//! HTTP fetching through the SSRF guard, with conditional GET
//! (ETag / Last-Modified), body size limits, timeouts and cache hints.
//!
//! [`Fetcher`] is the only way this crate sends requests: it checks every URL
//! (the first one and each redirect hop) with [`Guard::check_url`] and
//! resolves names through the guard's resolver. Its HTTP client is never
//! handed out, because a raw client would skip the IP-literal check.

use std::{
    sync::{
        Arc, PoisonError, RwLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use bytes::{Bytes, BytesMut};
use reqwest::{Client, StatusCode, header};
use serde::{Deserialize, Serialize};

use crate::net::Guard;

/// The `User-Agent` sent when the settings don't name one.
pub const DEFAULT_USER_AGENT: &str = concat!(
    "Lumen/",
    env!("CARGO_PKG_VERSION"),
    " (+",
    env!("CARGO_PKG_REPOSITORY"),
    "; RSS reader)"
);

/// Feeds and pages larger than this are rejected.
pub const MAX_BODY_BYTES: usize = 25 * 1024 * 1024;
/// How much of an error page is read for its explanation.
const ERROR_PAGE_BYTES: usize = 64 * 1024;

/// Redirect hops followed before giving up.
pub const MAX_REDIRECTS: usize = 8;

/// Shortest request timeout accepted from settings, in seconds.
const MIN_TIMEOUT_SECS: u64 = 5;

/// The `Accept` header for feed requests.
const FEED_ACCEPT: &str = "application/rss+xml, application/atom+xml, application/feed+json, \
     application/json;q=0.9, application/xml;q=0.9, text/xml;q=0.9, text/html;q=0.8, */*;q=0.5";

/// The `Accept` header for web pages.
const PAGE_ACCEPT: &str = "text/html, application/xhtml+xml;q=0.9, */*;q=0.5";

/// How the server's HTTP client behaves (admin settings).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FetchSettings {
    /// Whole-request timeout in seconds (at least 5).
    pub request_timeout_secs: u64,
    /// `None` sends [`DEFAULT_USER_AGENT`].
    pub user_agent: Option<String>,
    /// Optional HTTP(S)/SOCKS proxy URL for outbound requests.
    pub proxy: Option<String>,
}

impl Default for FetchSettings {
    fn default() -> Self {
        Self {
            request_timeout_secs: 30,
            user_agent: None,
            proxy: None,
        }
    }
}

/// Validators from the previous successful fetch, for a conditional GET.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Validators {
    /// The `ETag` the server sent last time.
    pub etag: Option<String>,
    /// The `Last-Modified` the server sent last time.
    pub last_modified: Option<String>,
}

/// Why a fetch failed. Messages never contain the URL (it can carry an
/// RSSHub access key, and errors are shown to users).
#[derive(Debug, Clone, thiserror::Error)]
pub enum FetchError {
    /// Non-success status. `retry_after` is in seconds (from `Retry-After`).
    #[error("HTTP {status}{}", detail.as_ref().map(|d| format!(": {d}")).unwrap_or_default())]
    Status {
        /// The status the server answered with.
        status: StatusCode,
        /// Seconds the server asked us to wait, if it said.
        retry_after: Option<i64>,
        /// What the server said went wrong, when it explains in a form
        /// Lumen knows (RSSHub's error page: [`crate::rsshub::error_message`]).
        detail: Option<String>,
    },
    /// More than [`MAX_REDIRECTS`] hops.
    #[error("too many redirects")]
    TooManyRedirects,
    /// The body was larger than the limit (in MB).
    #[error("response larger than {limit_mb} MB")]
    TooLarge {
        /// The limit that was exceeded, in MB.
        limit_mb: usize,
    },
    /// The response's `Content-Type` isn't one the caller asked for
    /// ([`Fetcher::get_of_type`]); its body was never read.
    #[error("unexpected content type")]
    UnwantedType {
        /// The `Content-Type` the server sent, if any.
        content_type: Option<String>,
    },
    /// Anything else: a refused address, DNS, TLS, timeouts, bad URLs.
    #[error("{0}")]
    Request(String),
}

