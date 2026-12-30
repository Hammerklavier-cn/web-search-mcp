//! Exa adapter: semantic/web search (`POST /search`) and page content extraction
//! (`POST /contents`). Implements both [`SearchProvider`] and [`FetchProvider`].
//!
//! # API spec (verified against <https://exa.ai/docs/exa-spec.yaml> and
//! <https://exa.ai/docs/reference/search-api-guide>, retrieved 2026-12-30)
//!
//! Base URL: `https://api.exa.ai` (override with `EXA_BASE_URL`).
//!
//! Headers:
//! - `x-api-key: <key>` (REQUIRED auth used by this adapter; Exa also accepts
//!   `Authorization: Bearer <key>`). The MCP client sends Bearer to us; this
//!   adapter converts it to `x-api-key`. Never log the key.
//! - `Accept: application/json`, `Content-Type: application/json` (added by
//!   [`UpstreamClient::post_json_headers`]).
//!
//! ## Search: `POST {base}/search`
//!
//! Request body (all fields optional except `query`):
//! - `query` (string, REQUIRED, minLength 1; we enforce 1..=10000 Unicode chars
//!   and not all whitespace). Natural-language queries are expected.
//! - `numResults` (integer, **1..=100**, default 10). Mapped from `req.count`;
//!   validated locally (NOT the unified 1..=50 limit).
//! - `type` (string, default `auto`): `auto` | `lite` | `deep-lite` | `deep`,
//!   plus legacy `instant` | `fast` | `deep-reasoning` (open enum in spec; we
//!   validate locally against this list). `lite` rejects `contents.summary`
//!   (and many other options) with HTTP 400.
//! - `category` (legacy string enum): `company` | `publication` | `news` |
//!   `personal site` | `financial report` | `people`.
//! - `includeDomains` / `excludeDomains`: arrays of up to 1200 hostnames, path
//!   prefixes or wildcard subdomains (e.g. `example.com/docs`, `*.example.com`).
//! - `startPublishedDate` / `endPublishedDate`: ISO 8601 date-time filters.
//! - `userLocation`: we map `req.country` (2-letter ISO 3166-1 code, uppercased)
//!   to this string field.
//! - `contents` (object): nested content options:
//!   - `highlights`: `true` or `{"maxCharacters": 1..=1000000}`. Requested by
//!     default (recommended output shape); `maxCharacters` is capped locally.
//!   - `text`: `true` or `{"maxCharacters": 1..=1000000}`; requested only when
//!     `req.need_content` is true (default cap 20000 chars, override via
//!     [`ExaSearchOptions::text_max_characters`]).
//!   - `summary`: object `{"query": "..."}` (or `{}`) — NOT a boolean in the
//!     current spec; requesting it costs extra at Exa. Enabled by
//!     `opts.summary == Some(true)` or `opts.summary_query`.
//!
//! SearchResponse 200:
//! ```json
//! {"requestId":"...","results":[{
//!   "id":"https://...","title":"...","url":"https://...",
//!   "publishedDate":"2026-01-01T00:00:00.000Z","author":"...",
//!   "image":"https://...","favicon":"https://...",
//!   "text":"full page text (only when requested)",
//!   "highlights":["excerpt 1","excerpt 2"],
//!   "summary":"LLM summary (only when requested)",
//!   "subpages":[], "entities":[], "extras":{}
//! }]}
//! ```
//! `results` items only guarantee `title` and `url`; every other field may be
//! absent (use `#[serde(default)]`). `type: "auto"` does not return
//! `results[].score`; legacy types may include a float `score` that is ignored
//! (never mapped onto DeepSeek's 0..=3 `rerank_score` scale).
//!
//! ## Contents: `POST {base}/contents`
//!
//! Request body:
//! - `urls` (array, 1..=100 items, each 1..=2048 chars) or `ids`; we send
//!   `urls: [req.url]` after local URL validation (http/https, host, no userinfo,
//!   <= 2048 chars).
//! - Content options sit at the TOP LEVEL next to `urls` (no `contents`
//!   wrapper!): `text` (`true` or `{"maxCharacters": 1..=5000000}`), `highlights`,
//!   `summary`, etc. We always request `text` with a 100000-char cap
//!   ([`DEFAULT_FETCH_TEXT_MAX_CHARS`]).
//!
//! ContentsResponse 200 has the same `results[]` shape plus `statuses[]`
//! (`{id, status: "success"|"error", source?, error?}`). URL-level failures are
//! reported in `statuses` with HTTP 200, not as request errors. We take the
//! first result: `title` → [`FetchResponse::title`], `text` →
//! [`FetchResponse::content`]. Missing/empty `results` (or missing `text`)
//! returns an empty [`FetchResponse`] (`title: ""`, `content: ""`); the tool
//! layer does not cache empty content.
//!
//! ## Mapping to unified [`SearchResult`]
//!
//! - `title` ← `title`, `url` ← `url`
//! - `snippet` ← highlights joined with `\n`; if none, a 300-char prefix of
//!   `text` (sliced on a char boundary, `…` appended when truncated)
//! - `summary` ← vendor `summary` if non-empty; otherwise highlights joined +
//!   a 600-char `text` excerpt (for model reading)
//! - `content` ← `text` when `req.need_content`, else `""`
//! - `site_name` ← `author` (fallback: host of `url`, sans `www.`)
//! - `site_icon` ← `favicon`
//! - `date` ← `publishedDate` (opaque RFC 3339 string)
//! - `rerank_score` ← `None`, `authority` ← `None` (Exa's relevance order is the
//!   result order; no DeepSeek-style 0..=3 score)
//!
//! Fields in [`SearchRequest`] without an Exa equivalent (`ori_question`,
//! `localization`, `search_lang`, `freshness`, `safesearch`, `offset` — Exa
//! search has no pagination) are ignored. `country` maps to `userLocation`.
//!
//! ## Errors, retries and limits
//!
//! Exa `ErrorResponse` shape (Search/Contents):
//! ```json
//! {"requestId":"...","error":"Human-readable message","tag":"INVALID_API_KEY"}
//! ```
//! `Error::from_upstream` reads the string `error` field as the message (so it
//! surfaces cleanly and never contains the key unless Exa echoed it; we never
//! include the key ourselves). Exa's `tag` is NOT mapped to `Error::code` by
//! the shared parser (which only reads `code`), so only the HTTP status and
//! message are surfaced. Statuses: 400 validation, 401 `INVALID_API_KEY`, 402
//! credits/budget exhausted, 403 `FEATURE_DISABLED`/`TEAM_BLOCKED`/region, 429
//! rate/concurrency limit (retry after `Retry-After` when present, else
//! exponential backoff), 500/503/504 retryable. 429/5xx are retried by
//! [`UpstreamClient`]; 400/401/402/403/404 are never retried.
//!
//! Official QPS: `/search` 10 (Starter) / 25 (Developer) / 50 (Growth); deep
//! search types 5/12/25; `/contents` 100. Our local guards default to
//! `WSM_EXA_SEARCH_QPS=20` and `WSM_EXA_FETCH_QPS=25`.

