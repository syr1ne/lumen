//! Signing in to MCP servers with OAuth, as the MCP authorization spec
//! describes: find the server's authorization server (protected resource
//! metadata, RFC 9728, then RFC 8414 metadata), register Lumen as a client
//! (dynamic client registration, RFC 7591), send the user to sign in with
//! PKCE (S256) and a `resource` indicator (RFC 8707), and keep the tokens
//! (encrypted), refreshing them when they expire.

use std::{
    collections::HashMap,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use lumen_types::HeaderPair;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use url::Url;

use crate::{Engine, EngineError, EngineResult};

const TIMEOUT: Duration = Duration::from_secs(30);
/// How long a started sign-in stays valid.
const PENDING_FOR: Duration = Duration::from_secs(15 * 60);
pub const CALLBACK_PATH: &str = "/api/ai/mcp/oauth/callback";

fn invalid(m: impl Into<String>) -> EngineError {
    EngineError::Invalid(m.into())
}

/// The registered client and the endpoints it talks to (not secret).
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Client {
    client_id: String,
    authorization_endpoint: String,
    token_endpoint: String,
    redirect_uri: String,
    resource: String,
    #[serde(default)]
    scope: Option<String>,
}

/// Tokens and the client secret, stored sealed.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Tokens {
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
    /// ms since the epoch.
    #[serde(default)]
    expires_at: Option<i64>,
    #[serde(default)]
    client_secret: Option<String>,
}

struct Pending {
    server_id: i64,
    /// Who started the sign-in: only their session may finish it.
    user_id: Option<i64>,
    verifier: String,
    client: Client,
    client_secret: Option<String>,
    started: Instant,
}

fn pending() -> &'static Mutex<HashMap<String, Pending>> {
    static P: OnceLock<Mutex<HashMap<String, Pending>>> = OnceLock::new();
    P.get_or_init(Default::default)
}

/// PKCE: (verifier, S256 challenge).
pub fn pkce() -> (String, String) {
    let verifier = URL_SAFE_NO_PAD.encode(crate::secrets::random_token(32).as_bytes());
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    (verifier, challenge)
}

/// `resource_metadata="…"` from a `WWW-Authenticate` header.
pub fn resource_metadata_url(header: &str) -> Option<String> {
    let i = header.find("resource_metadata=")?;
    let rest = &header[i + "resource_metadata=".len()..];
    let v = if let Some(q) = rest.strip_prefix('"') {
        q.split('"').next()?
    } else {
        rest.split([',', ' ']).next()?
    };
    Some(v.to_string())
}

/// `https://a.test/x/y` + `.well-known/name` → `https://a.test/.well-known/name/x/y`
/// (RFC 8414 path insertion), plus the root form.
fn well_known(base: &Url, name: &str) -> Vec<String> {
    let mut out = vec![];
    let origin = base.origin().ascii_serialization();
    let path = base.path().trim_end_matches('/');
    if !path.is_empty() {
        out.push(format!("{origin}/.well-known/{name}{path}"));
    }
    out.push(format!("{origin}/.well-known/{name}"));
    out
}

async fn get_json(client: &reqwest::Client, url: &str) -> Option<Value> {
    let r = client
        .get(url)
        .header("accept", "application/json")
        .timeout(TIMEOUT)
        .send()
        .await
        .ok()?;
    if !r.status().is_success() {
        return None;
    }
    crate::net::json_limited(r, 1024 * 1024).await.ok()
}

