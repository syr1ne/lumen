//! In-memory rate limits for sign-in, sign-up, data exports and the fetches
//! people can start (previews, OPML downloads, full texts, transcripts, the
//! image proxy's), and caps on what one account may have under way at once
//! (event streams, large image downloads).
//!
//! Counts live in this process. With several replicas each keeps its own
//! counts, which loosens the limit by the replica count; that is acceptable
//! for a self-hosted server and avoids a database write per attempt.

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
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
/// Rule previews ("matches N of the last M") and one-entry tests allowed
/// per account in the window: each compiles the rule's patterns, a preview
/// scans up to 1,000 entries; the editor asks as you type.
const RULE_PREVIEWS: u32 = 60;
const RULE_PREVIEW_WINDOW: Duration = Duration::from_secs(60);
/// Test notifications allowed per account in the window (each waits for
/// every push service the account's browsers use).
const PUSH_TESTS: u32 = 5;
const PUSH_TEST_WINDOW: Duration = Duration::from_secs(60);
/// Full texts and transcripts fetched per account in the window: each
/// fetches a page the entry links to (a full text already stored costs
/// nothing). One a second is far more than anyone reads.
pub const READER_FETCHES: u32 = 60;
const READER_FETCH_WINDOW: Duration = Duration::from_secs(60);
/// Pictures the image proxy fetches from their hosts per account in the
/// window. Pictures in the cache, copies already under way (another tile's
/// or another account's, a pending one asked again: joining fetches nothing
/// more, so it is free even past the limit) and copies made from kept ones
/// cost nothing; the fetch is counted to the request that starts the work,
/// before it starts, so past the limit none can be started. One download
/// makes a grid tile's low-resolution and sharp copies: a
/// page of 50 new pictures costs about 50, one seen before nothing. Ten new
/// pictures a second for a minute is more than scrolling the Pictures view
/// asks; a script using the server to crawl images stops here.
pub const IMAGE_FETCHES: u32 = 600;
const IMAGE_FETCH_WINDOW: Duration = Duration::from_secs(60);
/// Originals larger than the proxy's usual limit (up to 256 MB for a
/// thumbnail, 64 MB for Download) one account downloads at once. The server
/// downloads three at a time, so one account never holds them all.
pub const BIG_IMAGES_PER_ACCOUNT: usize = 2;
/// Event streams one account may have open at once: every tab and device
/// holds one, so this is far more than a person uses.
pub const EVENT_STREAMS: usize = 16;
/// What a refused event stream is told to wait.
const EVENT_STREAM_RETRY: Duration = Duration::from_secs(30);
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
    /// can't squeeze in extra tries. When limited, how long until every key
    /// over its limit starts a new window.
    fn try_take(&self, keys: &[(String, u32)]) -> Result<(), Duration> {
        let mut counts = self.counts.lock().expect("not poisoned");
        let window = self.window;
        counts.retain(|_, (_, at)| at.elapsed() < window);
        let wait = keys
            .iter()
            .filter_map(|(k, limit)| counts.get(k).filter(|(n, _)| n >= limit))
            .map(|(_, at)| window.saturating_sub(at.elapsed()))
            .max();
        if let Some(wait) = wait {
            return Err(wait);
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
        Ok(())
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

    #[cfg(test)]
    fn count(&self, key: &str) -> u32 {
        let counts = self.counts.lock().expect("not poisoned");
        counts
            .get(key)
            .filter(|(_, at)| at.elapsed() < self.window)
            .map_or(0, |(n, _)| *n)
    }
}

/// How many of something each account has under way at once.
#[derive(Debug, Default)]
struct InUse(Mutex<HashMap<i64, usize>>);

impl InUse {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<i64, usize>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// One more for `user`, unless they have `limit` under way already.
    fn begin(self: &Arc<Self>, user: i64, limit: usize) -> Option<Slot> {
        let mut map = self.lock();
        let n = map.entry(user).or_insert(0);
        if *n >= limit {
            return None;
        }
        *n += 1;
        Some(Slot {
            owner: self.clone(),
            user,
        })
    }

    #[cfg(test)]
    fn count(&self, user: i64) -> usize {
        self.lock().get(&user).copied().unwrap_or(0)
    }
}

/// One thing under way for an account; dropping it ends it.
#[derive(Debug)]
pub struct Slot {
    owner: Arc<InUse>,
    user: i64,
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut map = self.owner.lock();
        if let Some(n) = map.get_mut(&self.user) {
            *n = n.saturating_sub(1);
            if *n == 0 {
                map.remove(&self.user);
            }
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
    reader_fetch: Counter,
    event_streams: Arc<InUse>,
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
            reader_fetch: Counter::new(READER_FETCH_WINDOW),
            event_streams: Arc::default(),
        }
    }
}

