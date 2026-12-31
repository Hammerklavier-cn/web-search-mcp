//! Linkup adapter: implements both `SearchProvider` (`POST {base}/v1/search`)
//! and `FetchProvider` (`POST {base}/v1/fetch`). `/linkup` exposes
//! `web_search` and `web_fetch` (`ProviderMeta.tools` is
//! `["web_search", "web_fetch"]`).
//!
//! # API spec (verified against official Linkup OpenAPI, retrieved 2026-12-31)
//!
//! Sources: <https://docs.linkup.so/pages/documentation/endpoints/search/reference>,
//! <https://docs.linkup.so/pages/documentation/endpoints/search/overview>,
//! <https://docs.linkup.so/pages/documentation/platform/errors>,
//! <https://api.linkup.so/v1/openapi.json>.
//!
//! ## Search: `POST {base}/v1/search` (JSON request body)
//!
//! Headers:
//! - `Authorization: Bearer <api-key>` (REQUIRED). `UpstreamClient::post_json`
//!   sends this plus `Accept: application/json` and `Content-Type: application/json`.
//!
//! Request body (`SearchInput`):
//! - `q` (string, REQUIRED): natural-language question or instruction.
//! - `depth` (enum, REQUIRED): `flash` (alpha, <200ms keyword search),
//!   `fast` (~1s one-shot keyword search), `standard` (single-iteration agentic
//!   search, 1-3s, default here), `deep` (multi-iteration search-then-scrape,
//!   5-30s). The OpenAPI schema marks `depth` required and declares no default;
//!   the overview calls `fast` the recommended default for most agentic apps.
//! - `outputType` (enum, REQUIRED): `searchResults` | `sourcedAnswer` |
//!   `structured`. This adapter always sends `searchResults` (raw ranked
//!   sources) so results map cleanly onto the unified [`SearchResult`].
//! - `maxResults` (int, default `10`, **1..=20**): mapped from `req.count`.
//! - `includeDomains` (string[], **max 100 items**), `excludeDomains`
//!   (string[], unlimited): optional domain filters.
//! - `fromDate` / `toDate` (string, ISO 8601 `YYYY-MM-DD`): publication-date
//!   filters. Each must be later than `1970-01-01`; `fromDate` must be strictly
//!   earlier than `toDate` when both are set.
//! - `maxTokensPerSnippet` (int, minimum `1`): best-effort approximate token
//!   cap per snippet.
//! - `includeImages` (bool, default `false`): always sent as `false`; image
//!   result entries (`type: "image"`) are skipped when mapping.
//!
//! Response 200 for `outputType: "searchResults"`:
//! ```json
//! {"results": [{
//!   "type": "text",                  // or "image" (skipped); older payloads may say "html"
//!   "name": "Page title",
//!   "url": "https://example.com/page",
//!   "content": "Query-relevant excerpt ...",
//!   "favicon": "https://example.com/favicon.ico", // may be ""
//!   "publishedAt": "2026-12-26"      // optional YYYY-MM-DD
//! }]}
//! ```
//! `results` and every optional field may be absent; all are defaulted and
//! missing `results` maps to an empty result list. Entries without a usable
//! URL, or whose `type` is present and not a web type (`text`/`html`/`source`/
//! `web`), are skipped.
//!
//! Mapping to unified [`SearchResult`]:
//! - `title` <- `name` (alias `title`), `url` <- `url`
//! - `snippet` <- `content` when <= 400 Unicode chars, else the first 200
//!   Unicode chars of `content`
//! - `summary` <- full `content` (Linkup's content is an extracted,
//!   query-relevant page passage — useful for model reading)
//! - `content` <- `content` only when `req.need_content` is true, else `""`.
//!   Note Linkup `content` is a query-relevant excerpt, not guaranteed to be
//!   the full page body; use Linkup Fetch for whole-page extraction.
//! - `site_name` <- host derived from `url` (leading `www.` stripped)
//! - `site_icon` <- `favicon` when non-empty
//! - `date` <- `publishedAt` (aliases `published_at`/`publishedDate`/`date`)
//!   when non-empty
//! - `rerank_score` <- `None`, `authority` <- `None`
//!
//! Errors: Linkup's error envelope is
//! `{"statusCode": 400, "error": {"code": "VALIDATION_ERROR",
//! "message": "...", "details": [{"field": "...", "message": "..."}]}}`
//! (some deployments return `{"message": "..."}`). `Error::from_upstream`
//! already extracts `error.message` / `error.code` (or top-level `message`),
//! never for logging the API key. Notable statuses: `400` invalid parameters
//! or no result, `401` missing/invalid API key, `402` no key (x402 payment
//! required), `429` rate limit or insufficient credit, `500`/`504` server /
//! deadline errors. Per Linkup docs, 429 is retryable with backoff; 400/401/402
//! are not (handled by `Error::is_retryable` + `UpstreamClient`). Rate limit:
//! 10 QPS per organization (local guard default 20, configurable via
//! `WSM_LINKUP_SEARCH_QPS`).
//!
//! ## Fetch: `POST {base}/v1/fetch` (stable, non-beta endpoint)
//!
//! Headers: `Authorization: Bearer <api-key>` plus JSON headers (sent by
//! `UpstreamClient::post_json`).
//!
//! Request body (`FetchInput`):
//! - `url` (string, REQUIRED): HTTP/HTTPS page URL.
//! - `renderJs` (bool, default `false`): render the page with JavaScript
//!   before extracting Markdown. Mapped from `LinkupFetchOptions::render_js`.
//! - `mode` (enum `"standard"` | `"pro"`, default `"standard"`): `pro` has a
//!   higher success rate on hard-to-scrape pages. Mapped from
//!   `LinkupFetchOptions::mode`.
//! - Other optional upstream fields (`extractImages`, `includeRawContent`,
//!   deprecated `includeRawHtml`, `instructions`, `schema`) are deliberately
//!   not exposed.
//!
//! Response 200 (`FetchOutput`):
//! ```json
//! {
//!   "markdown": "# Page title ... Cleaned page body ...", // REQUIRED
//!   "favicon": "https://example.com/favicon.ico"          // REQUIRED
//!   // optional: rawContent, images, contentType, data
//! }
//! ```
//! Upstream does **not** return a `title` field. Mapping to unified
//! [`FetchResponse`]:
//! - `title` <- `""` (always empty string)
//! - `content` <- `markdown` (full cleaned page Markdown; missing `markdown`
//!   is tolerated via `#[serde(default)]` and maps to `""`)
//!
//! Errors: same envelope/statuses as search (`400` invalid params, `401`
//! invalid key, `402` x402 payment/quota, `429` rate limit or insufficient
//! balance). Uses the default `UpstreamClient` retry policy (no special
//! `retry_rate_limit`). Rate limit: local fetch guard default 25, configurable
//! via `WSM_LINKUP_FETCH_QPS`.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::credentials::ApiKey;
use crate::error::Error;
use crate::provider::{
    FetchProvider, FetchRequest, FetchResponse, SearchProvider, SearchRequest, SearchResponse,
    SearchResult,
};
use crate::upstream::UpstreamClient;

