//! MCP tool surface for the Wikipedia endpoint (`/wikipedia`, stdio
//! `--provider wikipedia`).
//!
//! Tools: `web_search` ONLY (official MediaWiki REST search returns
//! encyclopedia entries; no page-fetch endpoint is exposed).
//!
//! # Keyless use
//!
//! Wikipedia's MediaWiki REST API needs **no API key**. HTTP clients MAY omit
//! `Authorization` for `/wikipedia`; the handler resolves the key and falls
//! back to [`ANONYMOUS_KEY`] for local rate-limiter bucketing and cache
//! fingerprinting ONLY. The adapter never forwards any key or `Authorization`
//! header upstream.
//!
//! Handler pipeline:
//! 1. Key resolution with keyless fallback.
//! 2. Build `SearchRequest` + [`WikipediaSearchOptions`] with the effective
//!    language (`args.lang`, else `WIKIPEDIA_LANG`), then validate locally
//!    BEFORE rate limit / cache.
//! 3. Rate limit with `self.ctx.wikipedia_search_limiter.acquire(&key)`.
//! 4. Cache via `self.ctx.cache` with provider name `"wikipedia"` and the
//!    `(&req, &opts)` fingerprint (so different `lang` values are isolated).
//! 5. Call `self.ctx.wikipedia.search_with_options(&key, &req, &opts)`.
//! 6. Success → `to_structured`; errors → `into_tool_result`.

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
use crate::provider::SearchRequest;
use crate::provider::wikipedia::{ANONYMOUS_KEY, WikipediaSearchOptions, validate_request};
use crate::tools_common::{into_tool_result, resolve_key, to_structured};

/// Wikipedia web-search arguments. Field docs become the JSON schema descriptions.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct WikipediaSearchArgs {
    /// Search query, 1-300 characters (not blank). Wikipedia encyclopedia
    /// entries are matched; this is not a general open-web search.
    pub query: String,
    /// Number of results to return, 1-50 (default 10).
    pub count: Option<u32>,
    /// Wikipedia language code, e.g. `en`, `zh`, `simple`, `zh-yue` (2-12
    /// lowercase letters or dashes). Overrides the server's `WIKIPEDIA_LANG`.
    pub lang: Option<String>,
    /// Result offset. MediaWiki REST search has no pagination offset; only `0`
    /// or omitted is supported.
    pub offset: Option<u32>,
    /// Use the server-side result cache for this request (when enabled on the
    /// server). `false` forces a fresh upstream search. Omit for server default.
    pub use_cache: Option<bool>,
}

/// Wikipedia tool handler. Cloned per request by the stateless service factory;
/// all shared state lives in [`AppContext`].
#[derive(Clone)]
pub struct WikipediaTools {
    ctx: Arc<AppContext>,
    static_key: Option<ApiKey>,
    tool_router: ToolRouter<Self>,
}

impl WikipediaTools {
    pub fn new(ctx: Arc<AppContext>, static_key: Option<ApiKey>) -> Self {
        Self {
            ctx,
            static_key,
            tool_router: Self::tool_router(),
        }
    }
}

#[tool_router]
impl WikipediaTools {
    /// Search Wikipedia via the official MediaWiki REST API. Returns structured
    /// encyclopedia entries with `title`, `url` (article link), `snippet`
    /// (HTML tags stripped from the search excerpt), `summary` (description +
    /// snippet), empty `content`, and `site_name` `"Wikipedia"`. No API key is
    /// required. Use `lang` to select a Wikipedia language edition.
    #[tool(name = "web_search")]
    async fn web_search(
        &self,
        Parameters(args): Parameters<WikipediaSearchArgs>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let key = match resolve_key(&self.static_key, &ctx) {
            Ok(k) => k,
            Err(Error::MissingCredentials) => ApiKey::new(ANONYMOUS_KEY),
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
            offset: args.offset,
        };
        let lang = args
            .lang
            .unwrap_or_else(|| self.ctx.cfg.wikipedia_lang.clone());
        let opts = WikipediaSearchOptions { lang: Some(lang) };
        if let Err(e) = validate_request(&req, &opts) {
            return into_tool_result(e);
        }
        if let Err(e) = self.ctx.wikipedia_search_limiter.acquire(&key).await {
            return into_tool_result(e);
        }
        let use_cache = should_use_cache(self.ctx.cache.enabled(), req.use_cache);
        let fp = params_fingerprint(&(&req, &opts));
        if use_cache
            && let Some(CachedResponse::Search(resp)) =
                self.ctx.cache.get("wikipedia", &key, &fp).await
        {
            return to_structured(&resp);
        }
        let resp = match self
            .ctx
            .wikipedia
            .search_with_options(&key, &req, &opts)
            .await
        {
            Ok(resp) => resp,
            Err(e) => return into_tool_result(e),
        };
        if use_cache && !resp.results.is_empty() {
            self.ctx
                .cache
                .insert("wikipedia", &key, &fp, CachedResponse::Search(resp.clone()))
                .await;
        }
        to_structured(&resp)
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for WikipediaTools {
    fn get_info(&self) -> ServerConfig {
        let mut info = ServerConfig::new(ServerCapabilities::builder().enable_tools().build());
        info.server_info.name = "web-search-mcp (wikipedia)".into();
        info.server_info.version = env!("CARGO_PKG_VERSION").into();
        info.instructions = Some(
            "Keyless Wikipedia encyclopedia search via the official MediaWiki REST API. \
             No API key is required (HTTP clients may omit Authorization for /wikipedia). \
             Use the `lang` parameter to choose a Wikipedia language edition (e.g. `en`, \
             `zh`, `simple`); the default is configurable via WIKIPEDIA_LANG. Returns \
             encyclopedic entries only, not general open-web search results; snippets \
             are stripped of HTML tags."
                .into(),
        );
        info
    }
}