use async_trait::async_trait;
use reqwest::header::HeaderName;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::credentials::ApiKey;
use crate::error::Error;
use crate::provider::{FetchProvider, FetchRequest, FetchResponse};
use crate::provider::{SearchProvider, SearchRequest, SearchResponse, SearchResult};
use crate::upstream::UpstreamClient;

/// Exa search query length limit (matches the unified request contract).
const MAX_QUERY_CHARS: usize = 10_000;
/// Exa `numResults` maximum (official schema: min 1, max 100, default 10).
const MAX_RESULTS: u32 = 100;
/// Exa domain filter limit (`includeDomains` / `excludeDomains` maxItems).
const MAX_DOMAIN_FILTER_ENTRIES: usize = 1200;
/// Exa search `contents.text.maxCharacters` maximum.
const MAX_SEARCH_TEXT_CHARS: u32 = 1_000_000;
/// Exa search `contents.highlights.maxCharacters` maximum.
const MAX_HIGHLIGHTS_CHARS: u32 = 1_000_000;
/// Exa `/contents` `urls[]` item maximum length.
const MAX_FETCH_URL_CHARS: usize = 2048;
/// Default `contents.text.maxCharacters` for search when `need_content` is set.
const DEFAULT_SEARCH_TEXT_MAX_CHARS: u32 = 20_000;
/// Default `/contents` `text.maxCharacters` for `web_fetch`.
const DEFAULT_FETCH_TEXT_MAX_CHARS: u32 = 100_000;
/// `snippet` fallback: characters taken from `text` when highlights are absent.
const SNIPPET_TEXT_CHARS: usize = 300;
/// `summary` fallback: characters taken from `text` when no summary is returned.
const SUMMARY_TEXT_EXCERPT_CHARS: usize = 600;