impl Engine {
    /// Start signing in: returns the URL to open in the browser.
    pub async fn start_mcp_oauth(&self, id: i64, origin: &str) -> EngineResult<String> {
        let server = self.db().mcp_server(id).await?;
        let origin = Url::parse(origin.trim())
            .ok()
            .filter(|u| matches!(u.scheme(), "http" | "https"))
            .ok_or_else(|| invalid("not a valid address for Lumen"))?;
        let redirect_uri = format!("{}{CALLBACK_PATH}", origin.origin().ascii_serialization());
        let http = super::http();
        let mcp_url =
            Url::parse(&server.url).map_err(|_| invalid("the server address is invalid"))?;

        // 1. Which authorization server protects this MCP server?
        let probe = http
            .post(mcp_url.as_str())
            .header("accept", "application/json, text/event-stream")
            .json(
                &json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {
                "protocolVersion": "2025-06-18", "capabilities": {},
                "clientInfo": {"name": "Lumen", "version": env!("CARGO_PKG_VERSION")}}}),
            )
            .timeout(TIMEOUT)
            .send()
            .await
            .ok();
        let mut prm_urls: Vec<String> = probe
            .as_ref()
            .and_then(|r| r.headers().get("www-authenticate"))
            .and_then(|v| v.to_str().ok())
            .and_then(resource_metadata_url)
            .into_iter()
            .collect();
        prm_urls.extend(well_known(&mcp_url, "oauth-protected-resource"));
        let mut prm = None;
        for u in &prm_urls {
            if let Some(v) = get_json(&http, u).await {
                prm = Some(v);
                break;
            }
        }
        let auth_server = prm
            .as_ref()
            .and_then(|p| p["authorization_servers"].as_array())
            .and_then(|a| a.first())
            .and_then(Value::as_str)
            .map(String::from)
            // Older servers are their own authorization server.
            .unwrap_or_else(|| mcp_url.origin().ascii_serialization());
        let resource = prm
            .as_ref()
            .and_then(|p| p["resource"].as_str())
            .map(String::from)
            .unwrap_or_else(|| server.url.clone());
        let scope = prm
            .as_ref()
            .and_then(|p| p["scopes_supported"].as_array())
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .filter(|s| !s.is_empty());

        // 2. Its endpoints.
        let as_url = Url::parse(&auth_server)
            .map_err(|_| invalid("the authorization server address is invalid"))?;
        let mut meta = None;
        for u in well_known(&as_url, "oauth-authorization-server")
            .into_iter()
            .chain(well_known(&as_url, "openid-configuration"))
        {
            if let Some(v) = get_json(&http, &u).await {
                meta = Some(v);
                break;
            }
        }
        let meta = meta.ok_or_else(|| invalid("this server doesn't offer an OAuth sign-in"))?;
        let endpoint = |k: &str| meta[k].as_str().map(String::from);
        let authorization_endpoint = endpoint("authorization_endpoint")
            .ok_or_else(|| invalid("the authorization server has no authorization endpoint"))?;
        let token_endpoint = endpoint("token_endpoint")
            .ok_or_else(|| invalid("the authorization server has no token endpoint"))?;
        if let Some(methods) = meta["code_challenge_methods_supported"].as_array()
            && !methods.iter().any(|m| m == "S256")
        {
            return Err(invalid(
                "the authorization server doesn't support PKCE (S256)",
            ));
        }

        // 3. Register Lumen (once per redirect address).
        let (stored, _) = self.db().mcp_oauth(id).await?;
        let known: Option<Client> =
            stored
                .and_then(|s| serde_json::from_str(&s).ok())
                .filter(|c: &Client| {
                    c.redirect_uri == redirect_uri && c.token_endpoint == token_endpoint
                });
        let (client_id, client_secret) = match known {
            Some(c) => {
                let secret = self.mcp_tokens(id).await.and_then(|t| t.client_secret);
                (c.client_id, secret)
            }
            None => {
                let reg = endpoint("registration_endpoint").ok_or_else(|| {
                    invalid(
                        "this server needs a pre-registered app; paste a token as a header instead",
                    )
                })?;
                let resp = http
                    .post(&reg)
                    .timeout(TIMEOUT)
                    .json(&json!({
                        "client_name": "Lumen",
                        "redirect_uris": [redirect_uri],
                        "grant_types": ["authorization_code", "refresh_token"],
                        "response_types": ["code"],
                        "token_endpoint_auth_method": "none",
                    }))
                    .send()
                    .await
                    .map_err(|e| invalid(format!("client registration failed: {e}")))?;
                if !resp.status().is_success() {
                    return Err(invalid(format!(
                        "client registration failed: {}",
                        resp.status()
                    )));
                }
                let v: Value = crate::net::json_limited(resp, 1024 * 1024)
                    .await
                    .map_err(|e| invalid(format!("client registration failed: {e}")))?;
                let cid = v["client_id"]
                    .as_str()
                    .ok_or_else(|| invalid("client registration returned no client id"))?
                    .to_string();
                (cid, v["client_secret"].as_str().map(String::from))
            }
        };
        let client = Client {
            client_id,
            authorization_endpoint,
            token_endpoint,
            redirect_uri,
            resource,
            scope,
        };

        // 4. Send the user to sign in.
        let (verifier, challenge) = pkce();
        let state = crate::secrets::random_token(16);
        let mut url = Url::parse(&client.authorization_endpoint)
            .map_err(|_| invalid("the authorization endpoint is invalid"))?;
        {
            let mut q = url.query_pairs_mut();
            q.append_pair("response_type", "code")
                .append_pair("client_id", &client.client_id)
                .append_pair("redirect_uri", &client.redirect_uri)
                .append_pair("code_challenge", &challenge)
                .append_pair("code_challenge_method", "S256")
                .append_pair("state", &state)
                .append_pair("resource", &client.resource);
            if let Some(s) = &client.scope {
                q.append_pair("scope", s);
            }
        }
        let user_id = self.db().owner_of("mcp_servers", id).await?;
        let mut p = pending().lock().unwrap();
        p.retain(|_, v| v.started.elapsed() < PENDING_FOR);
        p.insert(
            state,
            Pending {
                server_id: id,
                user_id,
                verifier,
                client,
                client_secret,
                started: Instant::now(),
            },
        );
        Ok(url.to_string())
    }

    /// The browser came back from signing in: trade the code for tokens.
    /// Returns the server's name.
    /// Finish a sign-in. `session_user` is who the callback's browser is
    /// signed in as: it must be whoever started it, so a sign-in link can't
    /// be handed to someone else to capture their account.
    pub async fn finish_mcp_oauth(
        &self,
        state: &str,
        code: &str,
        session_user: Option<i64>,
    ) -> EngineResult<String> {
        let p = pending()
            .lock()
            .unwrap()
            .remove(state)
            .filter(|p| p.started.elapsed() < PENDING_FOR)
            .ok_or_else(|| invalid("this sign-in expired or was already used; start it again"))?;
        if p.user_id.is_none() || p.user_id != session_user {
            return Err(EngineError::Forbidden(
                "finish signing in from the Lumen account that started it".into(),
            ));
        }
        let mut form = vec![
            ("grant_type", "authorization_code".to_string()),
            ("code", code.to_string()),
            ("redirect_uri", p.client.redirect_uri.clone()),
            ("client_id", p.client.client_id.clone()),
            ("code_verifier", p.verifier.clone()),
            ("resource", p.client.resource.clone()),
        ];
        if let Some(s) = &p.client_secret {
            form.push(("client_secret", s.clone()));
        }
        let tokens = self
            .token_request(
                &p.client.token_endpoint,
                &form,
                p.client_secret.clone(),
                None,
            )
            .await?;
        self.save_mcp_oauth(p.server_id, &p.client, &tokens).await?;
        let server = self.db().mcp_server(p.server_id).await?;
        let _ = self.refresh_mcp_server(p.server_id).await;
        let owner = self.db().owner_of("mcp_servers", p.server_id).await?;
        self.emit_to(owner, lumen_types::Event::AiChanged);
        Ok(server.name)
    }

    pub async fn sign_out_mcp(&self, id: i64) -> EngineResult<()> {
        self.db().set_mcp_oauth(id, None, None).await?;
        let owner = self.db().owner_of("mcp_servers", id).await?;
        self.emit_to(owner, lumen_types::Event::AiChanged);
        Ok(())
    }

    async fn token_request(
        &self,
        endpoint: &str,
        form: &[(&str, String)],
        client_secret: Option<String>,
        old_refresh: Option<String>,
    ) -> EngineResult<Tokens> {
        let resp = super::http()
            .post(endpoint)
            .header("accept", "application/json")
            .timeout(TIMEOUT)
            .form(form)
            .send()
            .await
            .map_err(|e| invalid(format!("the token request failed: {e}")))?;
        let status = resp.status();
        let v: Value = crate::net::json_limited(resp, 1024 * 1024)
            .await
            .unwrap_or(Value::Null);
        if !status.is_success() {
            let why = v["error_description"]
                .as_str()
                .or(v["error"].as_str())
                .unwrap_or("no details");
            return Err(invalid(format!(
                "the token request failed ({status}): {why}"
            )));
        }
        let access_token = v["access_token"]
            .as_str()
            .ok_or_else(|| invalid("the token answer has no access token"))?
            .to_string();
        Ok(Tokens {
            access_token,
            refresh_token: v["refresh_token"]
                .as_str()
                .map(String::from)
                .or(old_refresh),
            expires_at: v["expires_in"]
                .as_i64()
                .map(|s| lumen_db::now_ms() + s * 1000),
            client_secret,
        })
    }

    async fn save_mcp_oauth(&self, id: i64, client: &Client, t: &Tokens) -> EngineResult<()> {
        let cj = serde_json::to_string(client).map_err(|e| EngineError::Other(e.into()))?;
        let tj = serde_json::to_string(t).map_err(|e| EngineError::Other(e.into()))?;
        self.db()
            .set_mcp_oauth(id, Some(&cj), Some(&self.seal(&tj)))
            .await?;
        Ok(())
    }

    async fn mcp_tokens(&self, id: i64) -> Option<Tokens> {
        let (_, enc) = self.db().mcp_oauth(id).await.ok()?;
        enc.and_then(|b| self.unseal(&b))
            .and_then(|s| serde_json::from_str(&s).ok())
    }

    /// `Authorization: Bearer …` for a signed-in server, refreshed if needed.
    pub(crate) async fn mcp_bearer(&self, id: i64) -> EngineResult<Option<HeaderPair>> {
        let (client, _) = self.db().mcp_oauth(id).await?;
        let Some(client) = client.and_then(|c| serde_json::from_str::<Client>(&c).ok()) else {
            return Ok(None);
        };
        let Some(mut t) = self.mcp_tokens(id).await else {
            return Ok(None);
        };
        let expiring = t
            .expires_at
            .is_some_and(|e| e < lumen_db::now_ms() + 60_000);
        if expiring {
            let Some(refresh) = t.refresh_token.clone() else {
                return Err(invalid(
                    "the sign-in expired; sign in to this MCP server again",
                ));
            };
            let mut form = vec![
                ("grant_type", "refresh_token".to_string()),
                ("refresh_token", refresh.clone()),
                ("client_id", client.client_id.clone()),
                ("resource", client.resource.clone()),
            ];
            if let Some(s) = &t.client_secret {
                form.push(("client_secret", s.clone()));
            }
            t = self
                .token_request(
                    &client.token_endpoint,
                    &form,
                    t.client_secret.clone(),
                    Some(refresh),
                )
                .await
                .map_err(|e| invalid(format!("{e}; sign in again")))?;
            self.save_mcp_oauth(id, &client, &t).await?;
        }
        Ok(Some(HeaderPair {
            name: "Authorization".into(),
            value: format!("Bearer {}", t.access_token),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers() {
        let (v, c) = pkce();
        assert!(v.len() >= 43);
        assert_eq!(c, URL_SAFE_NO_PAD.encode(Sha256::digest(v.as_bytes())));
        assert_eq!(
            resource_metadata_url(
                r#"Bearer error="invalid_token", resource_metadata="https://m.test/.well-known/oauth-protected-resource""#
            ),
            Some("https://m.test/.well-known/oauth-protected-resource".into())
        );
        assert_eq!(
            well_known(
                &Url::parse("https://a.test/tenant/x").unwrap(),
                "oauth-authorization-server"
            ),
            vec![
                "https://a.test/.well-known/oauth-authorization-server/tenant/x".to_string(),
                "https://a.test/.well-known/oauth-authorization-server".to_string()
            ]
        );
    }
}
