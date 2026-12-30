//! You.com Search API adapter. You.com implements `SearchProvider` ONLY —
//! `/youcom` exposes just `web_search` (no web-fetch or image-search tool).
//!
//! # API spec (from <https://you.com/docs/api-reference/search/v1-search>,
//! <https://you.com/docs/guides/search> and the legacy GET OpenAPI spec,
//! retrieved 2026-12-30)
//!
//! Endpoint: `GET {base}/v1/search` (query-string parameters). Official base is
//! `https://ydc-index.io` (matches `YOUCOM_BASE_URL` default). You.com now
//! recommends `POST /v1/search` with a JSON body and notes that `GET` is still
//! active but receives no new features; `GET` is used here to share the
//! upstream client's `get_json` path.
//!
//! Headers:
//! - `X-API-Key: <key>` (REQUIRED auth — NOT Bearer). Clients send
//!   `Authorization: Bearer <key>` to this server; the adapter converts it to
//!   `X-API-Key` using `key.secret()`. Never log it.
//! - `Accept: application/json`.
//!
//! Query parameters (verified against official docs / legacy GET OpenAPI):
//! - `query` (string, REQUIRED): search query, supports operators such as
//!   `site:`, `filetype:`, `"phrase"`, `AND`, `OR`, `NOT`, `+`, `-`.
//!   You.com documents no vendor length cap; enforce the unified 1..=10_000
//!   Unicode chars, non-blank limit locally.
//! - `count` (int, default 10): **1..=100**. Map from `req.count`.
//! - `offset` (int, default 0): **0..=9** page offset (`offset` is in multiples
//!   of `count`). Map from `req.offset`.
//! - `country` (string enum): 2-letter uppercase ISO code. Map from
//!   `req.country` (validated as 2 ASCII letters, uppercased on send).
//! - `language` (string enum, default `EN`): BCP 47 language code (e.g. `EN`,
//!   `ZH-HANS`, `JA`). Map from `req.search_lang`, uppercased on send.
//! - `safesearch` (string, default `moderate`): `off` | `moderate` | `strict`.
//! - `freshness` (string): `day` | `week` | `month` | `year` | date range
//!   `YYYY-MM-DDtoYYYY-MM-DD`.
//! - `knowledge` and `extraction` are POST-only; on GET only plain `snippets`
//!   are returned. Not forwarded.
//!
//! Response 200 shape:
//! ```json
//! {"results":{"web":[{
//!    "url":"https://example.com/article","title":"Article Title",
//!    "description":"Brief description","snippets":["...","..."],
//!    "thumbnail_url":"https://...","page_age":"2025-11-15T10:30:00",
//!    "favicon_url":"https://example.com/favicon.ico"
//!  }]},
//!  "metadata":{"search_uuid":"...","query":"...","latency":0.342}}
//! ```
//! `results`, `results.web`, `snippets`, `page_age`, `favicon_url` etc. may be
//! ABSENT — `#[serde(default)]` + `Option` wrappers mean missing containers
//! decode to an empty result list. The legacy GET response may also carry
//! `results.news`; only `results.web` (the unified web+news array in current
//! docs) is mapped.
//!
//! Mapping to unified [`SearchResult`]:
//! - `title` ← `title`, `url` ← `url`
//! - `snippet` ← `description` (fallback: first non-empty `snippets` entry)
//! - `summary` ← `description` plus each `snippets` entry appended
//!   (newline-separated) for richer LLM context
//! - `content` ← `""` (GET returns snippets only, no page body)
//! - `site_name` ← `None` (You.com returns no site/source name field)
//! - `site_icon` ← `favicon_url`
//! - `date` ← `page_age` (opaque string; You.com returns ISO-like timestamps)
//! - `rerank_score` ← `None`, `authority` ← `None`
//!
//! ## Errors
//! - 401 Unauthorized: `{"detail":"Invalid or expired API key"}` (not retryable).
//! - 402 Payment Required: `{"error":"...","message":"...","upgrade_url":"..."}`
//!   (not retryable).
//! - 403 Forbidden / 422 Unprocessable Entity / 500: `{"detail":"..."}` or
//!   `{"error":"..."}`.
//!
//! [`Error::from_upstream`] parses `detail`, `error`, `message` and truncated
//! raw bodies; messages never contain the API key. Retry policy follows the
//! shared client: 408/429/5xx, transport and timeout are retryable; 401/402/403/
//! 422 are not.

use async_trait::async_trait;
use serde::Deserialize;

use crate::credentials::ApiKey;
use crate::error::Error;
use crate::provider::{SearchProvider, SearchRequest, SearchResponse, SearchResult};
use crate::upstream::UpstreamClient;

#[derive(Debug, Default, Deserialize)]
struct VendorResponse {
    #[serde(default)]
    results: Option<VendorResults>,
}

#[derive(Debug, Default, Deserialize)]
struct VendorResults {
    #[serde(default)]
    web: Option<Vec<VendorResult>>,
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
    snippets: Option<Vec<String>>,
    #[serde(default)]
    page_age: Option<String>,
    #[serde(default)]
    favicon_url: Option<String>,
}

/// You.com Search adapter. Cheap to clone (shared HTTP client).
#[derive(Clone)]
pub struct YoucomProvider {
    client: UpstreamClient,
    base_url: String,
}

impl YoucomProvider {
    /// `base_url` is normally `https://ydc-index.io` (no trailing slash).
    pub fn new(client: UpstreamClient, base_url: impl Into<String>) -> Self {
        Self {
            client,
            base_url: base_url.into().trim_end_matches('/').to_string(),
        }
    }

    fn search_url(&self) -> String {
        format!("{}/v1/search", self.base_url)
    }
}

