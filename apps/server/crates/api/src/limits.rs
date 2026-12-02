//! In-memory rate limits for sign-in, sign-up, data exports and the fetches
//! people can start (previews, OPML downloads).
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

/// Failed sign-ins allowed per address, per username + address and per
/// username + known device in the window.
const LOGIN_FAILURES: u32 = 5;
/// Failed sign-ins allowed per username from devices the account doesn't
/// know: this stops guessing from many addresses. Devices that signed in to
/// the account before skip it, so strangers can't lock the owner out.
const LOGIN_FAILURES_PER_USERNAME: u32 = LOGIN_FAILURES * 6;
const LOGIN_WINDOW: Duration = Duration::from_secs(15 * 60);
/// Sign-ups allowed per address in the window.
const SIGNUPS: u32 = 5;
const SIGNUP_WINDOW: Duration = Duration::from_secs(60 * 60);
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

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A counter key: the kind plus a hash of the value, so keys have a fixed
/// size however long the value (a client controls usernames and addresses).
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
            export: Counter::new(EXPORT_WINDOW),
            rule_preview: Counter::new(RULE_PREVIEW_WINDOW),
            fetch: Counter::new(FETCH_WINDOW),
            push_test: Counter::new(PUSH_TEST_WINDOW),
        }
    }
}

/// What vouches for a password attempt besides the password.
#[derive(Debug, Clone, Copy)]
pub enum Vouch<'a> {
    /// Nothing: a sign-in from a browser or app the account doesn't know.
    Stranger,
    /// A known device's key hash (checked against the store first).
    KnownDevice(&'a [u8]),
    /// A signed-in session confirming its own password.
    Session(i64),
}

/// A password attempt that was let through; report its outcome.
pub struct LoginAttempt<'a> {
    limits: &'a RateLimits,
    /// Cleared on success: the narrow counter this attempt was in.
    narrow_key: String,
    /// Wide counters this attempt was counted in; a success takes back its
    /// own count there (and only that).
    wide_keys: Vec<String>,
}

impl LoginAttempt<'_> {
    /// A success clears the narrow counter (username + address, device or
    /// session) and takes back its own count from the address and the
    /// username. Other failures on the username stay: the owner signing in
    /// mustn't give strangers a fresh round of guesses.
    pub fn succeeded(self) {
        self.limits
            .login
            .forget(std::slice::from_ref(&self.narrow_key));
        for k in &self.wide_keys {
            self.limits.login.give_back(k);
        }
    }
}

