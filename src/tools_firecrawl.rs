//! MCP tool surface for the Firecrawl endpoint (`/firecrawl`, stdio
//! `--provider firecrawl`).
//!
//! Tools: `web_search` (`POST /v2/search`) and `web_fetch` (`POST /v2/scrape`).
//!
//! # Keyless access
//!
//! An API key is optional. When HTTP clients omit `Authorization` (and stdio
//! has no `FIRECRAWL_API_KEY`), [`Error::MissingCredentials`] is mapped to
//! Firecrawl's keyless sentinel [`crate::provider::firecrawl::KEYLESS_KEY`]
//! for local rate-limiter/cache bucketing only. The adapter then omits
//! `Authorization` completely upstream. Anonymous requests share one local
//! rate-limit and cache bucket; keyed requests are isolated per key and use
//! that key's account quota.
//!
//! Handler pipeline (per request):
//! 1. Resolve the key: HTTP `Authorization: Bearer <key>` (forwarded unchanged
//!    as Firecrawl's Bearer auth), stdio `FIRECRAWL_API_KEY`, or the keyless
//!    sentinel fallback above.
//! 2. Build the unified provider request and validate it locally BEFORE rate
//!    limiting / cache / HTTP (`provider::firecrawl::validate_request` for
//!    search, `FetchRequest::validate` for fetch).
//! 3. Rate limit via `ctx.firecrawl_search_limiter` / `ctx.firecrawl_fetch_limiter`.
//! 4. Cache (provider name `"firecrawl"`, params fingerprint of the unified
//!    request) when enabled; only non-empty results are cached.
//! 5. Call the Firecrawl adapter, map success to structured MCP content and
//!    errors through `tools_common::into_tool_result` (invalid params are
//!    protocol errors; upstream errors are tool-level errors).

use std::sync::Arc;

use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ErrorData, ServerCapabilities, ServerConfig};
use rmcp::service::RequestContext;
use rmcp::{RoleServer, ServerHandler, tool, tool_handler, tool_router};
use schemars::JsonSchema;
use serde::Deserialize;

use crate::cache::{CachedResponse, params_fingerprint, should_use_cache};
use crate::context::AppContext;
use crate::credentials::ApiKey;
use crate::error::Error;
use crate::provider::firecrawl::KEYLESS_KEY;
use crate::provider::{FetchProvider, FetchRequest, SearchProvider, SearchRequest};
use crate::tools_common::{into_tool_result, resolve_key, to_structured};

/// Firecrawl web-search arguments. Field docs become the JSON schema descriptions.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct FirecrawlSearchArgs {
    /// Search query, 1-500 characters. Supports operators such as
    /// `site:example.com`, `-site:example.com`, `"exact phrase"`, `-word`,
    /// `filetype:pdf`, `inurl:word`, `intitle:word`.
    pub query: String,
    /// Number of results to return, 1-50 (Firecrawl default 10; the Firecrawl
    /// API accepts up to 100, but this server caps results at 50 to match the
    /// unified `web_search` contract).
    pub count: Option<u32>,
    /// 2-letter ISO country code for geo-targeted results, e.g. `US`, `CN`,
    /// `GB`. Firecrawl default `US`.
    pub country: Option<String>,
    /// Limit results by time: `pd` (past 24h), `pw` (past week), `pm` (past
    /// month), `py` (past year), or an explicit range `YYYY-MM-DDtoYYYY-MM-DD`.
    /// Mapped to Firecrawl's `tbs` parameter.
    pub freshness: Option<String>,
    /// SafeSearch level: `off`, `moderate` or `strict`. Mapped to Firecrawl's
    /// `safe` boolean (`off` -> false; `moderate`/`strict` -> true).
    pub safesearch: Option<String>,
    /// Also scrape each result and return its full page body as Markdown in
    /// `content` (slower and costs more Firecrawl credits). When false,
    /// `content` is empty and results contain only title/url/snippet/summary.
    #[serde(default)]
    pub need_content: bool,
    /// Use the server-side result cache for this request (when enabled on the
    /// server). `false` forces a fresh upstream search. Omit for server default.
    pub use_cache: Option<bool>,
}

/// Firecrawl web-fetch arguments. Field docs become the JSON schema descriptions.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct FirecrawlFetchArgs {
    /// HTTP/HTTPS URL of the page to scrape (no username/password in the URL).
    pub url: String,
    /// Use the server-side result cache for this request (when enabled on the
    /// server). `false` forces a fresh upstream scrape. Omit for server default.
    pub use_cache: Option<bool>,
}

/// Firecrawl tool handler. Cloned per request by the stateless service factory;
/// all shared state lives in [`AppContext`].
#[derive(Clone)]
pub struct FirecrawlTools {
    ctx: Arc<AppContext>,
    static_key: Option<ApiKey>,
    tool_router: ToolRouter<Self>,
}