/// Validate a You.com search request locally, before any cache/rate-limit/HTTP
/// work.
///
/// Rules (return `Error::InvalidParam` on violation; also used by `search()`):
/// - `query`: 1..=10_000 Unicode chars, not all whitespace (You.com documents
///   no vendor length limit; this is the unified server limit).
/// - `count` (when Some): 1..=100 (You.com's maximum is 100, NOT 50 — do NOT
///   call `SearchRequest::validate()` for count).
/// - `offset` (when Some): 0..=9.
/// - `country` (when Some): exactly 2 ASCII letters (any case; uppercased on
///   send). You.com has no `ALL` value.
/// - `search_lang` (when Some): 2..=8 ASCII chars; letters and `-` (BCP 47,
///   uppercased on send).
/// - `safesearch` (when Some): `"off"` | `"moderate"` | `"strict"`.
/// - `freshness` (when Some): `"day"` | `"week"` | `"month"` | `"year"` OR
///   shape `YYYY-MM-DDtoYYYY-MM-DD`.
///
/// Ignored/unsupported fields on [`SearchRequest`]: `ori_question`,
/// `localization`, `need_content` (GET returns no page body), `use_cache`
/// (handled by the tool layer). `include_domains`/`exclude_domains`/
/// `boost_domains`, `knowledge` and `extraction` are not exposed.
pub fn validate_request(req: &SearchRequest) -> Result<(), Error> {
    let query_chars = req.query.chars().count();
    if query_chars == 0 || query_chars > 10_000 || req.query.trim().is_empty() {
        return Err(Error::InvalidParam(
            "query must be 1..=10000 Unicode characters and not all whitespace".into(),
        ));
    }
    if let Some(c) = req.count
        && !(1..=100).contains(&c)
    {
        return Err(Error::InvalidParam(
            "count must be between 1 and 100 for You.com".into(),
        ));
    }
    if let Some(o) = req.offset
        && !(0..=9).contains(&o)
    {
        return Err(Error::InvalidParam("offset must be between 0 and 9".into()));
    }
    if let Some(country) = &req.country {
        let valid =
            country.chars().count() == 2 && country.chars().all(|c| c.is_ascii_alphabetic());
        if !valid {
            return Err(Error::InvalidParam(
                "country must be a 2-letter ISO code".into(),
            ));
        }
    }
    if let Some(lang) = &req.search_lang {
        let n = lang.chars().count();
        let valid =
            (2..=8).contains(&n) && lang.chars().all(|c| c.is_ascii_alphabetic() || c == '-');
        if !valid {
            return Err(Error::InvalidParam(
                "search_lang must be a 2..=8 character BCP 47 language code".into(),
            ));
        }
    }
    if let Some(safe) = &req.safesearch
        && !matches!(safe.as_str(), "off" | "moderate" | "strict")
    {
        return Err(Error::InvalidParam(
            "safesearch must be one of off, moderate, strict".into(),
        ));
    }
    if let Some(freshness) = &req.freshness {
        let valid = matches!(freshness.as_str(), "day" | "week" | "month" | "year")
            || freshness
                .split_once("to")
                .is_some_and(|(a, b)| is_date(a) && is_date(b));
        if !valid {
            return Err(Error::InvalidParam(
                "freshness must be day, week, month, year or YYYY-MM-DDtoYYYY-MM-DD".into(),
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
impl SearchProvider for YoucomProvider {
    async fn search(&self, key: &ApiKey, req: &SearchRequest) -> Result<SearchResponse, Error> {
        validate_request(req)?;
        let mut query: Vec<(String, String)> = vec![("query".into(), req.query.clone())];
        if let Some(c) = req.count {
            query.push(("count".into(), c.to_string()));
        }
        if let Some(o) = req.offset {
            query.push(("offset".into(), o.to_string()));
        }
        if let Some(v) = &req.country {
            query.push(("country".into(), v.to_ascii_uppercase()));
        }
        if let Some(v) = &req.search_lang {
            query.push(("language".into(), v.to_ascii_uppercase()));
        }
        if let Some(v) = &req.freshness {
            query.push(("freshness".into(), v.clone()));
        }
        if let Some(v) = &req.safesearch {
            query.push(("safesearch".into(), v.clone()));
        }
        let vendor: VendorResponse = self
            .client
            .get_json(
                &self.search_url(),
                reqwest::header::HeaderName::from_static("x-api-key"),
                key.secret(),
                &query,
            )
            .await?;
        let results = vendor
            .results
            .unwrap_or_default()
            .web
            .unwrap_or_default()
            .into_iter()
            .map(|r| {
                let extras: Vec<&str> = r
                    .snippets
                    .as_deref()
                    .unwrap_or(&[])
                    .iter()
                    .map(String::as_str)
                    .filter(|s| !s.is_empty())
                    .collect();
                let snippet = if !r.description.is_empty() {
                    r.description.clone()
                } else {
                    extras.first().map(|s| (*s).to_string()).unwrap_or_default()
                };
                let summary = if r.description.is_empty() {
                    extras.join("\n")
                } else if extras.is_empty() {
                    r.description.clone()
                } else {
                    let mut parts = Vec::with_capacity(extras.len() + 1);
                    parts.push(r.description.as_str());
                    parts.extend(extras);
                    parts.join("\n")
                };
                SearchResult {
                    title: r.title,
                    url: r.url,
                    snippet,
                    summary,
                    content: String::new(),
                    site_name: None,
                    site_icon: r.favicon_url,
                    date: r.page_age,
                    rerank_score: None,
                    authority: None,
                }
            })
            .collect();
        Ok(SearchResponse { results })
    }
}