/// The image proxy's per-account limits ([`IMAGE_FETCHES`],
/// [`BIG_IMAGES_PER_ACCOUNT`]). The image loader holds them, so every
/// clone of it shares them.
#[derive(Debug)]
pub struct ImageLimits {
    fetches: Counter,
    big: Arc<InUse>,
}

impl Default for ImageLimits {
    fn default() -> Self {
        Self {
            fetches: Counter::new(IMAGE_FETCH_WINDOW),
            big: Arc::default(),
        }
    }
}

impl ImageLimits {
    fn fetch_key(user_id: i64) -> String {
        key("image", &user_id.to_string())
    }

    /// Counts a fetch from an image's host for `user_id`; when their
    /// budget is spent, how long until it is renewed.
    pub fn take_fetch(&self, user_id: i64) -> Result<(), Duration> {
        self.fetches
            .try_take(&[(Self::fetch_key(user_id), IMAGE_FETCHES)])
    }

    /// Takes back a fetch counted for work that didn't go ahead.
    pub fn give_back_fetch(&self, user_id: i64) {
        self.fetches.give_back(&Self::fetch_key(user_id));
    }

    /// A large original download for `user_id`, unless they have
    /// [`BIG_IMAGES_PER_ACCOUNT`] under way already.
    pub fn begin_big(&self, user_id: i64) -> Option<Slot> {
        self.big.begin(user_id, BIG_IMAGES_PER_ACCOUNT)
    }

    /// Counts a fetch for `user_id` before work that may fetch starts
    /// ([`FetchCharge`]); when their budget is spent, how long until it is
    /// renewed.
    pub fn charge_fetch(self: &Arc<Self>, user_id: i64) -> Result<FetchCharge, Duration> {
        self.take_fetch(user_id)?;
        Ok(FetchCharge {
            counted: Some((self.clone(), user_id)),
            spent: AtomicBool::new(false),
        })
    }

    /// Fetches counted for `user_id` in the current window (tests).
    #[cfg(test)]
    pub fn fetches_taken(&self, user_id: i64) -> u32 {
        self.fetches.count(&Self::fetch_key(user_id))
    }
}

/// A fetch counted against an account's image budget before the work that
/// may make it starts, so an account whose budget is spent can't start any.
/// Given back when dropped unless the work spent it ([`Self::spend`]):
/// work that needed nothing from the host (the copy was kept meanwhile),
/// or that the account didn't start after all (it joined the same work
/// under way), costs nothing.
#[derive(Debug)]
pub struct FetchCharge {
    counted: Option<(Arc<ImageLimits>, i64)>,
    spent: AtomicBool,
}

impl FetchCharge {
    /// Nothing counted: the server's own work, or work that needs nothing
    /// from the host.
    pub fn free() -> Self {
        Self {
            counted: None,
            spent: AtomicBool::new(false),
        }
    }

    /// The work fetched from the host: the fetch stays counted.
    pub fn spend(&self) {
        self.spent.store(true, Ordering::Relaxed);
    }

    /// Whether the work fetched from the host.
    pub fn is_spent(&self) -> bool {
        self.spent.load(Ordering::Relaxed)
    }

    /// Gives the fetch back once dropped, even if the work spent it.
    pub fn refund(&self) {
        self.spent.store(false, Ordering::Relaxed);
    }
}

