//! Tavily adapter: implements `SearchProvider` (`POST /search`) AND
//! `FetchProvider` (`POST /extract`).
//!
//! # API spec (from <https://docs.tavily.com/documentation/api-reference/endpoint/search>,
//! <https://docs.tavily.com/documentation/api-reference/endpoint/extract> and the
//! OpenAPI spec <https://docs.tavily.com/documentation/api-reference/openapi.json>,
//! retrieved 2026-12-30)
//!
//! Endpoints (base URL default `https://api.tavily.com`):
//! - `POST {base}/search` — web search for LLM agents.
//! - `POST {base}/extract` — extract cleaned page content from one or more URLs
//!   (up to 20 URLs per request; this adapter sends one).
//!
//! # Auth: API key or official keyless access
//!
//! - **Keyed** (`Bearer tvly-...`): `UpstreamClient::post_json` sends
//!   `Authorization: Bearer ...`, `Content-Type: application/json` and
//!   `Accept: application/json`.
//! - **Keyless** (sentinel [`KEYLESS_KEY`], substituted by the tool layer when
//!   the client omits `Authorization`): requests omit `Authorization`
//!   completely and send `X-Tavily-Access-Mode: keyless` instead. Both
//!   `POST /search` and `POST /extract` support this mode (verified against
//!   <https://docs.tavily.com/documentation/keyless>). The sentinel is local
//!   only and never sent upstream. Keyless is free but rate-limited per
//!   egress IP; hitting the cap returns HTTP 429, so internal rate-limit
//!   retries are disabled for keyless calls (`post_json_headers_policy(...,
//!   false)`) and 429/401/403 errors are decorated with upgrade guidance.
//!
//! Never log the key or request bodies.
//!
//! ## `POST /search` request body (verified)
//! - `query` (string, required): the search query. Local limit: 1..=10000
//!   Unicode chars, not all whitespace (docs recommend keeping it under ~400
//!   chars for best results).
//! - `max_results` (integer, default 10, range 0..=20): map from
//!   `SearchRequest.count`; validated locally as 1..=20 (0 would make a useless
//!   request). Omitted when `count` is `None` so Tavily's default applies.
//! - `search_depth` (string, default `basic`): `advanced` | `basic` | `fast` |
//!   `ultra-fast`. `basic`/`fast`/`ultra-fast` cost 1 credit, `advanced` costs 2.
//! - `topic` (string, default `general`): `general` | `news` | `finance`.
//!   `news` also returns `published_date`.
//! - `time_range` (string): `day` | `week` | `month` | `year` (the API also
//!   accepts the shorthands `d`, `w`, `m`, `y`).
//! - `include_domains` (string[], max 300 domains) / `exclude_domains`
//!   (string[], max 150 domains).
//! - `include_raw_content` (boolean or `"markdown"`/`"text"`, default false):
//!   sent as `"markdown"` when `SearchRequest.need_content` is true, otherwise
//!   omitted.
//! - `include_favicon` (boolean, default false): always sent as `true` so
//!   results can carry `favicon` -> `site_icon`.
//! - Other documented fields (`country`, `start_date`/`end_date`,
//!   `chunks_per_source`, `include_answer`, `include_images`, `safe_search`,
//!   `auto_parameters`, `include_usage`, ...) are NOT exposed. The
//!   Brave-specific `SearchRequest` fields (`country`, `search_lang`,
//!   `freshness`, `safesearch`, `offset`) as well as `ori_question` and
//!   `localization` are ignored by this adapter.
//!
//! ## `POST /search` response 200 (verified)
//! ```json
//! {"query":"...","results":[{
//!    "title":"...","url":"...","content":"...","score":0.81,
//!    "raw_content":"...","published_date":"...",
//!    "favicon":"https://example.com/favicon.ico"
//!  }],"images":[],"response_time":0.5,"request_id":"..."}
//! ```
//! `results` and all per-result optional fields may be absent or null; every
//! vendor field is deserialized through `#[serde(default)]`.
//!
//! Mapping to unified [`SearchResult`]:
//! - `title` <- `title`, `url` <- `url`
//! - `snippet` <- `content` (short query-relevant excerpt)
//! - `summary` <- `content`; if `content` is empty but `raw_content` is present,
//!   falls back to `raw_content` truncated to 2000 chars
//! - `content` <- `raw_content` ONLY when `need_content` was true (else `""`)
//! - `site_name` <- host of `url` with a leading `www.` stripped (best effort,
//!   `None` if the URL cannot be parsed)
//! - `site_icon` <- `favicon`, `date` <- `published_date` (usually only with
//!   `topic: "news"`)
//! - `rerank_score` <- `None` (Tavily `score` is 0..=1 relevance and is
//!   deliberately NOT mapped to DeepSeek's 0..=3 rerank score),
//!   `authority` <- `None`
//!
//! ## `POST /extract` request/response (verified)
//! Body: `{"urls": [url], "extract_depth": "basic", "format": "markdown"}`
//! (`extract_depth`: `basic` default, `advanced` for complex/JS pages;
//! `format`: `markdown` default or `text`; optional `include_favicon`,
//! `include_published_date`, `query`, `chunks_per_source`, `timeout`).
//! Response 200:
//! ```json
//! {"results":[{"url":"...","title":"...","raw_content":"...","images":[]}],
//!  "failed_results":[{"url":"...","error":"..."}],"response_time":0.5}
//! ```
//! Mapping to [`FetchResponse`]: `title` <- `title` (`""` when absent),
//! `content` <- `raw_content`. HTTP 200 can still report per-URL failures in
//! `failed_results` (with an empty `results` array); when no usable result is
//! returned, the `failed_results[].error` message is surfaced as a non-retryable
//! [`Error::Upstream`] with `status: 200` and `code: Some("EXTRACT_FAILED")`.
//!
//! ## Errors and retries
//! Non-2xx responses are built by `UpstreamClient` through
//! `Error::from_upstream`: 408/429/5xx and transport/timeout errors are retried
//! with exponential backoff + jitter (honoring `Retry-After`; default 2 retries
//! => 3 attempts total), while other 4xx (400, 401, 403, 432, 433, 434) are not
//! retried. Tavily error envelopes are normally `{"detail":{"error":"..."}}`
//! (plus keyless `{"error":{"code":"...","message":"..."}}` and FastAPI 422
//! `{"detail":[...]}`); [`normalize_upstream_error`] extracts `detail.error` /
//! `error.message` into a clean `Error::Upstream` message. Error messages never
//! contain the API key.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::credentials::ApiKey;
use crate::error::Error;
use crate::provider::{
    FetchProvider, FetchRequest, FetchResponse, SearchProvider, SearchRequest, SearchResponse,
    SearchResult,
};
use crate::upstream::UpstreamClient;