impl RateLimits {
    /// Counts an account-password attempt for `username` from `addr`.
    pub fn begin_login(
        &self,
        username: &str,
        addr: &str,
        vouch: Vouch<'_>,
    ) -> Result<LoginAttempt<'_>, ApiError> {
        let username = username.trim().to_lowercase();
        let narrow_key = match vouch {
            Vouch::Stranger => key("user+addr", &format!("{username}|{addr}")),
            Vouch::KnownDevice(hash) => key("user+device", &format!("{username}|{}", hex(hash))),
            Vouch::Session(id) => key("user+session", &format!("{username}|{id}")),
        };
        let mut wide = vec![(key("addr", addr), LOGIN_FAILURES * 4)];
        if matches!(vouch, Vouch::Stranger) {
            wide.push((key("user", &username), LOGIN_FAILURES_PER_USERNAME));
        }
        self.begin(
            narrow_key,
            wide,
            "too many failed sign-ins; try again in a few minutes",
        )
    }

    /// Counts a hidden-feeds password attempt. It has its own counters: a
    /// sign-in with the account password must not reset them (the hidden
    /// password exists to stop someone who knows that one).
    pub fn begin_unlock(&self, user_id: i64, addr: &str) -> Result<LoginAttempt<'_>, ApiError> {
        self.begin(
            key("unlock+addr", &format!("{user_id}|{addr}")),
            vec![(
                key("unlock", &user_id.to_string()),
                LOGIN_FAILURES_PER_USERNAME,
            )],
            "too many wrong passwords; try again in a few minutes",
        )
    }

    fn begin(
        &self,
        narrow_key: String,
        wide: Vec<(String, u32)>,
        refusal: &'static str,
    ) -> Result<LoginAttempt<'_>, ApiError> {
        let mut keys = wide.clone();
        keys.push((narrow_key.clone(), LOGIN_FAILURES));
        if !self.login.try_take(&keys) {
            return Err(ApiError::too_many(refusal));
        }
        Ok(LoginAttempt {
            limits: self,
            narrow_key,
            wide_keys: wide.into_iter().map(|(k, _)| k).collect(),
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
    /// Counts one use of `counter` by `user_id`, or answers 429 with
    /// `message`.
    fn take_per_user(
        counter: &Counter,
        kind: &str,
        user_id: i64,
        limit: u32,
        message: &'static str,
    ) -> Result<(), ApiError> {
        if counter.try_take(&[(key(kind, &user_id.to_string()), limit)]) {
            Ok(())
        } else {
            Err(ApiError::too_many(message))
        }
    }

    /// Counts a fetch the user asked for (a feed or page preview, an OPML
    /// download).
    pub fn take_fetch(&self, user_id: i64) -> Result<(), ApiError> {
        Self::take_per_user(
            &self.fetch,
            "user",
            user_id,
            FETCHES,
            "too many previews and downloads; try again in a minute",
        )
    }

    /// Counts a data export by `user_id`.
    pub fn take_export(&self, user_id: i64) -> Result<(), ApiError> {
        Self::take_per_user(
            &self.export,
            "export",
            user_id,
            EXPORTS,
            "you exported your data several times this hour; try again later",
        )
    }

    /// Counts a rule preview by `user_id`.
    pub fn take_rule_preview(&self, user_id: i64) -> Result<(), ApiError> {
        Self::take_per_user(
            &self.rule_preview,
            "rule_preview",
            user_id,
            RULE_PREVIEWS,
            "too many rule previews; wait a moment and try again",
        )
    }

    /// Counts a test notification by `user_id`.
    pub fn take_push_test(&self, user_id: i64) -> Result<(), ApiError> {
        Self::take_per_user(
            &self.push_test,
            "push_test",
            user_id,
            PUSH_TESTS,
            "too many test notifications; wait a minute and try again",
        )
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
    fn login_failures_lock_per_address_then_success_clears() {
        let limits = RateLimits::default();
        for _ in 0..LOGIN_FAILURES {
            drop(
                limits
                    .begin_login("alpha", "1.2.3.4", Vouch::Stranger)
                    .unwrap(),
            );
        }
        assert!(
            limits
                .begin_login("alpha", "1.2.3.4", Vouch::Stranger)
                .is_err()
        );
        // Another address may still try the same account.
        let attempt = limits
            .begin_login("ALPHA", "5.6.7.8", Vouch::Stranger)
            .unwrap();
        attempt.succeeded();
        assert!(
            limits
                .begin_login("alpha", "5.6.7.8", Vouch::Stranger)
                .is_ok()
        );
    }

    #[test]
    fn strangers_cant_lock_out_a_known_device() {
        let limits = RateLimits::default();
        // Guessing from many addresses locks the username for strangers…
        for i in 0..LOGIN_FAILURES_PER_USERNAME {
            drop(
                limits
                    .begin_login("alpha", &format!("10.0.0.{i}"), Vouch::Stranger)
                    .unwrap(),
            );
        }
        assert!(
            limits
                .begin_login("alpha", "10.0.1.1", Vouch::Stranger)
                .is_err()
        );
        assert!(
            limits
                .begin_login("bravo", "10.0.1.1", Vouch::Stranger)
                .is_ok()
        );
        // …but not for the owner's devices or a signed-in session.
        let owner = limits
            .begin_login("alpha", "192.0.2.7", Vouch::KnownDevice(b"key"))
            .unwrap();
        owner.succeeded();
        assert!(
            limits
                .begin_login("alpha", "192.0.2.7", Vouch::Session(9))
                .is_ok()
        );
        // The owner signing in doesn't give strangers a fresh round.
        assert!(
            limits
                .begin_login("alpha", "10.0.1.2", Vouch::Stranger)
                .is_err()
        );
        // A known device still has its own narrow limit.
        for _ in 0..LOGIN_FAILURES {
            drop(
                limits
                    .begin_login("alpha", "192.0.2.8", Vouch::KnownDevice(b"other"))
                    .unwrap(),
            );
        }
        assert!(
            limits
                .begin_login("alpha", "192.0.2.9", Vouch::KnownDevice(b"other"))
                .is_err()
        );
    }

    #[test]
    fn a_success_doesnt_use_up_a_guess() {
        let limits = RateLimits::default();
        for i in 0..LOGIN_FAILURES_PER_USERNAME * 2 {
            limits
                .begin_login("alpha", &format!("10.1.0.{i}"), Vouch::Stranger)
                .unwrap()
                .succeeded();
        }
        for i in 0..LOGIN_FAILURES_PER_USERNAME {
            drop(
                limits
                    .begin_login("alpha", &format!("10.2.0.{i}"), Vouch::Stranger)
                    .unwrap(),
            );
        }
        assert!(
            limits
                .begin_login("alpha", "10.3.0.1", Vouch::Stranger)
                .is_err()
        );
    }

    #[test]
    fn hidden_unlock_has_its_own_counters() {
        let limits = RateLimits::default();
        for _ in 0..LOGIN_FAILURES {
            drop(limits.begin_unlock(1, "1.2.3.4").unwrap());
        }
        assert!(limits.begin_unlock(1, "1.2.3.4").is_err());
        // Signing in with the account password doesn't reset them…
        limits
            .begin_login("alpha", "1.2.3.4", Vouch::Stranger)
            .unwrap()
            .succeeded();
        assert!(limits.begin_unlock(1, "1.2.3.4").is_err());
        // …and failed unlocks don't count against signing in.
        assert!(
            limits
                .begin_login("alpha", "1.2.3.4", Vouch::Stranger)
                .is_ok()
        );
        assert!(limits.begin_unlock(2, "1.2.3.4").is_ok());
        // Across addresses, the account's unlock limit still holds.
        for i in 0..LOGIN_FAILURES_PER_USERNAME {
            drop(
                limits
                    .begin_unlock(3, &format!("10.0.0.{i}"))
                    .unwrap_or_else(|_| panic!("attempt {i}")),
            );
        }
        assert!(limits.begin_unlock(3, "10.9.9.9").is_err());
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
