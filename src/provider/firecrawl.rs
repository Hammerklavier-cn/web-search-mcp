//! Firecrawl adapter implementing both `SearchProvider` and `FetchProvider`.
//!
//! # API spec (verified against <https://docs.firecrawl.dev> OpenAPI v2 and
//! guides, retrieved 2026-12-30)
//!
//! Base URL: `https://api.firecrawl.dev` (configurable via `FIRECRAWL_BASE_URL`).
//! Firecrawl v1 endpoints were retired (HTTP 410 `ENDPOINT_REMOVED`); this
//! adapter uses **v2** only.
//!
//! # Authentication: API key or official keyless access
//!
//! - **Keyed**: `Authorization: Bearer <key>` on every request (handled by
//!   `UpstreamClient::post_json`).
//! - **Keyless** (sentinel [`KEYLESS_KEY`], substituted by the tool layer when
//!   the client omits `Authorization`): requests omit `Authorization`
//!   completely — sending an empty Bearer or a sentinel returns HTTP 401
//!   (verified against <https://docs.firecrawl.dev/authentication>). Both
//!   `POST /v2/search` and `POST /v2/scrape` work keyless. The sentinel is
//!   local only and never sent upstream. Keyless is free but capped per egress
//!   IP per day (requests/day and credits/day); exceeding a cap returns HTTP
//!   429, so internal rate-limit retries are disabled for keyless calls
//!   (`post_json_headers_policy(..., false)`) and 429/401/403 errors are
//!   decorated with upgrade guidance.
//!
//! Never log the key.
//!
//! ## Search: `POST {base}/v2/search`
//!
//! Request body fields used (all optional besides `query`):
//! - `query` (string, REQUIRED): max 500 characters (OpenAPI `maxLength: 500`).
//!   Supports operators `site:`, `-site:`, `"phrase"`, `filetype:`, `inurl:`,
//!   `intitle:`, `related:`, `imagesize:`, etc.
//! - `limit` (integer): 1..=100 upstream, default 10 (OpenAPI). This server
//!   caps `count` at 1..=50 to match the unified [`SearchRequest`] contract and
//!   omits `limit` when unset (upstream default 10).
//! - `country` (string): ISO 3166-1 alpha-2 code (e.g. `US`, `CN`), upstream
//!   default `US`. Mapped from `SearchRequest::country` (uppercased on send).
//! - `tbs` (string): time filter `qdr:h` | `qdr:d` | `qdr:w` | `qdr:m` | `qdr:y`,
//!   sort `sbd:1`, or custom range
//!   `cdr:1,cd_min:MM/DD/YYYY,cd_max:MM/DD/YYYY`. Mapped from
//!   `SearchRequest::freshness`: `pd`->`qdr:d`, `pw`->`qdr:w`, `pm`->`qdr:m`,
//!   `py`->`qdr:y`, `YYYY-MM-DDtoYYYY-MM-DD`-> custom `cdr:1` range.
//! - `safe` (bool): SafeSearch filter. Mapped from `SearchRequest::safesearch`
//!   (`off` -> `false`; `moderate`/`strict` -> `true`).
//! - `scrapeOptions` (`{"formats":["markdown"]}`): sent only when
//!   `SearchRequest::need_content` is true. Otherwise Firecrawl returns only
//!   `title`/`url`/`description` (with query-relevant highlights enabled by
//!   default in `description`).
//!
//! `SearchRequest::search_lang`, `offset` (non-zero) and `localization` have
//! no Firecrawl equivalent; `search_lang` is validated for parity but not
//! sent, non-zero `offset` is rejected locally, `localization` is ignored.
//!
//! Response 200 shape:
//! ```json
//! {"success": true,
//!  "data": {"web": [{"url": "...", "title": "...", "description": "...",
//!                    "markdown": "..."?, "metadata": {"title": "...",
//!                    "description": "...", "siteName": "...", ...}}],
//!           "news": [...]},
//!  "id": "...", "creditsUsed": 2, "warning": "..."}
//! ```
//! `data` may also be a bare array (legacy v1 shape) or missing; `web`,
//! `news`, `markdown`, `description`, `metadata` etc. may be ABSENT or null —
//! every field is optional and defaults to empty.
//!
//! Mapping to unified [`SearchResult`]:
//! - `title` ← `title` (fallback `metadata.title`)
//! - `url` ← `url`
//! - `snippet` ← `description` (or news `snippet`); when absent, a ~300-char
//!   excerpt of `markdown`
//! - `summary` ← `description`; when absent, full `markdown` (or the snippet)
//! - `content` ← `markdown` only when `need_content` was set, else `""`
//! - `site_name` ← `metadata.siteName` (best effort)
//! - `site_icon` ← `metadata.siteIcon` / `favicon` (best effort)
//! - `date` ← result `date` (news) or `metadata.publishedTime` (best effort)
//! - `rerank_score` ← `None`, `authority` ← `None`
//!
//! ## Scrape: `POST {base}/v2/scrape`
//!
//! Request body: `{"url": "<validated http/https URL>", "formats": ["markdown"]}`.
//! Response 200 shape:
//! ```json
//! {"success": true,
//!  "data": {"markdown": "# Title\n...", "metadata": {"title": "Title"}}}
//! ```
//! `metadata.title` may be a string OR an array of strings (both accepted).
//! Missing/empty `data` or `markdown` yields an empty [`FetchResponse`] body
//! (and empty title) rather than a decode error, so callers can handle
//! unrenderable pages gracefully.
//!
//! ## Errors
//!
//! Error bodies: `{"success": false, "error": "...", "code": "..."}`.
//! Non-2xx responses are handled by `Error::from_upstream` (parses `error` /
//! `code`; fallback truncated raw body). `400`/`401`/`402`/`403`/`404` are not
//! retried; `408`/`429`/`5xx` are retried with backoff by `UpstreamClient`
//! (honoring `Retry-After`). A 2xx response with `success: false` (or an
//! `error` field) is surfaced as `Error::Upstream` with status 200 and the
//! vendor message/code, never including the API key.

