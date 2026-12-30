//! Kagi Search + Extract adapter.
//!
//! # API spec (verified against the official Kagi OpenAPI 3.0 spec at
//! <https://kagi.com/api/docs/_spec/openapi.yaml>, retrieved 2026-12-30)
//!
//! Production base: `https://kagi.com/api/v1` (this adapter takes the origin
//! `https://kagi.com` as `base_url` and appends `/api/v1/...`, so tests can
//! point `KAGI_BASE_URL` at a mock server).
//!
//! Authentication (BOTH endpoints):
//! - `Authorization: Bearer <key>` (`UpstreamClient::post_json` adds it plus
//!   `Accept: application/json` and `Content-Type: application/json`).
//! - Never log the key or request bodies.
//!
//! ## Search: `POST {base}/api/v1/search`
//!
//! Request JSON body (all fields optional except `query`):
//! - `query` (string, REQUIRED): search query; Kagi search operators work.
//! - `workflow` (string, default `"search"`): one of `"search"`, `"images"`,
//!   `"videos"`, `"news"`, `"podcasts"`.
//! - `limit` (int, 1..=1024): maximum number of results to return. Kagi's
//!   maximum is **1024** (NOT 50), so local validation checks 1..=1024 and
//!   does not call `SearchRequest::validate()` for count.
//! - `page` (int, 1..=10): 1-based page number. The unified zero-based
//!   `SearchRequest::offset` maps to `page = offset + 1` (validated 0..=9).
//! - `filters` (object):
//!   - `region`: ISO 3166-1 alpha-2 country code (uppercased on send).
//!   - `after` / `before`: `YYYY-MM-DD` date bounds. The unified `freshness`
//!     field maps explicit ranges `YYYY-MM-DDtoYYYY-MM-DD` directly to
//!     `after`/`before`; `pd`/`pw`/`pm`/`py` are converted to an `after` date
//!     of 1/7/31/365 days before today (UTC).
//!   - `safe_search`: boolean. Unified `safesearch` `off` -> false,
//!     `moderate`/`strict` -> true.
//! - `timeout` (number, 0.5..=4): collection timeout in seconds.
//! - `lens_id` (string): built-in lens identifier or shareable lens ID / URL.
//!
//! Kagi v1 has **no** search-language parameter; unified `search_lang` is
//! validated for shape (2..=8 chars) and accepted but not sent upstream.
//!
//! Response 200 shape:
//! ```json
//! {"meta":{"trace":"...","node":"...","ms":314},
//!  "data":{
//!    "search":[{"url":"...","title":"...","snippet":"...",
//!               "time":"2024-11-29T03:54:26Z",
//!               "image":{"url":"...","width":310,"height":300},
//!               "props":{"group_id":"en.wikipedia.org","language":"en"}}],
//!    "news":[...], "image":[...], "video":[...], "podcast":[...]
//!  }}
//! ```
//! Result buckets are selected by `workflow`: `search` -> `data.search`,
//! `news` -> `data.news`, `images` -> `data.image`, `videos` -> `data.video`,
//! `podcasts` -> `data.podcast`. Any missing bucket/field defaults to empty /
//! `None` (`#[serde(default)]` everywhere).
//!
//! Mapping to unified [`SearchResult`]:
//! - `title` <- `title`, `url` <- `url`
//! - `snippet` <- `snippet` (fallback `description` if present; empty if absent)
//! - `summary` <- same as `snippet` (Kagi v1 has no separate richer summary)
//! - `content` <- `""` (Search API returns no full page body; the paid
//!   `extract` option only replaces `snippet` with markdown)
//! - `site_name` <- `props.group_id` when non-empty (Kagi's domain grouping
//!   key), otherwise `None`
//! - `site_icon` <- `None` (Kagi's `image` is a result thumbnail, not a favicon)
//! - `date` <- `time` (opaque string, e.g. RFC 3339)
//! - `rerank_score` <- `None`, `authority` <- `None`
//!
//! ## Extract: `POST {base}/api/v1/extract`
//!
//! Request JSON body:
//! - `pages` (array, 1..=10 of `{"url": "<HTTPS URL>"}`, REQUIRED).
//! - `format` (`"json"` | `"markdown"`, default `"json"`). This adapter always
//!   sends `"json"` because `UpstreamClient` decodes JSON responses.
//!
//! Response 200 shape:
//! ```json
//! {"meta":{"trace":"...","ms":1250},
//!  "data":[{"url":"https://example.com/article",
//!           "markdown":"# Article Title\n\nContent...","error":null}]}
//! ```
//! A single unified `FetchRequest { url }` is sent as a one-element `pages`
//! array, and the matching entry's `markdown` becomes `FetchResponse.content`.
//! The Extract API does not return a title, so `title` is derived from the
//! first non-empty Markdown line when it is an H1 (`# Heading`), else `""`.
//! Missing/empty `data` returns an empty `FetchResponse`; a per-page `error`
//! without markdown becomes a tool-level error.
//!
//! ## Errors and retries
//!
//! Error responses use the Kagi envelope `{"meta":{...},"data":null,
//! "error":[{"code":"2","url":"...","message":"Unauthorized","location":null}]}`
//! (live responses sometimes use `"errors"` plural). Statuses: 400 invalid
//! params, 401 missing/invalid key, 403 forbidden (IP not allowlisted), 429
//! rate/quota limited, 500 server error. `UpstreamClient` retries 408/429/5xx
//! and transport/timeouts with exponential backoff (honoring `Retry-After`),
//! never retries other 4xx. `Error::from_upstream` preserves the HTTP status
//! and falls back to a truncated raw body when it cannot extract a scalar
//! message; it never includes the API key.
//!
//! This module only uses v1 endpoints; v0 `/api/v0/...` is legacy and
//! authenticates differently (`Authorization: Bot ...`).