impl FirecrawlTools {
    pub fn new(ctx: Arc<AppContext>, static_key: Option<ApiKey>) -> Self {
        Self {
            ctx,
            static_key,
            tool_router: Self::tool_router(),
        }
    }
}

#[tool_router]
impl FirecrawlTools {
    /// Search the web with Firecrawl. Returns structured results with `title`,
    /// `url`, `snippet` (short description/highlight), `summary` (Firecrawl's
    /// query-relevant highlight/description or scraped text), optional full
    /// page Markdown in `content` when `need_content` is true, plus best-effort
    /// `site_name`, `site_icon` and `date`. API key is optional: without one
    /// the request uses Firecrawl's rate-limited keyless mode (omits
    /// `Authorization` upstream).
    #[tool(name = "web_search")]
    async fn web_search(
        &self,
        Parameters(args): Parameters<FirecrawlSearchArgs>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let key = match resolve_key(&self.static_key, &ctx) {
            Ok(k) => k,
            Err(Error::MissingCredentials) => ApiKey::new(KEYLESS_KEY),
            Err(e) => return into_tool_result(e),
        };
        let req = SearchRequest {
            query: args.query,
            count: args.count,
            ori_question: None,
            localization: None,
            need_content: args.need_content,
            use_cache: args.use_cache,
            country: args.country,
            search_lang: None,
            freshness: args.freshness,
            safesearch: args.safesearch,
            offset: None,
        };
        if let Err(e) = crate::provider::firecrawl::validate_request(&req) {
            return into_tool_result(e);
        }
        if let Err(e) = self.ctx.firecrawl_search_limiter.acquire(&key).await {
            return into_tool_result(e);
        }
        let use_cache = should_use_cache(self.ctx.cache.enabled(), req.use_cache);
        let fp = params_fingerprint(&req);
        if use_cache
            && let Some(CachedResponse::Search(resp)) =
                self.ctx.cache.get("firecrawl", &key, &fp).await
        {
            return to_structured(&resp);
        }
        let resp = match self.ctx.firecrawl.search(&key, &req).await {
            Ok(resp) => resp,
            Err(e) => return into_tool_result(e),
        };
        if use_cache && !resp.results.is_empty() {
            self.ctx
                .cache
                .insert("firecrawl", &key, &fp, CachedResponse::Search(resp.clone()))
                .await;
        }
        to_structured(&resp)
    }

    /// Scrape a web page with Firecrawl and return its title and body converted
    /// to Markdown. API key is optional: without one the request uses
    /// Firecrawl's rate-limited keyless mode.
    #[tool(name = "web_fetch")]
    async fn web_fetch(
        &self,
        Parameters(args): Parameters<FirecrawlFetchArgs>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let key = match resolve_key(&self.static_key, &ctx) {
            Ok(k) => k,
            Err(Error::MissingCredentials) => ApiKey::new(KEYLESS_KEY),
            Err(e) => return into_tool_result(e),
        };
        let req = FetchRequest {
            url: args.url,
            use_cache: args.use_cache,
        };
        if let Err(e) = req.validate() {
            return into_tool_result(e);
        }
        if let Err(e) = self.ctx.firecrawl_fetch_limiter.acquire(&key).await {
            return into_tool_result(e);
        }
        let use_cache = should_use_cache(self.ctx.cache.enabled(), req.use_cache);
        let fp = params_fingerprint(&req);
        if use_cache
            && let Some(CachedResponse::Fetch(resp)) =
                self.ctx.cache.get("firecrawl", &key, &fp).await
        {
            return to_structured(&resp);
        }
        let resp = match self.ctx.firecrawl.fetch(&key, &req).await {
            Ok(resp) => resp,
            Err(e) => return into_tool_result(e),
        };
        if use_cache && !resp.content.is_empty() {
            self.ctx
                .cache
                .insert("firecrawl", &key, &fp, CachedResponse::Fetch(resp.clone()))
                .await;
        }
        to_structured(&resp)
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for FirecrawlTools {
    fn get_info(&self) -> ServerConfig {
        let mut info = ServerConfig::new(ServerCapabilities::builder().enable_tools().build());
        info.server_info.name = "web-search-mcp (firecrawl)".into();
        info.server_info.version = env!("CARGO_PKG_VERSION").into();
        info.instructions = Some(
            "Web search & fetch via Firecrawl (v2 Search + Scrape). API key is optional: \
             keyed requests take it per request from the Authorization: Bearer header \
             (HTTP) or FIRECRAWL_API_KEY (stdio) and use that account's quota; requests \
             without a key use Firecrawl's official keyless mode (daily per-IP quota, \
             no Authorization header sent upstream). Anonymous requests share one local \
             rate-limit/cache bucket, while keyed requests are isolated per key."
                .into(),
        );
        info
    }
}