use async_trait::async_trait;
use serde::{Deserialize, Deserializer, Serialize};

use crate::credentials::ApiKey;
use crate::error::Error;
use crate::provider::{
    FetchProvider, FetchRequest, FetchResponse, SearchProvider, SearchRequest, SearchResponse,
    SearchResult,
};
use crate::upstream::UpstreamClient;

/// Local sentinel key used when the client omits `Authorization` (keyless
/// access). Never sent upstream; used only for local cache/rate-limit bucketing.
pub const KEYLESS_KEY: &str = "firecrawl-keyless";

/// Whether `key` is the local keyless sentinel.
fn is_keyless(key: &ApiKey) -> bool {
    key.secret() == KEYLESS_KEY
}

/// Maximum query length accepted by Firecrawl Search (OpenAPI `maxLength`).
const MAX_QUERY_CHARS: usize = 500;
/// Local `count` ceiling (unified `SearchRequest` contract; upstream allows 100).
const MAX_COUNT: u32 = 50;

fn is_date(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && [0usize, 1, 2, 3, 5, 6, 8, 9]
            .iter()
            .all(|&i| b[i].is_ascii_digit())
}

fn freshness_to_tbs(freshness: &str) -> Result<String, Error> {
    match freshness {
        "pd" => Ok("qdr:d".to_string()),
        "pw" => Ok("qdr:w".to_string()),
        "pm" => Ok("qdr:m".to_string()),
        "py" => Ok("qdr:y".to_string()),
        other => {
            let (from, to) = other.split_once("to").ok_or_else(|| {
                Error::InvalidParam(
                    "freshness must be pd, pw, pm, py or YYYY-MM-DDtoYYYY-MM-DD".into(),
                )
            })?;
            Ok(format!(
                "cdr:1,cd_min:{}/{}/{},cd_max:{}/{}/{}",
                &from[5..7],
                &from[8..10],
                &from[0..4],
                &to[5..7],
                &to[8..10],
                &to[0..4],
            ))
        }
    }
}