/// Depth sent when `LinkupSearchOptions::depth` is `None`.
pub const DEFAULT_DEPTH: &str = "standard";
/// Linkup `maxResults` hard maximum.
pub const MAX_RESULTS: u32 = 20;
/// Unified server-side query cap (Linkup's OpenAPI does not document a max `q`
/// length; this matches the unified `SearchRequest` 10,000-char limit).
pub const MAX_QUERY_CHARS: usize = 10_000;
/// Linkup `includeDomains` maximum array length.
pub const MAX_INCLUDE_DOMAINS: usize = 100;

#[derive(Debug, Deserialize)]
struct VendorResponse {
    #[serde(default)]
    results: Vec<VendorResult>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct VendorResult {
    #[serde(default, rename = "type")]
    kind: Option<String>,
    #[serde(default, alias = "title")]
    name: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    content: String,
    #[serde(default)]
    favicon: Option<String>,
    #[serde(
        default,
        alias = "published_at",
        alias = "publishedDate",
        alias = "date"
    )]
    published_at: Option<String>,
}

#[derive(Debug, Deserialize)]
struct VendorFetchResponse {
    #[serde(default)]
    markdown: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct VendorFetchRequest<'a> {
    url: &'a str,
    render_js: bool,
    mode: &'a str,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct VendorRequest<'a> {
    q: &'a str,
    depth: &'a str,
    output_type: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_results: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    from_date: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    to_date: Option<&'a str>,
    #[serde(skip_serializing_if = "slice_is_empty")]
    include_domains: &'a [String],
    #[serde(skip_serializing_if = "slice_is_empty")]
    exclude_domains: &'a [String],
    #[serde(skip_serializing_if = "Option::is_none")]
    max_tokens_per_snippet: Option<u32>,
    include_images: bool,
}

fn slice_is_empty<T>(v: &&[T]) -> bool {
    v.is_empty()
}

/// Linkup-specific search options shared by the adapter and `/linkup` tools.
///
/// `outputType` is intentionally not an option: the adapter always requests
/// `searchResults` so responses map onto the unified [`SearchResult`] shape.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct LinkupSearchOptions {
    /// Search depth: `flash`, `fast`, `standard` (default) or `deep`.
    pub depth: Option<String>,
    /// Only include results published on or after this date (`YYYY-MM-DD`).
    pub from_date: Option<String>,
    /// Only include results published on or before this date (`YYYY-MM-DD`).
    pub to_date: Option<String>,
    /// Restrict results to these domains (up to 100 entries).
    pub include_domains: Vec<String>,
    /// Exclude results from these domains.
    pub exclude_domains: Vec<String>,
    /// Best-effort upper bound on approximate tokens per snippet (>= 1).
    pub max_tokens_per_snippet: Option<u32>,
}

