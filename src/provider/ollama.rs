//! Ollama Web Search adapter: implements `SearchProvider` (`POST /api/web_search`)
//! AND `FetchProvider` (`POST /api/web_fetch`) against Ollama's hosted cloud API.
//!
//! # API spec (from <https://docs.ollama.com/capabilities/web-search>, retrieved
//! 2026-12-31)
//!
//! Endpoints (base URL default `https://ollama.com` — the hosted cloud API, NOT
//! a local Ollama daemon on port 11434):
//! - `POST {base}/api/web_search` — web search.
//! - `POST {base}/api/web_fetch` — fetch a single web page.
//!
//! Auth: `Authorization: Bearer <OLLAMA_API_KEY>` on every request. A free
//! Ollama account API key is required for BOTH tools (no keyless mode).
//! `UpstreamClient::post_json` sends `Authorization: Bearer ...`,
//! `Content-Type: application/json` and `Accept: application/json`. Never log
//! the key or request bodies.
//!
//! ## `POST /api/web_search` request body
//! - `query` (string, required): the search query. Local limit: 1..=10000
//!   Unicode chars, not all whitespace.
//! - `max_results` (integer, range 1..=10; upstream default 3 when omitted):
//!   map from `SearchRequest.count`; validated locally as 1..=10 (0 is rejected).
//!   Omitted from the JSON body when `count` is `None` so Ollama's default (3)
//!   applies.
//!
//! ## `POST /api/web_search` response 200
//! ```json
//! {"results":[{"title":"...","url":"...","content":"..."}]}
//! ```
//! `results` and every per-result field are optional (`#[serde(default)]`).
//! Results with an empty/missing `url` are skipped.
//!
//! Mapping to unified [`SearchResult`]:
//! - `title` <- `title` (default `""`), `url` <- `url`
//! - `snippet` <- `content` (default `""`)
//! - `summary` <- full `content`
//! - `content` <- `content` ONLY when `need_content` was true (else `""`)
//! - `site_name` <- host of `url` with a leading `www.` stripped (best effort,
//!   `None` if the URL cannot be parsed)
//! - `site_icon`, `date`, `rerank_score`, `authority` <- `None`
//!
//! ## `POST /api/web_fetch` request/response
//! Body: `{"url": url}` after local [`FetchRequest::validate`].
//! Response 200:
//! ```json
//! {"title":"...","content":"...","links":["..."]}
//! ```
//! Mapping to [`FetchResponse`]: `title` <- `title` (`""` when absent),
//! `content` <- `content` (`""` when absent). `links` is ignored.
//!
//! ## Errors and retries
//! Ollama error envelopes are `{"error":"..."}`, already parsed by
//! `Error::from_upstream`. Status 401 (invalid/missing API key) and 402
//! (quota/billing limit reached) are non-retryable; 429 (rate limit, honoring
//! `Retry-After`) and 5xx are retried by `UpstreamClient` with exponential
//! backoff. On HTTP 402 a helpful hint is appended to the message. Error
//! messages never contain the API key.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::credentials::ApiKey;
use crate::error::Error;
use crate::provider::{
    FetchProvider, FetchRequest, FetchResponse, SearchProvider, SearchRequest, SearchResponse,
    SearchResult,
};
use crate::upstream::UpstreamClient;

/// Maximum query length accepted locally (same as the unified request limit).
const MAX_QUERY_CHARS: usize = 10_000;
/// Ollama maximum `max_results` (upstream default is 3 when omitted).
const MAX_RESULTS: u32 = 10;

const QUOTA_HINT: &str =
    "; Ollama web search quota/credits exhausted — check your ollama.com account usage/plan";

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
}

#[derive(Debug, Default, Deserialize)]
struct VendorFetchResponse {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    content: Option<String>,
    // `links` is accepted but deliberately ignored.
    #[allow(dead_code)]
    #[serde(default)]
    links: Vec<String>,
}

#[derive(Debug, Serialize)]
struct SearchBody<'a> {
    query: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_results: Option<u32>,
}

