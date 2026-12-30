//! Jina Reader + Search adapter. Implements BOTH `FetchProvider` (Jina Reader,
//! `r.jina.ai`) and `SearchProvider` (Jina Search, `s.jina.ai`).
//!
//! # API spec (from <https://docs.jina.ai/api.md>, `https://r.jina.ai/docs`,
//! `https://s.jina.ai/openapi.json`, retrieved 2026-12-30; JSON shape verified
//! with a live unauthenticated `r.jina.ai` request)
//!
//! ## Authentication
//!
//! Every request sends `Authorization: Bearer <key>` (`JINA_API_KEY` in stdio
//! mode, per-request Bearer header in HTTP mode). Never log the key. Search
//! (`s.jina.ai`) REQUIRES a key; Reader answers without one at a lower rate
//! limit, but this adapter always sends the caller's key.
//!
//! ## Fetch — Jina Reader (`r.jina.ai`)
//!
//! Endpoint: `GET {fetch_base_url}/{target_url}` (base default
//! `https://r.jina.ai`), e.g. `https://r.jina.ai/https://example.com/a?b=1`.
//! The target URL is appended verbatim after the base slash; its query string
//! remains part of the outer request URL, which is Jina's documented
//! convention.
//!
//! JSON output: **`Accept: application/json`** is what makes Reader return the
//! JSON envelope instead of plain Markdown text (verified live). The shared
//! [`UpstreamClient::get_json_headers`] ALWAYS sends `Accept: application/json`,
//! so the adapter does not need an extra format header. `X-Return-Format` /
//! `X-Respond-With` select the *content* format (default `content` = Markdown
//! of the main page), NOT JSON — they are not set here.
//!
//! Response 200 (envelope; `code` mirrors the HTTP status, `status` is Jina's
//! inner status code; `data` is an object for a single read):
//! ```json
//! {"code":200,"status":20000,"data":{
//!   "title":"Example Domain","description":"","url":"https://example.com/",
//!   "finalUrl":"https://example.com/","content":"<markdown>",
//!   "publishedTime":"Wed, 23 Dec 2026 16:49:07 GMT", "...":"..."}}
//! ```
//! `data`, `title`, `content` etc. may be absent — all optional fields use
//! `#[serde(default)]`. Mapping: [`FetchResponse`] `title` ← `data.title`,
//! `content` ← `data.content`.
//!
//! ## Search — Jina Search (`s.jina.ai`)
//!
//! Endpoint: `GET {search_base_url}/{percent-encoded query}` (base default
//! `https://s.jina.ai`), e.g. `https://s.jina.ai/jina%20ai`. The query is put
//! in a single URL path segment and percent-encoded with `url::Url` (so `?`,
//! `#`, `/`, `%` and Unicode inside the query stay in the query instead of
//! leaking into the outer request path/query).
//!
//! Query-string parameters (official OpenAPI):
//! - `num` (number, **0..=20**, default 10; alias `count`): maximum results.
//!   Mapped from `SearchRequest::count`; adapter validates 1..=20 locally
//!   (unified `SearchRequest` allows up to 50, Jina does not).
//! - `gl` (2-letter country code): mapped from `SearchRequest::country`.
//! - `hl` (language code): mapped from `SearchRequest::search_lang`.
//! - `page` (pagination index) exists upstream but the base offset is
//!   ambiguous, so `SearchRequest::offset` is not sent.
//!
//! Headers: `Authorization: Bearer <key>`, `Accept: application/json` (always
//! sent by `UpstreamClient`). When `need_content == false`, the adapter adds
//! `X-Respond-With: no-content` so Jina skips crawling each result page and
//! returns results without content (cheaper/faster). When `need_content ==
//! true`, the default `content` format returns each result page as Markdown.
//!
//! Response 200 (same envelope, but `data` is an ARRAY):
//! ```json
//! {"code":200,"status":20000,"data":[{
//!   "title":"...","description":"...","url":"https://...",
//!   "finalUrl":"https://...","content":"<markdown or empty>",
//!   "publishedTime":"...", "...":"..."}]}
//! ```
//! Fields per official OpenAPI `FormattedPageDto`: `title`, `description`,
//! `url` (required), `finalUrl`, `content`, `chunks`, `publishedTime`, ...
//! All are optional/tolerated here.
//!
//! Mapping to unified [`SearchResult`]:
//! - `title` ← `title`
//! - `url` ← `url` (falls back to `finalUrl` when `url` is empty)
//! - `snippet` ← `description`, or a char-safe 200-char excerpt of `content`
//!   when `description` is empty
//! - `summary` ← `content` when present, otherwise `description`
//! - `content` ← `content` only when `need_content == true`; otherwise `""`
//! - `date` ← `publishedTime` (opaque string, nullable)
//! - `site_name`, `site_icon`, `rerank_score`, `authority` ← `None` (Jina does
//!   not provide them)
//!
//! ## Errors
//!
//! Non-2xx responses use Jina's JSON error body, e.g. HTTP 401:
//! ```json
//! {"data":null,"code":401,"name":"AuthenticationRequiredError",
//!  "status":40103,"message":"Authentication is required...",
//!  "readableMessage":"AuthenticationRequiredError: ..."}
//! ```
//! `Error::from_upstream` (inside `UpstreamClient`) already parses the
//! top-level `message` and `code`. Jina can also return HTTP 200 with an
//! error envelope (`code` non-2xx, `name`, `message`); the adapter checks
//! `code` and surfaces those as [`Error::Upstream`] instead of silently
//! mapping empty data.
//!
//! ## Limits
//!
//! Official rate limits: `r.jina.ai` 500 RPM with a key (20 RPM anonymous);
//! `s.jina.ai` 100 RPM and requires a key. Search returns at most 20 results
//! (`num` 0..=20, default 10). Local QPS guards are configured separately
//! (`WSM_JINA_SEARCH_QPS` / `WSM_JINA_FETCH_QPS`).