impl LinkupSearchOptions {
    /// Validate Linkup-specific options locally, before any HTTP call.
    pub fn validate(&self) -> Result<(), Error> {
        if let Some(depth) = &self.depth
            && !matches!(depth.as_str(), "flash" | "fast" | "standard" | "deep")
        {
            return Err(Error::InvalidParam(
                "depth must be one of flash, fast, standard, deep".into(),
            ));
        }
        if let Some(from) = &self.from_date {
            validate_date("from_date", from)?;
        }
        if let Some(to) = &self.to_date {
            validate_date("to_date", to)?;
        }
        if let (Some(from), Some(to)) = (&self.from_date, &self.to_date)
            && from >= to
        {
            return Err(Error::InvalidParam(
                "from_date must be earlier than to_date".into(),
            ));
        }
        if self.include_domains.len() > MAX_INCLUDE_DOMAINS {
            return Err(Error::InvalidParam(format!(
                "include_domains must contain at most {MAX_INCLUDE_DOMAINS} domains"
            )));
        }
        for domain in &self.include_domains {
            validate_domain("include_domains", domain)?;
        }
        for domain in &self.exclude_domains {
            validate_domain("exclude_domains", domain)?;
        }
        if let Some(max) = self.max_tokens_per_snippet
            && max == 0
        {
            return Err(Error::InvalidParam(
                "max_tokens_per_snippet must be at least 1".into(),
            ));
        }
        Ok(())
    }
}

fn validate_date(field: &str, value: &str) -> Result<(), Error> {
    if !is_date(value) {
        return Err(Error::InvalidParam(format!(
            "{field} must be a valid date in YYYY-MM-DD format"
        )));
    }
    if value <= "1970-01-01" {
        return Err(Error::InvalidParam(format!(
            "{field} must be later than 1970-01-01"
        )));
    }
    Ok(())
}

fn validate_domain(field: &str, value: &str) -> Result<(), Error> {
    let trimmed = value.trim();
    if trimmed.is_empty()
        || trimmed.chars().any(char::is_whitespace)
        || trimmed.contains("://")
        || trimmed.contains('/')
    {
        return Err(Error::InvalidParam(format!(
            "{field} entries must be non-empty bare domains without scheme, path, or whitespace"
        )));
    }
    Ok(())
}

/// Validate `YYYY-MM-DD` shape and basic month/day ranges.
fn is_date(s: &str) -> bool {
    let b = s.as_bytes();
    let shape_ok = b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && [0usize, 1, 2, 3, 5, 6, 8, 9]
            .iter()
            .all(|&i| b[i].is_ascii_digit());
    if !shape_ok {
        return false;
    }
    let month: u32 = s[5..7].parse().unwrap_or(0);
    let day: u32 = s[8..10].parse().unwrap_or(0);
    (1..=12).contains(&month) && (1..=31).contains(&day)
}

/// Linkup-specific fetch options shared by the adapter and `/linkup` tools.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct LinkupFetchOptions {
    /// Render the page with JavaScript before extracting Markdown (default
    /// `false`).
    pub render_js: Option<bool>,
    /// Fetch mode: `standard` (default) or `pro` (higher success rate on
    /// hard-to-scrape pages).
    pub mode: Option<String>,
}

impl LinkupFetchOptions {
    /// Validate Linkup fetch options locally, before any HTTP call.
    pub fn validate(&self) -> Result<(), Error> {
        if let Some(mode) = &self.mode
            && !matches!(mode.as_str(), "standard" | "pro")
        {
            return Err(Error::InvalidParam(
                "mode must be one of standard or pro".into(),
            ));
        }
        Ok(())
    }
}

/// Linkup search/fetch adapter. Cheap to clone (shared HTTP client).
#[derive(Clone)]
pub struct LinkupProvider {
    client: UpstreamClient,
    base_url: String,
}

impl LinkupProvider {
    /// `base_url` is normally `https://api.linkup.so` (trailing `/` trimmed).
    pub fn new(client: UpstreamClient, base_url: impl Into<String>) -> Self {
        Self {
            client,
            base_url: base_url.into().trim_end_matches('/').to_string(),
        }
    }

    fn search_url(&self) -> String {
        format!("{}/v1/search", self.base_url)
    }

