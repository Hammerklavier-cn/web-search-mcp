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
//! Query parameters (verified against official OpenAPI, 2026-12-30):
//! - `q` (string, REQUIRED): 1..=600 Unicode chars, max 75 words, not blank.
//!   Supports operators (`site:`, `filetype:`, `"phrase"`, `-word`).
//! - `country` (string, default `US`): 2-letter uppercase ISO code or `ALL`.
//!   Map from `req.country` (case-insensitive locally, uppercased on send).
//! - `search_lang` (string, default `en`): map from `req.search_lang`.
//! - `count` (int, default 20): **1..=20** (Brave's maximum is 20, NOT 50!).
//!   Map from `req.count`; validate 1..=20 locally (not 1..=50!).
//! - `offset` (int, default 0): **0..=9** zero-based page index. Map from `req.offset`.
//! - `safesearch` (string, default `moderate`): `off` | `moderate` | `strict`.
//! - `freshness` (string): `pd` | `pw` | `pm` | `py` | `YYYY-MM-DDtoYYYY-MM-DD`.
//! - `text_decorations` (bool, default true): send `text_decorations=false` so
//!   snippets have no `<strong>` markup (better for LLM consumption).
//! - Send `extra_snippets=true` so Brave returns up to 5 additional excerpts per
//!   result (included in `summary` for richer model context).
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
//! seconds) as retry-after when `Retry-After` is absent (official rate-limiting
//! guide: Brave never sends `Retry-After`).
//! Notable statuses: 422 `SUBSCRIPTION_TOKEN_INVALID` (bad key) / validation,
//! 403 `RESOURCE_NOT_ALLOWED` (not granted on plan), 402 `CREDIT_EXHAUSTED` /
//! `USAGE_LIMIT_EXCEEDED` (not retryable), 429 as above.

use async_trait::async_trait;
use serde::Deserialize;

use crate::credentials::ApiKey;
use crate::error::Error;
use crate::provider::{SearchProvider, SearchRequest, SearchResponse, SearchResult};
use crate::upstream::UpstreamClient;

#[derive(Debug, Deserialize)]
struct VendorResponse {
    #[serde(default)]
    web: Option<VendorWeb>,
}

#[derive(Debug, Default, Deserialize)]
struct VendorWeb {
    #[serde(default)]
    results: Vec<VendorResult>,
}

