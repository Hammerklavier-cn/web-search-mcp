//! 智谱 (Zhipu / BigModel) Web Search adapter. Zhipu implements `SearchProvider`
//! ONLY — the standalone Web Search API has no page-fetch endpoint, so `/zhipu`
//! exposes just `web_search`.
//!
//! # API spec (from <https://docs.bigmodel.cn/api-reference/工具-api/网络搜索>
//! and <https://docs.bigmodel.cn/cn/guide/tools/web-search>, retrieved 2026-12-30)
//!
//! Endpoint: `POST {base}/api/paas/v4/web_search` (base default
//! `https://open.bigmodel.cn`). JSON request body.
//!
//! Headers:
//! - `Authorization: Bearer <key>` — standard HTTP Bearer auth using a Zhipu
//!   API Key from the BigModel console (OpenAPI `bearerAuth` security scheme).
//!   `UpstreamClient::post_json` sends this header and `Content-Type:
//!   application/json`. Never log the key.
//! - `Accept: application/json` (sent by `UpstreamClient`).
//!
//! Request JSON fields (verified against the official OpenAPI spec):
//! - `search_query` (string, REQUIRED): `maxLength: 70` Unicode chars. Reject
//!   empty/blank queries and queries over 70 chars locally.
//! - `search_engine` (string, REQUIRED): one of `search_std` (base),
//!   `search_pro` (high-tier, multi-engine; default here), `search_pro_sogou`
//!   (Sogou), `search_pro_quark` (Quark).
//! - `search_intent` (bool, REQUIRED in OpenAPI, default false): always send
//!   `false` (skip intent recognition, always search).
//! - `count` (integer, optional): **1..=50**, default 10. For
//!   `search_pro_sogou` the allowed values are the enum `10, 20, 30, 40, 50`
//!   (validated locally when that engine is selected).
//! - `search_recency_filter` (string, optional, default `noLimit`): `oneDay`,
//!   `oneWeek`, `oneMonth`, `oneYear`, `noLimit`.
//! - `content_size` (string, optional, default `medium`): `medium` | `high`.
//!   Controls summary detail; `high` maximizes context.
//! - Other documented fields not exposed here: `search_domain_filter`,
//!   `request_id` (6..=64 chars), `user_id` (6..=128 chars).
//!
//! Response 200 shape:
//! ```json
//! {"id":"...","created":1748261757,"request_id":"...",
//!  "search_intent":[{"query":"...","intent":"SEARCH_ALL","keywords":"..."}],
//!  "search_result":[{
//!    "title":"...","content":"...","link":"https://...",
//!    "media":"搜狐","icon":"https://...","refer":"ref_1",
//!    "publish_date":"2025-05-23"
//!  }]}
//! ```
//! `search_result` (and all item fields) may be absent — `#[serde(default)]`
//! and a missing/empty `search_result` maps to an empty `results` list.
//!
//! Mapping to unified [`SearchResult`]:
//! - `title` ← `title`, `url` ← `link` (results with blank `link` are dropped)
//! - `snippet` ← first 200 Unicode chars of `content` (UTF-8 safe)
//! - `summary` ← full `content` (best for model reading; Zhipu's `content` is
//!   already an LLM-oriented summary whose length is controlled by
//!   `content_size`)
//! - `content` ← `""` (Web Search API has no full page body)
//! - `site_name` ← `media` (empty → `None`)
//! - `site_icon` ← `icon` (empty → `None`)
//! - `date` ← `publish_date` (empty → `None`; opaque string, e.g. `2025-05-23`)
//! - `rerank_score` ← `None`, `authority` ← `None` (Zhipu doesn't provide them)
//!
//! ## Errors / retries
//! Error body: `{"error":{"code":"1001","message":"..."}}` (business code is
//! usually a numeric string; `Error::from_upstream` parses both string and
//! number `code` plus `message`). Notable HTTP statuses (official error table):
//! 401 auth errors (`1000`/`1001`/`1003` — not retried), 400 invalid params
//! (`1210`-`1222`), 403 no permission (`1220`), 429 rate limit / overload /
//! quota (`1113`, `1302`, `1305`, `1308`, ...), 500 internal errors. Web-search
//! specific default errors: codes `1701` (concurrency limit), `1702` (no
//! search engine available), `1703` (engine returned no valid data).
//! `UpstreamClient` retries only retryable errors (408/429/5xx, transport,
//! timeout) up to `max_retries` (default 2), honoring `Retry-After` if present;
//! 401/400/403 are never retried. If a 2xx body nevertheless contains an
//! `error` object, it is surfaced as `Error::Upstream` (status 200, not
//! retryable).
//!
//! Concurrency/rate limits: Zhipu accounts have per-model concurrency limits
//! tied to account tier; web search errors `1701`/`1302` indicate overload.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::credentials::ApiKey;
use crate::error::Error;
use crate::provider::{SearchProvider, SearchRequest, SearchResponse, SearchResult};
use crate::upstream::UpstreamClient;