#[derive(Debug, Serialize)]
struct FetchBody<'a> {
    url: &'a str,
}

/// Ollama Web Search adapter. Cheap to clone (shared HTTP client).
#[derive(Clone)]
pub struct OllamaProvider {
    client: UpstreamClient,
    base_url: String,
}

impl OllamaProvider {
    /// `base_url` is normally `https://ollama.com` (trailing `/` is trimmed).
    pub fn new(client: UpstreamClient, base_url: impl Into<String>) -> Self {
        Self {
            client,
            base_url: base_url.into().trim_end_matches('/').to_string(),
        }
    }

    fn search_url(&self) -> String {
        format!("{}/api/web_search", self.base_url)
    }

    fn fetch_url(&self) -> String {
        format!("{}/api/web_fetch", self.base_url)
    }
}

fn map_search_result(r: VendorSearchResult, need_content: bool) -> SearchResult {
    let title = r.title.unwrap_or_default();
    let url = r.url.unwrap_or_default();
    let content_text = r.content.unwrap_or_default();

    let snippet = content_text.clone();
    let summary = content_text.clone();
    let content = if need_content {
        content_text
    } else {
        String::new()
    };

    let site_name = url::Url::parse(&url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_string))
        .map(|h| h.strip_prefix("www.").unwrap_or(&h).to_string())
        .filter(|s| !s.is_empty());

    SearchResult {
        title,
        url,
        snippet,
        summary,
        content,
        site_name,
        site_icon: None,
        date: None,
        rerank_score: None,
        authority: None,
    }
}

/// Validate an Ollama search request locally, before any cache/rate-limit/HTTP
/// work.
///
/// Rules (return `Error::InvalidParam` on violation; also used by
/// [`OllamaProvider::search`]):
/// - `query`: 1..=10000 Unicode chars, not all whitespace.
/// - `count` (when Some): 1..=10 (Ollama's `max_results` maximum is 10 — do
///   NOT call `SearchRequest::validate()` for count; it allows 50).
///
/// Brave-specific fields on `SearchRequest` (`country`, `search_lang`,
/// `freshness`, `safesearch`, `offset`) are ignored by Ollama and not checked.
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
            "count must be between 1 and 10 for Ollama".into(),
        ));
    }
    Ok(())
}

/// Append a quota/billing hint to HTTP 402 errors (non-retryable). Preserves
/// status/code/retry_after/retryable and never touches the API key.
fn normalize_upstream_error(err: Error) -> Error {
    match err {
        Error::Upstream {
            status: 402,
            code,
            message,
            retry_after,
            retryable,
        } => Error::Upstream {
            status: 402,
            code,
            message: format!("{message}{QUOTA_HINT}"),
            retry_after,
            retryable: retryable.or(Some(false)),
        },
        other => other,
    }
}

#[async_trait]
impl SearchProvider for OllamaProvider {
    async fn search(&self, key: &ApiKey, req: &SearchRequest) -> Result<SearchResponse, Error> {
        validate_request(req)?;
        let body = SearchBody {
            query: &req.query,
            max_results: req.count,
        };
        let vendor: VendorSearchResponse = self
            .client
            .post_json(&self.search_url(), key, &body)
            .await
            .map_err(normalize_upstream_error)?;
        let results = vendor
            .results
            .into_iter()
            .filter(|r| r.url.as_deref().is_some_and(|u| !u.trim().is_empty()))
            .map(|r| map_search_result(r, req.need_content))
            .collect();
        Ok(SearchResponse { results })
    }
}

#[async_trait]
impl FetchProvider for OllamaProvider {
    async fn fetch(&self, key: &ApiKey, req: &FetchRequest) -> Result<FetchResponse, Error> {
        req.validate()?;
        let body = FetchBody { url: &req.url };
        let vendor: VendorFetchResponse = self
            .client
            .post_json(&self.fetch_url(), key, &body)
            .await
            .map_err(normalize_upstream_error)?;
        Ok(FetchResponse {
            title: vendor.title.unwrap_or_default(),
            content: vendor.content.unwrap_or_default(),
        })
    }
}