/// Extra Exa-specific search options not expressed by the unified
/// [`SearchRequest`]. All fields are optional; defaults mirror Exa's documented
/// defaults (`type: auto`, highlights requested, no summary, no text unless
/// `need_content`).
///
/// Serialized with `skip_serializing_if` so it is deterministic for
/// [`crate::cache::params_fingerprint`].
#[derive(Debug, Clone, Default, Serialize)]
pub struct ExaSearchOptions {
    /// Exa `type`: `auto` (default), `lite`, `deep-lite`, `deep`, or legacy
    /// `instant`, `fast`, `deep-reasoning`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub search_type: Option<String>,
    /// Legacy Exa `category`: `company`, `publication`, `news`,
    /// `personal site`, `financial report`, `people`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    /// Hostnames / path prefixes / wildcard subdomains to include (<= 1200).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub include_domains: Option<Vec<String>>,
    /// Hostnames / path prefixes / wildcard subdomains to exclude (<= 1200).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exclude_domains: Option<Vec<String>>,
    /// ISO 8601 lower bound on `publishedDate`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_published_date: Option<String>,
    /// ISO 8601 upper bound on `publishedDate`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end_published_date: Option<String>,
    /// Request highlight excerpts (default `true` when `None`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub highlights: Option<bool>,
    /// `highlights.maxCharacters`, 1..=1000000.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub highlights_max_characters: Option<u32>,
    /// `contents.text.maxCharacters`, 1..=1000000. Only valid with
    /// `SearchRequest::need_content == true`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text_max_characters: Option<u32>,
    /// Request an LLM summary per result (extra cost at Exa; unsupported with
    /// `search_type == "lite"`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<bool>,
    /// Custom query guiding the summary; implies summary is requested.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary_query: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct VendorResponse {
    #[serde(default)]
    results: Vec<VendorResult>,
}

/// One Exa result (`SearchResultOutput`), shared by `/search` and `/contents`.
/// Only `title` and `url` are guaranteed by the spec; everything else is
/// optional and absent fields are tolerated. `score` / `highlightScores` are
/// intentionally ignored (auto search does not return them and they must not be
/// mapped to the unified `rerank_score` 0..=3 scale).
#[derive(Debug, Deserialize)]
struct VendorResult {
    #[serde(default)]
    title: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    highlights: Option<Vec<String>>,
    #[serde(default)]
    summary: Option<String>,
    #[serde(default)]
    author: Option<String>,
    #[serde(default, rename = "publishedDate")]
    published_date: Option<String>,
    #[serde(default)]
    favicon: Option<String>,
}

/// Exa semantic search + contents adapter. Cheap to clone (shared HTTP client).
#[derive(Clone)]
pub struct ExaProvider {
    client: UpstreamClient,
    base_url: String,
}

impl ExaProvider {
    /// `base_url` is normally `https://api.exa.ai` (trailing slash trimmed).
    pub fn new(client: UpstreamClient, base_url: impl Into<String>) -> Self {
        Self {
            client,
            base_url: base_url.into().trim_end_matches('/').to_string(),
        }
    }

