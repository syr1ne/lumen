//! Accounts (ADR 0009): Argon2id passwords, sessions and API tokens (only
//! their SHA-256 is stored), setup, sign-up, sign-in with throttling, and
//! account administration.

use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};

use argon2::{
    Argon2,
    password_hash::{PasswordHasher, PasswordVerifier, phc::PasswordHash},
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use lumen_db::accounts::SessionUser;
use lumen_types::{
    AdminNewUser, AdminUserPatch, NewAccount, PASSWORD_MIN, ProfilePatch, ServerSettings,
    TokenKind, User,
};
use sha2::{Digest, Sha256};

use crate::{Engine, EngineError, EngineResult};

/// Browser sessions last this long without use.
pub const SESSION_DAYS: i64 = 30;
/// Failed sign-ins allowed per email or address in `WINDOW`.
const MAX_FAILURES: u32 = 5;
const WINDOW: Duration = Duration::from_secs(15 * 60);
/// Most failure records kept; past this, the oldest are dropped.
const MAX_TRACKED: usize = 50_000;

fn invalid(m: impl Into<String>) -> EngineError {
    EngineError::Invalid(m.into())
}

/// SHA-256 (hex) of a session token, as stored.
pub fn token_hash(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

/// A new random token (256 bits) and its hash.
pub fn new_token() -> (String, String) {
    let mut b = [0u8; 32];
    getrandom::fill(&mut b).expect("the OS random number generator works");
    let token = format!("lmn_{}", URL_SAFE_NO_PAD.encode(b));
    let hash = token_hash(&token);
    (token, hash)
}

async fn hash_password(password: String) -> EngineResult<String> {
    tokio::task::spawn_blocking(move || {
        Argon2::default()
            .hash_password(password.as_bytes())
            .map(|h| h.to_string())
            .map_err(|e| EngineError::Other(anyhow::anyhow!("hashing failed: {e}")))
    })
    .await
    .map_err(|e| EngineError::Other(e.into()))?
}

async fn verify_password(password: String, hash: String) -> bool {
    tokio::task::spawn_blocking(move || {
        PasswordHash::new(&hash)
            .map(|h| {
                Argon2::default()
                    .verify_password(password.as_bytes(), &h)
                    .is_ok()
            })
            .unwrap_or(false)
    })
    .await
    .unwrap_or(false)
}

/// A real hash to verify against when an account doesn't exist, so a wrong
/// email takes as long as a wrong password.
async fn dummy_hash() -> String {
    static H: tokio::sync::OnceCell<String> = tokio::sync::OnceCell::const_new();
    H.get_or_init(|| async {
        hash_password("not a real password".into())
            .await
            .unwrap_or_default()
    })
    .await
    .clone()
}

fn check_password(p: &str) -> EngineResult<()> {
    if p.chars().count() < PASSWORD_MIN {
        return Err(invalid(format!(
            "the password needs at least {PASSWORD_MIN} characters"
        )));
    }
    if p.len() > 1024 {
        return Err(invalid("that password is too long"));
    }
    Ok(())
}

fn check_email(e: &str) -> EngineResult<String> {
    let e = e.trim().to_lowercase();
    let ok = e.len() <= 254
        && e.split_once('@').is_some_and(|(a, d)| {
            !a.is_empty() && d.contains('.') && !d.starts_with('.') && !d.ends_with('.')
        })
        && !e.contains(char::is_whitespace);
    if !ok {
        return Err(invalid("enter a valid email address"));
    }
    Ok(e)
}

/// Recent sign-in attempts by key (email, email + address, address), kept
/// per engine.
pub(crate) type Attempts = Mutex<HashMap<String, (u32, Instant)>>;

/// Sign-in attempts allowed per window for one key.
fn limit_for(key: &str) -> u32 {
    // The per-email ceiling is looser, so a stranger can't lock someone out
    // with a handful of tries, but it still stops guessing from many places.
    if key.starts_with("email:") {
        MAX_FAILURES * 6
    } else {
        MAX_FAILURES
    }
}

/// Check the limits and count this attempt, atomically: parallel requests
/// can't squeeze in extra guesses. Returns false when throttled.
fn begin_attempt(attempts: &Attempts, keys: &[String]) -> bool {
    let mut f = attempts.lock().unwrap();
    f.retain(|_, (_, at)| at.elapsed() < WINDOW);
    if keys
        .iter()
        .any(|k| f.get(k).is_some_and(|(n, _)| *n >= limit_for(k)))
    {
        return false;
    }
    drop(f);
    record_attempt(attempts, keys);
    true
}

fn record_attempt(attempts: &Attempts, keys: &[String]) {
    let mut f = attempts.lock().unwrap();
    if f.len() >= MAX_TRACKED {
        f.retain(|_, (_, at)| at.elapsed() < WINDOW);
        if f.len() >= MAX_TRACKED {
            let mut by_age: Vec<(String, Instant)> =
                f.iter().map(|(k, (_, at))| (k.clone(), *at)).collect();
            by_age.sort_by_key(|(_, at)| *at);
            for (k, _) in by_age.into_iter().take(MAX_TRACKED / 10) {
                f.remove(&k);
            }
        }
    }
    for k in keys {
        let e = f.entry(k.clone()).or_insert((0, Instant::now()));
        e.0 += 1;
        e.1 = Instant::now();
    }
}

/// A successful sign-in: forget its email's failures and take back the
/// attempt counted against its address.
fn attempt_succeeded(attempts: &Attempts, email_keys: &[String], addr_key: &str) {
    let mut f = attempts.lock().unwrap();
    for k in email_keys {
        f.remove(k);
    }
    if let Some(e) = f.get_mut(addr_key) {
        e.0 = e.0.saturating_sub(1);
    }
}

impl Engine {
    pub async fn server_settings(&self) -> EngineResult<ServerSettings> {
        Ok(self.db().settings().await?)
    }

    /// Create the first account (an admin). The library from before accounts
    /// existed becomes theirs.
    pub async fn setup(&self, a: &NewAccount) -> EngineResult<User> {
        if self.db().user_count().await? > 0 {
            return Err(EngineError::Forbidden("Lumen is already set up".into()));
        }
        let email = check_email(&a.email)?;
        check_password(&a.password)?;
        let hash = hash_password(a.password.clone()).await?;
        let user = self
            .db()
            .create_first_user(&email, &a.name, &hash)
            .await?
            .ok_or_else(|| EngineError::Forbidden("Lumen is already set up".into()))?;
        self.db().claim_unowned(user.id).await?;
        self.refresh_network_policy().await;
        Ok(user)
    }

    /// Create an account through open sign-up.
    pub async fn signup(&self, a: &NewAccount) -> EngineResult<User> {
        if self.db().user_count().await? == 0 {
            return self.setup(a).await;
        }
        if !self.server_settings().await?.allow_signup {
            return Err(EngineError::Forbidden(
                "sign-up is closed; ask an admin for an account".into(),
            ));
        }
        let email = check_email(&a.email)?;
        check_password(&a.password)?;
        let hash = hash_password(a.password.clone()).await?;
        let user = self.db().create_user(&email, &a.name, &hash, false).await?;
        self.refresh_network_policy().await;
        Ok(user)
    }

    /// Check an email and password. `addr` is the client's address (for
    /// throttling).
    pub async fn login(&self, email: &str, password: &str, addr: &str) -> EngineResult<User> {
        let email_l = email.trim().to_lowercase();
        let addr_key = format!("addr:{addr}");
        let email_keys = [
            format!("email:{email_l}"),
            format!("email+addr:{email_l}|{addr}"),
        ];
        let keys = [
            email_keys[0].clone(),
            email_keys[1].clone(),
            addr_key.clone(),
        ];
        if !begin_attempt(&self.0.login_attempts, &keys) {
            return Err(EngineError::Forbidden(
                "too many failed sign-ins; try again in a few minutes".into(),
            ));
        }
        let found = self.db().user_by_email(email).await?;
        let ok = match &found {
            Some((u, hash)) if !u.disabled => {
                verify_password(password.to_string(), hash.clone()).await
            }
            // Spend the same time when the account doesn't exist.
            _ => {
                let _ = verify_password(password.to_string(), dummy_hash().await).await;
                false
            }
        };
        if !ok {
            return Err(EngineError::Unauthorized);
        }
        attempt_succeeded(&self.0.login_attempts, &email_keys, &addr_key);
        Ok(found.expect("checked above").0)
    }

    /// Start a session (browser) or issue an API token for `uid`.
    pub async fn issue_token(
        &self,
        uid: i64,
        kind: TokenKind,
        name: &str,
        user_agent: Option<&str>,
    ) -> EngineResult<(String, i64)> {
        let (token, hash) = new_token();
        let expires = match kind {
            TokenKind::Browser => Some(lumen_db::now_ms() + SESSION_DAYS * 86_400_000),
            TokenKind::Token => None,
        };
        let id = self
            .db()
            .create_session(uid, &hash, kind, name, user_agent, expires)
            .await?;
        Ok((token, id))
    }

    /// The user a token belongs to (browser sessions are extended).
    pub async fn authenticate(&self, token: &str) -> EngineResult<Option<SessionUser>> {
        let extend = lumen_db::now_ms() + SESSION_DAYS * 86_400_000;
        Ok(self
            .db()
            .session_user(&token_hash(token), Some(extend))
            .await?)
    }

    pub async fn change_password(
        &self,
        uid: i64,
        current: &str,
        new: &str,
        keep_session: i64,
    ) -> EngineResult<()> {
        let hash = self.db().password_hash(uid).await?;
        if !verify_password(current.to_string(), hash).await {
            return Err(invalid("the current password is wrong"));
        }
        check_password(new)?;
        let h = hash_password(new.to_string()).await?;
        self.db().set_password_hash(uid, &h).await?;
        // Sign out everywhere else.
        self.db().delete_sessions(uid, Some(keep_session)).await?;
        Ok(())
    }

    pub async fn update_profile(&self, uid: i64, p: &ProfilePatch) -> EngineResult<User> {
        let email = match p.email.as_deref() {
            Some(e) => {
                let e = check_email(e)?;
                let user = self.db().user(uid).await?;
                if e != user.email.to_lowercase() {
                    let hash = self.db().password_hash(uid).await?;
                    let pw = p.password.clone().unwrap_or_default();
                    if !verify_password(pw, hash).await {
                        return Err(invalid("enter your password to change the email"));
                    }
                }
                Some(e)
            }
            None => None,
        };
        Ok(self
            .db()
            .update_user(uid, p.name.as_deref(), email.as_deref(), None, None)
            .await?)
    }

    // ── Admin ──────────────────────────────────────────────────────────────

    pub async fn admin_create_user(&self, u: &AdminNewUser) -> EngineResult<User> {
        let email = check_email(&u.email)?;
        check_password(&u.password)?;
        let hash = hash_password(u.password.clone()).await?;
        let user = self
            .db()
            .create_user(&email, &u.name, &hash, u.admin)
            .await?;
        self.refresh_network_policy().await;
        Ok(user)
    }

    pub async fn admin_update_user(
        &self,
        acting: i64,
        id: i64,
        p: &AdminUserPatch,
    ) -> EngineResult<User> {
        let target = self.db().user(id).await?;
        let losing_admin = target.admin
            && !target.disabled
            && (p.admin == Some(false) || p.disabled == Some(true));
        if losing_admin && self.db().admin_count().await? <= 1 {
            return Err(invalid("Lumen needs at least one active admin"));
        }
        if id == acting && p.disabled == Some(true) {
            return Err(invalid("you can't disable your own account"));
        }
        if let Some(pw) = &p.password {
            check_password(pw)?;
            let h = hash_password(pw.clone()).await?;
            self.db().set_password_hash(id, &h).await?;
            self.db().delete_sessions(id, None).await?;
        }
        let user = self
            .db()
            .update_user(id, p.name.as_deref(), None, p.admin, p.disabled)
            .await?;
        if user.disabled {
            self.db().delete_sessions(id, None).await?;
        }
        Ok(user)
    }

    pub async fn admin_delete_user(&self, acting: i64, id: i64) -> EngineResult<()> {
        if id == acting {
            return Err(invalid("you can't delete your own account here"));
        }
        let target = self.db().user(id).await?;
        if target.admin && self.db().admin_count().await? <= 1 {
            return Err(invalid("Lumen needs at least one active admin"));
        }
        self.db().delete_user(id).await?;
        self.refresh_network_policy().await;
        Ok(())
    }

    /// Give an account a new random password (the `reset-password` command
    /// for when nobody can sign in). Ends its sessions; returns the password.
    pub async fn reset_password(&self, email: &str) -> EngineResult<String> {
        let (user, _) = self
            .db()
            .user_by_email(email)
            .await?
            .ok_or_else(|| invalid(format!("no account uses {}", email.trim())))?;
        let mut b = [0u8; 15];
        getrandom::fill(&mut b).expect("the OS random number generator works");
        let password = URL_SAFE_NO_PAD.encode(b);
        let h = hash_password(password.clone()).await?;
        self.db().set_password_hash(user.id, &h).await?;
        self.db().delete_sessions(user.id, None).await?;
        Ok(password)
    }

    /// Delete your own account and everything in it.
    pub async fn delete_own_account(&self, uid: i64, password: &str) -> EngineResult<()> {
        let hash = self.db().password_hash(uid).await?;
        if !verify_password(password.to_string(), hash).await {
            return Err(invalid("the password is wrong"));
        }
        let me = self.db().user(uid).await?;
        if me.admin && self.db().admin_count().await? <= 1 && self.db().user_count().await? > 1 {
            return Err(invalid(
                "make someone else an admin before deleting the last admin account",
            ));
        }
        self.db().delete_user(uid).await?;
        self.refresh_network_policy().await;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn passwords_and_tokens() {
        let h = hash_password("correct horse".into()).await.unwrap();
        assert!(h.starts_with("$argon2id$"));
        assert!(verify_password("correct horse".into(), h.clone()).await);
        assert!(!verify_password("wrong".into(), h).await);
        let (t, hash) = new_token();
        assert!(t.starts_with("lmn_") && t.len() > 40);
        assert_eq!(token_hash(&t), hash);
        assert_eq!(check_email(" Me@Example.COM ").unwrap(), "me@example.com");
        assert!(check_email("nope").is_err());
        assert!(check_password("short").is_err());
    }
}
