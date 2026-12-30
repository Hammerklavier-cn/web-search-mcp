//! MCP tool surface for the Zhipu endpoint (`/zhipu`, stdio `--provider zhipu`).
//!
//! Tools: `web_search` ONLY (the standalone Zhipu Web Search API has no
//! page-fetch tool).
//!
//! Handler flow:
//! 1. Resolve the key: `tools_common::resolve_key` (HTTP: `Authorization:
//!    Bearer <key>` from clients, forwarded to Zhipu as Bearer; stdio:
//!    `ZHIPU_API_KEY` static key). Error → `into_tool_result`.
//! 2. Build `SearchRequest` + `ZhipuSearchOptions`.
//! 3. Validate locally (`validate_request_with_options`) BEFORE rate limit /
//!    cache — invalid params fail fast as protocol errors.
//! 4. Rate limit with `ctx.zhipu_search_limiter.acquire(&key)`.
//! 5. Cache via `ctx.cache` with provider name `"zhipu"` and fingerprint
//!    `params_fingerprint(&(&req, &opts))` so engine/filter variations never
//!    share cache entries; only non-empty results are cached.
//! 6. Call `ctx.zhipu.search_with_options(&key, &req, &opts).await`.
//! 7. Success → `to_structured`; errors → `into_tool_result`.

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
use crate::provider::zhipu::{ZhipuSearchOptions, validate_request_with_options};
use crate::provider::{SearchRequest, SearchResponse};
use crate::tools_common::{into_tool_result, resolve_key, to_structured};

/// Zhipu web-search arguments. Field docs become the JSON schema descriptions.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct ZhipuSearchArgs {
    /// Search query, 1-70 Unicode characters and not all whitespace. Zhipu's
    /// `search_query` has a documented maximum length of 70 characters.
    pub query: String,
    /// Number of results to return, 1-50 (Zhipu default 10). When
    /// `search_engine` is `search_pro_sogou`, only `10`, `20`, `30`, `40` or
    /// `50` are accepted.
    pub count: Option<u32>,
    /// Search engine: `search_std` (Zhipu base), `search_pro` (Zhipu
    /// high-tier, default; multi-engine for better recall), `search_pro_sogou`
    /// (Sogou) or `search_pro_quark` (Quark).
    pub search_engine: Option<String>,
    /// Recency filter: `oneDay`, `oneWeek`, `oneMonth`, `oneYear` or
    /// `noLimit` (default, no time limit).
    pub search_recency_filter: Option<String>,
    /// Amount of returned page summary text: `medium` (summary, default) or
    /// `high` (maximizes context with more detail).
    pub content_size: Option<String>,
    /// Use the server-side result cache for this request (when enabled on the
    /// server). `false` forces a fresh upstream search. Omit for server default.
    pub use_cache: Option<bool>,
}

/// Zhipu tool handler. Cloned per request by the stateless service factory;
/// all shared state lives in [`AppContext`].
#[derive(Clone)]
pub struct ZhipuTools {
    ctx: Arc<AppContext>,
    static_key: Option<ApiKey>,
    tool_router: ToolRouter<Self>,
}

impl ZhipuTools {
    pub fn new(ctx: Arc<AppContext>, static_key: Option<ApiKey>) -> Self {
        Self {
            ctx,
            static_key,
            tool_router: Self::tool_router(),
        }
    }
}

#[tool_router]
impl ZhipuTools {
    /// Search the web with Zhipu (智谱 AI) Web Search. Returns structured
    /// results with `title`, `url`, `snippet` (first 200 chars of the summary),
    /// `summary` (full Zhipu `content` summary — best for reading), `site_name`
    /// (Zhipu `media`), `site_icon` (Zhipu `icon`) and `date` (Zhipu
    /// `publish_date`). The standalone Web Search API returns no full page body
    /// (`content` is always empty).
    #[tool(name = "web_search")]
    async fn web_search(
        &self,
        Parameters(args): Parameters<ZhipuSearchArgs>,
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
            country: None,
            search_lang: None,
            freshness: None,
            safesearch: None,
            offset: None,
        };
        let opts = ZhipuSearchOptions {
            search_engine: args.search_engine,
            search_recency_filter: args.search_recency_filter,
            content_size: args.content_size,
        };
        if let Err(e) = validate_request_with_options(&req, &opts) {
            return into_tool_result(e);
        }
        if let Err(e) = self.ctx.zhipu_search_limiter.acquire(&key).await {
            return into_tool_result(e);
        }
        let use_cache = should_use_cache(self.ctx.cache.enabled(), req.use_cache);
        let fp = params_fingerprint(&(&req, &opts));
        if use_cache
            && let Some(CachedResponse::Search(resp)) = self.ctx.cache.get("zhipu", &key, &fp).await
        {
            return to_structured(&resp);
        }
        let resp: SearchResponse = match self.ctx.zhipu.search_with_options(&key, &req, &opts).await
        {
            Ok(resp) => resp,
            Err(e) => return into_tool_result(e),
        };
        if use_cache && !resp.results.is_empty() {
            self.ctx
                .cache
                .insert("zhipu", &key, &fp, CachedResponse::Search(resp.clone()))
                .await;
        }
        to_structured(&resp)
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for ZhipuTools {
    fn get_info(&self) -> ServerConfig {
        let mut info = ServerConfig::new(ServerCapabilities::builder().enable_tools().build());
        info.server_info.name = "web-search-mcp (zhipu)".into();
        info.server_info.version = env!("CARGO_PKG_VERSION").into();
        info.instructions = Some(
            "Web search via Zhipu (智谱 AI) Web Search API. API key is taken per \
             request from the Authorization: Bearer header (HTTP) or ZHIPU_API_KEY \
             (stdio)."
                .into(),
        );
        info
    }
}