    fn search_url(&self) -> String {
        format!("{}/search", self.base_url)
    }

    fn contents_url(&self) -> String {
        format!("{}/contents", self.base_url)
    }

    /// Search with extra Exa-specific options. Validates locally before any
    /// HTTP work and sends the key as `x-api-key` (never Bearer upstream).
    pub async fn search_with_options(
        &self,
        key: &ApiKey,
        req: &SearchRequest,
        opts: &ExaSearchOptions,
    ) -> Result<SearchResponse, Error> {
        validate_request_with_options(req, opts)?;
        let body = build_search_body(req, opts);
        let vendor: VendorResponse = self
            .client
            .post_json_headers(&self.search_url(), &x_api_key_headers(key), &body)
            .await?;
        let results = vendor
            .results
            .into_iter()
            .map(|r| map_search_result(r, req.need_content))
            .collect();
        Ok(SearchResponse { results })
    }
}

fn x_api_key_headers(key: &ApiKey) -> [(HeaderName, String); 1] {
    [(
        HeaderName::from_static("x-api-key"),
        key.secret().to_string(),
    )]
}

/// Validate a search request with default [`ExaSearchOptions`] locally, before
/// any cache/rate-limit/HTTP work.
pub fn validate_request(req: &SearchRequest) -> Result<(), Error> {
    validate_request_with_options(req, &ExaSearchOptions::default())
}

