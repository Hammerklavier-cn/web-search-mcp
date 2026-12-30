//! MCP tool surface for the Bocha endpoint (`/bocha`, stdio `--provider bocha`).
//!
//! Tools: `web_search` ONLY (Bocha has no public web-fetch endpoint).
//!
//! Pipeline: resolve key → build request/options → local validation → local
//! per-key rate limit → result cache → Bocha adapter → structured result.
//! Invalid params fail fast as protocol errors; upstream failures are tool-level
//! errors.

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
use crate::provider::bocha::{BochaSearchOptions, validate_options, validate_request};
use crate::tools_common::{into_tool_result, resolve_key, to_structured};

/// Bocha web-search arguments. Field docs become the JSON schema descriptions.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct BochaSearchArgs {
    /// Search query, 1-10000 characters and not all whitespace.
    pub query: String,
    /// Number of results to return, 1-50 (Bocha default 10). The actual count
    /// returned may be lower than requested.
    pub count: Option<u32>,
    /// Time range filter: `noLimit` (default), `oneDay`, `oneWeek`, `oneMonth`,
    /// `oneYear`, a single date `YYYY-MM-DD`, or a date range
    /// `YYYY-MM-DD..YYYY-MM-DD`.
    pub freshness: Option<String>,
    /// Request Bocha's long LLM-friendly text summary for each result
    /// (`summary`). Defaults to `true`; set `false` to omit summaries.
    pub summary: Option<bool>,
    /// Restrict the search to these domains (`include`). Multiple domains are
    /// separated by `|` or `,`, at most 100 entries (e.g. `qq.com,m.163.com`).
    pub include: Option<String>,
    /// Exclude these domains from the search (`exclude`). Same format as
    /// `include`: `|` or `,` separated, at most 100 entries.
    pub exclude: Option<String>,
    /// Use the server-side result cache for this request (when enabled on the
    /// server). `false` forces a fresh upstream search. Omit for server default.
    pub use_cache: Option<bool>,
}

/// Bocha tool handler. Cloned per request by the stateless service factory;
/// all shared state lives in [`AppContext`].
#[derive(Clone)]
pub struct BochaTools {
    ctx: Arc<AppContext>,
    static_key: Option<ApiKey>,
    tool_router: ToolRouter<Self>,
}

impl BochaTools {
    pub fn new(ctx: Arc<AppContext>, static_key: Option<ApiKey>) -> Self {
        Self {
            ctx,
            static_key,
            tool_router: Self::tool_router(),
        }
    }
}

#[tool_router]
impl BochaTools {
    /// Search the web with Bocha AI Search (博查). Returns structured results
    /// with `title`, `url`, `snippet` (short description), `summary` (long
    /// LLM-friendly summary when available, falling back to `snippet`),
    /// `site_name`, `site_icon` and `date`. Bocha returns no full page body
    /// (`content` is always empty).
    #[tool(name = "web_search")]
    async fn web_search(
        &self,
        Parameters(args): Parameters<BochaSearchArgs>,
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
            freshness: args.freshness,
            safesearch: None,
            offset: None,
        };
        let opts = BochaSearchOptions {
            summary: Some(args.summary.unwrap_or(true)),
            include: args.include,
            exclude: args.exclude,
        };
        if let Err(e) = validate_request(&req).and_then(|()| validate_options(&opts)) {
            return into_tool_result(e);
        }
        if let Err(e) = self.ctx.bocha_search_limiter.acquire(&key).await {
            return into_tool_result(e);
        }
        let use_cache = should_use_cache(self.ctx.cache.enabled(), req.use_cache);
        let fp = params_fingerprint(&(&req, &opts));
        if use_cache
            && let Some(CachedResponse::Search(resp)) = self.ctx.cache.get("bocha", &key, &fp).await
        {
            return to_structured(&resp);
        }
        let resp = match self.ctx.bocha.search_with_options(&key, &req, &opts).await {
            Ok(resp) => resp,
            Err(e) => return into_tool_result(e),
        };
        if use_cache && !resp.results.is_empty() {
            self.ctx
                .cache
                .insert("bocha", &key, &fp, CachedResponse::Search(resp.clone()))
                .await;
        }
        to_structured(&resp)
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for BochaTools {
    fn get_info(&self) -> ServerConfig {
        let mut info = ServerConfig::new(ServerCapabilities::builder().enable_tools().build());
        info.server_info.name = "web-search-mcp (bocha)".into();
        info.server_info.version = env!("CARGO_PKG_VERSION").into();
        info.instructions = Some(
            "Web search via Bocha AI Search (博查). API key is taken per request from the \
             Authorization: Bearer header (HTTP) or BOCHA_API_KEY (stdio)."
                .into(),
        );
        info
    }
}