/// Local sentinel key used when the client omits `Authorization` (keyless
/// access). Never sent upstream; used only for local cache/rate-limit bucketing.
pub const KEYLESS_KEY: &str = "tavily-keyless";

/// Whether `key` is the local keyless sentinel.
fn is_keyless(key: &ApiKey) -> bool {
    key.secret() == KEYLESS_KEY
}

/// Maximum query length accepted locally (same as the unified request limit).
const MAX_QUERY_CHARS: usize = 10_000;
/// Tavily maximum `max_results`.
const MAX_RESULTS: u32 = 20;
/// Maximum domains in `include_domains`.
const MAX_INCLUDE_DOMAINS: usize = 300;
/// Maximum domains in `exclude_domains`.
const MAX_EXCLUDE_DOMAINS: usize = 150;
/// Fallback `summary` length when only `raw_content` is available.
const SUMMARY_FALLBACK_CHARS: usize = 2000;

#[derive(Debug, Default, Deserialize)]
struct VendorSearchResponse {
    #[serde(default)]
    results: Vec<VendorSearchResult>,
}

#[derive(Debug, Default, Deserialize)]
struct VendorSearchResult {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    content: Option<String>,
    #[serde(default)]
    raw_content: Option<String>,
    #[serde(default)]
    published_date: Option<String>,
    #[serde(default)]
    favicon: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct VendorExtractResponse {
    #[serde(default)]
    results: Vec<VendorExtractResult>,
    #[serde(default)]
    failed_results: Vec<VendorFailedResult>,
}

#[derive(Debug, Default, Deserialize)]
struct VendorExtractResult {
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    raw_content: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct VendorFailedResult {
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    error: Option<String>,
}

#[derive(Debug, Serialize)]
struct SearchBody<'a> {
    query: &'a str,
    include_favicon: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_results: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    search_depth: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    topic: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    time_range: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    include_domains: Option<&'a [String]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    exclude_domains: Option<&'a [String]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    include_raw_content: Option<&'static str>,
}

#[derive(Debug, Serialize)]
struct ExtractBody<'a> {
    urls: [&'a str; 1],
    extract_depth: &'static str,
    format: &'static str,
}

/// Optional provider-specific Tavily search parameters.
///
/// `None` fields are omitted from the upstream request so Tavily's defaults
/// apply. Serialized into the cache fingerprint together with [`SearchRequest`]
/// by the tool layer.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TavilySearchOptions {
    /// `advanced` | `basic` | `fast` | `ultra-fast` (Tavily default `basic`).
    pub search_depth: Option<String>,
    /// `general` | `news` | `finance` (Tavily default `general`).
    pub topic: Option<String>,
    /// `day` | `week` | `month` | `year` (or `d` | `w` | `m` | `y`).
    pub time_range: Option<String>,
    /// Domains to restrict results to (maximum 300 entries).
    pub include_domains: Option<Vec<String>>,
    /// Domains to exclude from results (maximum 150 entries).
    pub exclude_domains: Option<Vec<String>>,
}