/// Validate a search request together with Exa-specific options locally.
///
/// Rules (return `Error::InvalidParam` on violation; also used by
/// `search_with_options` and the MCP tool handler):
/// - `query`: 1..=10000 Unicode chars, not all whitespace.
/// - `count` (when Some): 1..=100 (Exa `numResults` max; NOT the unified 1..=50).
/// - `country` (when Some): exactly two ASCII letters (ISO 3166-1 alpha-2; sent
///   as `userLocation` uppercased).
/// - `search_type`: `auto` | `lite` | `deep-lite` | `deep` | `instant` | `fast`
///   | `deep-reasoning`.
/// - `category`: `company` | `publication` | `news` | `personal site` |
///   `financial report` | `people`.
/// - `include_domains` / `exclude_domains`: at most 1200 entries, each
///   non-empty and <= 2048 chars.
/// - `start_published_date` / `end_published_date`: ISO 8601 date or date-time;
///   start must not be after end (compared by date prefix).
/// - `highlights_max_characters` (when Some): 1..=1000000; cannot be combined
///   with `highlights == Some(false)`.
/// - `text_max_characters` (when Some): requires `need_content == true` and is
///   1..=1000000.
/// - `summary_query` (when Some): 1..=10000 Unicode chars, not all whitespace,
///   and not combined with `summary == Some(false)`.
/// - `summary` (or `summary_query`) is rejected with `search_type == "lite"`
///   (Exa returns 400 for that combination).
pub fn validate_request_with_options(
    req: &SearchRequest,
    opts: &ExaSearchOptions,
) -> Result<(), Error> {
    let query_chars = req.query.chars().count();
    if query_chars == 0 || query_chars > MAX_QUERY_CHARS || req.query.trim().is_empty() {
        return Err(Error::InvalidParam(format!(
            "query must be 1..={MAX_QUERY_CHARS} Unicode characters and not all whitespace"
        )));
    }
    if let Some(c) = req.count
        && !(1..=MAX_RESULTS).contains(&c)
    {
        return Err(Error::InvalidParam(
            "count must be between 1 and 100 for Exa".into(),
        ));
    }
    if let Some(country) = &req.country {
        let valid =
            country.chars().count() == 2 && country.chars().all(|c| c.is_ascii_alphabetic());
        if !valid {
            return Err(Error::InvalidParam(
                "country must be a 2-letter ISO 3166-1 code for Exa".into(),
            ));
        }
    }
    if let Some(search_type) = &opts.search_type
        && !matches!(
            search_type.as_str(),
            "auto" | "lite" | "deep-lite" | "deep" | "instant" | "fast" | "deep-reasoning"
        )
    {
        return Err(Error::InvalidParam(
            "search_type must be one of auto, lite, deep-lite, deep, instant, fast, deep-reasoning"
                .into(),
        ));
    }
    if let Some(category) = &opts.category
        && !matches!(
            category.as_str(),
            "company" | "publication" | "news" | "personal site" | "financial report" | "people"
        )
    {
        return Err(Error::InvalidParam(
            "category must be one of company, publication, news, personal site, financial report, people"
                .into(),
        ));
    }
    for (name, list) in [
        ("include_domains", &opts.include_domains),
        ("exclude_domains", &opts.exclude_domains),
    ] {
        if let Some(domains) = list {
            if domains.len() > MAX_DOMAIN_FILTER_ENTRIES {
                return Err(Error::InvalidParam(format!(
                    "{name} must contain at most {MAX_DOMAIN_FILTER_ENTRIES} entries"
                )));
            }
            if domains
                .iter()
                .any(|d| d.trim().is_empty() || d.chars().count() > MAX_FETCH_URL_CHARS)
            {
                return Err(Error::InvalidParam(format!(
                    "{name} entries must be non-empty and at most {MAX_FETCH_URL_CHARS} characters"
                )));
            }
        }
    }
    if let Some(start) = &opts.start_published_date {
        validate_iso_datetime("start_published_date", start)?;
    }
    if let Some(end) = &opts.end_published_date {
        validate_iso_datetime("end_published_date", end)?;
    }
    if let (Some(start), Some(end)) = (&opts.start_published_date, &opts.end_published_date)
        && let (Some(start_date), Some(end_date)) = (start.get(..10), end.get(..10))
        && start_date > end_date
    {
        return Err(Error::InvalidParam(
            "start_published_date must not be after end_published_date".into(),
        ));
    }
    if let Some(max) = opts.highlights_max_characters
        && !(1..=MAX_HIGHLIGHTS_CHARS).contains(&max)
    {
        return Err(Error::InvalidParam(
            "highlights_max_characters must be between 1 and 1000000".into(),
        ));
    }
    if opts.highlights == Some(false) && opts.highlights_max_characters.is_some() {
        return Err(Error::InvalidParam(
            "highlights_max_characters cannot be set when highlights is false".into(),
        ));
    }
    if let Some(max) = opts.text_max_characters {
        if !req.need_content {
            return Err(Error::InvalidParam(
                "text_max_characters requires need_content=true".into(),
            ));
        }
        if !(1..=MAX_SEARCH_TEXT_CHARS).contains(&max) {
            return Err(Error::InvalidParam(
                "text_max_characters must be between 1 and 1000000".into(),
            ));
        }
    }
    if let Some(query) = &opts.summary_query {
        let chars = query.chars().count();
        if chars == 0 || chars > MAX_QUERY_CHARS || query.trim().is_empty() {
            return Err(Error::InvalidParam(format!(
                "summary_query must be 1..={MAX_QUERY_CHARS} Unicode characters and not all whitespace"
            )));
        }
        if opts.summary == Some(false) {
            return Err(Error::InvalidParam(
                "summary_query cannot be used with summary=false".into(),
            ));
        }
    }
    if opts.search_type.as_deref() == Some("lite")
        && (opts.summary == Some(true) || opts.summary_query.is_some())
    {
        return Err(Error::InvalidParam(
            "summary is not supported with search_type lite; use auto".into(),
        ));
    }
    Ok(())
}

/// Validate a fetch request locally: unified HTTP/HTTPS URL rules plus Exa's
/// 2048-char `urls[]` item limit.
pub fn validate_fetch_request(req: &FetchRequest) -> Result<(), Error> {
    req.validate()?;
    let chars = req.url.chars().count();
    if chars == 0 || chars > MAX_FETCH_URL_CHARS {
        return Err(Error::InvalidParam(format!(
            "url must be 1..={MAX_FETCH_URL_CHARS} characters for Exa"
        )));
    }
    Ok(())
}

