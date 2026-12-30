//! MCP tool surface for the Staan endpoint (`/staan`, stdio `--provider staan`).
//!
//! Tools: `web_search` ONLY (`POST {base}/v2/search/web`; Staan `/v1/fetch` is
//! beta/allowlist-only and not implemented).
//!
//! Handler pipeline: resolve key (no keyless fallback: `Authorization: Bearer`
//! for HTTP, static `STAAN_API_KEY` for stdio; missing key is a protocol error)
//! -> build request/options and validate locally -> acquire the per-key
//! rate-limiter token (before cache) -> cache lookup/instrument using provider
//! name `"staan"` -> provider adapter call -> cache insert ONLY on non-empty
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
use crate::provider::SearchRequest;
use crate::provider::staan::{StaanSearchOptions, validate_options, validate_request};
use crate::tools_common::{into_tool_result, resolve_key, to_structured};

/// Staan web-search arguments. Field docs become the JSON schema descriptions.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct StaanSearchArgs {
    /// Search query, 1-400 characters (Unicode chars, not all whitespace).
    pub query: String,
    /// Number of results to return, 1-10. Staan returns a fixed page of 10
    /// results per call, so the server truncates the mapped list locally.
    pub count: Option<u32>,
    /// Market/locale for results: `en-us` (default), `fr-fr` or `de-de`.
    /// Staan supports English, French and German markets only (no Chinese
    /// market).
    pub market: Option<String>,
    /// Restrict results to these domains (e.g. `["docs.rs", "github.com"]`),
    /// maximum 20 entries. Each entry must be a lowercase bare domain or
    /// `domain/path` (no scheme, no `www.` prefix). Mutually exclusive with
    /// `exclude_domains`.
    pub include_domains: Option<Vec<String>>,
    /// Exclude results from these domains, maximum 20 entries. Each entry must
    /// be a lowercase bare domain or `domain/path` (no scheme, no `www.`
    /// prefix). Mutually exclusive with `include_domains`.
    pub exclude_domains: Option<Vec<String>>,
    /// SafeSearch level: `off`, `moderate` (mapped to upstream `strict`) or
    /// `strict`. Omit to use the Staan default.
    pub safesearch: Option<String>,
    /// Zero-based page number, 0-3. Each page has a fixed 10 results; sent
    /// upstream as `page * 10`. Omit for page 0.
    pub offset: Option<u32>,
    /// Use the server-side result cache for this request (when enabled on the
    /// server). `false` forces a fresh upstream search. Omit for server default.
    pub use_cache: Option<bool>,
}

/// Staan tool handler. Cloned per request by the stateless service factory;
/// all shared state lives in [`AppContext`].
#[derive(Clone)]
pub struct StaanTools {
    ctx: Arc<AppContext>,
    static_key: Option<ApiKey>,
    tool_router: ToolRouter<Self>,
}

impl StaanTools {
    pub fn new(ctx: Arc<AppContext>, static_key: Option<ApiKey>) -> Self {
        Self {
            ctx,
            static_key,
            tool_router: Self::tool_router(),
        }
    }
}

#[tool_router]
impl StaanTools {
    /// Search the web with Staan's European search index (Qwant/Ecosia stack).
    /// Returns structured results with `title`, `url`, `snippet`, `summary`,
    /// `site_name` (hostname or URL host), `site_icon` (favicon) and empty
    /// `content` (search only). Supports English (`en-us`), French (`fr-fr`)
    /// and German (`de-de`) markets, 10 results per page with a 0-based page
    /// offset 0-3.
    #[tool(name = "web_search")]
    async fn web_search(
        &self,
        Parameters(args): Parameters<StaanSearchArgs>,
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
            safesearch: args.safesearch,
            offset: args.offset,
        };
        let opts = StaanSearchOptions {
            market: args.market,
            include_domains: args.include_domains,
            exclude_domains: args.exclude_domains,
        };
        if let Err(e) = validate_request(&req).and_then(|()| validate_options(&opts)) {
            return into_tool_result(e);
        }
        if let Err(e) = self.ctx.staan_search_limiter.acquire(&key).await {
            return into_tool_result(e);
        }
        let use_cache = should_use_cache(self.ctx.cache.enabled(), req.use_cache);
        let fp = params_fingerprint(&(&req, &opts));
        if use_cache
            && let Some(CachedResponse::Search(resp)) = self.ctx.cache.get("staan", &key, &fp).await
        {
            return to_structured(&resp);
        }
        let resp = match self.ctx.staan.search_with_options(&key, &req, &opts).await {
            Ok(resp) => resp,
            Err(e) => return into_tool_result(e),
        };
        if use_cache && !resp.results.is_empty() {
            self.ctx
                .cache
                .insert("staan", &key, &fp, CachedResponse::Search(resp.clone()))
                .await;
        }
        to_structured(&resp)
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for StaanTools {
    fn get_info(&self) -> ServerConfig {
        let mut info = ServerConfig::new(ServerCapabilities::builder().enable_tools().build());
        info.server_info.name = "web-search-mcp (staan)".into();
        info.server_info.version = env!("CARGO_PKG_VERSION").into();
        info.instructions = Some(
            "Web search via Staan's European search index (Qwant/Ecosia stack). \
             API key is taken per request from the Authorization: Bearer header \
             (HTTP) or STAAN_API_KEY (stdio). Supported markets: fr-fr, en-us and \
             de-de (English, French and German only; no Chinese market). Query max \
             400 characters. Each call returns a fixed page of 10 results; use the \
             0-based page offset 0-3 to paginate. A monthly free credit allowance \
             is available (sign up at staan.ai; check your console for the exact \
             free credit allowance)."
                .into(),
        );
        info
    }
}