/// Tavily search + extract adapter. Cheap to clone (shared HTTP client).
#[derive(Clone)]
pub struct TavilyProvider {
    client: UpstreamClient,
    base_url: String,
}

impl TavilyProvider {
    /// `base_url` is normally `https://api.tavily.com` (trailing `/` is trimmed).
    pub fn new(client: UpstreamClient, base_url: impl Into<String>) -> Self {
        Self {
            client,
            base_url: base_url.into().trim_end_matches('/').to_string(),
        }
    }

    fn search_url(&self) -> String {
        format!("{}/search", self.base_url)
    }

    fn extract_url(&self) -> String {
        format!("{}/extract", self.base_url)
    }

    /// Search with optional Tavily-specific options (used by the tool layer;
    /// `SearchProvider::search` calls this with default options).
    pub async fn search_with_options(
        &self,
        key: &ApiKey,
        req: &SearchRequest,
        opts: &TavilySearchOptions,
    ) -> Result<SearchResponse, Error> {
        validate_request(req)?;
        validate_options(opts)?;
        let body = SearchBody {
            query: &req.query,
            include_favicon: true,
            max_results: req.count,
            search_depth: opts.search_depth.as_deref(),
            topic: opts.topic.as_deref(),
            time_range: opts.time_range.as_deref(),
            include_domains: opts.include_domains.as_deref(),
            exclude_domains: opts.exclude_domains.as_deref(),
            include_raw_content: req.need_content.then_some("markdown"),
        };
        let url = self.search_url();
        let response = if is_keyless(key) {
            self.client
                .post_json_headers_policy(
                    &url,
                    &[(
                        reqwest::header::HeaderName::from_static("x-tavily-access-mode"),
                        "keyless".to_string(),
                    )],
                    &body,
                    false,
                )
                .await
        } else {
            self.client.post_json(&url, key, &body).await
        };
        let vendor: VendorSearchResponse = response
            .map_err(normalize_upstream_error)
            .map_err(|e| keyless_error(key, e))?;
        let results = vendor
            .results
            .into_iter()
            .map(|r| map_search_result(r, req.need_content))
            .collect();
        Ok(SearchResponse { results })
    }
}

fn map_search_result(r: VendorSearchResult, need_content: bool) -> SearchResult {
    let title = r.title.unwrap_or_default();
    let url = r.url.unwrap_or_default();
    let content_excerpt = r.content.unwrap_or_default();
    let raw_content = r.raw_content.unwrap_or_default();

    let snippet = content_excerpt.clone();
    let summary = if content_excerpt.is_empty() {
        truncate_chars(&raw_content, SUMMARY_FALLBACK_CHARS)
    } else {
        content_excerpt
    };
    let content = if need_content {
        raw_content
    } else {
        String::new()
    };

    let site_name = url::Url::parse(&url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_string))
        .map(|h| h.strip_prefix("www.").unwrap_or(&h).to_string())
        .filter(|s| !s.is_empty());
    let site_icon = r.favicon.filter(|s| !s.is_empty());
    let date = r.published_date.filter(|s| !s.is_empty());

    SearchResult {
        title,
        url,
        snippet,
        summary,
        content,
        site_name,
        site_icon,
        date,
        rerank_score: None,
        authority: None,
    }
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        s.chars().take(max_chars).collect()
    }
}