impl From<reqwest::Error> for FetchError {
    fn from(e: reqwest::Error) -> Self {
        // Without the URL: it can carry an RSSHub access key.
        let e = e.without_url();
        if e.is_timeout() {
            return FetchError::Request("request timed out".into());
        }
        // Walk the source chain for a useful message (DNS, TLS, refused address…).
        let mut msg = e.to_string();
        let mut src = std::error::Error::source(&e);
        while let Some(s) = src {
            msg = format!("{msg}: {s}");
            src = s.source();
        }
        FetchError::Request(msg)
    }
}

/// The result of a (possibly conditional) fetch.
#[derive(Debug, Clone)]
pub enum FetchOutcome {
    /// `304 Not Modified`; `max_age` is from `Cache-Control`, in seconds.
    NotModified {
        /// Seconds from `Cache-Control: max-age`.
        max_age: Option<i64>,
    },
    /// A full response.
    Fetched(Fetched),
}

/// A successful response with its body read.
#[derive(Debug, Clone)]
pub struct Fetched {
    /// The body (at most the size limit).
    pub body: Bytes,
    /// The URL after redirects.
    pub final_url: String,
    /// `Content-Type`.
    pub content_type: Option<String>,
    /// `ETag`, for the next conditional GET.
    pub etag: Option<String>,
    /// `Last-Modified`, for the next conditional GET.
    pub last_modified: Option<String>,
    /// Seconds from `Cache-Control: max-age` (or `s-maxage`).
    pub max_age: Option<i64>,
    /// Set when every redirect hop was permanent (301/308): the feed has moved.
    pub moved_permanently_to: Option<String>,
}

/// An HTTP client bound to a [`Guard`]. Cheap to clone; clones share the
/// client, so [`Fetcher::reconfigure`] reaches all of them.
#[derive(Debug, Clone)]
pub struct Fetcher {
    /// The client and its whole-request timeout.
    client: Arc<RwLock<(Client, Duration)>>,
    /// Requests go through the admin's proxy (`FETCH_PROXY`), which
    /// resolves names itself: only IP literals are checked then.
    proxied: Arc<AtomicBool>,
    guard: Guard,
}

/// Per-request options for [`Fetcher::request`].
struct RequestOptions<'a> {
    validators: Option<&'a Validators>,
    accept: &'a str,
    max_bytes: usize,
    timeout: Option<Duration>,
    /// Keep the first `max_bytes` of a longer body instead of failing.
    truncate: bool,
    /// Refuse a response whose `Content-Type` (a missing one included)
    /// this rejects, before reading its body.
    wanted_type: Option<fn(&str) -> bool>,
}

impl Fetcher {
    /// Build a client from the settings. Redirects are followed by the
    /// fetcher itself (each hop is checked, and permanent moves are noticed).
    pub fn new(settings: &FetchSettings, guard: Guard) -> Result<Self, FetchError> {
        Ok(Self {
            client: Arc::new(RwLock::new((
                build_client(settings, &guard)?,
                request_timeout(settings),
            ))),
            proxied: Arc::new(AtomicBool::new(proxied(settings))),
            guard,
        })
    }

    /// Applies new settings (user agent, timeout, proxy) to this fetcher and
    /// every clone of it. Requests already sent finish with the old client.
    pub fn reconfigure(&self, settings: &FetchSettings) -> Result<(), FetchError> {
        let client = build_client(settings, &self.guard)?;
        *self.client.write().unwrap_or_else(PoisonError::into_inner) =
            (client, request_timeout(settings));
        self.proxied.store(proxied(settings), Ordering::Relaxed);
        Ok(())
    }

