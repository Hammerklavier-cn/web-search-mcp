//! Bocha (博查 AI Search) adapter. Bocha implements `SearchProvider` ONLY —
//! Bocha has no public web-fetch endpoint, so `/bocha` exposes just `web_search`.
//!
//! # API spec (verified against <https://docs.bocha.cn/api/web-search.md>,
//! <https://docs.bocha.cn/api-reference/web-search.md> and
//! <https://docs.bocha.cn/error-codes.md>, retrieved 2026-12-30)
//!
//! Endpoint: `POST {base}/v1/web-search` with a JSON body. The documented host
//! is `https://api.bocha.cn`; the legacy host `https://api.bochaai.com` (the
//! default `BOCHA_BASE_URL`) serves the same path and was verified live to
//! return the same JSON error envelope for an invalid key.
//!
//! Headers:
//! - `Authorization: Bearer <key>` (REQUIRED; never log it)
//! - `Content-Type: application/json` (set by `UpstreamClient::post_json`)
//! - `Accept: application/json` (set by `UpstreamClient::post_json`)
//!
//! Request body fields:
//! - `query` (string, REQUIRED): the user's search query. Locally validated as
//!   1..=10000 Unicode characters, not all whitespace (Bocha docs publish no
//!   explicit character limit; we keep the unified request ceiling).
//! - `count` (int, OPTIONAL, default 10): **1..=50**. Actual returned result
//!   count may be lower than `count`.
//! - `summary` (bool, OPTIONAL, default false upstream; we default to `true`
//!   so each result includes Bocha's long LLM-friendly `summary` text).
//! - `freshness` (string, OPTIONAL, default `noLimit`): `noLimit` | `oneDay` |
//!   `oneWeek` | `oneMonth` | `oneYear` | single date `YYYY-MM-DD` | date range
//!   `YYYY-MM-DD..YYYY-MM-DD`. NOTE: different enum values from Brave's
//!   `pd`/`pw`..., so we validate Bocha's own vocabulary locally.
//! - `include` / `exclude` (string, OPTIONAL): restrict / exclude domains,
//!   multiple domains separated by `|` or `,`, at most 100 entries.
//!
//! Bocha does NOT support `country`, `search_lang`, `safesearch` or `offset`
//! pagination; those unified request fields are ignored on send.
//!
//! Response 200 shape:
//! ```json
//! {"code": 200, "log_id": "d71841ad20095f61", "msg": null,
//!  "data": {"_type": "SearchResponse",
//!    "queryContext": {"originalQuery": "..."},
//!    "webPages": {"webSearchUrl": "...", "totalEstimatedMatches": 8912791,
//!      "someResultsRemoved": false,
//!      "value": [{
//!        "id": null, "name": "...", "url": "...", "displayUrl": "...",
//!        "snippet": "...", "summary": "...", "siteName": "...",
//!        "siteIcon": "...", "datePublished": "2025-02-23T08:18:30+08:00",
//!        "dateLastCrawled": "2025-02-23T08:18:30Z",
//!        "cachedPageUrl": null, "language": null, ...
//!      }]},
//!    "images": {...}, "videos": null}}
//! ```
//! Fields may be absent OR explicitly `null` (e.g. `id`, `summary`, `images`,
//! `videos`), so optional fields use `Option` and missing `data` / `webPages` /
//! `value` default to an empty result list.
//!
//! Mapping to unified [`SearchResult`]:
//! - `title` ← `name`, `url` ← `url`
//! - `snippet` ← `snippet` (empty string if absent)
//! - `summary` ← `summary` when non-empty, otherwise fallback to `snippet`
//! - `content` ← `""` (Bocha's summary is not a full page body)
//! - `site_name` ← `siteName` (when empty/absent, fallback to `displayUrl`)
//! - `site_icon` ← `siteIcon` (or `None`)
//! - `date` ← `datePublished`, fallback `dateLastCrawled` (first non-empty)
//! - `rerank_score` ← `None`, `authority` ← `None` (preserve DeepSeek 0–3
//!   semantics; Bocha provides no equivalent signals)
//!
//! ## Errors
//! Non-success HTTP responses use a DIFFERENT field name than success:
//! ```json
//! {"code": "401", "message": "Invalid API KEY", "log_id": "..."}
//! ```
//! Here `code` is the HTTP status as a STRING and `message` carries the reason.
//! `Error::from_upstream` already parses top-level `message`/`msg`/`code`, so
//! `UpstreamClient::post_json` maps HTTP 4xx/5xx cleanly (HTTP 429 and 5xx are
//! retried per the shared retry policy; 400/401/403 are not).
//!
//! A response can also arrive with HTTP 200 but a business `code` other than
//! `200` (success `code` is the integer `200`; non-success `code` may be a
//! string such as `"429"` or `"401"` with `msg`/`message`). The adapter checks
//! this after decoding and returns `Error::Upstream` with a clean message and
//! the parsed status/code — never the API key. Notable HTTP statuses per docs:
//! 400 bad params, 401 auth failure, 403 insufficient balance, 404 wrong path,
//! 429 rate limit, 500 internal error.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::credentials::ApiKey;
use crate::error::Error;
use crate::provider::{SearchProvider, SearchRequest, SearchResponse, SearchResult};
use crate::upstream::UpstreamClient;