use async_trait::async_trait;
use serde::Deserialize;

use crate::credentials::ApiKey;
use crate::error::Error;
use crate::provider::{
    FetchProvider, FetchRequest, FetchResponse, SearchProvider, SearchRequest, SearchResponse,
    SearchResult,
};
use crate::upstream::UpstreamClient;

/// Default Jina Search base URL (Reader base comes from `new`).
const DEFAULT_SEARCH_BASE_URL: &str = "https://s.jina.ai";
/// Unified query limit, matching the shared `SearchRequest` bound.
const MAX_QUERY_CHARS: usize = 10_000;
/// Jina `num` maximum (official: 0..=20, default 10).
const MAX_RESULTS: u32 = 20;
/// Max chars kept in `snippet` when falling back to a content excerpt.
const SNIPPET_EXCERPT_CHARS: usize = 200;

/// Shared Jina JSON envelope: both Reader and Search wrap their payload in
/// `{code, status, data, ...}`. `data` is an object for Reader and an array
/// for Search; error envelopes (even with HTTP 200) carry `name`/`message`.
#[derive(Debug, Deserialize)]
struct Envelope<T> {
    #[serde(default)]
    code: Option<i64>,
    #[serde(default)]
    status: Option<i64>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    data: Option<T>,
}

#[derive(Debug, Default, Deserialize)]
struct ReaderData {
    #[serde(default)]
    title: String,
    #[serde(default)]
    content: String,
}

#[derive(Debug, Default, Deserialize)]
struct SearchItem {
    #[serde(default)]
    title: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    url: String,
    #[serde(default, rename = "finalUrl")]
    final_url: Option<String>,
    #[serde(default)]
    content: String,
    #[serde(default, rename = "publishedTime")]
    published_time: Option<String>,
}

/// Jina Reader + Search adapter. Cheap to clone (shared HTTP client).
#[derive(Clone)]
pub struct JinaProvider {
    client: UpstreamClient,
    fetch_base_url: String,
    search_base_url: String,
}

impl JinaProvider {
    /// `base_url` is the Jina Reader base URL, normally `https://r.jina.ai`
    /// (no trailing slash). Search defaults to `https://s.jina.ai`; override
    /// it with [`Self::with_search_base_url`].
    pub fn new(client: UpstreamClient, base_url: impl Into<String>) -> Self {
        Self {
            client,
            fetch_base_url: base_url.into().trim_end_matches('/').to_string(),
            search_base_url: DEFAULT_SEARCH_BASE_URL.to_string(),
        }
    }

    pub fn with_search_base_url(mut self, search_base_url: impl Into<String>) -> Self {
        self.search_base_url = search_base_url.into().trim_end_matches('/').to_string();
        self
    }

    /// Reader URL: `{fetch_base}/{target_url}` (target query preserved as the
    /// outer request query, per Jina's path convention).
    fn fetch_url(&self, target_url: &str) -> String {
        format!("{}/{}", self.fetch_base_url, target_url)
    }