/// Validate a Firecrawl search request locally, before any cache/rate-limit/HTTP
/// work.
///
/// Rules (return `Error::InvalidParam` on violation; also used by `search()`):
/// - `query`: 1..=500 Unicode chars, not all whitespace.
/// - `count` (when Some): 1..=50 (local server cap; Firecrawl accepts up to
///   100).
/// - `country` (when Some): exactly 2 ASCII letters (ISO 3166-1 alpha-2).
/// - `search_lang` (when Some): 2..=8 chars (validated for parity; Firecrawl
///   has no search-language parameter, so it is not forwarded).
/// - `safesearch` (when Some): `"off"` | `"moderate"` | `"strict"`.
/// - `freshness` (when Some): `"pd"` | `"pw"` | `"pm"` | `"py"` or
///   `YYYY-MM-DDtoYYYY-MM-DD`.
/// - `offset` (when Some): must be 0 (Firecrawl Search has no pagination).
pub fn validate_request(req: &SearchRequest) -> Result<(), Error> {
    let query_chars = req.query.chars().count();
    if query_chars == 0 || query_chars > MAX_QUERY_CHARS || req.query.trim().is_empty() {
        return Err(Error::InvalidParam(
            "query must be 1..=500 Unicode characters and not all whitespace".into(),
        ));
    }
    if let Some(c) = req.count
        && !(1..=MAX_COUNT).contains(&c)
    {
        return Err(Error::InvalidParam(format!(
            "count must be between 1 and {MAX_COUNT} for Firecrawl"
        )));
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
    if let Some(o) = req.offset
        && o != 0
    {
        return Err(Error::InvalidParam(
            "offset is not supported by Firecrawl search".into(),
        ));
    }
    Ok(())
}

/// Deserialize a string-or-array-of-strings field (Firecrawl metadata fields
/// such as `title`/`description` may be either) into `Option<String>`.
fn de_opt_string_or_vec<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(match value {
        None | Some(serde_json::Value::Null) => None,
        Some(serde_json::Value::String(s)) => Some(s),
        Some(serde_json::Value::Array(items)) => {
            let parts: Vec<String> = items
                .into_iter()
                .filter_map(|v| match v {
                    serde_json::Value::String(s) if !s.is_empty() => Some(s),
                    _ => None,
                })
                .collect();
            if parts.is_empty() {
                None
            } else {
                Some(parts.join(", "))
            }
        }
        Some(other) => Some(other.to_string()),
    })
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct VendorMetadata {
    #[serde(deserialize_with = "de_opt_string_or_vec")]
    title: Option<String>,
    #[serde(deserialize_with = "de_opt_string_or_vec")]
    description: Option<String>,
    #[serde(rename = "siteName", alias = "site_name", alias = "ogSiteName")]
    site_name: Option<String>,
    #[serde(
        rename = "siteIcon",
        alias = "site_icon",
        alias = "favicon",
        alias = "icon"
    )]
    site_icon: Option<String>,
    #[serde(
        rename = "publishedTime",
        alias = "published_time",
        alias = "date",
        alias = "publishedDate"
    )]
    published_time: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct VendorResult {
    title: Option<String>,
    url: Option<String>,
    description: Option<String>,
    snippet: Option<String>,
    date: Option<String>,
    markdown: Option<String>,
    metadata: Option<VendorMetadata>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct VendorGroups {
    web: Vec<VendorResult>,
    news: Vec<VendorResult>,
}

/// Firecrawl v2 returns `data: {web: [...], news: [...]}`; legacy v1 returned
/// `data: [...]`. Accept both shapes.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum VendorData {
    Grouped(VendorGroups),
    List(Vec<VendorResult>),
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct VendorResponse {
    success: Option<bool>,
    error: Option<String>,
    code: Option<String>,
    data: Option<VendorData>,
    /// Fallback for a hypothetical top-level `web` array.
    web: Option<Vec<VendorResult>>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct VendorScrapeResponse {
    success: Option<bool>,
    error: Option<String>,
    code: Option<String>,
    data: Option<VendorScrapeData>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct VendorScrapeData {
    markdown: Option<String>,
    metadata: Option<VendorMetadata>,
}

#[derive(Debug, Serialize)]
struct VendorScrapeOptions {
    formats: [&'static str; 1],
}

#[derive(Debug, Serialize)]
struct VendorSearchRequest<'a> {
    query: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    limit: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    country: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tbs: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    safe: Option<bool>,
    #[serde(rename = "scrapeOptions", skip_serializing_if = "Option::is_none")]
    scrape_options: Option<VendorScrapeOptions>,
}

#[derive(Debug, Serialize)]
struct VendorScrapeRequest<'a> {
    url: &'a str,
    formats: [&'static str; 1],
}

/// Decorate keyless upstream failures with actionable upgrade guidance. Keyed
/// errors pass through unchanged.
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
                "{message} (Firecrawl keyless per-IP daily quota or rate limit reached; retry later or provide a Firecrawl API key via Authorization: Bearer / FIRECRAWL_API_KEY)"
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

/// Map a 2xx Firecrawl body with `success: false` (or a non-empty `error`
/// string) into an `Error::Upstream` (status 200) without exposing the key.
fn check_vendor_success(
    success: Option<bool>,
    error: Option<String>,
    code: Option<String>,
) -> Result<(), Error> {
    if success == Some(false) || error.is_some() {
        let message = error
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "Firecrawl reported failure".to_string());
        return Err(Error::Upstream {
            status: 200,
            code,
            message,
            retry_after: None,
            retryable: None,
        });
    }
    Ok(())
}

fn non_empty(value: Option<String>) -> Option<String> {
    value.filter(|s| !s.is_empty())
}

fn excerpt(text: &str, max_chars: usize) -> String {
    let trimmed = text.trim();
    if trimmed.chars().count() <= max_chars {
        trimmed.to_string()
    } else {
        let mut out: String = trimmed.chars().take(max_chars).collect();
        out.push('…');
        out
    }
}

/// Firecrawl search + scrape adapter. Cheap to clone (shared HTTP client).
#[derive(Clone)]
pub struct FirecrawlProvider {
    client: UpstreamClient,
    base_url: String,
}

impl FirecrawlProvider {
    /// `base_url` is normally `https://api.firecrawl.dev` (no trailing slash).
    pub fn new(client: UpstreamClient, base_url: impl Into<String>) -> Self {
        Self {
            client,
            base_url: base_url.into().trim_end_matches('/').to_string(),
        }
    }

    fn search_url(&self) -> String {
        format!("{}/v2/search", self.base_url)
    }

    fn scrape_url(&self) -> String {
        format!("{}/v2/scrape", self.base_url)
    }
}

#[async_trait]
impl SearchProvider for FirecrawlProvider {
    async fn search(&self, key: &ApiKey, req: &SearchRequest) -> Result<SearchResponse, Error> {
        validate_request(req)?;
        let body = VendorSearchRequest {
            query: &req.query,
            limit: req.count,
            country: req.country.as_ref().map(|c| c.to_ascii_uppercase()),
            tbs: match &req.freshness {
                Some(f) => Some(freshness_to_tbs(f)?),
                None => None,
            },
            safe: req
                .safesearch
                .as_deref()
                .map(|s| !s.eq_ignore_ascii_case("off")),
            scrape_options: req.need_content.then_some(VendorScrapeOptions {
                formats: ["markdown"],
            }),
        };
        let url = self.search_url();
        let response = if is_keyless(key) {
            self.client
                .post_json_headers_policy(&url, &[], &body, false)
                .await
        } else {
            self.client.post_json(&url, key, &body).await
        };
        let vendor: VendorResponse = response.map_err(|e| keyless_error(key, e))?;
        let VendorResponse {
            success,
            error,
            code,
            data,
            web,
        } = vendor;
        check_vendor_success(success, error, code)?;

        let mut groups = match data {
            Some(VendorData::Grouped(g)) => g,
            Some(VendorData::List(items)) => VendorGroups {
                web: items,
                news: Vec::new(),
            },
            None => VendorGroups::default(),
        };
        if groups.web.is_empty() && groups.news.is_empty() {
            groups.web = web.unwrap_or_default();
        }
        let items = if !groups.web.is_empty() {
            groups.web
        } else {
            groups.news
        };

        let need_content = req.need_content;
        let results = items
            .into_iter()
            .map(|r| {
                let VendorResult {
                    title,
                    url,
                    description,
                    snippet,
                    date,
                    markdown,
                    metadata,
                } = r;
                let meta = metadata.unwrap_or_default();
                let VendorMetadata {
                    title: meta_title,
                    description: meta_description,
                    site_name,
                    site_icon,
                    published_time,
                } = meta;

                let title = title
                    .filter(|s| !s.is_empty())
                    .or(meta_title)
                    .unwrap_or_default();
                let url = url.unwrap_or_default();
                let description = description.unwrap_or_default();
                let news_snippet = snippet.unwrap_or_default();
                let raw_desc = if !description.is_empty() {
                    description
                } else if !news_snippet.is_empty() {
                    news_snippet
                } else {
                    meta_description.unwrap_or_default()
                };
                let markdown = markdown.unwrap_or_default();

                let snippet_text = if !raw_desc.is_empty() {
                    raw_desc.clone()
                } else if !markdown.is_empty() {
                    excerpt(&markdown, 300)
                } else {
                    String::new()
                };
                let summary = if !raw_desc.is_empty() {
                    raw_desc
                } else if !markdown.is_empty() {
                    markdown.clone()
                } else {
                    snippet_text.clone()
                };
                let content = if need_content {
                    markdown
                } else {
                    String::new()
                };
                let date = non_empty(date).or_else(|| non_empty(published_time));

                SearchResult {
                    title,
                    url,
                    snippet: snippet_text,
                    summary,
                    content,
                    site_name: non_empty(site_name),
                    site_icon: non_empty(site_icon),
                    date,
                    rerank_score: None,
                    authority: None,
                }
            })
            .collect();
        Ok(SearchResponse { results })
    }
}

#[async_trait]
impl FetchProvider for FirecrawlProvider {
    async fn fetch(&self, key: &ApiKey, req: &FetchRequest) -> Result<FetchResponse, Error> {
        req.validate()?;
        let body = VendorScrapeRequest {
            url: &req.url,
            formats: ["markdown"],
        };
        let url = self.scrape_url();
        let response = if is_keyless(key) {
            self.client
                .post_json_headers_policy(&url, &[], &body, false)
                .await
        } else {
            self.client.post_json(&url, key, &body).await
        };
        let vendor: VendorScrapeResponse = response.map_err(|e| keyless_error(key, e))?;
        let VendorScrapeResponse {
            success,
            error,
            code,
            data,
        } = vendor;
        check_vendor_success(success, error, code)?;

        let VendorScrapeData { markdown, metadata } = data.unwrap_or_default();
        let meta = metadata.unwrap_or_default();
        Ok(FetchResponse {
            title: meta.title.filter(|s| !s.is_empty()).unwrap_or_default(),
            content: markdown.unwrap_or_default(),
        })
    }
}