/// Validate a Tavily search request locally, before any cache/rate-limit/HTTP
/// work.
///
/// Rules (return `Error::InvalidParam` on violation; also used by
/// [`TavilyProvider::search_with_options`]):
/// - `query`: 1..=10000 Unicode chars, not all whitespace.
/// - `count` (when Some): 1..=20 (Tavily's `max_results` maximum is 20 — do
///   NOT call `SearchRequest::validate()` for count; it allows 50).
///
/// Brave-specific fields on `SearchRequest` (`country`, `search_lang`,
/// `freshness`, `safesearch`, `offset`) are ignored by Tavily and not checked.
pub fn validate_request(req: &SearchRequest) -> Result<(), Error> {
    let query_chars = req.query.chars().count();
    if query_chars == 0 || query_chars > MAX_QUERY_CHARS || req.query.trim().is_empty() {
        return Err(Error::InvalidParam(
            "query must be 1..=10000 Unicode characters and not all whitespace".into(),
        ));
    }
    if let Some(c) = req.count
        && !(1..=MAX_RESULTS).contains(&c)
    {
        return Err(Error::InvalidParam(
            "count must be between 1 and 20 for Tavily".into(),
        ));
    }
    Ok(())
}

/// Validate optional Tavily search options locally.
///
/// Rules: `search_depth` in `basic`/`advanced`/`fast`/`ultra-fast`; `topic` in
/// `general`/`news`/`finance`; `time_range` in `day`/`week`/`month`/`year` (or
/// shorthands `d`/`w`/`m`/`y`); `include_domains` <= 300 entries;
/// `exclude_domains` <= 150 entries; each domain non-empty without whitespace.
pub fn validate_options(opts: &TavilySearchOptions) -> Result<(), Error> {
    if let Some(depth) = &opts.search_depth
        && !matches!(depth.as_str(), "basic" | "advanced" | "fast" | "ultra-fast")
    {
        return Err(Error::InvalidParam(
            "search_depth must be one of basic, advanced, fast, ultra-fast".into(),
        ));
    }
    if let Some(topic) = &opts.topic
        && !matches!(topic.as_str(), "general" | "news" | "finance")
    {
        return Err(Error::InvalidParam(
            "topic must be one of general, news, finance".into(),
        ));
    }
    if let Some(range) = &opts.time_range
        && !matches!(
            range.as_str(),
            "day" | "week" | "month" | "year" | "d" | "w" | "m" | "y"
        )
    {
        return Err(Error::InvalidParam(
            "time_range must be one of day, week, month, year (or d, w, m, y)".into(),
        ));
    }
    if let Some(domains) = &opts.include_domains {
        if domains.len() > MAX_INCLUDE_DOMAINS {
            return Err(Error::InvalidParam(
                "include_domains supports at most 300 domains".into(),
            ));
        }
        validate_domains("include_domains", domains)?;
    }
    if let Some(domains) = &opts.exclude_domains {
        if domains.len() > MAX_EXCLUDE_DOMAINS {
            return Err(Error::InvalidParam(
                "exclude_domains supports at most 150 domains".into(),
            ));
        }
        validate_domains("exclude_domains", domains)?;
    }
    Ok(())
}

fn validate_domains(field: &str, domains: &[String]) -> Result<(), Error> {
    for domain in domains {
        if domain.is_empty()
            || domain.trim() != domain
            || domain.chars().any(char::is_whitespace)
            || domain.contains("://")
        {
            return Err(Error::InvalidParam(format!(
                "{field} entries must be non-empty bare domains without whitespace or scheme"
            )));
        }
    }
    Ok(())
}