    fn client(&self) -> (Client, Duration) {
        self.client
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// Whether the settings send requests through a proxy.
fn proxied(settings: &FetchSettings) -> bool {
    settings.proxy.as_deref().is_some_and(|p| !p.is_empty())
}

fn request_timeout(settings: &FetchSettings) -> Duration {
    Duration::from_secs(settings.request_timeout_secs.max(MIN_TIMEOUT_SECS))
}

/// The most response-header bytes taken over HTTP/2. hyper's default is
/// 16 KB, and YouTube's pages now send about 18 KB (one report-only policy
/// header is 13 KB), which hyper refuses as "stream error detected:
/// unspecific protocol error". Still a bound, so a server can't make us
/// hold megabytes of headers.
const MAX_RESPONSE_HEADER_BYTES: u32 = 256 * 1024;

/// The client behind a [`Fetcher`]: redirects off (the fetcher follows
/// them itself, checking each hop), names resolved through the guard.
fn build_client(settings: &FetchSettings, guard: &Guard) -> Result<Client, FetchError> {
    Ok(client_builder(settings, guard)?.build()?)
}

fn client_builder(
    settings: &FetchSettings,
    guard: &Guard,
) -> Result<reqwest::ClientBuilder, FetchError> {
    let mut b = Client::builder()
        .user_agent(
            settings
                .user_agent
                .clone()
                .unwrap_or_else(|| DEFAULT_USER_AGENT.to_string()),
        )
        .timeout(request_timeout(settings))
        .connect_timeout(Duration::from_secs(10))
        .pool_idle_timeout(Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::none())
        .dns_resolver(guard.resolver())
        // Never a proxy from the environment (HTTP_PROXY, HTTPS_PROXY,
        // ALL_PROXY): it would resolve names itself, out of the guard's
        // sight. Only the one the admin set in FETCH_PROXY is used.
        .no_proxy()
        .http2_max_header_list_size(MAX_RESPONSE_HEADER_BYTES);
    if let Some(p) = settings.proxy.as_deref().filter(|_| proxied(settings)) {
        b = b.proxy(reqwest::Proxy::all(p)?);
    }
    Ok(b)
}

impl Fetcher {
    /// The guard every request goes through.
    pub fn guard(&self) -> &Guard {
        &self.guard
    }

    /// May something this fetcher fetched from `u` earlier (the image cache)
    /// still be served? [`Guard::check_kept`], as a request now would be
    /// checked: through a proxy, names aren't resolved here, so they aren't
    /// looked up for this either (only the URL is checked); otherwise a
    /// proxy-only server would refuse everything it keeps.
    pub async fn check_kept(&self, u: &url::Url) -> Result<(), String> {
        let resolves_names = !self.proxied.load(Ordering::Relaxed);
        self.guard.check_kept(u, resolves_names).await
    }

    /// Fetch a feed or page (at most [`MAX_BODY_BYTES`]), sending the
    /// validators from the last fetch so an unchanged feed answers 304.
    pub async fn fetch(
        &self,
        url: &str,
        validators: &Validators,
    ) -> Result<FetchOutcome, FetchError> {
        self.request(
            url,
            RequestOptions {
                validators: Some(validators),
                accept: FEED_ACCEPT,
                max_bytes: MAX_BODY_BYTES,
                timeout: None,
                truncate: false,
                wanted_type: None,
            },
        )
        .await
    }

    /// Fetch a web page (conditionally, like [`Fetcher::fetch`]), reading
    /// at most `max_bytes`: the page-to-feed scraper's source.
    pub async fn fetch_page(
        &self,
        url: &str,
        validators: &Validators,
        max_bytes: usize,
    ) -> Result<FetchOutcome, FetchError> {
        self.request(
            url,
            RequestOptions {
                validators: Some(validators),
                accept: PAGE_ACCEPT,
                max_bytes,
                timeout: None,
                truncate: false,
                wanted_type: None,
            },
        )
        .await
    }

    /// Fetch any document unconditionally, reading at most `max_bytes`, with
    /// an optional timeout that replaces the client's (for the whole fetch,
    /// redirects included).
    pub async fn get(
        &self,
        url: &str,
        max_bytes: usize,
        timeout: Option<Duration>,
    ) -> Result<Fetched, FetchError> {
        self.get_with(url, max_bytes, timeout, None).await
    }

    /// [`Fetcher::get`], refusing a response whose `Content-Type` `wanted`
    /// rejects (or that has none) with [`FetchError::UnwantedType`] before
    /// any of its body is read: an image proxy needn't download a large
    /// page to learn that it isn't a picture.
    pub async fn get_of_type(
        &self,
        url: &str,
        max_bytes: usize,
        timeout: Option<Duration>,
        wanted: fn(&str) -> bool,
    ) -> Result<Fetched, FetchError> {
        self.get_with(url, max_bytes, timeout, Some(wanted)).await
    }

    async fn get_with(
        &self,
        url: &str,
        max_bytes: usize,
        timeout: Option<Duration>,
        wanted_type: Option<fn(&str) -> bool>,
    ) -> Result<Fetched, FetchError> {
        let outcome = self
            .request(
                url,
                RequestOptions {
                    validators: None,
                    accept: "*/*",
                    max_bytes,
                    timeout,
                    truncate: false,
                    wanted_type,
                },
            )
            .await?;
        match outcome {
            FetchOutcome::Fetched(f) => Ok(f),
            FetchOutcome::NotModified { .. } => Err(FetchError::Status {
                status: StatusCode::NOT_MODIFIED,
                retry_after: None,
                detail: None,
            }),
        }
    }

    /// The first `max_bytes` of a feed address's response (the rest is
    /// never read): enough to tell whether it is a feed. Discovery probes
    /// many addresses at once, and each could otherwise send up to
    /// [`MAX_BODY_BYTES`].
    pub(crate) async fn sniff(&self, url: &str, max_bytes: usize) -> Result<Fetched, FetchError> {
        match self
            .request(
                url,
                RequestOptions {
                    validators: None,
                    accept: FEED_ACCEPT,
                    max_bytes,
                    timeout: None,
                    truncate: true,
                    wanted_type: None,
                },
            )
            .await?
        {
            FetchOutcome::Fetched(f) => Ok(f),
            FetchOutcome::NotModified { .. } => Err(FetchError::Status {
                status: StatusCode::NOT_MODIFIED,
                retry_after: None,
                detail: None,
            }),
        }
    }

    async fn request(
        &self,
        url: &str,
        opts: RequestOptions<'_>,
    ) -> Result<FetchOutcome, FetchError> {
        let mut current = url::Url::parse(url).map_err(|e| FetchError::Request(e.to_string()))?;
        if !matches!(current.scheme(), "http" | "https") {
            return Err(FetchError::Request(format!(
                "unsupported URL scheme: {}",
                current.scheme()
            )));
        }
        let (client, client_timeout) = self.client();
        // One deadline for the whole fetch: each redirect hop gets what is
        // left, so a chain of slow hops can't hold a worker for
        // MAX_REDIRECTS times the timeout. The last hop's timeout also
        // covers reading its body.
        let deadline = Instant::now() + opts.timeout.unwrap_or(client_timeout);
        let mut all_permanent = true;
        let mut hops = 0;
        let resp = loop {
            self.guard
                .check_url(&current)
                .map_err(FetchError::Request)?;
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(FetchError::Request("request timed out".into()));
            }
            let mut req = client
                .get(current.clone())
                .header(header::ACCEPT, opts.accept)
                .timeout(left);
            // Validators only apply to the URL they were issued for.
            if hops == 0
                && let Some(v) = opts.validators
            {
                if let Some(e) = &v.etag {
                    req = req.header(header::IF_NONE_MATCH, e);
                }
                if let Some(lm) = &v.last_modified {
                    req = req.header(header::IF_MODIFIED_SINCE, lm);
                }
            }
            let resp = req.send().await?;
            let status = resp.status();
            if !status.is_redirection() || status == StatusCode::NOT_MODIFIED {
                break resp;
            }
            let Some(next) = resp
                .headers()
                .get(header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .and_then(|l| current.join(l).ok())
            else {
                break resp;
            };
            if !matches!(next.scheme(), "http" | "https") {
                return Err(FetchError::Request(format!(
                    "redirect to unsupported URL scheme: {}",
                    next.scheme()
                )));
            }
            hops += 1;
            if hops > MAX_REDIRECTS {
                return Err(FetchError::TooManyRedirects);
            }
            all_permanent &= matches!(
                status,
                StatusCode::MOVED_PERMANENTLY | StatusCode::PERMANENT_REDIRECT
            );
            current = next;
        };

        let status = resp.status();
        let headers = resp.headers().clone();
        let max_age = headers
            .get(header::CACHE_CONTROL)
            .and_then(|v| v.to_str().ok())
            .and_then(parse_max_age);
        if status == StatusCode::NOT_MODIFIED {
            return Ok(FetchOutcome::NotModified { max_age });
        }
        if !status.is_success() {
            let retry_after = headers
                .get(header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .and_then(parse_retry_after);
            // The start of the error page, for its explanation (RSSHub
            // says which account or route wasn't found). Never fails the
            // fetch more than the status already has.
            let detail = read_body(resp, ERROR_PAGE_BYTES, true)
                .await
                .ok()
                .and_then(|body| crate::rsshub::error_message(&body));
            return Err(FetchError::Status {
                status,
                retry_after,
                detail,
            });
        }
        let header_str = |h: header::HeaderName| {
            headers
                .get(h)
                .and_then(|v| v.to_str().ok())
                .map(String::from)
        };
        if let Some(wanted) = opts.wanted_type {
            let content_type = header_str(header::CONTENT_TYPE);
            if !content_type.as_deref().is_some_and(wanted) {
                return Err(FetchError::UnwantedType { content_type });
            }
        }
        let final_url = resp.url().to_string();
        let body = read_body(resp, opts.max_bytes, opts.truncate).await?;
        Ok(FetchOutcome::Fetched(Fetched {
            body,
            moved_permanently_to: (hops > 0 && all_permanent).then(|| final_url.clone()),
            final_url,
            content_type: header_str(header::CONTENT_TYPE),
            etag: header_str(header::ETAG),
            last_modified: header_str(header::LAST_MODIFIED),
            max_age,
        }))
    }
}

/// Read the whole body, failing as soon as it exceeds `max` bytes (or, with
/// `truncate`, keeping the first `max` bytes and dropping the rest).
async fn read_body(
    mut resp: reqwest::Response,
    max: usize,
    truncate: bool,
) -> Result<Bytes, FetchError> {
    let too_large = FetchError::TooLarge {
        limit_mb: max / 1024 / 1024,
    };
    if !truncate
        && resp
            .content_length()
            .is_some_and(|l| usize::try_from(l).map_or(true, |l| l > max))
    {
        return Err(too_large);
    }
    let mut body = BytesMut::new();
    while let Some(chunk) = resp.chunk().await? {
        if body.len() + chunk.len() > max {
            if truncate {
                body.extend_from_slice(&chunk[..max - body.len()]);
                break;
            }
            return Err(too_large);
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body.freeze())
}

/// `Retry-After: 120` or an HTTP date → seconds from now (never negative).
fn parse_retry_after(v: &str) -> Option<i64> {
    let v = v.trim();
    if let Ok(secs) = v.parse::<i64>() {
        return Some(secs.max(0));
    }
    let when = chrono::DateTime::parse_from_rfc2822(v).ok()?;
    Some((when.timestamp() - chrono::Utc::now().timestamp()).max(0))
}

/// `max-age` (or `s-maxage`) from a `Cache-Control` header, in seconds.
fn parse_max_age(cc: &str) -> Option<i64> {
    cc.split(',').find_map(|d| {
        let d = d.trim();
        d.strip_prefix("max-age=")
            .or_else(|| d.strip_prefix("s-maxage="))
            .and_then(|v| v.parse().ok())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// YouTube's pages send ~18 KB of headers over HTTP/2; hyper's default
    /// 16 KB limit refused them. The mock speaks HTTP/2 (prior knowledge,
    /// as there's no TLS to negotiate it); the 16 KB client shows the test
    /// does reach the limit.
    #[tokio::test]
    async fn large_response_headers_over_http2_are_taken() {
        use crate::net::PrivateNetworks;
        use wiremock::{Mock, MockServer, ResponseTemplate, matchers::any};
        let server = MockServer::start().await;
        Mock::given(any())
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("x-policy", "a".repeat(20 * 1024).as_str())
                    .set_body_string("ok"),
            )
            .mount(&server)
            .await;
        let guard = Guard::new(PrivateNetworks::Block, ["127.0.0.1"]);
        let builder = || {
            client_builder(&FetchSettings::default(), &guard)
                .unwrap()
                .http2_prior_knowledge()
        };

        let ours = builder().build().unwrap();
        let res = ours.get(server.uri()).send().await.expect("headers taken");
        assert_eq!(res.version(), reqwest::Version::HTTP_2);
        assert_eq!(res.headers()["x-policy"].len(), 20 * 1024);

        let hypers_default = builder()
            .http2_max_header_list_size(16 * 1024)
            .build()
            .unwrap();
        assert!(hypers_default.get(server.uri()).send().await.is_err());
    }

    #[test]
    fn max_age() {
        assert_eq!(parse_max_age("public, max-age=600"), Some(600));
        assert_eq!(parse_max_age("no-cache"), None);
    }

    #[test]
    fn retry_after() {
        assert_eq!(parse_retry_after("120"), Some(120));
        assert_eq!(parse_retry_after("Wed, 21 Oct 2015 07:28:00 GMT"), Some(0));
        let future = (chrono::Utc::now() + chrono::Duration::seconds(3600)).to_rfc2822();
        let secs = parse_retry_after(&future).unwrap();
        assert!((3590..=3600).contains(&secs));
        assert_eq!(parse_retry_after("soon"), None);
    }

    /// Through a proxy, names are resolved by the proxy, never here: kept
    /// content is checked the same way (the URL only), so a server whose
    /// only way out is its proxy still serves what it keeps.
    #[tokio::test]
    async fn kept_content_is_checked_as_a_request_through_the_proxy_would_be() {
        use crate::net::PrivateNetworks;

        let guard = Guard::new(PrivateNetworks::Auto, [""; 0]);
        guard.set_multi_user(true);
        let proxy = FetchSettings {
            proxy: Some("http://127.0.0.1:3128".into()),
            ..FetchSettings::default()
        };
        let fetcher = Fetcher::new(&proxy, guard).unwrap();
        let url = |s: &str| url::Url::parse(s).unwrap();
        // Not resolvable here: a local lookup would refuse it.
        let name = url("http://pictures.invalid/a.jpg");
        assert!(fetcher.check_kept(&name).await.is_ok());
        // IP literals are still checked.
        for u in ["http://192.168.1.10/a.jpg", "http://169.254.169.254/a.jpg"] {
            assert!(fetcher.check_kept(&url(u)).await.is_err(), "{u}");
        }
        // Without the proxy, names are looked up again.
        fetcher.reconfigure(&FetchSettings::default()).unwrap();
        assert!(fetcher.check_kept(&name).await.is_err());
        fetcher.reconfigure(&proxy).unwrap();
        assert!(fetcher.check_kept(&name).await.is_ok());
    }

    #[test]
    fn user_agent_names_lumen() {
        assert!(DEFAULT_USER_AGENT.starts_with("Lumen/"));
        assert!(DEFAULT_USER_AGENT.contains("RSS reader"));
    }
}