const MAX_QUERY_CHARS: usize = 10_000;
const MAX_COUNT: u32 = 50;
const MAX_DOMAIN_ENTRIES: usize = 100;

#[derive(Debug, Deserialize)]
struct VendorResponse {
    /// Business status: integer `200` on success; may be a string (e.g. `"401"`)
    /// or other value on a 200-wrapped error. Absent is treated leniently.
    #[serde(default)]
    code: Option<serde_json::Value>,
    #[serde(default)]
    msg: Option<serde_json::Value>,
    #[serde(default)]
    message: Option<serde_json::Value>,
    #[serde(default)]
    data: Option<VendorData>,
}

#[derive(Debug, Default, Deserialize)]
struct VendorData {
    #[serde(default)]
    #[serde(rename = "webPages")]
    web_pages: Option<VendorWebPages>,
}

#[derive(Debug, Default, Deserialize)]
struct VendorWebPages {
    #[serde(default)]
    value: Option<Vec<VendorResult>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct VendorResult {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    display_url: Option<String>,
    #[serde(default)]
    snippet: Option<String>,
    #[serde(default)]
    summary: Option<String>,
    #[serde(default)]
    site_name: Option<String>,
    #[serde(default)]
    site_icon: Option<String>,
    #[serde(default)]
    date_published: Option<String>,
    #[serde(default)]
    date_last_crawled: Option<String>,
}

/// Bocha request options not represented in the unified [`SearchRequest`].
///
/// `summary` defaults to `true` on the wire so Bocha returns its long
/// LLM-friendly `summary` field for each result. `include`/`exclude` accept
/// multiple domains separated by `|` or `,` (at most 100 entries each).
#[derive(Debug, Clone, Default, Serialize)]
pub struct BochaSearchOptions {
    /// Request Bocha's long text summary (`summary: true`). `None` means the
    /// default, which is `true`.
    pub summary: Option<bool>,
    /// Restrict search to these domains (`include`).
    pub include: Option<String>,
    /// Exclude these domains (`exclude`).
    pub exclude: Option<String>,
}

#[derive(Debug, Serialize)]
struct VendorRequest<'a> {
    query: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    count: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    freshness: Option<&'a str>,
    summary: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    include: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    exclude: Option<&'a str>,
}

/// Bocha Web Search adapter. Cheap to clone (shared HTTP client).
#[derive(Clone)]
pub struct BochaProvider {
    client: UpstreamClient,
    base_url: String,
}

impl BochaProvider {
    /// `base_url` is normally `https://api.bochaai.com` (or
    /// `https://api.bocha.cn`), with or without a trailing slash.
    pub fn new(client: UpstreamClient, base_url: impl Into<String>) -> Self {
        Self {
            client,
            base_url: base_url.into().trim_end_matches('/').to_string(),
        }
    }

    fn search_url(&self) -> String {
        format!("{}/v1/web-search", self.base_url)
    }

