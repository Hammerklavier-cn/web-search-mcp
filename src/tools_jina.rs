//! MCP tool surface for the Jina endpoint (`/jina`, stdio `--provider jina`).
//!
//! Tools: `web_search` (Jina Search, `s.jina.ai`) and `web_fetch` (Jina Reader,
//! `r.jina.ai`).
//!
//! Handler pipeline (same contract as `tools.rs` / `tools_brave.rs`):
//! 1. Resolve the key: `crate::tools_common::resolve_key(&self.static_key, &ctx)`
//!    (HTTP: `Authorization: Bearer <key>` header from clients, forwarded as
//!    upstream Bearer; stdio: `JINA_API_KEY`).
//! 2. Build the unified request and validate locally (`jina::validate_request`
//!    for search, `FetchRequest::validate` for fetch) BEFORE rate limiting,
//!    cache or HTTP.
//! 3. Rate limit with `ctx.jina_search_limiter` / `ctx.jina_fetch_limiter`.
//! 4. Cache via `ctx.cache` using provider name `"jina"` and the unified
//!    `params_fingerprint`; insert only non-empty results.
//! 5. Call the adapter (`ctx.jina`), map errors via `into_tool_result`, return
//!    success via `to_structured`.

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
use crate::provider::{FetchProvider, FetchRequest, SearchProvider, SearchRequest};
use crate::tools_common::{into_tool_result, resolve_key, to_structured};

/// Jina web-search arguments. Field docs become the JSON schema descriptions.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct JinaSearchArgs {
    /// Search query, 1-10000 characters (not blank). Search operators and
    /// quoted phrases are passed to Jina as-is.
    pub query: String,
    /// Number of results to return, 1-20 (Jina default 10). Maximum is 20.
    pub count: Option<u32>,
    /// Return full page content in each result's `content` field (large; Jina
    /// crawls each result page). When false, Jina is asked for results without
    /// page content (`X-Respond-With: no-content`) and `content` is empty.
    #[serde(default)]
    pub need_content: bool,
    /// Two-letter country code to search from (forwarded to Jina `gl`), e.g.
    /// `US`, `CN`.
    pub country: Option<String>,
    /// Language code for results (forwarded to Jina `hl`), e.g. `en`, `zh`.
    pub search_lang: Option<String>,
    /// Use the server-side result cache for this request (when enabled on the
    /// server). `false` forces a fresh upstream search. Omit for server default.
    pub use_cache: Option<bool>,
}

/// Jina web-fetch arguments. Field docs become the JSON schema descriptions.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct JinaFetchArgs {
    /// HTTP/HTTPS URL of the page to read (no credentials in the URL).
    pub url: String,
    /// Use the server-side result cache for this request (when enabled).
    pub use_cache: Option<bool>,
}

/// Jina tool handler. Cloned per request by the stateless service factory;
/// all shared state lives in [`AppContext`].
#[derive(Clone)]
pub struct JinaTools {
    ctx: Arc<AppContext>,
    static_key: Option<ApiKey>,
    tool_router: ToolRouter<Self>,
}

impl JinaTools {
    pub fn new(ctx: Arc<AppContext>, static_key: Option<ApiKey>) -> Self {
        Self {
            ctx,
            static_key,
            tool_router: Self::tool_router(),
        }
    }
}

#[tool_router]
impl JinaTools {
    /// Search the web with Jina Search. Returns structured results with
    /// `title`, `url`, `snippet` (short description), `summary` (page content
    /// when available, otherwise description) and `date` when published. Set
    /// `need_content` to also return each page's Markdown in `content`
    /// (otherwise `content` is empty and no result pages are crawled).
    #[tool(name = "web_search")]
    async fn web_search(
        &self,
        Parameters(args): Parameters<JinaSearchArgs>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let key = match resolve_key(&self.static_key, &ctx) {
            Ok(k) => k,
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
            search_lang: args.search_lang,
            freshness: None,
            safesearch: None,
            offset: None,
        };
        if let Err(e) = crate::provider::jina::validate_request(&req) {
            return into_tool_result(e);
        }
        if let Err(e) = self.ctx.jina_search_limiter.acquire(&key).await {
            return into_tool_result(e);
        }
        let use_cache = should_use_cache(self.ctx.cache.enabled(), req.use_cache);
        let fp = params_fingerprint(&req);
        if use_cache
            && let Some(CachedResponse::Search(resp)) = self.ctx.cache.get("jina", &key, &fp).await
        {
            return to_structured(&resp);
        }
        let resp = match self.ctx.jina.search(&key, &req).await {
            Ok(resp) => resp,
            Err(e) => return into_tool_result(e),
        };
        if use_cache && !resp.results.is_empty() {
            self.ctx
                .cache
                .insert("jina", &key, &fp, CachedResponse::Search(resp.clone()))
                .await;
        }
        to_structured(&resp)
    }

    /// Fetch a web page with Jina Reader and return its title and main content
    /// converted to Markdown.
    #[tool(name = "web_fetch")]
    async fn web_fetch(
        &self,
        Parameters(args): Parameters<JinaFetchArgs>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let key = match resolve_key(&self.static_key, &ctx) {
            Ok(k) => k,
            Err(e) => return into_tool_result(e),
        };
        let req = FetchRequest {
            url: args.url,
            use_cache: args.use_cache,
        };
        if let Err(e) = req.validate() {
            return into_tool_result(e);
        }
        if let Err(e) = self.ctx.jina_fetch_limiter.acquire(&key).await {
            return into_tool_result(e);
        }
        let use_cache = should_use_cache(self.ctx.cache.enabled(), req.use_cache);
        let fp = params_fingerprint(&req);
        if use_cache
            && let Some(CachedResponse::Fetch(resp)) = self.ctx.cache.get("jina", &key, &fp).await
        {
            return to_structured(&resp);
        }
        let resp = match self.ctx.jina.fetch(&key, &req).await {
            Ok(resp) => resp,
            Err(e) => return into_tool_result(e),
        };
        if use_cache && !resp.content.is_empty() {
            self.ctx
                .cache
                .insert("jina", &key, &fp, CachedResponse::Fetch(resp.clone()))
                .await;
        }
        to_structured(&resp)
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for JinaTools {
    fn get_info(&self) -> ServerConfig {
        let mut info = ServerConfig::new(ServerCapabilities::builder().enable_tools().build());
        info.server_info.name = "web-search-mcp (jina)".into();
        info.server_info.version = env!("CARGO_PKG_VERSION").into();
        info.instructions = Some(
            "Web search (Jina Search) and web fetch (Jina Reader) via Jina. API key \
             is taken per request from the Authorization: Bearer header (HTTP) or \
             JINA_API_KEY (stdio)."
                .into(),
        );
        info
    }
}
