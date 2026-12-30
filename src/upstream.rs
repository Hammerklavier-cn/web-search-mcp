//! Shared upstream HTTP client: connection pooling, HTTP/2, timeouts, retries.
//!
//! Performance contract:
//! - ONE `reqwest::Client` per process (built in [`UpstreamClient::new`]),
//!   cloned into every provider. TLS sessions and connections are reused.
//! - TLS is rustls with the ferritls CryptoProvider installed by `tls::install()`
//!   at startup; trust anchors come from `webpki-roots` (bundled Mozilla roots),
//!   so no system trust store / native TLS is involved.
//!
//! Retry contract (DeepSeek docs: search/fetch are read-only):
//! - Retry ONLY when `Error::is_retryable()` (408/429/5xx, transport, timeout).
//! - At most `max_retries` retries (default 2 → 3 attempts total).
//! - Exponential backoff with full jitter: base 250ms, factor 2, cap 4s;
//!   honor `Retry-After` (seconds) when the upstream sends it (use the larger
//!   of backoff and Retry-After, still capped).
//! - Never retry non-retryable errors; return them immediately.

use std::time::Duration;

use rand::Rng;
use serde::{Serialize, de::DeserializeOwned};
use tracing::{debug, warn};

use crate::credentials::ApiKey;
use crate::error::Error;

/// Base delay for exponential backoff before jitter.
const BACKOFF_BASE: Duration = Duration::from_millis(250);
/// Upper bound applied to the exponential backoff before jitter.
const BACKOFF_CAP: Duration = Duration::from_secs(4);
/// Upper bound applied to any single retry wait (including Retry-After).
const RETRY_WAIT_CAP: Duration = Duration::from_secs(30);

#[derive(Debug, Clone)]
pub struct UpstreamConfig {
    /// Total per-attempt timeout (DeepSeek search can take seconds).
    pub request_timeout: Duration,
    pub connect_timeout: Duration,
    pub pool_max_idle_per_host: usize,
    /// Retries after the first attempt.
    pub max_retries: u32,
}

impl Default for UpstreamConfig {
    fn default() -> Self {
        Self {
            request_timeout: Duration::from_secs(60),
            connect_timeout: Duration::from_secs(10),
            pool_max_idle_per_host: 32,
            max_retries: 2,
        }
    }
}

/// Cloneable handle to the shared HTTP client + retry policy.
#[derive(Clone)]
pub struct UpstreamClient {
    http: reqwest::Client,
    max_retries: u32,
}