    /// Search with Bocha-specific options (`summary`, `include`, `exclude`).
    pub async fn search_with_options(
        &self,
        key: &ApiKey,
        req: &SearchRequest,
        opts: &BochaSearchOptions,
    ) -> Result<SearchResponse, Error> {
        validate_request(req)?;
        validate_options(opts)?;
        let summary = opts.summary.unwrap_or(true);
        let body = VendorRequest {
            query: &req.query,
            count: req.count,
            freshness: req.freshness.as_deref(),
            summary,
            include: opts.include.as_deref(),
            exclude: opts.exclude.as_deref(),
        };
        let vendor: VendorResponse = self
            .client
            .post_json(&self.search_url(), key, &body)
            .await?;
        if let Some(code) = vendor.code.as_ref()
            && !is_success_code(code)
        {
            let code_str = value_to_string(code).unwrap_or_else(|| "unknown".into());
            let msg = vendor
                .message
                .as_ref()
                .and_then(value_to_string)
                .or_else(|| vendor.msg.as_ref().and_then(value_to_string));
            return Err(business_error(code_str, msg));
        }
        let results = vendor
            .data
            .and_then(|d| d.web_pages)
            .and_then(|w| w.value)
            .unwrap_or_default()
            .into_iter()
            .map(|r| {
                let title = r.name.unwrap_or_default();
                let url = r.url.unwrap_or_default();
                let snippet = r.snippet.unwrap_or_default();
                let summary = non_empty(r.summary).unwrap_or_else(|| snippet.clone());
                let site_name = non_empty(r.site_name).or_else(|| non_empty(r.display_url));
                let site_icon = non_empty(r.site_icon);
                let date = non_empty(r.date_published).or_else(|| non_empty(r.date_last_crawled));
                SearchResult {
                    title,
                    url,
                    snippet,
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

fn non_empty(v: Option<String>) -> Option<String> {
    v.filter(|s| !s.trim().is_empty())
}

fn value_to_string(v: &serde_json::Value) -> Option<String> {
    match v {
        serde_json::Value::String(s) if !s.is_empty() => Some(s.clone()),
        serde_json::Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn is_success_code(code: &serde_json::Value) -> bool {
    match code {
        serde_json::Value::Number(n) => n.as_u64() == Some(200) || n.as_f64() == Some(200.0),
        serde_json::Value::String(s) => s.trim() == "200",
        _ => false,
    }
}

fn business_error(code: String, message: Option<String>) -> Error {
    let status = code
        .trim()
        .parse::<u16>()
        .ok()
        .filter(|s| (100..=599).contains(s))
        .unwrap_or(502);
    let message = message
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "Bocha search returned a non-success code".into());
    Error::Upstream {
        status,
        code: Some(code),
        message,
        retry_after: None,
        retryable: None,
    }
}

/// Validate a Bocha search request locally, before any cache/rate-limit/HTTP work.
///
/// Rules (return `Error::InvalidParam` on violation; also used by `search()`):
/// - `query`: 1..=10000 Unicode chars, not all whitespace.
/// - `count` (when Some): 1..=50 (Bocha's documented range; Bocha default 10).
/// - `freshness` (when Some): `noLimit` | `oneDay` | `oneWeek` | `oneMonth` |
///   `oneYear`, a single date `YYYY-MM-DD`, or a date range
///   `YYYY-MM-DD..YYYY-MM-DD` (shape-checked).
pub fn validate_request(req: &SearchRequest) -> Result<(), Error> {
    let query_chars = req.query.chars().count();
    if query_chars == 0 || query_chars > MAX_QUERY_CHARS || req.query.trim().is_empty() {
        return Err(Error::InvalidParam(
            "query must be 1..=10000 Unicode characters and not all whitespace".into(),
        ));
    }
    if let Some(c) = req.count
        && !(1..=MAX_COUNT).contains(&c)
    {
        return Err(Error::InvalidParam(
            "count must be between 1 and 50 for Bocha".into(),
        ));
    }
    if let Some(freshness) = &req.freshness {
        let valid = matches!(
            freshness.as_str(),
            "noLimit" | "oneDay" | "oneWeek" | "oneMonth" | "oneYear"
        ) || is_date(freshness)
            || freshness
                .split_once("..")
                .is_some_and(|(a, b)| is_date(a) && is_date(b));
        if !valid {
            return Err(Error::InvalidParam(
                "freshness must be noLimit, oneDay, oneWeek, oneMonth, oneYear, YYYY-MM-DD or YYYY-MM-DD..YYYY-MM-DD".into(),
            ));
        }
    }
    Ok(())
}

/// Validate Bocha-specific options (`include` / `exclude` domain lists).
pub fn validate_options(opts: &BochaSearchOptions) -> Result<(), Error> {
    if let Some(include) = &opts.include {
        validate_domain_list("include", include)?;
    }
    if let Some(exclude) = &opts.exclude {
        validate_domain_list("exclude", exclude)?;
    }
    Ok(())
}

fn validate_domain_list(field: &str, value: &str) -> Result<(), Error> {
    if value.trim().is_empty() {
        return Err(Error::InvalidParam(format!(
            "{field} must not be empty; list domains separated by `|` or `,`"
        )));
    }
    let entries: Vec<&str> = value
        .split(['|', ','])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if entries.is_empty() || entries.len() > MAX_DOMAIN_ENTRIES {
        return Err(Error::InvalidParam(format!(
            "{field} must contain 1..={MAX_DOMAIN_ENTRIES} domains separated by `|` or `,`"
        )));
    }
    if entries
        .iter()
        .any(|d| d.chars().count() > 253 || d.chars().any(char::is_whitespace))
    {
        return Err(Error::InvalidParam(format!(
            "{field} contains an invalid domain entry"
        )));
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
impl SearchProvider for BochaProvider {
    async fn search(&self, key: &ApiKey, req: &SearchRequest) -> Result<SearchResponse, Error> {
        self.search_with_options(key, req, &BochaSearchOptions::default())
            .await
    }
}
