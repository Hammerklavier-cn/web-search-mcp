//! Brave Search adapter. Brave implements `SearchProvider` ONLY — Brave has NO
//! public web-fetch endpoint, so `/brave` exposes just `web_search`.
//!
//! # API spec (from <https://api-dashboard.search.brave.com> OpenAPI & guides,
//! retrieved 2026-12-29)
//!
//! Endpoint: `GET {base}/res/v1/web/search` (query-string parameters).
//!
//! Headers:
//! - `X-Subscription-Token: <key>` (REQUIRED auth — NOT Bearer). Pass
//!   `key.secret()` here. Never log it.
//! - `Accept: application/json`, `Accept-Encoding: gzip` (reqwest gzip feature handles decompression).
//!
//! Query parameters (all optional except `q`):
//! - `q` (string, REQUIRED): 1..=400 Unicode chars (also NOT all whitespace),
//!   max 50 words. Supports operators (`site:`, `filetype:`, `"phrase"`, `-word`).
//! - `country` (string, default `us`): 2-letter ISO code or `ALL`. Map from `req.country`.
//! - `search_lang` (string, default `en`): map from `req.search_lang`.
//! - `count` (int, default 20): **1..=20** (Brave's maximum is 20, NOT 50!).
//!   Map from `req.count`; validate 1..=20 locally (not 1..=50!).
//! - `offset` (int, default 0): **0..=9** zero-based page index. Map from `req.offset`.
//! - `safesearch` (string, default `moderate`): `off` | `moderate` | `strict`.
//! - `freshness` (string): `pd` | `pw` | `pm` | `py` | `YYYY-MM-DDtoYYYY-MM-DD`.
//! - `text_decorations` (bool, default true): send `text_decorations=false` so
//!   snippets have no `<strong>` markup (better for LLM consumption).
//! - Always request `result_filter=web` so the response only includes web results.
//!
//! Response 200 shape:
//! ```json
//! {"type":"search","query":{"original":"...","more_results_available":true},
//!  "web":{"type":"search","results":[{
//!    "title":"...","url":"...","description":"...",
//!    "age":"2 days ago","page_age":"2024-01-01","language":"en",
//!    "profile":{"name":"Site","long_name":"Site Full","url":"...","img":"https://.../favicon.png"},
//!    "extra_snippets":["..."]
//!  }]}}
//! ```
//! `web`, `web.results`, `description`, `profile`, `extra_snippets` etc. may be
//! ABSENT — use `#[serde(default)]` on all optional fields and default missing
//! `web.results` to an empty vec.
//!
//! Mapping to unified [`SearchResult`]:
//! - `title` ← `title`, `url` ← `url`
//! - `snippet` ← `description` (empty string if absent)
//! - `summary` ← `description` plus, when `extra_snippets` is non-empty, each
//!   extra snippet appended (newline-separated) for richer LLM context
//! - `content` ← `""` (Brave Web Search returns no full page body)
//! - `site_name` ← `profile.name` (fallback `profile.long_name`), `None` if no profile
//! - `site_icon` ← `profile.img` (or `None`)
//! - `date` ← `page_age` (fallback `age`) — Brave gives non-RFC3339 human strings;
//!   pass through as an opaque string
//! - `rerank_score` ← `None`, `authority` ← `None` (Brave doesn't provide them)
//!
//! ## Errors (error body shape differs from DeepSeek!)
//! ```json
//! {"type":"ErrorResponse","error":{"id":"...","status":422,
//!  "code":"SUBSCRIPTION_TOKEN_INVALID","detail":"..."},"time":0}
//! ```
//! `Error::from_upstream` ALREADY parses `detail`/`code` and handles Brave retry
//! overrides: `RATE_LIMITED` (429) retryable, `QUOTA_LIMITED` (429) NOT retryable.
//! `UpstreamClient::get_json` ALREADY handles `X-RateLimit-Reset` (first value =
//! seconds) as retry-after when `Retry-After` is absent.
//! Notable statuses: 422 `SUBSCRIPTION_TOKEN_INVALID` (bad key) / `VALIDATION`,
//! 403 not granted, 402 `CREDIT_EXHAUSTED`, 429 as above.

use async_trait::async_trait;

use crate::credentials::ApiKey;
use crate::error::Error;
use crate::provider::{SearchProvider, SearchRequest, SearchResponse};
use crate::upstream::UpstreamClient;

/// Brave Web Search adapter. Cheap to clone (shared HTTP client).
#[derive(Clone)]
#[allow(dead_code)] // TODO(M3 brave task): remove when implemented
pub struct BraveProvider {
    client: UpstreamClient,
    base_url: String,
}

impl BraveProvider {
    /// `base_url` is normally `https://api.search.brave.com` (no trailing slash).
    pub fn new(client: UpstreamClient, base_url: impl Into<String>) -> Self {
        Self {
            client,
            base_url: base_url.into().trim_end_matches('/').to_string(),
        }
    }

    fn search_url(&self) -> String {
        format!("{}/res/v1/web/search", self.base_url)
    }
}

/// Validate a Brave search request locally, before any cache/rate-limit/HTTP work.
///
/// Rules (return `Error::InvalidParam` on violation; also used by `search()`):
/// - `query`: 1..=400 Unicode chars, not all whitespace, at most 50 words
///   (`query.split_whitespace().count() <= 50`).
/// - `count` (when Some): 1..=20 (Brave's maximum is 20, NOT 50 — do NOT call
///   `SearchRequest::validate()` for count; it allows 50).
/// - `offset` (when Some): 0..=9.
/// - `country` (when Some): length 2 (ISO code) or equals `"ALL"`/`"all"` (case-insensitive).
/// - `search_lang` (when Some): non-empty, <= 8 chars.
/// - `safesearch` (when Some): `"off"` | `"moderate"` | `"strict"`.
/// - `freshness` (when Some): `"pd"` | `"pw"` | `"pm"` | `"py"` OR shape
///   `YYYY-MM-DDtoYYYY-MM-DD` (10 chars + "to" + 10 chars, digits and '-' in the
///   right places — a simple shape check is fine).
pub fn validate_request(req: &SearchRequest) -> Result<(), Error> {
    let _ = req;
    todo!("Brave request validation")
}

#[async_trait]
impl SearchProvider for BraveProvider {
    async fn search(&self, key: &ApiKey, req: &SearchRequest) -> Result<SearchResponse, Error> {
        // TODO(M3 brave task): implement per module doc spec. Steps:
        // 1. Call `validate_request(req)?` first (Error::InvalidParam BEFORE
        //    any HTTP call).
        // 2. Build query vec (always include q and result_filter=web and
        //    text_decorations=false; optional params only when Some).
        // 3. self.client.get_json::<VendorResponse>(&self.search_url(),
        //    HeaderName::from_static("x-subscription-token"), key.secret(), &query).await?
        // 4. Map web.results (default empty) into SearchResult.
        let _ = (key, req, self.search_url(), self.client.clone());
        todo!("Brave web search")
    }
}