use std::time::{SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::credentials::ApiKey;
use crate::error::Error;
use crate::provider::{
    FetchProvider, FetchRequest, FetchResponse, SearchProvider, SearchRequest, SearchResponse,
    SearchResult,
};
use crate::upstream::UpstreamClient;

#[derive(Debug, Default, Deserialize)]
struct VendorResponse {
    #[serde(default)]
    data: Option<VendorData>,
}

#[derive(Debug, Default, Deserialize)]
struct VendorData {
    #[serde(default)]
    search: Vec<VendorResult>,
    #[serde(default)]
    news: Vec<VendorResult>,
    #[serde(default)]
    image: Vec<VendorResult>,
    #[serde(default)]
    video: Vec<VendorResult>,
    #[serde(default)]
    podcast: Vec<VendorResult>,
}

#[derive(Debug, Default, Deserialize)]
struct VendorResult {
    #[serde(default)]
    url: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    snippet: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    time: Option<String>,
    #[serde(default)]
    props: Option<VendorProps>,
}

#[derive(Debug, Default, Deserialize)]
struct VendorProps {
    #[serde(default)]
    group_id: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct ExtractResponse {
    #[serde(default)]
    data: Vec<PageOutput>,
}

#[derive(Debug, Default, Deserialize)]
struct PageOutput {
    #[serde(default)]
    url: String,
    #[serde(default)]
    markdown: Option<String>,
    #[serde(default)]
    error: Option<String>,
}

#[derive(Debug, Serialize)]
struct SearchBody<'a> {
    query: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    workflow: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    limit: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    page: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    filters: Option<FiltersBody<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    timeout: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    lens_id: Option<&'a str>,
}

#[derive(Debug, Serialize)]
struct FiltersBody<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    region: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    after: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    before: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    safe_search: Option<bool>,
}

impl FiltersBody<'_> {
    fn is_empty(&self) -> bool {
        self.region.is_none()
            && self.after.is_none()
            && self.before.is_none()
            && self.safe_search.is_none()
    }
}

#[derive(Debug, Serialize)]
struct ExtractBody<'a> {
    pages: Vec<PageInput<'a>>,
    format: &'static str,
}

#[derive(Debug, Serialize)]
struct PageInput<'a> {
    url: &'a str,
}

/// Kagi result vertical (`workflow` request field).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum KagiWorkflow {
    /// Web results (`data.search`), the default.
    #[default]
    Search,
    Images,
    Videos,
    News,
    Podcasts,
}

impl KagiWorkflow {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Search => "search",
            Self::Images => "images",
            Self::Videos => "videos",
            Self::News => "news",
            Self::Podcasts => "podcasts",
        }
    }
}

