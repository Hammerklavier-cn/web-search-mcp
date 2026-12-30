//! MCP tool surface for the You.com endpoint (`/youcom`, stdio `--provider youcom`).
//!
//! Tools: `web_search` ONLY (You.com GET `/v1/search` returns web results;
//! no web-fetch tool is exposed).
//!
//! Handler contract:
//! 1. Resolve the key: `crate::tools_common::resolve_key(&self.static_key, &ctx)`
//!    (HTTP: `Authorization: Bearer <key>` header from clients; the provider
//!    converts it to You.com's `X-API-Key`). stdio: static env key
//!    (`YOUCOM_API_KEY`). Error → `crate::tools_common::into_tool_result`.
//! 2. Build `SearchRequest { query, count, country, search_lang, freshness,
//!    safesearch, offset, use_cache: args.use_cache, ori_question: None,
//!    localization: None, need_content: false }`.
//! 3. Call `crate::provider::youcom::validate_request(&req)` BEFORE rate limit
//!    / cache — invalid params fail fast as a protocol error.
//! 4. Rate limit with `self.ctx.youcom_search_limiter.acquire(&key)`.
//! 5. Cache via `self.ctx.cache` using provider name `"youcom"` (`should_use_cache`,
//!    `params_fingerprint`, `CachedResponse::Search`, only non-empty results
//!    cached).
//! 6. Call `self.ctx.youcom.search(&key, &req).await` (import the
//!    `SearchProvider` trait). Errors → `into_tool_result`.
//! 7. Success → `crate::tools_common::to_structured(&resp)`.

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
use crate::provider::{SearchProvider, SearchRequest};
use crate::tools_common::{into_tool_result, resolve_key, to_structured};

/// You.com web-search arguments. Field docs become the JSON schema descriptions.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct YoucomSearchArgs {
    /// Search query (supports operators such as `site:example.com`,
    /// `"exact phrase"`, `filetype:pdf`, `AND`, `OR`, `NOT`, `+`, `-`).
    /// 1-10000 characters, not all whitespace.
    pub query: String,
    /// Number of results to return, 1-100 (You.com default 10). Maximum is 100.
    pub count: Option<u32>,
    /// 2-letter country code (e.g. `US`, `CN`, `GB`; case-insensitive) for
    /// geographical focus of web results.
    pub country: Option<String>,
    /// BCP 47 language code for results, e.g. `en`, `zh-hans`, `ja`
    /// (case-insensitive; You.com default `EN`).
    pub search_lang: Option<String>,
    /// Limit results by recency: `day` (past 24h), `week` (past 7 days),
    /// `month` (past 30 days), `year` (past 365 days), or an explicit date range
    /// `YYYY-MM-DDtoYYYY-MM-DD`.
    pub freshness: Option<String>,
    /// SafeSearch level: `off`, `moderate` (default) or `strict`.
    pub safesearch: Option<String>,
    /// Zero-based page offset for pagination, 0-9 (default 0). Offset is in
    /// multiples of `count` (e.g. `count=5, offset=1` returns results 5-10).
    pub offset: Option<u32>,
    /// Use the server-side result cache for this request (when enabled on the
    /// server). `false` forces a fresh upstream search. Omit for server default.
    pub use_cache: Option<bool>,
}

/// You.com tool handler. Cloned per request by the stateless service factory;
/// all shared state lives in [`AppContext`].
#[derive(Clone)]
pub struct YoucomTools {
    ctx: Arc<AppContext>,
    static_key: Option<ApiKey>,
    tool_router: ToolRouter<Self>,
}

impl YoucomTools {
    pub fn new(ctx: Arc<AppContext>, static_key: Option<ApiKey>) -> Self {
        Self {
            ctx,
            static_key,
            tool_router: Self::tool_router(),
        }
    }
}

#[tool_router]
impl YoucomTools {
    /// Search the web with You.com Search. Returns structured results with
    /// `title`, `url`, `snippet` (short description), `summary` (description
    /// plus snippets — best for reading), `site_icon` (favicon) and `date`.
    /// You.com GET `/v1/search` returns no full page body (`content` is always
    /// empty).
    #[tool(name = "web_search")]
    async fn web_search(
        &self,
        Parameters(args): Parameters<YoucomSearchArgs>,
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
        if let Err(e) = crate::provider::youcom::validate_request(&req) {
            return into_tool_result(e);
        }
        if let Err(e) = self.ctx.youcom_search_limiter.acquire(&key).await {
            return into_tool_result(e);
        }
        let use_cache = should_use_cache(self.ctx.cache.enabled(), req.use_cache);
        let fp = params_fingerprint(&req);
        if use_cache
            && let Some(CachedResponse::Search(resp)) =
                self.ctx.cache.get("youcom", &key, &fp).await
        {
            return to_structured(&resp);
        }
        let resp = match self.ctx.youcom.search(&key, &req).await {
            Ok(resp) => resp,
            Err(e) => return into_tool_result(e),
        };
        if use_cache && !resp.results.is_empty() {
            self.ctx
                .cache
                .insert("youcom", &key, &fp, CachedResponse::Search(resp.clone()))
                .await;
        }
        to_structured(&resp)
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for YoucomTools {
    fn get_info(&self) -> ServerConfig {
        let mut info = ServerConfig::new(ServerCapabilities::builder().enable_tools().build());
        info.server_info.name = "web-search-mcp (youcom)".into();
        info.server_info.version = env!("CARGO_PKG_VERSION").into();
        info.instructions = Some(
            "Web search via You.com Search API. API key is taken per request from \
             the Authorization: Bearer header (HTTP) or YOUCOM_API_KEY (stdio)."
                .into(),
        );
        info
    }
}