fn validate_iso_datetime(field: &str, value: &str) -> Result<(), Error> {
    if !is_iso_datetime(value) {
        return Err(Error::InvalidParam(format!(
            "{field} must be an ISO 8601 date or date-time, e.g. 2025-01-01 or 2025-01-01T00:00:00Z"
        )));
    }
    Ok(())
}

/// Shape check for `YYYY-MM-DD` or `YYYY-MM-DDTHH:MM[:SS[.fff]][Z|±HH:MM]`.
fn is_iso_datetime(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() < 10
        || b[4] != b'-'
        || b[7] != b'-'
        || ![0usize, 1, 2, 3, 5, 6, 8, 9]
            .iter()
            .all(|&i| b[i].is_ascii_digit())
    {
        return false;
    }
    let month = u32::from(b[5] - b'0') * 10 + u32::from(b[6] - b'0');
    let day = u32::from(b[8] - b'0') * 10 + u32::from(b[9] - b'0');
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return false;
    }
    if b.len() == 10 {
        return true;
    }
    if b[10] != b'T' && b[10] != b't' {
        return false;
    }
    let t = &b[11..];
    if t.len() < 5
        || !t[0..2].iter().all(|c| c.is_ascii_digit())
        || t[2] != b':'
        || !t[3..5].iter().all(|c| c.is_ascii_digit())
    {
        return false;
    }
    let hour = u32::from(t[0] - b'0') * 10 + u32::from(t[1] - b'0');
    let minute = u32::from(t[3] - b'0') * 10 + u32::from(t[4] - b'0');
    if hour > 23 || minute > 59 {
        return false;
    }
    let mut i = 5;
    if t.len() > i && t[i] == b':' {
        if t.len() < i + 3
            || !t[i + 1..i + 3].iter().all(|c| c.is_ascii_digit())
            || u32::from(t[i + 1] - b'0') * 10 + u32::from(t[i + 2] - b'0') > 60
        {
            return false;
        }
        i += 3;
    }
    if t.len() > i && t[i] == b'.' {
        i += 1;
        let start = i;
        while i < t.len() && t[i].is_ascii_digit() {
            i += 1;
        }
        if i == start {
            return false;
        }
    }
    let tz = &t[i..];
    if tz.is_empty() {
        return true;
    }
    if tz.len() == 1 {
        return tz[0] == b'Z' || tz[0] == b'z';
    }
    if tz.len() != 6 || (tz[0] != b'+' && tz[0] != b'-') || tz[3] != b':' {
        return false;
    }
    if !tz[1..3].iter().all(|c| c.is_ascii_digit()) || !tz[4..6].iter().all(|c| c.is_ascii_digit())
    {
        return false;
    }
    let off_hour = u32::from(tz[1] - b'0') * 10 + u32::from(tz[2] - b'0');
    let off_minute = u32::from(tz[4] - b'0') * 10 + u32::from(tz[5] - b'0');
    off_hour <= 23 && off_minute <= 59
}

fn build_search_body(req: &SearchRequest, opts: &ExaSearchOptions) -> Value {
    let mut body = Map::new();
    body.insert("query".into(), Value::String(req.query.clone()));
    if let Some(count) = req.count {
        body.insert("numResults".into(), json!(count));
    }
    if let Some(search_type) = &opts.search_type {
        body.insert("type".into(), json!(search_type));
    }
    if let Some(category) = &opts.category {
        body.insert("category".into(), json!(category));
    }
    if let Some(domains) = &opts.include_domains {
        body.insert("includeDomains".into(), json!(domains));
    }
    if let Some(domains) = &opts.exclude_domains {
        body.insert("excludeDomains".into(), json!(domains));
    }
    if let Some(start) = &opts.start_published_date {
        body.insert("startPublishedDate".into(), json!(start));
    }
    if let Some(end) = &opts.end_published_date {
        body.insert("endPublishedDate".into(), json!(end));
    }
    if let Some(country) = &req.country {
        body.insert("userLocation".into(), json!(country.to_ascii_uppercase()));
    }
    let mut contents = Map::new();
    if opts.highlights.unwrap_or(true) {
        let highlights = match opts.highlights_max_characters {
            Some(max) => json!({ "maxCharacters": max }),
            None => json!(true),
        };
        contents.insert("highlights".into(), highlights);
    }
    if req.need_content {
        let max = opts
            .text_max_characters
            .unwrap_or(DEFAULT_SEARCH_TEXT_MAX_CHARS);
        contents.insert("text".into(), json!({ "maxCharacters": max }));
    }
    if opts.summary == Some(true) || opts.summary_query.is_some() {
        let mut summary = Map::new();
        if let Some(query) = &opts.summary_query {
            summary.insert("query".into(), json!(query));
        }
        contents.insert("summary".into(), Value::Object(summary));
    }
    if !contents.is_empty() {
        body.insert("contents".into(), Value::Object(contents));
    }
    Value::Object(body)
}