/// Optional Kagi-specific search parameters not represented in the unified
/// [`SearchRequest`]. Included in the MCP tool cache fingerprint.
#[derive(Debug, Clone, Default, Serialize)]
pub struct KagiSearchOptions {
    /// Result vertical; `None` uses Kagi's default (`search`).
    pub workflow: Option<KagiWorkflow>,
    /// Collection timeout in seconds, 0.5..=4.
    pub timeout: Option<f64>,
    /// Built-in lens identifier or shareable lens ID / URL.
    pub lens_id: Option<String>,
}

/// Kagi Search + Extract adapter. Cheap to clone (shared HTTP client).
#[derive(Clone)]
pub struct KagiProvider {
    client: UpstreamClient,
    base_url: String,
}

impl KagiProvider {
    /// `base_url` is normally `https://kagi.com` (no trailing slash).
    pub fn new(client: UpstreamClient, base_url: impl Into<String>) -> Self {
        Self {
            client,
            base_url: base_url.into().trim_end_matches('/').to_string(),
        }
    }

    fn search_url(&self) -> String {
        format!("{}/api/v1/search", self.base_url)
    }

    fn extract_url(&self) -> String {
        format!("{}/api/v1/extract", self.base_url)
    }
}

/// Validate a Kagi search request locally, before any cache/rate-limit/HTTP work.
///
/// Rules (return `Error::InvalidParam` on violation; also used by `search()`):
/// - `query`: 1..=10,000 Unicode chars, not all whitespace.
/// - `count` (when Some): 1..=1024 (Kagi's `limit` maximum is 1024, NOT 50 —
///   do not call `SearchRequest::validate()` for count).
/// - `offset` (when Some): 0..=9 (maps to Kagi `page` 1..=10).
/// - `country` (when Some): 2 ASCII letters (ISO 3166-1 alpha-2, any case;
///   uppercased on send).
/// - `search_lang` (when Some): 2..=8 chars (accepted for compatibility;
///   Kagi v1 has no language parameter and ignores it).
/// - `safesearch` (when Some): `"off"` | `"moderate"` | `"strict"`.
/// - `freshness` (when Some): `"pd"` | `"pw"` | `"pm"` | `"py"` OR shape
///   `YYYY-MM-DDtoYYYY-MM-DD`.
pub fn validate_request(req: &SearchRequest) -> Result<(), Error> {
    let query_chars = req.query.chars().count();
    if query_chars == 0 || query_chars > 10_000 || req.query.trim().is_empty() {
        return Err(Error::InvalidParam(
            "query must be 1..=10000 Unicode characters and not all whitespace".into(),
        ));
    }
    if let Some(c) = req.count
        && !(1..=1024).contains(&c)
    {
        return Err(Error::InvalidParam(
            "count must be between 1 and 1024 for Kagi".into(),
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
                "country must be a 2-letter ISO 3166-1 alpha-2 code".into(),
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
    if let Some(safe) = &req.safesearch
        && !matches!(safe.as_str(), "off" | "moderate" | "strict")
    {
        return Err(Error::InvalidParam(
            "safesearch must be one of off, moderate, strict".into(),
        ));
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

/// Validate Kagi-specific search options (`workflow`, `timeout`, `lens_id`).
pub fn validate_options(opts: &KagiSearchOptions) -> Result<(), Error> {
    if let Some(t) = opts.timeout
        && (!t.is_finite() || !(0.5..=4.0).contains(&t))
    {
        return Err(Error::InvalidParam(
            "timeout must be between 0.5 and 4 seconds".into(),
        ));
    }
    if let Some(lens) = &opts.lens_id
        && lens.trim().is_empty()
    {
        return Err(Error::InvalidParam("lens_id must not be blank".into()));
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

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (y + if m <= 2 { 1 } else { 0 }, m, d)
}

fn utc_days_since_epoch() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| (d.as_secs() / 86_400) as i64)
        .unwrap_or(0)
}

fn iso_date_days_ago(days: i64) -> String {
    let (y, m, d) = civil_from_days(utc_days_since_epoch() - days);
    format!("{y:04}-{m:02}-{d:02}")
}

fn freshness_after(freshness: &str) -> Option<String> {
    match freshness {
        "pd" => Some(iso_date_days_ago(1)),
        "pw" => Some(iso_date_days_ago(7)),
        "pm" => Some(iso_date_days_ago(31)),
        "py" => Some(iso_date_days_ago(365)),
        _ => None,
    }
}

fn title_from_markdown(md: &str) -> String {
    md.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .and_then(|line| line.strip_prefix("# "))
        .map(|title| title.trim_end_matches('#').trim().to_string())
        .filter(|title| !title.is_empty())
        .unwrap_or_default()
}

#[async_trait]
impl SearchProvider for KagiProvider {
    async fn search(&self, key: &ApiKey, req: &SearchRequest) -> Result<SearchResponse, Error> {
        self.search_with_options(key, req, &KagiSearchOptions::default())
            .await
    }
}

impl KagiProvider {
    /// Search with Kagi-specific options (workflow, timeout, lens_id).
    pub async fn search_with_options(
        &self,
        key: &ApiKey,
        req: &SearchRequest,
        opts: &KagiSearchOptions,
    ) -> Result<SearchResponse, Error> {
        validate_request(req)?;
        validate_options(opts)?;

        let mut filters = FiltersBody {
            region: req.country.as_ref().map(|c| c.to_ascii_uppercase()),
            after: None,
            before: None,
            safe_search: None,
        };
        if let Some(freshness) = req.freshness.as_deref() {
            if let Some((after, before)) = freshness.split_once("to") {
                filters.after = Some(after.to_string());
                filters.before = Some(before);
            } else {
                filters.after = freshness_after(freshness);
            }
        }
        if let Some(safe) = req.safesearch.as_deref() {
            filters.safe_search = Some(!matches!(safe, "off"));
        }
        let filters = if filters.is_empty() {
            None
        } else {
            Some(filters)
        };
        let body = SearchBody {
            query: &req.query,
            workflow: opts.workflow.map(KagiWorkflow::as_str),
            limit: req.count,
            page: req.offset.map(|o| o + 1),
            filters,
            timeout: opts.timeout,
            lens_id: opts.lens_id.as_deref(),
        };
        let vendor: VendorResponse = self
            .client
            .post_json(&self.search_url(), key, &body)
            .await?;
        let data = vendor.data.unwrap_or_default();
        let raw = match opts.workflow.unwrap_or_default() {
            KagiWorkflow::Search => data.search,
            KagiWorkflow::News => data.news,
            KagiWorkflow::Images => data.image,
            KagiWorkflow::Videos => data.video,
            KagiWorkflow::Podcasts => data.podcast,
        };
        let results = raw
            .into_iter()
            .map(|r| {
                let snippet = r
                    .snippet
                    .or(r.description)
                    .filter(|s| !s.is_empty())
                    .unwrap_or_default();
                let site_name = r.props.and_then(|p| p.group_id).filter(|s| !s.is_empty());
                SearchResult {
                    title: r.title,
                    url: r.url,
                    summary: snippet.clone(),
                    snippet,
                    content: String::new(),
                    site_name,
                    site_icon: None,
                    date: r.time,
                    rerank_score: None,
                    authority: None,
                }
            })
            .collect();
        Ok(SearchResponse { results })
    }
}

#[async_trait]
impl FetchProvider for KagiProvider {
    async fn fetch(&self, key: &ApiKey, req: &FetchRequest) -> Result<FetchResponse, Error> {
        req.validate()?;
        let body = ExtractBody {
            pages: vec![PageInput { url: &req.url }],
            format: "json",
        };
        let vendor: ExtractResponse = self
            .client
            .post_json(&self.extract_url(), key, &body)
            .await?;
        let entry = vendor
            .data
            .iter()
            .find(|p| p.url == req.url)
            .or_else(|| vendor.data.first());
        let Some(entry) = entry else {
            return Ok(FetchResponse {
                title: String::new(),
                content: String::new(),
            });
        };
        let content = entry.markdown.clone().unwrap_or_default();
        if content.is_empty() {
            if let Some(err) = entry.error.as_deref().filter(|e| !e.is_empty()) {
                return Err(Error::Decode(format!("Kagi extract failed: {err}")));
            }
            return Ok(FetchResponse {
                title: String::new(),
                content: String::new(),
            });
        }
        let title = title_from_markdown(&content);
        Ok(FetchResponse { title, content })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_date_conversion() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(11_016), (2000, 2, 29));
        assert_eq!(civil_from_days(20_000), (2024, 10, 4));
    }

    #[test]
    fn markdown_title_extraction() {
        assert_eq!(
            title_from_markdown("\n# Example Article\n\nBody"),
            "Example Article"
        );
        assert_eq!(title_from_markdown("Plain text\n# Later"), "");
        assert_eq!(title_from_markdown(""), "");
    }
}
