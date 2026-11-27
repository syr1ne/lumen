//! In-memory rate limits for sign-in, sign-up, the public list pages, data
//! exports and the fetches people can start (previews, OPML downloads).
//!
//! Counts live in this process. With several replicas each keeps its own
//! counts, which loosens the limit by the replica count; that is acceptable
//! for a self-hosted server and avoids a database write per attempt.

use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};

use axum::{extract::FromRequestParts, http::request::Parts};

use crate::{
    AppState,
    auth::{client_addr, connect_addr},
    error::ApiError,
};

/// Failed sign-ins allowed per address (and per email + address) in the window.
const LOGIN_FAILURES: u32 = 5;
/// Failed sign-ins allowed per email from anywhere: looser, so a stranger
/// can't lock someone out with a handful of tries, yet it still stops
/// guessing from many addresses.
const LOGIN_FAILURES_PER_EMAIL: u32 = LOGIN_FAILURES * 6;
const LOGIN_WINDOW: Duration = Duration::from_secs(15 * 60);
/// Sign-ups allowed per address in the window.
const SIGNUPS: u32 = 5;
const SIGNUP_WINDOW: Duration = Duration::from_secs(60 * 60);
/// Requests to the public list pages allowed per address in the window.
const PUBLIC_REQUESTS: u32 = 120;
const PUBLIC_WINDOW: Duration = Duration::from_secs(60);
/// Fetches a person can start (previews, OPML and page downloads) in the
/// window: enough to try addresses by hand, not to use the server as a
/// crawler.
const FETCHES: u32 = 30;
const FETCH_WINDOW: Duration = Duration::from_secs(60);
/// Data exports allowed per account in the window (each reads everything
/// the account holds).
const EXPORTS: u32 = 5;
const EXPORT_WINDOW: Duration = Duration::from_secs(60 * 60);
/// Rule previews ("matches N of the last M") allowed per account in the
/// window: each scans up to 1,000 entries; the editor asks as you type.
const RULE_PREVIEWS: u32 = 60;
const RULE_PREVIEW_WINDOW: Duration = Duration::from_secs(60);
/// Test notifications allowed per account in the window (each waits for
/// every push service the account's browsers use).
const PUSH_TESTS: u32 = 5;
const PUSH_TEST_WINDOW: Duration = Duration::from_secs(60);
/// Most keys remembered; past this the oldest are dropped.
const MAX_TRACKED: usize = 50_000;

