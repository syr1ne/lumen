//! Web Push without a third-party service: payload encryption per RFC 8291
//! (`aes128gcm`, RFC 8188) and VAPID authentication per RFC 8292, with the
//! RustCrypto P-256, HKDF and AES-GCM crates (no OpenSSL).
//!
//! Push endpoints are addresses the browser's push service hands out
//! (`fcm.googleapis.com`, `updates.push.services.mozilla.com`,
//! `web.push.apple.com`, …). They come from clients, so [`PushClient`] is a
//! client of its own: https only, no redirects, no proxy, and names resolved
//! through a [`Guard`] that always refuses loopback and private addresses,
//! whatever the operator allowed for feeds.

use std::time::Duration;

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

use crate::net::{Guard, PrivateNetworks};

/// Record size advertised in the header (one record is enough: push
/// services accept at most 4096 bytes).
const RECORD_SIZE: u32 = 4096;
/// The longest endpoint accepted.
pub const MAX_ENDPOINT_LEN: usize = 1024;
/// How long one delivery may take.
const TIMEOUT: Duration = Duration::from_secs(15);

/// The keys of a browser's push subscription (`PushSubscription.toJSON().keys`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubscriptionKeys {
    /// The browser's P-256 public key, base64url (uncompressed point).
    pub p256dh: String,
    /// 16-byte authentication secret, base64url.
    pub auth: String,
}

/// The server's VAPID key pair (RFC 8292).
#[derive(Clone)]
pub struct Vapid {
    key: SigningKey,
}

impl std::fmt::Debug for Vapid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never the private key.
        f.debug_struct("Vapid")
            .field("public", &self.public_b64())
            .finish()
    }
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

fn decode_b64(s: &str) -> Option<Vec<u8>> {
    B64.decode(s.trim().trim_end_matches('=')).ok()
}

impl Vapid {
    /// A new random key pair.
    pub fn generate() -> Self {
        Vapid {
            key: SigningKey::from(secret_key()),
        }
    }

    /// From the base64url private scalar (32 bytes).
    pub fn from_private(b64: &str) -> Option<Self> {
        let bytes = decode_b64(b64)?;
        Some(Vapid {
            key: SigningKey::from(SecretKey::from_slice(&bytes).ok()?),
        })
    }

    /// The private scalar, base64url. A secret: store it, never send it.
    pub fn private_b64(&self) -> String {
        B64.encode(self.key.to_bytes())
    }

    /// The public key as browsers want it for `applicationServerKey`
    /// (base64url, uncompressed point).
    pub fn public_b64(&self) -> String {
        let pk = PublicKey::from(self.key.verifying_key());
        B64.encode(uncompressed(&pk))
    }

