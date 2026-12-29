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

use serde::{de::DeserializeOwned, Serialize};

use crate::credentials::ApiKey;
use crate::error::Error;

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
#[allow(dead_code)] // TODO(M1 foundation task): remove when implemented
pub struct UpstreamClient {
    http: reqwest::Client,
    max_retries: u32,
}

impl UpstreamClient {
    /// Build the shared client. Requires `tls::install()` to have run.
    ///
    /// Implementation notes (M1 foundation task):
    /// - Trust anchors: `rustls::RootCertStore::empty()` then
    ///   `roots.roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned())`
    ///   (the `roots` field is public; pki-types versions are unified).
    /// - TLS config: `rustls::ClientConfig::builder()` (picks up the installed
    ///   ferritls process-default provider) `.with_root_certificates(roots)
    ///   .with_no_client_auth()`, then
    ///   `reqwest::Client::builder().tls_backend_preconfigured(tls_config)`.
    ///   See `tests/tls_smoke.rs` for a verified working example.
    /// - `.http2_prior_knowledge()` NO — use ALPN negotiation (default) so
    ///   HTTP/1.1 fallback works; enable `.http2_keep_alive_interval(...)` and
    ///   `.http2_keep_alive_while_idle(true)` to keep pooled h2 connections warm.
    /// - `.pool_max_idle_per_host(...)`, `.pool_idle_timeout(Duration::from_secs(90))`,
    ///   `.connect_timeout(...)`, `.timeout(...)`,
    ///   `.user_agent(concat!("web-search-mcp/", env!("CARGO_PKG_VERSION")))`.
    pub fn new(cfg: &UpstreamConfig) -> Result<Self, Error> {
        let _ = cfg;
        todo!("build shared reqwest client (webpki roots, pool, http2, timeouts)")
    }

    /// POST JSON with Bearer auth; decode a JSON response.
    ///
    /// Implementation notes (M1 foundation task):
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
        let _ = (url, key, body);
        todo!("POST with retry/backoff policy")
    }
}