/// A counter key: the kind plus a hash of the value, so keys have a fixed
/// size however long the value (a client controls emails and addresses).
fn key(kind: &str, value: &str) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(value.as_bytes());
    let mut out = String::with_capacity(kind.len() + 33);
    out.push_str(kind);
    out.push(':');
    for b in &digest[..16] {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// A fixed-window counter per key.
#[derive(Debug)]
struct Counter {
    window: Duration,
    counts: Mutex<HashMap<String, (u32, Instant)>>,
}

impl Counter {
    fn new(window: Duration) -> Self {
        Self {
            window,
            counts: Mutex::new(HashMap::new()),
        }
    }

    /// Checks every key against its limit and, when none is over, counts
    /// this attempt against all of them, atomically, so parallel requests
    /// can't squeeze in extra tries. Returns false when limited.
    fn try_take(&self, keys: &[(String, u32)]) -> bool {
        let mut counts = self.counts.lock().expect("not poisoned");
        let window = self.window;
        counts.retain(|_, (_, at)| at.elapsed() < window);
        if keys
            .iter()
            .any(|(k, limit)| counts.get(k).is_some_and(|(n, _)| n >= limit))
        {
            return false;
        }
        if counts.len() + keys.len() > MAX_TRACKED {
            let mut by_age: Vec<(String, Instant)> =
                counts.iter().map(|(k, (_, at))| (k.clone(), *at)).collect();
            by_age.sort_by_key(|(_, at)| *at);
            for (k, _) in by_age.into_iter().take(MAX_TRACKED / 10) {
                counts.remove(&k);
            }
        }
        let now = Instant::now();
        for (k, _) in keys {
            let entry = counts.entry(k.clone()).or_insert((0, now));
            entry.0 += 1;
        }
        true
    }

    fn forget(&self, keys: &[String]) {
        let mut counts = self.counts.lock().expect("not poisoned");
        for k in keys {
            counts.remove(k);
        }
    }

    fn give_back(&self, key: &str) {
        let mut counts = self.counts.lock().expect("not poisoned");
        if let Some(entry) = counts.get_mut(key) {
            entry.0 = entry.0.saturating_sub(1);
        }
    }
}

#[derive(Debug)]
pub struct RateLimits {
    login: Counter,
    signup: Counter,
    public: Counter,
    export: Counter,
    rule_preview: Counter,
    fetch: Counter,
    push_test: Counter,
}

impl Default for RateLimits {
    fn default() -> Self {
        Self {
            login: Counter::new(LOGIN_WINDOW),
            signup: Counter::new(SIGNUP_WINDOW),
            public: Counter::new(PUBLIC_WINDOW),
            export: Counter::new(EXPORT_WINDOW),
            rule_preview: Counter::new(RULE_PREVIEW_WINDOW),
            fetch: Counter::new(FETCH_WINDOW),
            push_test: Counter::new(PUSH_TEST_WINDOW),
        }
    }
}

/// A sign-in attempt that was let through; report its outcome.
pub struct LoginAttempt<'a> {
    limits: &'a RateLimits,
    email_keys: [String; 2],
    addr_key: String,
}

impl LoginAttempt<'_> {
    /// A successful sign-in clears its email's failures and takes back the
    /// attempt counted against its address.
    pub fn succeeded(self) {
        self.limits.login.forget(&self.email_keys);
        self.limits.login.give_back(&self.addr_key);
    }
}

impl RateLimits {
    pub fn begin_login(&self, email: &str, addr: &str) -> Result<LoginAttempt<'_>, ApiError> {
        let email = email.trim().to_lowercase();
        let email_keys = [
            key("email", &email),
            key("email+addr", &format!("{email}|{addr}")),
        ];
        let addr_key = key("addr", addr);
        let keys = [
            (email_keys[0].clone(), LOGIN_FAILURES_PER_EMAIL),
            (email_keys[1].clone(), LOGIN_FAILURES),
            (addr_key.clone(), LOGIN_FAILURES * 4),
        ];
        if !self.login.try_take(&keys) {
            return Err(ApiError::too_many(
                "too many failed sign-ins; try again in a few minutes",
            ));
        }
        Ok(LoginAttempt {
            limits: self,
            email_keys,
            addr_key,
        })
    }

    pub fn take_signup(&self, addr: &str) -> Result<(), ApiError> {
        if self.signup.try_take(&[(key("addr", addr), SIGNUPS)]) {
            Ok(())
        } else {
            Err(ApiError::too_many(
                "too many sign-ups from this address; try again later",
            ))
        }
    }
}

impl RateLimits {
    /// Counts a request to the public list pages (or "subscribe to all")
    /// from `addr`.
    pub fn take_public(&self, addr: &str) -> Result<(), ApiError> {
        if self
            .public
            .try_take(&[(key("addr", addr), PUBLIC_REQUESTS)])
        {
            Ok(())
        } else {
            Err(ApiError::too_many(
                "too many requests from this address; try again in a minute",
            ))
        }
    }
}

impl RateLimits {
    /// Counts a fetch the user asked for (a feed or page preview, an OPML
    /// download).
    pub fn take_fetch(&self, user_id: i64) -> Result<(), ApiError> {
        if self
            .fetch
            .try_take(&[(key("user", &user_id.to_string()), FETCHES)])
        {
            Ok(())
        } else {
            Err(ApiError::too_many(
                "too many previews and downloads; try again in a minute",
            ))
        }
    }

