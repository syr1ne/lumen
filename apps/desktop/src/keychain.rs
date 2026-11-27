//! The device token, in the OS keychain (macOS Keychain, Windows Credential
//! Manager, the Secret Service on Linux), one entry per server origin. The
//! token never reaches the web view.

const SERVICE: &str = "io.github.s1ngularitarians.lumen";

/// Where tokens are kept. The real one is the OS keychain; tests use memory.
pub trait TokenStore: Send + Sync {
    fn get(&self, origin: &str) -> Option<String>;
    fn set(&self, origin: &str, token: &str) -> Result<(), String>;
    fn delete(&self, origin: &str);
}

pub struct OsKeychain;

impl TokenStore for OsKeychain {
    fn get(&self, origin: &str) -> Option<String> {
        let entry = keyring::Entry::new(SERVICE, origin).ok()?;
        match entry.get_password() {
            Ok(token) => Some(token),
            Err(keyring::Error::NoEntry) => None,
            Err(e) => {
                tracing::warn!(error = %e, "couldn't read the token from the keychain");
                None
            }
        }
    }

    fn set(&self, origin: &str, token: &str) -> Result<(), String> {
        keyring::Entry::new(SERVICE, origin)
            .and_then(|e| e.set_password(token))
            .map_err(|e| format!("couldn't save the sign-in to the system keychain: {e}"))
    }

    fn delete(&self, origin: &str) {
        if let Ok(entry) = keyring::Entry::new(SERVICE, origin)
            && let Err(e) = entry.delete_credential()
            && !matches!(e, keyring::Error::NoEntry)
        {
            tracing::warn!(error = %e, "couldn't remove the token from the keychain");
        }
    }
}

#[cfg(test)]
#[derive(Default)]
pub struct MemoryStore(pub std::sync::Mutex<std::collections::HashMap<String, String>>);

#[cfg(test)]
impl TokenStore for MemoryStore {
    fn get(&self, origin: &str) -> Option<String> {
        self.0.lock().unwrap().get(origin).cloned()
    }

    fn set(&self, origin: &str, token: &str) -> Result<(), String> {
        self.0
            .lock()
            .unwrap()
            .insert(origin.to_owned(), token.to_owned());
        Ok(())
    }

    fn delete(&self, origin: &str) {
        self.0.lock().unwrap().remove(origin);
    }
}
