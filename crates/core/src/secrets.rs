//! Encryption for stored credentials (channel tokens, integration passwords,
//! the Web Push key pair). AES-256-GCM with a random 96-bit nonce per value.
//!
//! The key lives in `DATA_DIR/secret.key` (created on first start, mode 0600),
//! separate from the database, so a copied database alone doesn't reveal
//! tokens. `LUMEN_SECRET_KEY` (base64, 32 bytes) overrides the file.

use std::path::Path;

use aes_gcm::{
    Aes256Gcm, KeyInit, Nonce,
    aead::{Aead, Generate},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};

const NONCE_LEN: usize = 12;

pub struct SecretBox {
    cipher: Aes256Gcm,
}

impl std::fmt::Debug for SecretBox {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SecretBox(..)")
    }
}

fn random<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).expect("the OS random number generator works");
    b
}

/// A random URL-safe token of `bytes` random bytes (hex).
pub fn random_token(bytes: usize) -> String {
    let mut b = vec![0u8; bytes];
    getrandom::fill(&mut b).expect("the OS random number generator works");
    hex::encode(b)
}

impl SecretBox {
    pub fn from_key(key: [u8; 32]) -> Self {
        SecretBox {
            cipher: Aes256Gcm::new(&key.into()),
        }
    }

    /// A throwaway key (tests, or no data folder).
    pub fn ephemeral() -> Self {
        Self::from_key(random())
    }

    /// Load the key from `LUMEN_SECRET_KEY` or `path`, creating the file if needed.
    pub fn load_or_create(path: Option<&Path>) -> anyhow::Result<Self> {
        if let Ok(b64) = std::env::var("LUMEN_SECRET_KEY") {
            let bytes = STANDARD.decode(b64.trim())?;
            let key: [u8; 32] = bytes.try_into().map_err(|_| {
                anyhow::anyhow!("LUMEN_SECRET_KEY must be 32 bytes, base64-encoded")
            })?;
            return Ok(Self::from_key(key));
        }
        let Some(path) = path else {
            return Ok(Self::ephemeral());
        };
        if let Ok(text) = std::fs::read_to_string(path) {
            let bytes = STANDARD.decode(text.trim())?;
            let key: [u8; 32] = bytes
                .try_into()
                .map_err(|_| anyhow::anyhow!("{} is not a valid key file", path.display()))?;
            return Ok(Self::from_key(key));
        }
        let key: [u8; 32] = random();
        write_private(path, &STANDARD.encode(key))?;
        tracing::info!(path = %path.display(), "created a new key for stored secrets; back it up with the database");
        Ok(Self::from_key(key))
    }

    /// Encrypt: nonce ‖ ciphertext.
    pub fn seal(&self, plain: &str) -> Vec<u8> {
        let nonce = Nonce::generate();
        let mut out = nonce.to_vec();
        out.extend(
            self.cipher
                .encrypt(&nonce, plain.as_bytes())
                .expect("AES-GCM encryption can't fail for in-memory data"),
        );
        out
    }

    /// Decrypt; `None` if the data was tampered with or the key changed.
    pub fn open(&self, data: &[u8]) -> Option<String> {
        if data.len() <= NONCE_LEN {
            return None;
        }
        let (nonce, ct) = data.split_at(NONCE_LEN);
        let nonce: [u8; NONCE_LEN] = nonce.try_into().ok()?;
        let plain = self.cipher.decrypt(&Nonce::from(nonce), ct).ok()?;
        String::from_utf8(plain).ok()
    }
}

fn write_private(path: &Path, contents: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    #[cfg(unix)]
    {
        use std::{io::Write, os::unix::fs::OpenOptionsExt};
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)?;
        f.write_all(contents.as_bytes())
    }
    #[cfg(not(unix))]
    {
        std::fs::write(path, contents)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_and_open() {
        let b = SecretBox::ephemeral();
        let sealed = b.seal("tk_123");
        assert_ne!(&sealed[NONCE_LEN..], b"tk_123");
        assert_eq!(b.open(&sealed).as_deref(), Some("tk_123"));
        // Two seals of the same value differ (random nonce).
        assert_ne!(b.seal("x"), b.seal("x"));
        let mut tampered = sealed.clone();
        *tampered.last_mut().unwrap() ^= 1;
        assert!(b.open(&tampered).is_none());
        assert!(SecretBox::ephemeral().open(&sealed).is_none(), "other key");
    }

    #[test]
    fn key_file_is_created_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("secret.key");
        let a = SecretBox::load_or_create(Some(&path)).unwrap();
        let sealed = a.seal("hello");
        let b = SecretBox::load_or_create(Some(&path)).unwrap();
        assert_eq!(b.open(&sealed).as_deref(), Some("hello"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }
}