    /// Counts a data export by `user_id`.
    pub fn take_export(&self, user_id: i64) -> Result<(), ApiError> {
        if self
            .export
            .try_take(&[(key("export", &user_id.to_string()), EXPORTS)])
        {
            Ok(())
        } else {
            Err(ApiError::too_many(
                "you exported your data several times this hour; try again later",
            ))
        }
    }
}

impl RateLimits {
    /// Counts a rule preview by `user_id`.
    pub fn take_rule_preview(&self, user_id: i64) -> Result<(), ApiError> {
        if self
            .rule_preview
            .try_take(&[(key("rule_preview", &user_id.to_string()), RULE_PREVIEWS)])
        {
            Ok(())
        } else {
            Err(ApiError::too_many(
                "too many rule previews; wait a moment and try again",
            ))
        }
    }
}

impl RateLimits {
    /// Counts a test notification by `user_id`.
    pub fn take_push_test(&self, user_id: i64) -> Result<(), ApiError> {
        if self
            .push_test
            .try_take(&[(key("push_test", &user_id.to_string()), PUSH_TESTS)])
        {
            Ok(())
        } else {
            Err(ApiError::too_many(
                "too many test notifications; wait a minute and try again",
            ))
        }
    }
}

/// The client's address (see [`client_addr`]).
pub struct ClientAddr(pub String);

impl FromRequestParts<AppState> for ClientAddr {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, s: &AppState) -> Result<Self, Self::Rejection> {
        Ok(ClientAddr(client_addr(
            s,
            &parts.headers,
            connect_addr(&parts.extensions),
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn login_failures_lock_then_success_clears() {
        let limits = RateLimits::default();
        for _ in 0..LOGIN_FAILURES {
            drop(limits.begin_login("a@x.io", "1.2.3.4").unwrap());
        }
        assert!(limits.begin_login("a@x.io", "1.2.3.4").is_err());
        // Another address may still try the same account.
        let attempt = limits.begin_login("A@x.io", "5.6.7.8").unwrap();
        attempt.succeeded();
        assert!(limits.begin_login("a@x.io", "5.6.7.8").is_ok());
    }

    #[test]
    fn public_limit_per_address() {
        let limits = RateLimits::default();
        for _ in 0..PUBLIC_REQUESTS {
            limits.take_public("1.1.1.1").unwrap();
        }
        assert!(limits.take_public("1.1.1.1").is_err());
        assert!(limits.take_public("2.2.2.2").is_ok());
    }

    #[test]
    fn fetch_limit_per_user() {
        let limits = RateLimits::default();
        for _ in 0..FETCHES {
            limits.take_fetch(1).unwrap();
        }
        assert!(limits.take_fetch(1).is_err());
        assert!(limits.take_fetch(2).is_ok());
    }

    #[test]
    fn export_limit_per_account() {
        let limits = RateLimits::default();
        for _ in 0..EXPORTS {
            limits.take_export(1).unwrap();
        }
        assert!(limits.take_export(1).is_err());
        assert!(limits.take_export(2).is_ok());
    }

    #[test]
    fn rule_preview_limit_per_account() {
        let limits = RateLimits::default();
        for _ in 0..RULE_PREVIEWS {
            limits.take_rule_preview(7).unwrap();
        }
        assert!(limits.take_rule_preview(7).is_err());
        assert!(limits.take_rule_preview(8).is_ok());
    }

    #[test]
    fn push_test_limit_per_account() {
        let limits = RateLimits::default();
        for _ in 0..PUSH_TESTS {
            limits.take_push_test(3).unwrap();
        }
        assert!(limits.take_push_test(3).is_err());
        assert!(limits.take_push_test(4).is_ok());
    }

    #[test]
    fn signup_limit_per_address() {
        let limits = RateLimits::default();
        for _ in 0..SIGNUPS {
            limits.take_signup("1.1.1.1").unwrap();
        }
        assert!(limits.take_signup("1.1.1.1").is_err());
        assert!(limits.take_signup("2.2.2.2").is_ok());
    }
}