const MAX_QUERY_CHARS: usize = 70;
const MAX_COUNT: u32 = 50;
const SNIPPET_MAX_CHARS: usize = 200;
const DEFAULT_SEARCH_ENGINE: &str = "search_pro";

const SEARCH_ENGINES: &[&str] = &[
    "search_std",
    "search_pro",
    "search_pro_sogou",
    "search_pro_quark",
];
const RECENCY_FILTERS: &[&str] = &["oneDay", "oneWeek", "oneMonth", "oneYear", "noLimit"];
const CONTENT_SIZES: &[&str] = &["medium", "high"];
const SOGOU_COUNTS: &[u32] = &[10, 20, 30, 40, 50];

#[derive(Debug, Default, Deserialize)]
struct VendorResponse {
    #[serde(default)]
    search_result: Vec<VendorResult>,
    #[serde(default)]
    error: Option<VendorError>,
}

#[derive(Debug, Deserialize)]
struct VendorError {
    #[serde(default)]
    code: Option<serde_json::Value>,
    #[serde(default)]
    message: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct VendorResult {
    #[serde(default)]
    title: String,
    #[serde(default)]
    content: String,
    #[serde(default)]
    link: String,
    #[serde(default)]
    media: Option<String>,
    #[serde(default)]
    icon: Option<String>,
    #[serde(default)]
    publish_date: Option<String>,
}

#[derive(Debug, Serialize)]
struct SearchBody<'a> {
    search_query: &'a str,
    search_engine: &'a str,
    search_intent: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    count: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    search_recency_filter: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    content_size: Option<&'a str>,
}

/// Provider-specific Zhipu Web Search options (defaults are applied at send
/// time: engine `search_pro`, recency `noLimit`, content size `medium`).
#[derive(Debug, Clone, Default, Serialize)]
pub struct ZhipuSearchOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub search_engine: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub search_recency_filter: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content_size: Option<String>,
}

impl ZhipuSearchOptions {
    /// Validate the provider-specific enums locally (`Error::InvalidParam`).
    pub fn validate(&self) -> Result<(), Error> {
        if let Some(engine) = &self.search_engine
            && !SEARCH_ENGINES.contains(&engine.as_str())
        {
            return Err(Error::InvalidParam(format!(
                "search_engine must be one of {}",
                SEARCH_ENGINES.join(", ")
            )));
        }
        if let Some(recency) = &self.search_recency_filter
            && !RECENCY_FILTERS.contains(&recency.as_str())
        {
            return Err(Error::InvalidParam(format!(
                "search_recency_filter must be one of {}",
                RECENCY_FILTERS.join(", ")
            )));
        }
        if let Some(size) = &self.content_size
            && !CONTENT_SIZES.contains(&size.as_str())
        {
            return Err(Error::InvalidParam(format!(
                "content_size must be one of {}",
                CONTENT_SIZES.join(", ")
            )));
        }
        Ok(())
    }

    fn effective_engine(&self) -> &str {
        self.search_engine
            .as_deref()
            .unwrap_or(DEFAULT_SEARCH_ENGINE)
    }
}

