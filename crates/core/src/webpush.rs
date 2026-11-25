//! Web Push without third-party services or OpenSSL: payload encryption per
//! RFC 8291 (`aes128gcm`, RFC 8188) and VAPID authentication per RFC 8292,
//! using the RustCrypto P-256, HKDF and AES-GCM crates.

use aes_gcm::{Aes128Gcm, KeyInit, Nonce, aead::Aead};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use hkdf::Hkdf;
use p256::{
    PublicKey, SecretKey,
    ecdsa::{Signature, SigningKey, signature::Signer},
    elliptic_curve::sec1::ToSec1Point,
};
use serde::{Deserialize, Serialize};
use sha2::Sha256;

/// Record size advertised in the header (one record is enough for us).
const RECORD_SIZE: u32 = 4096;

/// A browser's push subscription (`PushSubscription.toJSON()`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Subscription {
    pub endpoint: String,
    pub keys: SubscriptionKeys,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SubscriptionKeys {
    /// The browser's P-256 public key, base64url (uncompressed point).
    pub p256dh: String,
    /// 16-byte authentication secret, base64url.
    pub auth: String,
}

/// The server's VAPID key pair (stored encrypted).
#[derive(Clone)]
pub struct Vapid {
    key: SigningKey,
}

fn random<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).expect("the OS random number generator works");
    b
}

fn secret_key() -> SecretKey {
    loop {
        if let Ok(k) = SecretKey::from_slice(&random::<32>()) {
            return k;
        }
    }
}

fn uncompressed(pk: &PublicKey) -> Vec<u8> {
    pk.to_sec1_point(false).as_bytes().to_vec()
}

impl Vapid {
    pub fn generate() -> Self {
        Vapid {
            key: SigningKey::from(secret_key()),
        }
    }

    /// From the base64url private scalar.
    pub fn from_private(b64: &str) -> Option<Self> {
        let bytes = B64.decode(b64).ok()?;
        Some(Vapid {
            key: SigningKey::from(SecretKey::from_slice(&bytes).ok()?),
        })
    }

    pub fn private_b64(&self) -> String {
        B64.encode(self.key.to_bytes())
    }

    /// Public key as browsers want it for `applicationServerKey`.
    pub fn public_b64(&self) -> String {
        let pk = PublicKey::from(self.key.verifying_key());
        B64.encode(uncompressed(&pk))
    }