impl Drop for FetchCharge {
    fn drop(&mut self) {
        if let Some((limits, user_id)) = &self.counted
            && !self.is_spent()
        {
            limits.give_back_fetch(*user_id);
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
        if self.login.try_take(&keys).is_err() {
            return Err(ApiError::too_many(refusal));
        }
        Ok(LoginAttempt {
            limits: self,
            narrow_key,
            wide_keys: wide.into_iter().map(|(k, _)| k).collect(),
        })
    }

    pub fn take_signup(&self, addr: &str) -> Result<(), ApiError> {
        if self
            .signup
            .try_take(&[(key("addr", addr), SIGNUPS)])
            .is_ok()
        {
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
    /// `message` and when to try again.
    fn take_per_user(
        counter: &Counter,
        kind: &str,
        user_id: i64,
        limit: u32,
        message: &'static str,
    ) -> Result<(), ApiError> {
        counter
            .try_take(&[(key(kind, &user_id.to_string()), limit)])
            .map_err(|wait| ApiError::too_many(message).retry_after(wait))
    }

    /// Counts a full text or transcript `user_id` has the server fetch.
    pub fn take_reader_fetch(&self, user_id: i64) -> Result<(), ApiError> {
        Self::take_per_user(
            &self.reader_fetch,
            "reader_fetch",
            user_id,
            READER_FETCHES,
            "too many full texts and transcripts fetched; try again in a minute",
        )
    }

    /// An event stream for `user_id`, open until the slot is dropped; 429
    /// once they have [`EVENT_STREAMS`] open. The new one is refused rather
    /// than the oldest closed: clients reconnect a stream that ends at once,
    /// so closing one would only move the problem to another tab, round and
    /// round, while a refused client backs off and tries again later.
    pub fn begin_event_stream(&self, user_id: i64) -> Result<Slot, ApiError> {
        self.event_streams
            .begin(user_id, EVENT_STREAMS)
            .ok_or_else(|| {
                ApiError::too_many("too many live update streams open for this account")
                    .retry_after(EVENT_STREAM_RETRY)
            })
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

    #[test]
    fn per_account_refusals_say_when_to_try_again() {
        let limits = RateLimits::default();
        for _ in 0..PUSH_TESTS {
            limits.take_push_test(5).unwrap();
        }
        let refused = limits.take_push_test(5).unwrap_err();
        assert_eq!(refused.status(), axum::http::StatusCode::TOO_MANY_REQUESTS);
        let resp = axum::response::IntoResponse::into_response(refused);
        let secs: u64 = resp.headers()[axum::http::header::RETRY_AFTER]
            .to_str()
            .unwrap()
            .parse()
            .unwrap();
        assert!((1..=PUSH_TEST_WINDOW.as_secs()).contains(&secs), "{secs}");
    }

    #[test]
    fn reader_fetch_limit_per_account() {
        let limits = RateLimits::default();
        for _ in 0..READER_FETCHES {
            limits.take_reader_fetch(1).unwrap();
        }
        assert!(limits.take_reader_fetch(1).is_err());
        assert!(limits.take_reader_fetch(2).is_ok());
    }

    #[test]
    fn image_fetch_budget_per_account() {
        let limits = ImageLimits::default();
        for _ in 0..IMAGE_FETCHES {
            limits.take_fetch(1).unwrap();
        }
        let wait = limits.take_fetch(1).unwrap_err();
        assert!(wait <= IMAGE_FETCH_WINDOW);
        assert!(limits.take_fetch(2).is_ok());
        // A fetch that didn't go ahead is taken back.
        limits.give_back_fetch(1);
        assert!(limits.take_fetch(1).is_ok());
        assert!(limits.take_fetch(1).is_err());
    }

    /// A fetch counted before work starts stays counted only if the work
    /// fetched; one refunded or never spent is given back.
    #[test]
    fn image_fetch_charges_are_given_back_unless_spent() {
        let limits = Arc::new(ImageLimits::default());
        let spent = limits.charge_fetch(1).unwrap();
        spent.spend();
        drop(spent);
        assert_eq!(limits.fetches_taken(1), 1);
        drop(limits.charge_fetch(1).unwrap());
        assert_eq!(limits.fetches_taken(1), 1, "unspent: given back");
        let refunded = limits.charge_fetch(1).unwrap();
        refunded.spend();
        refunded.refund();
        drop(refunded);
        assert_eq!(limits.fetches_taken(1), 1, "refunded: given back");
        // Over budget: nothing to charge.
        for _ in 1..IMAGE_FETCHES {
            limits.take_fetch(1).unwrap();
        }
        assert!(limits.charge_fetch(1).is_err());
        assert_eq!(limits.fetches_taken(1), IMAGE_FETCHES);
        drop(FetchCharge::free());
        assert_eq!(limits.fetches_taken(1), IMAGE_FETCHES);
    }

    #[test]
    fn large_image_downloads_per_account() {
        let limits = ImageLimits::default();
        let held: Vec<Slot> = (0..BIG_IMAGES_PER_ACCOUNT)
            .map(|_| limits.begin_big(1).unwrap())
            .collect();
        assert!(limits.begin_big(1).is_none());
        // Another account isn't held up.
        let other = limits.begin_big(2).unwrap();
        drop(held);
        assert_eq!(limits.big.count(1), 0);
        assert!(limits.begin_big(1).is_some());
        drop(other);
        assert_eq!(limits.big.count(2), 0);
        assert!(
            limits.big.lock().is_empty(),
            "nothing kept for idle accounts"
        );
    }

    #[test]
    fn event_streams_per_account() {
        let limits = RateLimits::default();
        let mut open: Vec<Slot> = (0..EVENT_STREAMS)
            .map(|_| limits.begin_event_stream(1).unwrap())
            .collect();
        let refused = limits.begin_event_stream(1).unwrap_err();
        assert_eq!(refused.status(), axum::http::StatusCode::TOO_MANY_REQUESTS);
        assert!(limits.begin_event_stream(2).is_ok());
        // A closed stream frees its place.
        open.pop();
        open.push(limits.begin_event_stream(1).unwrap());
        assert_eq!(limits.event_streams.count(1), EVENT_STREAMS);
    }
}