    /// Search URL: `{search_base}/{percent-encoded query}`. Building via
    /// `url::Url::path_segments_mut().push()` keeps `/`, `?`, `#`, `%` and
    /// non-ASCII inside the single path segment.
    fn search_url(&self, query: &str) -> Result<String, Error> {
        let mut url = url::Url::parse(&self.search_base_url)
            .map_err(|e| Error::InvalidParam(format!("invalid Jina search base URL: {e}")))?;
        url.path_segments_mut()
            .map_err(|()| Error::InvalidParam("invalid Jina search base URL".into()))?
            .pop_if_empty()
            .push(query);
        Ok(url.to_string())
    }
}

/// Validate a Jina search request locally, before any cache/rate-limit/HTTP
/// work. Also called by [`SearchProvider::search`].
///
/// Rules (`Error::InvalidParam` on violation):
/// - `query`: 1..=10,000 Unicode chars, not all whitespace.
/// - `count` (when Some): **1..=20** (Jina `num` / `count` maximum is 20;
///   the unified `SearchRequest` allows 50, so do not rely on its count rule).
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
            "count must be between 1 and 20 for Jina".into(),
        ));
    }
    Ok(())
}

/// Turn a non-2xx `code` inside an HTTP 200 JSON envelope into an upstream
/// error. `code` mirrors the HTTP status (default 200); `status` is Jina's
/// internal code and is only used as a fallback error code string.
fn check_envelope<T>(env: &Envelope<T>) -> Result<(), Error> {
    if let Some(code) = env.code
        && !(200..300).contains(&code)
    {
        let status = u16::try_from(code).unwrap_or(502);
        let message = env
            .message
            .as_deref()
            .filter(|s| !s.is_empty())
            .or_else(|| env.name.as_deref().filter(|s| !s.is_empty()))
            .unwrap_or("Jina returned an error")
            .to_string();
        let code_name = env
            .name
            .clone()
            .filter(|s| !s.is_empty())
            .or_else(|| env.status.map(|s| s.to_string()));
        return Err(Error::Upstream {
            status,
            code: code_name,
            message,
            retry_after: None,
            retryable: None,
        });
    }
    Ok(())
}

/// Char-safe excerpt of at most `max_chars` Unicode scalar values.
fn excerpt(text: &str, max_chars: usize) -> String {
    text.trim().chars().take(max_chars).collect()
}

#[async_trait]
impl SearchProvider for JinaProvider {
    async fn search(&self, key: &ApiKey, req: &SearchRequest) -> Result<SearchResponse, Error> {
        validate_request(req)?;
        let url = self.search_url(&req.query)?;
        let mut query: Vec<(String, String)> = Vec::new();
        if let Some(c) = req.count {
            query.push(("num".into(), c.to_string()));
        }
        if let Some(country) = &req.country {
            query.push(("gl".into(), country.clone()));
        }
        if let Some(lang) = &req.search_lang {
            query.push(("hl".into(), lang.clone()));
        }
        let mut headers = vec![(
            reqwest::header::AUTHORIZATION,
            format!("Bearer {}", key.secret()),
        )];
        if !req.need_content {
            headers.push((
                reqwest::header::HeaderName::from_static("x-respond-with"),
                "no-content".to_string(),
            ));
        }
        let env: Envelope<Vec<SearchItem>> =
            self.client.get_json_headers(&url, &headers, &query).await?;
        check_envelope(&env)?;
        let results = env
            .data
            .unwrap_or_default()
            .into_iter()
            .map(|item| {
                let url = if item.url.is_empty() {
                    item.final_url.unwrap_or_default()
                } else {
                    item.url
                };
                let snippet = if !item.description.is_empty() {
                    item.description.clone()
                } else {
                    excerpt(&item.content, SNIPPET_EXCERPT_CHARS)
                };
                let summary = if !item.content.is_empty() {
                    item.content.clone()
                } else {
                    item.description.clone()
                };
                let content = if req.need_content {
                    item.content
                } else {
                    String::new()
                };
                let date = item.published_time.filter(|s| !s.is_empty());
                SearchResult {
                    title: item.title,
                    url,
                    snippet,
                    summary,
                    content,
                    site_name: None,
                    site_icon: None,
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
impl FetchProvider for JinaProvider {
    async fn fetch(&self, key: &ApiKey, req: &FetchRequest) -> Result<FetchResponse, Error> {
        req.validate()?;
        let url = self.fetch_url(&req.url);
        let headers = [(
            reqwest::header::AUTHORIZATION,
            format!("Bearer {}", key.secret()),
        )];
        // UpstreamClient always sends `Accept: application/json`, which is
        // Jina's JSON-mode switch for Reader.
        let env: Envelope<ReaderData> = self.client.get_json_headers(&url, &headers, &[]).await?;
        check_envelope(&env)?;
        let data = env.data.unwrap_or_default();
        Ok(FetchResponse {
            title: data.title,
            content: data.content,
        })
    }
}
