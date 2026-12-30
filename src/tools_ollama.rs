//! MCP tool surface for the Ollama endpoint (`/ollama`, stdio `--provider ollama`).
//!
//! Tools: `web_search` (`POST {base}/api/web_search`) and `web_fetch`
//! (`POST {base}/api/web_fetch`) against Ollama's hosted cloud API
//! (`https://ollama.com`), authenticated with an Ollama account API key.
//!
//! Handler pipeline: resolve key (`Authorization: Bearer` for HTTP, static env
//! key for stdio) -> build request and validate locally -> acquire the per-key
//! rate-limiter token (before cache) -> cache lookup/instrument using provider
//! name `"ollama"` -> provider adapter call -> cache insert ONLY on non-empty
//! success -> structured result. Errors map through `tools_common::into_tool_result`
//! (invalid params / missing key are protocol errors; upstream failures are
//! tool-level errors). Never log keys or bodies.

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
use crate::provider::ollama::validate_request;
use crate::provider::{FetchProvider, FetchRequest, SearchProvider, SearchRequest};
use crate::tools_common::{into_tool_result, resolve_key, to_structured};

/// Ollama web-search arguments. Field docs become the JSON schema descriptions.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct OllamaSearchArgs {
    /// Search query, 1-10000 characters.
    pub query: String,
    /// Number of results to return, 1-10 (Ollama default 3 when omitted).
    /// Maximum is 10.
    pub count: Option<u32>,
    /// Also copy the result `content` text into each result's `content` field.
    /// Note: Ollama returns relevant text chunks here; use `web_fetch` for the
    /// full page.
    #[serde(default)]
    pub need_content: bool,
    /// Use the server-side result cache for this request (when enabled on the
    /// server). `false` forces a fresh upstream search. Omit for server default.
    pub use_cache: Option<bool>,
}

/// Ollama web-fetch arguments. Field docs become the JSON schema descriptions.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct OllamaFetchArgs {
    /// HTTP/HTTPS URL of the page to fetch (no username/password in the URL).
    pub url: String,
    /// Use the server-side result cache for this request (when enabled).
    pub use_cache: Option<bool>,
}

/// Ollama tool handler. Cloned per request by the stateless service factory;
/// all shared state lives in [`AppContext`].
#[derive(Clone)]
pub struct OllamaTools {
    ctx: Arc<AppContext>,
    static_key: Option<ApiKey>,
    tool_router: ToolRouter<Self>,
}

impl OllamaTools {
    pub fn new(ctx: Arc<AppContext>, static_key: Option<ApiKey>) -> Self {
        Self {
            ctx,
            static_key,
            tool_router: Self::tool_router(),
        }
    }
}

#[tool_router]
impl OllamaTools {
    /// Search the web with Ollama Web Search. Returns structured results with
    /// `title`, `url`, `snippet`, `summary` and `site_name`. Ollama returns
    /// relevant text chunks; set `need_content` to also copy that text into the
    /// result's `content` field (use `web_fetch` for full pages).
    #[tool(name = "web_search")]
    async fn web_search(
        &self,
        Parameters(args): Parameters<OllamaSearchArgs>,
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
            country: None,
            search_lang: None,
            freshness: None,
            safesearch: None,
            offset: None,
        };
        if let Err(e) = req.validate().and_then(|()| validate_request(&req)) {
            return into_tool_result(e);
        }
        if let Err(e) = self.ctx.ollama_search_limiter.acquire(&key).await {
            return into_tool_result(e);
        }
        let use_cache = should_use_cache(self.ctx.cache.enabled(), req.use_cache);
        let fp = params_fingerprint(&req);
        if use_cache
            && let Some(CachedResponse::Search(resp)) =
                self.ctx.cache.get("ollama", &key, &fp).await
        {
            return to_structured(&resp);
        }
        let resp = match self.ctx.ollama.search(&key, &req).await {
            Ok(resp) => resp,
            Err(e) => return into_tool_result(e),
        };
        if use_cache && !resp.results.is_empty() {
            self.ctx
                .cache
                .insert("ollama", &key, &fp, CachedResponse::Search(resp.clone()))
                .await;
        }
        to_structured(&resp)
    }

    /// Fetch a web page with Ollama Web Fetch and return its title and body
    /// content.
    #[tool(name = "web_fetch")]
    async fn web_fetch(
        &self,
        Parameters(args): Parameters<OllamaFetchArgs>,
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
        if let Err(e) = self.ctx.ollama_fetch_limiter.acquire(&key).await {
            return into_tool_result(e);
        }
        let use_cache = should_use_cache(self.ctx.cache.enabled(), req.use_cache);
        let fp = params_fingerprint(&req);
        if use_cache
            && let Some(CachedResponse::Fetch(resp)) = self.ctx.cache.get("ollama", &key, &fp).await
        {
            return to_structured(&resp);
        }
        let resp = match self.ctx.ollama.fetch(&key, &req).await {
            Ok(resp) => resp,
            Err(e) => return into_tool_result(e),
        };
        if use_cache && !resp.content.is_empty() {
            self.ctx
                .cache
                .insert("ollama", &key, &fp, CachedResponse::Fetch(resp.clone()))
                .await;
        }
        to_structured(&resp)
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for OllamaTools {
    fn get_info(&self) -> ServerConfig {
        let mut info = ServerConfig::new(ServerCapabilities::builder().enable_tools().build());
        info.server_info.name = "web-search-mcp (ollama)".into();
        info.server_info.version = env!("CARGO_PKG_VERSION").into();
        info.instructions = Some(
            "Web search and page fetch via Ollama's hosted Web Search REST API \
             (https://ollama.com, not a local Ollama daemon): POST /api/web_search \
             and POST /api/web_fetch. Requires a free Ollama account API key passed \
             as Authorization: Bearer <key> (HTTP) or OLLAMA_API_KEY (stdio); quota \
             is included with the account (Ollama does not publish exact numeric \
             free limits; HTTP 402 means quota/billing limit reached). web_search \
             max_results is 1-10 (default 3 when omitted); use web_fetch to retrieve \
             full page content."
                .into(),
        );
        info
    }
}