impl UpstreamClient {
    /// Build the shared client. Requires `tls::install()` to have run.
    ///
    /// Implementation notes:
    /// - Trust anchors: `rustls::RootCertStore::empty()` then
    ///   `roots.roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned())`
    ///   (the `roots` field is public; pki-types versions are unified).
    /// - TLS config: take the installed ferritls provider via
    ///   `rustls::crypto::CryptoProvider::get_default()` and use
    ///   `rustls::ClientConfig::builder_with_provider(provider)
    ///   .with_safe_default_protocol_versions()?` (the `custom-provider` feature
    ///   deprecates the implicit `builder()`), then `.with_root_certificates(roots)
    ///   .with_no_client_auth()` and
    ///   `reqwest::Client::builder().tls_backend_preconfigured(tls_config)`.
    ///   See `tests/tls_smoke.rs` for a verified working example.
    /// - `.http2_prior_knowledge()` NO — use ALPN negotiation (default) so
    ///   HTTP/1.1 fallback works; enable `.http2_keep_alive_interval(...)` and
    ///   `.http2_keep_alive_while_idle(true)` to keep pooled h2 connections warm.
    /// - `.pool_max_idle_per_host(...)`, `.pool_idle_timeout(Duration::from_secs(90))`,
    ///   `.connect_timeout(...)`, `.timeout(...)`,
    ///   `.user_agent(concat!("web-search-mcp/", env!("CARGO_PKG_VERSION")))`.
    pub fn new(cfg: &UpstreamConfig) -> Result<Self, Error> {
        let mut roots = rustls::RootCertStore::empty();
        roots
            .roots
            .extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        let provider = rustls::crypto::CryptoProvider::get_default()
            .expect("tls::install() must run before building a client")
            .clone();
        let tls_config = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .expect("safe default TLS versions")
            .with_root_certificates(roots)
            .with_no_client_auth();
        let http = reqwest::Client::builder()
            .tls_backend_preconfigured(tls_config)
            .pool_max_idle_per_host(cfg.pool_max_idle_per_host)
            .pool_idle_timeout(Duration::from_secs(90))
            .connect_timeout(cfg.connect_timeout)
            .timeout(cfg.request_timeout)
            .http2_keep_alive_interval(Duration::from_secs(30))
            .http2_keep_alive_while_idle(true)
            .user_agent(concat!("web-search-mcp/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(Error::Transport)?;
        Ok(Self {
            http,
            max_retries: cfg.max_retries,
        })
    }

    /// POST JSON with Bearer auth; decode a JSON response.
    ///
    /// Implementation notes:
    /// - Header: `Authorization: Bearer {key.secret()}`; reqwest `.json(body)`
    ///   sets Content-Type.
    /// - On non-2xx: read body bytes, parse `Retry-After` (seconds form),
    ///   return `Error::from_upstream(status, retry_after, &bytes)`.
    /// - On reqwest error: map `is_timeout()` → `Error::Timeout`, else
    ///   `Error::Transport`.
    /// - On 2xx: `serde_json::from_slice` → `Error::Decode` on failure.
    /// - Wrap the single attempt in the retry loop described in the module docs
    ///   (`rand` jitter; `tokio::time::sleep` between attempts).
    /// - tracing: log method/url/status/attempt at debug, retries at warn.
    ///   NEVER log the key or the request body (may contain base64 images).
    pub async fn post_json<B: Serialize + ?Sized, R: DeserializeOwned>(
        &self,
        url: &str,
        key: &ApiKey,
        body: &B,
    ) -> Result<R, Error> {
        self.post_json_headers(
            url,
            &[(
                reqwest::header::AUTHORIZATION,
                format!("Bearer {}", key.secret()),
            )],
            body,
        )
        .await
    }

    /// POST JSON with arbitrary auth / custom headers (e.g. `x-api-key` for Exa,
    /// `X-API-KEY` for Serper, or extra format headers). Callers construct the
    /// header values from `key.secret()` locally and must NEVER log them.
    /// Same retry policy as `post_json`. Always sends `Accept: application/json`.
    pub async fn post_json_headers<B: Serialize + ?Sized, R: DeserializeOwned>(
        &self,
        url: &str,
        headers: &[(reqwest::header::HeaderName, String)],
        body: &B,
    ) -> Result<R, Error> {
        self.post_json_headers_policy(url, headers, body, true)
            .await
    }

    /// Same as [`Self::post_json_headers`], with control over rate-limit retries.
    /// When `retry_rate_limit` is false, HTTP 429 (and HTTP 503 quota/QPM-limit
    /// bodies) are marked non-retryable and returned after a single attempt —
    /// useful for keyless/shared-IP quotas where retrying cannot succeed.
    pub async fn post_json_headers_policy<B: Serialize + ?Sized, R: DeserializeOwned>(
        &self,
        url: &str,
        headers: &[(reqwest::header::HeaderName, String)],
        body: &B,
        retry_rate_limit: bool,
    ) -> Result<R, Error> {
        self.execute(url, retry_rate_limit, || {
            let mut req = self
                .http
                .post(url)
                .header(reqwest::header::ACCEPT, "application/json");
            for (name, value) in headers {
                req = req.header(name.clone(), value.clone());
            }
            req.json(body)
        })
        .await
    }

    /// GET with query parameters and a custom API-key header (Brave uses
    /// `X-Subscription-Token` instead of Bearer). Same retry policy as POST.
    pub async fn get_json<R: DeserializeOwned>(
        &self,
        url: &str,
        header_name: reqwest::header::HeaderName,
        header_value: &str,
        query: &[(String, String)],
    ) -> Result<R, Error> {
        self.get_json_headers(url, &[(header_name, header_value.to_string())], query)
            .await
    }

    /// GET with query parameters and multiple custom headers (e.g. Bearer token
    /// plus `X-Return-Format` for Jina Reader). Always sends
    /// `Accept: application/json`; never logs headers. Same retry policy.
    pub async fn get_json_headers<R: DeserializeOwned>(
        &self,
        url: &str,
        headers: &[(reqwest::header::HeaderName, String)],
        query: &[(String, String)],
    ) -> Result<R, Error> {
        self.get_json_headers_policy(url, headers, query, true)
            .await
    }

    /// Same as [`Self::get_json_headers`], with control over rate-limit retries.
    /// See [`Self::post_json_headers_policy`] for `retry_rate_limit = false`.
    pub async fn get_json_headers_policy<R: DeserializeOwned>(
        &self,
        url: &str,
        headers: &[(reqwest::header::HeaderName, String)],
        query: &[(String, String)],
        retry_rate_limit: bool,
    ) -> Result<R, Error> {
        self.execute(url, retry_rate_limit, || {
            let mut req = self
                .http
                .get(url)
                .header(reqwest::header::ACCEPT, "application/json");
            for (name, value) in headers {
                req = req.header(name.clone(), value.clone());
            }
            req.query(query)
        })
        .await
    }

    /// Shared retry loop around a closure that builds a fresh request per attempt.
    async fn execute<R: DeserializeOwned, F>(
        &self,
        url: &str,
        retry_rate_limit: bool,
        build: F,
    ) -> Result<R, Error>
    where
        F: Fn() -> reqwest::RequestBuilder,
    {
        let mut attempt: u32 = 0;
        loop {
            let err = match self
                .send_once(url, build(), attempt, retry_rate_limit)
                .await
            {
                Ok(resp) => return Ok(resp),
                Err(err) => err,
            };

            if !err.is_retryable() || attempt >= self.max_retries {
                return Err(err);
            }

            let retry_after = match &err {
                Error::Upstream { retry_after, .. } => *retry_after,
                _ => None,
            };

            // Exponential backoff with full jitter: base * 2^attempt, capped at
            // BACKOFF_CAP before jitter.
            let factor = 2u32.saturating_pow(attempt.min(16));
            let backoff_cap = BACKOFF_BASE.saturating_mul(factor).min(BACKOFF_CAP);
            let jitter: f64 = rand::rng().random_range(0.0..=1.0);
            let mut delay = backoff_cap.mul_f64(jitter);
            if let Some(retry_after) = retry_after {
                delay = delay.max(retry_after);
            }
            delay = delay.min(RETRY_WAIT_CAP);

            warn!(
                url,
                attempt,
                delay_ms = delay.as_millis() as u64,
                error = %err,
                "retrying upstream request"
            );
            tokio::time::sleep(delay).await;
            attempt += 1;
        }
    }

    /// Perform a single attempt from the given request builder. Never logs the API key or bodies.
    async fn send_once<R: DeserializeOwned>(
        &self,
        url: &str,
        request: reqwest::RequestBuilder,
        attempt: u32,
        retry_rate_limit: bool,
    ) -> Result<R, Error> {
        debug!(method = "request", url, attempt, "sending upstream request");

        let response = request.send().await.map_err(map_reqwest_error)?;

        let status = response.status();
        debug!(
            method = "request",
            url,
            status = status.as_u16(),
            attempt,
            "upstream response"
        );

        if !status.is_success() {
            // DeepSeek sends `Retry-After` (seconds). Brave sends NO Retry-After;
            // it sends `X-RateLimit-Reset: 1, 1419704` where the FIRST value is
            // seconds until the per-second window resets.
            let retry_after = response
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.trim().parse::<u64>().ok())
                .map(Duration::from_secs)
                .or_else(|| {
                    response
                        .headers()
                        .get("x-ratelimit-reset")
                        .and_then(|v| v.to_str().ok())
                        .and_then(|v| v.split(',').next())
                        .and_then(|first| first.trim().parse::<u64>().ok())
                        .map(Duration::from_secs)
                });
            let bytes = response.bytes().await.map_err(map_reqwest_error)?;
            let mut err = Error::from_upstream(status.as_u16(), retry_after, &bytes);
            if !retry_rate_limit
                && (status.as_u16() == 429 || is_quota_limit_503(status.as_u16(), &bytes))
                && let Error::Upstream { retryable, .. } = &mut err
            {
                *retryable = Some(false);
            }
            return Err(err);
        }

        let bytes = response.bytes().await.map_err(map_reqwest_error)?;
        serde_json::from_slice::<R>(&bytes).map_err(|e| Error::Decode(e.to_string()))
    }
}

/// Some upstreams (e.g. SearXNG-style proxies or community search APIs) signal a
/// shared QPM/daily quota exhaustion with HTTP 503 rather than 429.
fn is_quota_limit_503(status: u16, body: &[u8]) -> bool {
    if status != 503 {
        return false;
    }
    let prefix_len = body.len().min(4096);
    let text = String::from_utf8_lossy(&body[..prefix_len]).to_lowercase();
    text.contains("limit")
        && (text.contains("exceed") || text.contains("quota") || text.contains("qpm"))
}

fn map_reqwest_error(err: reqwest::Error) -> Error {
    if err.is_timeout() {
        Error::Timeout
    } else {
        Error::Transport(err)
    }
}