    fn fetch_url(&self) -> String {
        format!("{}/v1/fetch", self.base_url)
    }

    /// Search with explicit Linkup options (depth, domain/date filters,
    /// snippet token cap). Validates locally before any HTTP work.
    pub async fn search_with_options(
        &self,
        key: &ApiKey,
        req: &SearchRequest,
        opts: &LinkupSearchOptions,
    ) -> Result<SearchResponse, Error> {
        validate_request(req)?;
        opts.validate()?;

        let depth = opts.depth.as_deref().unwrap_or(DEFAULT_DEPTH);
        let body = VendorRequest {
            q: &req.query,
            depth,
            output_type: "searchResults",
            max_results: req.count,
            from_date: opts.from_date.as_deref(),
            to_date: opts.to_date.as_deref(),
            include_domains: &opts.include_domains,
            exclude_domains: &opts.exclude_domains,
            max_tokens_per_snippet: opts.max_tokens_per_snippet,
            include_images: false,
        };
        let vendor: VendorResponse = self
            .client
            .post_json(&self.search_url(), key, &body)
            .await?;

        let results = vendor
            .results
            .into_iter()
            .filter_map(|r| map_result(r, req.need_content))
            .collect();
        Ok(SearchResponse { results })
    }

    /// Fetch a page with explicit Linkup options (`render_js`, `mode`).
    /// Validates the request and options locally before any HTTP work.
    pub async fn fetch_with_options(
        &self,
        key: &ApiKey,
        req: &FetchRequest,
        opts: &LinkupFetchOptions,
    ) -> Result<FetchResponse, Error> {
        req.validate()?;
        opts.validate()?;

        let body = VendorFetchRequest {
            url: &req.url,
            render_js: opts.render_js.unwrap_or(false),
            mode: opts.mode.as_deref().unwrap_or("standard"),
        };
        let vendor: VendorFetchResponse =
            self.client.post_json(&self.fetch_url(), key, &body).await?;

        Ok(FetchResponse {
            title: String::new(),
            content: vendor.markdown,
        })
    }
}

/// Validate a Linkup search request locally, before any cache/rate-limit/HTTP work.
///
/// Rules (return `Error::InvalidParam` on violation; also used by `search()`):
/// - `query`: 1..=10,000 Unicode chars, not all whitespace. (Linkup's OpenAPI
///   does not document a max `q` length; this is the unified request cap.)
/// - `count` (when Some, sent as `maxResults`): 1..=20 (Linkup's maximum is
///   20, default 10 — do NOT call `SearchRequest::validate()` for count; it
///   allows 50).
pub fn validate_request(req: &SearchRequest) -> Result<(), Error> {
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
            "count must be between 1 and 20 for Linkup".into(),
        ));
    }
    Ok(())
}

fn map_result(r: VendorResult, need_content: bool) -> Option<SearchResult> {
    // Linkup emits `type: "text"` for web results and `type: "image"` for image
    // entries; older payloads used `"html"`. Accept web-like types, skip others.
    if let Some(kind) = r.kind.as_deref() {
        let kind = kind.trim().to_ascii_lowercase();
        if !matches!(kind.as_str(), "text" | "html" | "source" | "web") {
            return None;
        }
    }
    let url = r.url.trim().to_string();
    if url.is_empty() {
        return None;
    }
    let content_chars = r.content.chars().count();
    let snippet = if content_chars <= 400 {
        r.content.clone()
    } else {
        r.content.chars().take(200).collect()
    };
    let summary = r.content.clone();
    let content = if need_content {
        r.content
    } else {
        String::new()
    };
    let site_name = site_name_from_url(&url);
    let site_icon = r
        .favicon
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty());
    let date = r
        .published_at
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty());
    Some(SearchResult {
        title: r.name,
        url,
        snippet,
        summary,
        content,
        site_name,
        site_icon,
        date,
        rerank_score: None,
        authority: None,
    })
}

fn site_name_from_url(raw: &str) -> Option<String> {
    let host = url::Url::parse(raw)
        .ok()?
        .host_str()?
        .trim()
        .to_ascii_lowercase();
    if host.is_empty() {
        return None;
    }
    Some(host.strip_prefix("www.").unwrap_or(&host).to_string())
}

#[async_trait]
impl SearchProvider for LinkupProvider {
    async fn search(&self, key: &ApiKey, req: &SearchRequest) -> Result<SearchResponse, Error> {
        self.search_with_options(key, req, &LinkupSearchOptions::default())
            .await
    }
}

#[async_trait]
impl FetchProvider for LinkupProvider {
    async fn fetch(&self, key: &ApiKey, req: &FetchRequest) -> Result<FetchResponse, Error> {
        self.fetch_with_options(key, req, &LinkupFetchOptions::default())
            .await
    }
}