    /// The `Authorization` header for a push endpoint: a JWT for the
    /// endpoint's origin, valid 12 hours, signed with ES256.
    pub fn authorization(&self, endpoint: &url::Url, subject: &str, now_secs: i64) -> String {
        let aud = endpoint.origin().ascii_serialization();
        let header = B64.encode(br#"{"typ":"JWT","alg":"ES256"}"#);
        let claims = B64.encode(
            serde_json::json!({ "aud": aud, "exp": now_secs + 12 * 3600, "sub": subject })
                .to_string(),
        );
        let signing_input = format!("{header}.{claims}");
        let sig: Signature = self.key.sign(signing_input.as_bytes());
        let jwt = format!("{signing_input}.{}", B64.encode(sig.to_bytes()));
        format!("vapid t={jwt}, k={}", self.public_b64())
    }
}

fn hkdf_expand(salt: &[u8], ikm: &[u8], info: &[u8], len: usize) -> Vec<u8> {
    let hk = Hkdf::<Sha256>::new(Some(salt), ikm);
    let mut out = vec![0u8; len];
    hk.expand(info, &mut out).expect("valid HKDF output length");
    out
}

/// Checks a subscription's keys: a P-256 point and a 16-byte secret.
pub fn validate_keys(keys: &SubscriptionKeys) -> Result<(), String> {
    let point = decode_b64(&keys.p256dh).ok_or("p256dh isn't base64url")?;
    PublicKey::from_sec1_bytes(&point).map_err(|_| "p256dh isn't a P-256 public key")?;
    if point.len() != 65 {
        return Err("p256dh must be an uncompressed P-256 point".into());
    }
    let auth = decode_b64(&keys.auth).ok_or("auth isn't base64url")?;
    if auth.len() != 16 {
        return Err("auth must be 16 bytes".into());
    }
    Ok(())
}

/// Encrypts `plaintext` for a subscription (RFC 8291). `ephemeral` and
/// `salt` are parameters so tests can use the RFC's fixed values.
pub fn encrypt_with(
    keys: &SubscriptionKeys,
    plaintext: &[u8],
    ephemeral: &SecretKey,
    salt: [u8; 16],
) -> Result<Vec<u8>, String> {
    let ua_public_bytes = decode_b64(&keys.p256dh).ok_or("bad p256dh key")?;
    let auth = decode_b64(&keys.auth).ok_or("bad auth secret")?;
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
    // Header (86 bytes) + record + tag must fit one push message.
    if 86 + record.len() + 16 > RECORD_SIZE as usize {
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

/// Encrypts with a fresh ephemeral key and salt.
pub fn encrypt(keys: &SubscriptionKeys, plaintext: &[u8]) -> Result<Vec<u8>, String> {
    encrypt_with(keys, plaintext, &secret_key(), random())
}

/// Which endpoints a [`PushClient`] may reach.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndpointPolicy {
    /// https, public addresses only (production).
    Public,
    /// Also http and loopback: tests with a local mock push service.
    AllowLocal,
}

/// Checks an endpoint a browser handed us: an https URL on a public host
/// (no IP literal in a private range, no `localhost`), without credentials,
/// at most [`MAX_ENDPOINT_LEN`] long. Names are checked again when they are
/// resolved, at delivery.
pub fn validate_endpoint(endpoint: &str, policy: EndpointPolicy) -> Result<url::Url, String> {
    if endpoint.len() > MAX_ENDPOINT_LEN {
        return Err("the push endpoint is too long".into());
    }
    let url = url::Url::parse(endpoint).map_err(|_| "the push endpoint isn't a URL")?;
    if policy == EndpointPolicy::AllowLocal {
        return match url.scheme() {
            "http" | "https" => Ok(url),
            _ => Err("the push endpoint must be an https URL".into()),
        };
    }
    if url.scheme() != "https" {
        return Err("the push endpoint must be an https URL".into());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("the push endpoint can't carry credentials".into());
    }
    let host = url
        .host_str()
        .ok_or("the push endpoint has no host")?
        .to_ascii_lowercase();
    if host == "localhost" || host.ends_with(".localhost") || !host.contains(['.', ':']) {
        return Err("the push endpoint must be a public address".into());
    }
    strict_guard()
        .check_url(&url)
        .map_err(|_| "the push endpoint must be a public address".to_string())?;
    Ok(url)
}

fn strict_guard() -> Guard {
    Guard::new(PrivateNetworks::Block, Vec::<String>::new())
}

/// What a push service answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Delivery {
    /// Accepted (201 or another 2xx).
    Sent,
    /// The subscription expired or was revoked (404, 410): forget it.
    Gone,
    /// Anything else; the message says what (kept for the user to see).
    Failed(String),
}

/// One message for one subscription.
#[derive(Debug, Clone, Copy)]
pub struct PushMessage<'a> {
    /// The endpoint (already validated).
    pub endpoint: &'a url::Url,
    /// The subscription's keys.
    pub keys: &'a SubscriptionKeys,
    /// The cleartext payload (JSON the service worker reads).
    pub payload: &'a [u8],
    /// Seconds the push service keeps the message for an offline browser.
    pub ttl_secs: u32,
    /// Replaces an undelivered message with the same topic (RFC 8030 §5.4;
    /// at most 32 base64url characters).
    pub topic: Option<&'a str>,
}

/// The HTTP client for push services. Cheap to clone.
#[derive(Debug, Clone)]
pub struct PushClient {
    client: reqwest::Client,
    policy: EndpointPolicy,
}

impl PushClient {
    /// A client for the given endpoint policy.
    pub fn new(policy: EndpointPolicy) -> Result<Self, String> {
        let mut b = reqwest::Client::builder()
            .user_agent(crate::fetch::DEFAULT_USER_AGENT)
            .timeout(TIMEOUT)
            .connect_timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy();
        if policy == EndpointPolicy::Public {
            b = b.dns_resolver(strict_guard().resolver());
        }
        Ok(Self {
            client: b.build().map_err(|e| e.to_string())?,
            policy,
        })
    }

    /// The policy endpoints are checked against.
    pub fn policy(&self) -> EndpointPolicy {
        self.policy
    }