#[derive(Debug, Deserialize)]
struct VendorResult {
    #[serde(default)]
    title: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    age: Option<String>,
    #[serde(default)]
    page_age: Option<String>,
    #[serde(default)]
    profile: Option<VendorProfile>,
    #[serde(default)]
    extra_snippets: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
struct VendorProfile {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    long_name: Option<String>,
    #[serde(default)]
    img: Option<String>,
}

/// Brave Web Search adapter. Cheap to clone (shared HTTP client).
#[derive(Clone)]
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
/// - `query`: 1..=600 Unicode chars, not all whitespace, at most 75 words
///   (`query.split_whitespace().count() <= 75`).
/// - `count` (when Some): 1..=20 (Brave's maximum is 20, NOT 50 — do NOT call
///   `SearchRequest::validate()` for count; it allows 50).
/// - `offset` (when Some): 0..=9.
/// - `country` (when Some): length 2 (ASCII letters, any case — uppercased on
///   send to match Brave's uppercase enum) or `"ALL"` (case-insensitive).
/// - `search_lang` (when Some): 2..=8 chars (official: 2+ char language code).
/// - `safesearch` (when Some): `"off"` | `"moderate"` | `"strict"`.
/// - `freshness` (when Some): `"pd"` | `"pw"` | `"pm"` | `"py"` OR shape
///   `YYYY-MM-DDtoYYYY-MM-DD` (10 chars + "to" + 10 chars, digits and '-' in the
///   right places — a simple shape check is fine).
pub fn validate_request(req: &SearchRequest) -> Result<(), Error> {
    let query_chars = req.query.chars().count();
    if query_chars == 0 || query_chars > 600 || req.query.trim().is_empty() {
        return Err(Error::InvalidParam(
            "query must be 1..=600 Unicode characters and not all whitespace".into(),
        ));
    }
    if req.query.split_whitespace().count() > 75 {
        return Err(Error::InvalidParam(
            "query must contain at most 75 words".into(),
        ));
    }
    if let Some(c) = req.count {
        if !(1..=20).contains(&c) {
            return Err(Error::InvalidParam(
                "count must be between 1 and 20 for Brave".into(),
            ));
        }
    }
    if let Some(o) = req.offset {
        if !(0..=9).contains(&o) {
            return Err(Error::InvalidParam("offset must be between 0 and 9".into()));
        }
    }
    if let Some(country) = &req.country {
        let valid = country.eq_ignore_ascii_case("all")
            || (country.chars().count() == 2 && country.chars().all(|c| c.is_ascii_alphabetic()));
        if !valid {
            return Err(Error::InvalidParam(
                "country must be a 2-letter ISO code or ALL".into(),
            ));
        }
    }
    if let Some(lang) = &req.search_lang {
        let n = lang.chars().count();
        if !(2..=8).contains(&n) {
            return Err(Error::InvalidParam(
                "search_lang must be 2..=8 characters".into(),
            ));
        }
    }
    if let Some(safe) = &req.safesearch {
        if !matches!(safe.as_str(), "off" | "moderate" | "strict") {
            return Err(Error::InvalidParam(
                "safesearch must be one of off, moderate, strict".into(),
            ));
        }
    }
    if let Some(freshness) = &req.freshness {
        let valid = matches!(freshness.as_str(), "pd" | "pw" | "pm" | "py")
            || freshness
                .split_once("to")
                .is_some_and(|(a, b)| is_date(a) && is_date(b));
        if !valid {
            return Err(Error::InvalidParam(
                "freshness must be pd, pw, pm, py or YYYY-MM-DDtoYYYY-MM-DD".into(),
            ));
        }
    }
    Ok(())
}

fn is_date(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && [0usize, 1, 2, 3, 5, 6, 8, 9]
            .iter()
            .all(|&i| b[i].is_ascii_digit())
}

#[async_trait]
impl SearchProvider for BraveProvider {
    async fn search(&self, key: &ApiKey, req: &SearchRequest) -> Result<SearchResponse, Error> {
        validate_request(req)?;
        let mut query: Vec<(String, String)> = vec![
            ("q".into(), req.query.clone()),
            ("result_filter".into(), "web".into()),
            ("text_decorations".into(), "false".into()),
            ("extra_snippets".into(), "true".into()),
        ];
        if let Some(c) = req.count {
            query.push(("count".into(), c.to_string()));
        }
        if let Some(v) = &req.country {
            query.push(("country".into(), v.to_ascii_uppercase()));
        }
        if let Some(v) = &req.search_lang {
            query.push(("search_lang".into(), v.clone()));
        }
        if let Some(v) = &req.freshness {
            query.push(("freshness".into(), v.clone()));
        }
        if let Some(v) = &req.safesearch {
            query.push(("safesearch".into(), v.clone()));
        }
        if let Some(o) = req.offset {
            query.push(("offset".into(), o.to_string()));
        }
        let vendor: VendorResponse = self
            .client
            .get_json(
                &self.search_url(),
                reqwest::header::HeaderName::from_static("x-subscription-token"),
                key.secret(),
                &query,
            )
            .await?;
        let results = vendor
            .web
            .unwrap_or_default()
            .results
            .into_iter()
            .map(|r| {
                let mut summary_parts: Vec<&str> = Vec::new();
                if !r.description.is_empty() {
                    summary_parts.push(&r.description);
                }
                if let Some(extras) = &r.extra_snippets {
                    for s in extras {
                        if !s.is_empty() {
                            summary_parts.push(s.as_str());
                        }
                    }
                }
                let summary = if summary_parts.is_empty() {
                    r.description.clone()
                } else {
                    summary_parts.join("\n")
                };
                let site_name = r.profile.as_ref().and_then(|p| {
                    p.name
                        .as_deref()
                        .filter(|s| !s.is_empty())
                        .or_else(|| p.long_name.as_deref().filter(|s| !s.is_empty()))
                        .map(str::to_string)
                });
                let site_icon = r.profile.as_ref().and_then(|p| p.img.clone());
                let date = r.page_age.or(r.age);
                SearchResult {
                    title: r.title,
                    url: r.url,
                    snippet: r.description,
                    summary,
                    content: String::new(),
                    site_name,
                    site_icon,
                    date,
                    rerank_score: None,
                    authority: None,
                }
            })
            .collect();
        Ok(SearchResponse { results })
    }
}