fn build_fetch_body(req: &FetchRequest) -> Value {
    json!({
        "urls": [req.url],
        "text": { "maxCharacters": DEFAULT_FETCH_TEXT_MAX_CHARS }
    })
}

fn map_search_result(vendor: VendorResult, need_content: bool) -> SearchResult {
    let VendorResult {
        title,
        url,
        text,
        highlights,
        summary,
        author,
        published_date,
        favicon,
    } = vendor;
    let text = text.unwrap_or_default();
    let highlights = join_highlights(highlights.as_deref());
    let snippet = if highlights.is_empty() {
        truncate_chars(&text, SNIPPET_TEXT_CHARS)
    } else {
        highlights.clone()
    };
    let summary = match non_empty(summary) {
        Some(summary) => summary,
        None => {
            let excerpt = truncate_chars(&text, SUMMARY_TEXT_EXCERPT_CHARS);
            match (highlights.is_empty(), excerpt.is_empty()) {
                (false, false) => format!("{highlights}\n\n{excerpt}"),
                (false, true) => highlights,
                (true, false) => excerpt,
                (true, true) => String::new(),
            }
        }
    };
    let content = if need_content { text } else { String::new() };
    let site_name = non_empty(author).or_else(|| domain_from_url(&url));
    SearchResult {
        title,
        url,
        snippet,
        summary,
        content,
        site_name,
        site_icon: non_empty(favicon),
        date: non_empty(published_date),
        rerank_score: None,
        authority: None,
    }
}

fn non_empty(value: Option<String>) -> Option<String> {
    value.filter(|s| !s.trim().is_empty())
}

fn join_highlights(highlights: Option<&[String]>) -> String {
    highlights
        .map(|items| {
            items
                .iter()
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

/// Truncate on a Unicode char boundary, appending `…` when truncated.
fn truncate_chars(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max_chars).collect();
    out.push('…');
    out
}

fn domain_from_url(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    let host = parsed.host_str()?.trim_start_matches("www.");
    if host.is_empty() {
        None
    } else {
        Some(host.to_string())
    }
}

#[async_trait]
impl SearchProvider for ExaProvider {
    async fn search(&self, key: &ApiKey, req: &SearchRequest) -> Result<SearchResponse, Error> {
        self.search_with_options(key, req, &ExaSearchOptions::default())
            .await
    }
}

#[async_trait]
impl FetchProvider for ExaProvider {
    async fn fetch(&self, key: &ApiKey, req: &FetchRequest) -> Result<FetchResponse, Error> {
        validate_fetch_request(req)?;
        let body = build_fetch_body(req);
        let vendor: VendorResponse = self
            .client
            .post_json_headers(&self.contents_url(), &x_api_key_headers(key), &body)
            .await?;
        // URL-level failures arrive as HTTP 200 with an entry in `statuses` and
        // no `results[]` entry; return an empty response (not cached).
        let Some(first) = vendor.results.into_iter().next() else {
            return Ok(FetchResponse {
                title: String::new(),
                content: String::new(),
            });
        };
        Ok(FetchResponse {
            title: first.title,
            content: first.text.unwrap_or_default(),
        })
    }
}