    /// `Authorization` header value for a push endpoint.
    pub fn authorization(
        &self,
        endpoint: &str,
        subject: &str,
        now_secs: i64,
    ) -> Result<String, String> {
        let url = url::Url::parse(endpoint).map_err(|e| e.to_string())?;
        let aud = url.origin().ascii_serialization();
        let header = B64.encode(br#"{"typ":"JWT","alg":"ES256"}"#);
        let claims = B64.encode(
            serde_json::json!({ "aud": aud, "exp": now_secs + 12 * 3600, "sub": subject })
                .to_string(),
        );
        let signing_input = format!("{header}.{claims}");
        let sig: Signature = self.key.sign(signing_input.as_bytes());
        let jwt = format!("{signing_input}.{}", B64.encode(sig.to_bytes()));
        Ok(format!("vapid t={jwt}, k={}", self.public_b64()))
    }
}

fn hkdf_expand(salt: &[u8], ikm: &[u8], info: &[u8], len: usize) -> Vec<u8> {
    let hk = Hkdf::<Sha256>::new(Some(salt), ikm);
    let mut out = vec![0u8; len];
    hk.expand(info, &mut out).expect("valid HKDF output length");
    out
}

/// Encrypt `plaintext` for a subscription (RFC 8291). `ephemeral` and `salt`
/// are parameters so tests can use fixed values.
pub fn encrypt_with(
    sub: &SubscriptionKeys,
    plaintext: &[u8],
    ephemeral: &SecretKey,
    salt: [u8; 16],
) -> Result<Vec<u8>, String> {
    let ua_public_bytes = B64
        .decode(sub.p256dh.trim_end_matches('='))
        .map_err(|_| "bad p256dh key")?;
    let auth = B64
        .decode(sub.auth.trim_end_matches('='))
        .map_err(|_| "bad auth secret")?;
    let ua_public = PublicKey::from_sec1_bytes(&ua_public_bytes).map_err(|_| "bad p256dh key")?;
    let as_public = uncompressed(&ephemeral.public_key());
    let shared = p256::ecdh::diffie_hellman(ephemeral.to_nonzero_scalar(), ua_public.as_affine());

    // IKM = HKDF(auth, ecdh, "WebPush: info" ‖ 0 ‖ ua_public ‖ as_public)
    let mut key_info = b"WebPush: info\0".to_vec();
    key_info.extend_from_slice(&ua_public_bytes);
    key_info.extend_from_slice(&as_public);
    let ikm = hkdf_expand(&auth, shared.raw_secret_bytes().as_slice(), &key_info, 32);
    let cek = hkdf_expand(&salt, &ikm, b"Content-Encoding: aes128gcm\0", 16);
    let nonce = hkdf_expand(&salt, &ikm, b"Content-Encoding: nonce\0", 12);

    // One record: payload ‖ 0x02 (last-record delimiter, no padding).
    let mut record = plaintext.to_vec();
    record.push(2);
    if record.len() + 16 > RECORD_SIZE as usize {
        return Err("notification too large".into());
    }
    let cipher = Aes128Gcm::new_from_slice(&cek).map_err(|e| e.to_string())?;
    let nonce: [u8; 12] = nonce.try_into().map_err(|_| "nonce length")?;
    let ct = cipher
        .encrypt(&Nonce::from(nonce), record.as_slice())
        .map_err(|e| e.to_string())?;

    // Header: salt ‖ rs ‖ idlen ‖ keyid(as_public)
    let mut body = salt.to_vec();
    body.extend_from_slice(&RECORD_SIZE.to_be_bytes());
    body.push(as_public.len() as u8);
    body.extend_from_slice(&as_public);
    body.extend_from_slice(&ct);
    Ok(body)
}

pub fn encrypt(sub: &SubscriptionKeys, plaintext: &[u8]) -> Result<Vec<u8>, String> {
    encrypt_with(sub, plaintext, &secret_key(), random())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The receiving side of RFC 8291, to check what we produce.
    fn decrypt(ua_secret: &SecretKey, auth: &[u8], body: &[u8]) -> Vec<u8> {
        let salt = &body[..16];
        let rs = u32::from_be_bytes(body[16..20].try_into().unwrap());
        assert_eq!(rs, RECORD_SIZE);
        let idlen = body[20] as usize;
        let as_public_bytes = &body[21..21 + idlen];
        let ct = &body[21 + idlen..];
        let as_public = PublicKey::from_sec1_bytes(as_public_bytes).unwrap();
        let shared =
            p256::ecdh::diffie_hellman(ua_secret.to_nonzero_scalar(), as_public.as_affine());
        let ua_public = uncompressed(&ua_secret.public_key());
        let mut key_info = b"WebPush: info\0".to_vec();
        key_info.extend_from_slice(&ua_public);
        key_info.extend_from_slice(as_public_bytes);
        let ikm = hkdf_expand(auth, shared.raw_secret_bytes().as_slice(), &key_info, 32);
        let cek = hkdf_expand(salt, &ikm, b"Content-Encoding: aes128gcm\0", 16);
        let nonce: [u8; 12] = hkdf_expand(salt, &ikm, b"Content-Encoding: nonce\0", 12)
            .try_into()
            .unwrap();
        let mut plain = Aes128Gcm::new_from_slice(&cek)
            .unwrap()
            .decrypt(&Nonce::from(nonce), ct)
            .unwrap();
        assert_eq!(plain.pop(), Some(2), "last-record delimiter");
        plain
    }

    #[test]
    fn rfc8291_example_round_trips() {
        // Keys and secrets from RFC 8291, Appendix A.
        let ua_secret = SecretKey::from_slice(
            &B64.decode("q1dXpw3UpT5VOmu_cf_v6ih07Aems3njxI-JWgLcM94")
                .unwrap(),
        )
        .unwrap();
        let as_secret = SecretKey::from_slice(
            &B64.decode("yfWPiYE-n46HLnH0KqZOF1fJJU3MYrct3AELtAQ-oRw")
                .unwrap(),
        )
        .unwrap();
        let auth = B64.decode("BTBZMqHH6r4Tts7J_aSIgg").unwrap();
        let salt: [u8; 16] = B64
            .decode("DGv6ra1nlYgDCS1FRnbzlw")
            .unwrap()
            .try_into()
            .unwrap();
        let keys = SubscriptionKeys {
            p256dh: B64.encode(uncompressed(&ua_secret.public_key())),
            auth: B64.encode(&auth),
        };
        let msg = b"When I grow up, I want to be a watermelon";
        let body = encrypt_with(&keys, msg, &as_secret, salt).unwrap();
        // Header layout: salt, record size 4096, a 65-byte key id.
        assert_eq!(&body[..16], &salt);
        assert_eq!(&body[16..21], &[0, 0, 16, 0, 65]);
        assert_eq!(decrypt(&ua_secret, &auth, &body), msg);
        // Random ephemeral keys and salts also decrypt.
        assert_eq!(
            decrypt(&ua_secret, &auth, &encrypt(&keys, b"hi").unwrap()),
            b"hi"
        );
    }

    #[test]
    fn vapid_jwt_verifies() {
        use p256::ecdsa::{VerifyingKey, signature::Verifier};
        let v = Vapid::generate();
        let again = Vapid::from_private(&v.private_b64()).unwrap();
        assert_eq!(v.public_b64(), again.public_b64());
        let auth = v
            .authorization(
                "https://push.example.net/send/abc",
                "mailto:a@b.test",
                1_700_000_000,
            )
            .unwrap();
        let (t, k) = auth
            .strip_prefix("vapid t=")
            .unwrap()
            .split_once(", k=")
            .unwrap();
        assert_eq!(k, v.public_b64());
        let mut parts = t.split('.');
        let (h, c, s) = (
            parts.next().unwrap(),
            parts.next().unwrap(),
            parts.next().unwrap(),
        );
        let claims: serde_json::Value = serde_json::from_slice(&B64.decode(c).unwrap()).unwrap();
        assert_eq!(claims["aud"], "https://push.example.net");
        let vk = VerifyingKey::from_sec1_bytes(&B64.decode(k).unwrap()).unwrap();
        let sig = Signature::from_slice(&B64.decode(s).unwrap()).unwrap();
        vk.verify(format!("{h}.{c}").as_bytes(), &sig).unwrap();
    }
}