    /// Encrypts and sends one message. Never panics; every failure is a
    /// [`Delivery::Failed`] with a short reason.
    pub async fn send(
        &self,
        vapid: &Vapid,
        subject: &str,
        now_secs: i64,
        msg: PushMessage<'_>,
    ) -> Delivery {
        if let Err(e) = validate_endpoint(msg.endpoint.as_str(), self.policy) {
            return Delivery::Failed(e);
        }
        let body = match encrypt(msg.keys, msg.payload) {
            Ok(b) => b,
            Err(e) => return Delivery::Failed(e),
        };
        let mut req = self
            .client
            .post(msg.endpoint.clone())
            .header(
                reqwest::header::AUTHORIZATION,
                vapid.authorization(msg.endpoint, subject, now_secs),
            )
            .header(reqwest::header::CONTENT_ENCODING, "aes128gcm")
            .header(reqwest::header::CONTENT_TYPE, "application/octet-stream")
            .header("TTL", msg.ttl_secs.to_string())
            .header("Urgency", "normal")
            .body(body);
        if let Some(topic) = msg.topic {
            req = req.header("Topic", topic);
        }
        match req.send().await {
            Ok(resp) => {
                let status = resp.status();
                if status.is_success() {
                    Delivery::Sent
                } else if status.as_u16() == 404 || status.as_u16() == 410 {
                    Delivery::Gone
                } else {
                    Delivery::Failed(format!("the push service answered {status}"))
                }
            }
            Err(e) if e.is_timeout() => Delivery::Failed("the push service timed out".into()),
            Err(e) if e.is_connect() => Delivery::Failed("couldn't reach the push service".into()),
            Err(_) => Delivery::Failed("the push request failed".into()),
        }
    }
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

    fn key(b64: &str) -> SecretKey {
        SecretKey::from_slice(&B64.decode(b64).unwrap()).unwrap()
    }

    #[test]
    fn rfc8291_test_vector() {
        // RFC 8291 Section 5 and Appendix A.
        let ua_secret = key("q1dXpw3UpT5VOmu_cf_v6ih07Aems3njxI-JWgLcM94");
        let as_secret = key("yfWPiYE-n46HLnH0KqZOF1fJJU3MYrct3AELtAQ-oRw");
        assert_eq!(
            B64.encode(uncompressed(&ua_secret.public_key())),
            "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4"
        );
        let keys = SubscriptionKeys {
            p256dh: "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4".into(),
            auth: "BTBZMqHH6r4Tts7J_aSIgg".into(),
        };
        validate_keys(&keys).unwrap();
        let salt: [u8; 16] = B64
            .decode("DGv6ra1nlYgDCS1FRnbzlw")
            .unwrap()
            .try_into()
            .unwrap();
        let body = encrypt_with(
            &keys,
            b"When I grow up, I want to be a watermelon",
            &as_secret,
            salt,
        )
        .unwrap();
        assert_eq!(
            B64.encode(&body),
            "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27ml\
             mlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A_yl95bQpu6cVPT\
             pK4Mqgkf1CXztLVBSt2Ks3oZwbuwXPXLWyouBWLVWGNWQexSgSxsj_Qulcy4a-fN"
        );
        // Random ephemeral keys and salts decrypt too.
        let auth = B64.decode("BTBZMqHH6r4Tts7J_aSIgg").unwrap();
        assert_eq!(
            decrypt(&ua_secret, &auth, &encrypt(&keys, b"hi").unwrap()),
            b"hi"
        );
    }

    #[test]
    fn oversized_payloads_are_refused() {
        let ua = secret_key();
        let keys = SubscriptionKeys {
            p256dh: B64.encode(uncompressed(&ua.public_key())),
            auth: B64.encode([7u8; 16]),
        };
        assert!(encrypt(&keys, &[b'x'; 3993]).is_ok());
        assert!(encrypt(&keys, &[b'x'; 3994]).is_err());
    }

    #[test]
    fn bad_keys_are_refused() {
        let good = SubscriptionKeys {
            p256dh: B64.encode(uncompressed(&secret_key().public_key())),
            auth: B64.encode([1u8; 16]),
        };
        validate_keys(&good).unwrap();
        let short_auth = SubscriptionKeys {
            auth: B64.encode([1u8; 8]),
            ..good.clone()
        };
        assert!(validate_keys(&short_auth).is_err());
        let not_a_point = SubscriptionKeys {
            p256dh: B64.encode([4u8; 65]),
            ..good.clone()
        };
        assert!(validate_keys(&not_a_point).is_err());
        let not_b64 = SubscriptionKeys {
            p256dh: "!!".into(),
            ..good
        };
        assert!(validate_keys(&not_b64).is_err());
    }