/// Extract the structured message from a Tavily error envelope that
/// `Error::from_upstream` could not recognize (Tavily uses
/// `{"detail":{"error":"..."}}` and keyless `{"error":{"message":"..."}}`).
/// `Error::from_upstream` falls back to `message = "HTTP <status>: <raw body>"`
/// in those cases; this helper parses that raw JSON and rebuilds a clean
/// `Error::Upstream`. Anything else is returned unchanged.
fn normalize_upstream_error(err: Error) -> Error {
    let Error::Upstream {
        status,
        code,
        message,
        retry_after,
        retryable,
    } = err
    else {
        return err;
    };
    if code.is_some() {
        return Error::Upstream {
            status,
            code,
            message,
            retry_after,
            retryable,
        };
    }
    let prefix = format!("HTTP {status}: ");
    let parsed = message
        .strip_prefix(&prefix)
        .and_then(|raw| serde_json::from_str::<serde_json::Value>(raw).ok());
    let Some(value) = parsed else {
        return Error::Upstream {
            status,
            code,
            message,
            retry_after,
            retryable,
        };
    };
    let extracted = value
        .pointer("/detail/error")
        .and_then(|v| v.as_str())
        .or_else(|| value.pointer("/detail/message").and_then(|v| v.as_str()))
        .or_else(|| value.pointer("/error/message").and_then(|v| v.as_str()))
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let Some(message) = extracted else {
        return Error::Upstream {
            status,
            code,
            message,
            retry_after,
            retryable,
        };
    };
    let code = value
        .pointer("/error/code")
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .or(code);
    Error::Upstream {
        status,
        code,
        message,
        retry_after,
        retryable,
    }
}

/// Decorate keyless upstream failures with actionable upgrade guidance.
/// `normalize_upstream_error` runs first; keyed errors pass through unchanged.
fn keyless_error(key: &ApiKey, err: Error) -> Error {
    if !is_keyless(key) {
        return err;
    }
    let Error::Upstream {
        status,
        code,
        message,
        retry_after,
        retryable,
    } = err
    else {
        return err;
    };
    if matches!(status, 401 | 403 | 429) {
        return Error::Upstream {
            status,
            code,
            message: format!(
                "{message} (Tavily keyless access limit reached for this server's egress IP; retry later or provide a Tavily API key via Authorization: Bearer / TAVILY_API_KEY — free tier is 1,000 credits/month, no credit card required)"
            ),
            retry_after,
            retryable: Some(false),
        };
    }
    Error::Upstream {
        status,
        code,
        message,
        retry_after,
        retryable,
    }
}

#[async_trait]
impl SearchProvider for TavilyProvider {
    async fn search(&self, key: &ApiKey, req: &SearchRequest) -> Result<SearchResponse, Error> {
        self.search_with_options(key, req, &TavilySearchOptions::default())
            .await
    }
}

#[async_trait]
impl FetchProvider for TavilyProvider {
    async fn fetch(&self, key: &ApiKey, req: &FetchRequest) -> Result<FetchResponse, Error> {
        req.validate()?;
        let body = ExtractBody {
            urls: [req.url.as_str()],
            extract_depth: "basic",
            format: "markdown",
        };
        let url = self.extract_url();
        let response = if is_keyless(key) {
            self.client
                .post_json_headers_policy(
                    &url,
                    &[(
                        reqwest::header::HeaderName::from_static("x-tavily-access-mode"),
                        "keyless".to_string(),
                    )],
                    &body,
                    false,
                )
                .await
        } else {
            self.client.post_json(&url, key, &body).await
        };
        let vendor: VendorExtractResponse = response
            .map_err(normalize_upstream_error)
            .map_err(|e| keyless_error(key, e))?;
        if let Some(result) = vendor
            .results
            .iter()
            .find(|r| r.url.as_deref() == Some(req.url.as_str()))
            .or_else(|| vendor.results.first())
        {
            return Ok(FetchResponse {
                title: result.title.clone().unwrap_or_default(),
                content: result.raw_content.clone().unwrap_or_default(),
            });
        }
        let reason = vendor
            .failed_results
            .iter()
            .find(|f| f.url.as_deref() == Some(req.url.as_str()))
            .or_else(|| vendor.failed_results.first())
            .and_then(|f| f.error.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Tavily returned no extracted content for the URL".to_string());
        Err(Error::Upstream {
            status: 200,
            code: Some("EXTRACT_FAILED".into()),
            message: reason,
            retry_after: None,
            retryable: Some(false),
        })
    }
}
