//! MCP tool surface for the Brave endpoint (`/brave`, stdio `--provider brave`).
//!
//! Tools: `web_search` ONLY (Brave has no public web-fetch endpoint).
//!
//! Handler contract (subagent task):
//! 1. Resolve the key: `crate::tools_common::resolve_key(&self.static_key, &ctx)`
//!    (HTTP: `Authorization: Bearer <key>` header from clients; the provider
//!    converts it to Brave's `X-Subscription-Token`). stdio: static env key.
//!    Error → `crate::tools::into_tool_result`.
//! 2. Build `SearchRequest { query, count, country, search_lang, freshness,
//!    safesearch, offset, use_cache: args.use_cache, ori_question: None,
//!    localization: None, need_content: false }`.
//! 3. Call `crate::provider::brave::validate_request(&req)` BEFORE rate limit /
//!    cache — invalid params must fail fast as a protocol error (`InvalidParam`
//!    maps to `Err(ErrorData)` in `into_tool_result`, which is what e2e_brave
//!    asserts for `count: 21`).
//! 4. Rate limit with `self.ctx.brave_search_limiter.acquire(&key)`.
//! 5. Cache via `self.ctx.cache` using provider name `"brave"` (same pattern as
//!    `tools.rs` web_search: `should_use_cache`, `params_fingerprint`,
//!    `CachedResponse::Search`, only non-empty results cached).
//! 6. Call `self.ctx.brave.search(&key, &req).await` (import the `SearchProvider`
//!    trait). Errors → `into_tool_result`.
//! 7. Success → `crate::tools::to_structured(&resp)`.

use std::sync::Arc;

use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ErrorData, ServerCapabilities, ServerConfig};
use rmcp::service::RequestContext;
use rmcp::{tool, tool_handler, tool_router, RoleServer, ServerHandler};
use schemars::JsonSchema;
use serde::Deserialize;

use crate::cache::{params_fingerprint, should_use_cache, CachedResponse};
use crate::context::AppContext;
use crate::credentials::ApiKey;
use crate::provider::{SearchProvider, SearchRequest};
use crate::tools_common::{into_tool_result, resolve_key, to_structured};

/// Brave web-search arguments. Field docs become the JSON schema descriptions.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct BraveSearchArgs {
    /// Search query, 1-600 characters and at most 75 words. Supports operators
    /// such as `site:example.com`, `"exact phrase"`, `-word`, `filetype:pdf`.
    pub query: String,
    /// Number of results to return, 1-20 (Brave default 20). Maximum is 20.
    pub count: Option<u32>,
    /// 2-letter country code (e.g. `US`, `CN`, `GB`; case-insensitive) or `ALL`
    /// to include all countries. Brave default is `US`.
    pub country: Option<String>,
    /// Search language code, e.g. `en`, `zh-hans`, `zh-hant`. Brave default `en`.
    pub search_lang: Option<String>,
    /// Limit results to when they were discovered/updated: `pd` (past 24h),
    /// `pw` (past week), `pm` (past month), `py` (past year), or an explicit
    /// range `YYYY-MM-DDtoYYYY-MM-DD`.
    pub freshness: Option<String>,
    /// SafeSearch level: `off`, `moderate` (default) or `strict`.
    pub safesearch: Option<String>,
    /// Zero-based page index for pagination, 0-9 (default 0).
    pub offset: Option<u32>,
    /// Use the server-side result cache for this request (when enabled on the
    /// server). `false` forces a fresh upstream search. Omit for server default.
    pub use_cache: Option<bool>,
}

/// Brave tool handler. Cloned per request by the stateless service factory;
/// all shared state lives in [`AppContext`].
#[derive(Clone)]
pub struct BraveTools {
    ctx: Arc<AppContext>,
    static_key: Option<ApiKey>,
    tool_router: ToolRouter<Self>,
}

impl BraveTools {
    pub fn new(ctx: Arc<AppContext>, static_key: Option<ApiKey>) -> Self {
        Self {
            ctx,
            static_key,
            tool_router: Self::tool_router(),
        }
    }
}

#[tool_router]
impl BraveTools {
    /// Search the web with Brave Search. Returns structured results with
    /// `title`, `url`, `snippet` (short description), `summary` (description
    /// plus extra snippets — best for reading), `site_name`,
    /// `site_icon` and `date`. Brave returns no full page body (`content` is
    /// always empty).
    #[tool(name = "web_search")]
    async fn web_search(
        &self,
        Parameters(args): Parameters<BraveSearchArgs>,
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
            need_content: false,
            use_cache: args.use_cache,
            country: args.country,
            search_lang: args.search_lang,
            freshness: args.freshness,
            safesearch: args.safesearch,
            offset: args.offset,
        };
        if let Err(e) = crate::provider::brave::validate_request(&req) {
            return into_tool_result(e);
        }
        if let Err(e) = self.ctx.brave_search_limiter.acquire(&key).await {
            return into_tool_result(e);
        }
        let use_cache = should_use_cache(self.ctx.cache.enabled(), req.use_cache);
        let fp = params_fingerprint(&req);
        if use_cache {
            if let Some(CachedResponse::Search(resp)) = self.ctx.cache.get("brave", &key, &fp).await
            {
                return to_structured(&resp);
            }
        }
        let resp = match self.ctx.brave.search(&key, &req).await {
            Ok(resp) => resp,
            Err(e) => return into_tool_result(e),
        };
        if use_cache && !resp.results.is_empty() {
            self.ctx
                .cache
                .insert("brave", &key, &fp, CachedResponse::Search(resp.clone()))
                .await;
        }
        to_structured(&resp)
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for BraveTools {
    fn get_info(&self) -> ServerConfig {
        let mut info = ServerConfig::new(ServerCapabilities::builder().enable_tools().build());
        info.server_info.name = "web-search-mcp (brave)".into();
        info.server_info.version = env!("CARGO_PKG_VERSION").into();
        info.instructions = Some(
            "Web search via Brave Search. API key is taken per request from the \
             Authorization: Bearer header (HTTP) or BRAVE_API_KEY (stdio)."
                .into(),
        );
        info
    }
}