    #[test]
    fn vapid_jwt_verifies_and_keys_round_trip() {
        use p256::ecdsa::{VerifyingKey, signature::Verifier};
        let v = Vapid::generate();
        let again = Vapid::from_private(&v.private_b64()).unwrap();
        assert_eq!(v.public_b64(), again.public_b64());
        assert!(!format!("{v:?}").contains(&v.private_b64()));
        let endpoint = url::Url::parse("https://push.example.net/send/abc").unwrap();
        let auth = v.authorization(&endpoint, "mailto:a@b.test", 1_700_000_000);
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
        assert_eq!(claims["exp"], 1_700_000_000 + 12 * 3600);
        assert_eq!(claims["sub"], "mailto:a@b.test");
        let vk = VerifyingKey::from_sec1_bytes(&B64.decode(k).unwrap()).unwrap();
        let sig = Signature::from_slice(&B64.decode(s).unwrap()).unwrap();
        vk.verify(format!("{h}.{c}").as_bytes(), &sig).unwrap();
        assert!(Vapid::from_private("not a key").is_none());
    }

    #[test]
    fn endpoints_must_be_public_https() {
        let ok = |e: &str| validate_endpoint(e, EndpointPolicy::Public).is_ok();
        assert!(ok("https://fcm.googleapis.com/fcm/send/abc:def"));
        assert!(ok(
            "https://updates.push.services.mozilla.com/wpush/v2/gAAA"
        ));
        assert!(ok("https://web.push.apple.com/QGuQyavXutnMH"));
        assert!(!ok("http://fcm.googleapis.com/fcm/send/abc"));
        assert!(!ok("https://localhost/push"));
        assert!(!ok("https://push.localhost/x"));
        assert!(!ok("https://intranet/push"));
        assert!(!ok("https://127.0.0.1/push"));
        assert!(!ok("https://10.0.0.5/push"));
        assert!(!ok("https://192.168.1.2:8443/push"));
        assert!(!ok("https://[::1]/push"));
        assert!(!ok("https://[fd00::1]/push"));
        assert!(!ok("https://169.254.169.254/latest"));
        assert!(!ok("https://user:pw@push.example.com/x"));
        assert!(!ok("ftp://push.example.com/x"));
        assert!(!ok("not a url"));
        assert!(!ok(&format!(
            "https://push.example.com/{}",
            "a".repeat(1100)
        )));
        // Tests may use a local mock.
        assert!(validate_endpoint("http://127.0.0.1:9/x", EndpointPolicy::AllowLocal).is_ok());
    }

    #[tokio::test]
    async fn deliveries_report_gone_and_failures() {
        use wiremock::{
            Mock, MockServer, ResponseTemplate,
            matchers::{header, header_exists, method, path},
        };
        let server = MockServer::start().await;
        for (p, status) in [
            ("/ok", 201),
            ("/gone", 410),
            ("/missing", 404),
            ("/busy", 503),
        ] {
            Mock::given(method("POST"))
                .and(path(p))
                .and(header("content-encoding", "aes128gcm"))
                .and(header("ttl", "60"))
                .and(header_exists("authorization"))
                .respond_with(ResponseTemplate::new(status))
                .mount(&server)
                .await;
        }
        let client = PushClient::new(EndpointPolicy::AllowLocal).unwrap();
        let vapid = Vapid::generate();
        let keys = SubscriptionKeys {
            p256dh: B64.encode(uncompressed(&secret_key().public_key())),
            auth: B64.encode([3u8; 16]),
        };
        let send = |p: &str| {
            let endpoint = url::Url::parse(&format!("{}{p}", server.uri())).unwrap();
            let client = client.clone();
            let vapid = vapid.clone();
            let keys = keys.clone();
            async move {
                client
                    .send(
                        &vapid,
                        "mailto:t@example.com",
                        1_700_000_000,
                        PushMessage {
                            endpoint: &endpoint,
                            keys: &keys,
                            payload: b"{}",
                            ttl_secs: 60,
                            topic: None,
                        },
                    )
                    .await
            }
        };
        assert_eq!(send("/ok").await, Delivery::Sent);
        assert_eq!(send("/gone").await, Delivery::Gone);
        assert_eq!(send("/missing").await, Delivery::Gone);
        assert!(matches!(send("/busy").await, Delivery::Failed(_)));
        // The production client refuses the same local endpoint.
        let strict = PushClient::new(EndpointPolicy::Public).unwrap();
        let endpoint = url::Url::parse(&format!("{}/ok", server.uri())).unwrap();
        let r = strict
            .send(
                &vapid,
                "mailto:t@example.com",
                0,
                PushMessage {
                    endpoint: &endpoint,
                    keys: &keys,
                    payload: b"{}",
                    ttl_secs: 60,
                    topic: None,
                },
            )
            .await;
        assert!(matches!(r, Delivery::Failed(_)));
    }
}