/// Validate a Zhipu search request locally, before any cache/rate-limit/HTTP
/// work (`Error::InvalidParam` on violation; also used by `search()`):
/// - `query`: 1..=70 Unicode chars, not all whitespace.
/// - `count` (when Some): 1..=50.
///
/// Engine-specific constraints (e.g. `search_pro_sogou` only allows count
/// `10/20/30/40/50`) are enforced by [`validate_request_with_options`].
pub fn validate_request(req: &SearchRequest) -> Result<(), Error> {
    let query_chars = req.query.chars().count();
    if query_chars == 0 || query_chars > MAX_QUERY_CHARS || req.query.trim().is_empty() {
        return Err(Error::InvalidParam(
            "query must be 1..=70 Unicode characters and not all whitespace for Zhipu".into(),
        ));
    }
    if let Some(c) = req.count
        && !(1..=MAX_COUNT).contains(&c)
    {
        return Err(Error::InvalidParam(
            "count must be between 1 and 50 for Zhipu".into(),
        ));
    }
    Ok(())
}

/// Validate the request plus Zhipu-specific options, including the
/// `search_pro_sogou` count restriction (only 10, 20, 30, 40 or 50).
pub fn validate_request_with_options(
    req: &SearchRequest,
    opts: &ZhipuSearchOptions,
) -> Result<(), Error> {
    validate_request(req)?;
    opts.validate()?;
    if opts.effective_engine() == "search_pro_sogou"
        && let Some(c) = req.count
        && !SOGOU_COUNTS.contains(&c)
    {
        return Err(Error::InvalidParam(
            "count must be 10, 20, 30, 40 or 50 when search_engine is search_pro_sogou".into(),
        ));
    }
    Ok(())
}

/// Zhipu Web Search adapter. Cheap to clone (shared HTTP client).
#[derive(Clone)]
pub struct ZhipuProvider {
    client: UpstreamClient,
    base_url: String,
}

impl ZhipuProvider {
    /// `base_url` is normally `https://open.bigmodel.cn` (no trailing slash).
    pub fn new(client: UpstreamClient, base_url: impl Into<String>) -> Self {
        Self {
            client,
            base_url: base_url.into().trim_end_matches('/').to_string(),
        }
    }

    fn search_url(&self) -> String {
        format!("{}/api/paas/v4/web_search", self.base_url)
    }

    /// Run a Zhipu web search with provider-specific options. Callers using
    /// the MCP tool layer supply `ZhipuSearchOptions` so that cache
    /// fingerprints distinguish different `search_engine` / filter values.
    pub async fn search_with_options(
        &self,
        key: &ApiKey,
        req: &SearchRequest,
        opts: &ZhipuSearchOptions,
    ) -> Result<SearchResponse, Error> {
        validate_request_with_options(req, opts)?;
        let body = SearchBody {
            search_query: &req.query,
            search_engine: opts.effective_engine(),
            search_intent: false,
            count: req.count,
            search_recency_filter: opts.search_recency_filter.as_deref(),
            content_size: opts.content_size.as_deref(),
        };
        let vendor: VendorResponse = self
            .client
            .post_json(&self.search_url(), key, &body)
            .await?;
        if let Some(err) = vendor.error {
            let code = err.code.and_then(|v| match v {
                serde_json::Value::String(s) if !s.is_empty() => Some(s),
                serde_json::Value::Number(n) => Some(n.to_string()),
                _ => None,
            });
            let message = err
                .message
                .filter(|m| !m.is_empty())
                .unwrap_or_else(|| "upstream returned an error".to_string());
            return Err(Error::Upstream {
                status: 200,
                code,
                message,
                retry_after: None,
                retryable: Some(false),
            });
        }
        let results = vendor
            .search_result
            .into_iter()
            .filter(|r| !r.link.trim().is_empty())
            .map(|r| {
                let snippet: String = r.content.chars().take(SNIPPET_MAX_CHARS).collect();
                let summary = r.content;
                SearchResult {
                    title: r.title,
                    url: r.link,
                    snippet,
                    summary,
                    content: String::new(),
                    site_name: r.media.filter(|s| !s.is_empty()),
                    site_icon: r.icon.filter(|s| !s.is_empty()),
                    date: r.publish_date.filter(|s| !s.is_empty()),
                    rerank_score: None,
                    authority: None,
                }
            })
            .collect();
        Ok(SearchResponse { results })
    }
}

#[async_trait]
impl SearchProvider for ZhipuProvider {
    async fn search(&self, key: &ApiKey, req: &SearchRequest) -> Result<SearchResponse, Error> {
        self.search_with_options(key, req, &ZhipuSearchOptions::default())
            .await
    }
}
