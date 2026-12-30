//! MCP tool surface for the SearXNG endpoint (`/searxng`, stdio
//! `--provider searxng`).
//!
//! Tools: `web_search` ONLY (SearXNG has no page-fetch endpoint).
//!
//! # Keyless use
//!
//! SearXNG is self-hosted metasearch and normally needs **no API key**. HTTP
//! clients MAY omit `Authorization` for `/searxng`; the handler resolves the
//! key with [`crate::tools_common::resolve_key`], and on
//! [`Error::MissingCredentials`](crate::error::Error::MissingCredentials)
//! falls back to [`ANONYMOUS_KEY`] for local rate-limiter bucketing and cache
//! fingerprinting ONLY (the adapter never sends the sentinel upstream). If a
//! client does send `Authorization: Bearer <token>` (or stdio sets
//! `SEARXNG_API_KEY`), that token is forwarded upstream as
//! `Authorization: Bearer <token>` so a SearXNG instance behind an auth proxy
//! can be used; cache and rate-limit buckets then isolate by that token.
//!
//! Handler pipeline:
//! 1. Key resolution with keyless fallback (above).
//! 2. Build `SearchRequest` and call
//!    `crate::provider::searxng::validate_request(&req)` BEFORE rate limit /
//!    cache — invalid params fail fast as a protocol error (`InvalidParam`).
//! 3. Rate limit with `self.ctx.searxng_search_limiter.acquire(&key)`.
//! 4. Cache via `self.ctx.cache` with provider name `"searxng"`
//!    (`should_use_cache`, `params_fingerprint`, `CachedResponse::Search`,
//!    only non-empty results cached).
//! 5. Call `self.ctx.searxng.search(&key, &req)` (adapter truncates to
//!    `count` locally).
//! 6. Success → `crate::tools_common::to_structured`; errors →
//!    `crate::tools_common::into_tool_result`.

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
use crate::provider::searxng::{ANONYMOUS_KEY, validate_request};
use crate::provider::{SearchProvider, SearchRequest};
use crate::tools_common::{into_tool_result, resolve_key, to_structured};

/// SearXNG web-search arguments. Field docs become the JSON schema descriptions.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct SearxngSearchArgs {
    /// Search query, 1-10000 characters. Passed through to the SearXNG
    /// instance's configured engines (operators work when those engines support
    /// them).
    pub query: String,
    /// Number of results to return, 1-50. SearXNG has no uniform count
    /// parameter, so the server fetches the default page and truncates the
    /// result list to this many items locally.
    pub count: Option<u32>,
    /// Search language code sent as SearXNG `language`, e.g. `en`, `zh-CN`,
    /// `zh-Hant` (2-10 characters). Omit to use the instance default.
    pub search_lang: Option<String>,
    /// SafeSearch level: `off` (mapped to `0`), `moderate` (`1`) or `strict`
    /// (`2`). Omit to use the instance default.
    pub safesearch: Option<String>,
    /// Zero-based page offset, 0-99. Converted to SearXNG's 1-based `pageno`
    /// (`offset + 1`). Omit for page 1.
    pub offset: Option<u32>,
    /// Use the server-side result cache for this request (when enabled on the
    /// server). `false` forces a fresh upstream search. Omit for server default.
    pub use_cache: Option<bool>,
}

/// SearXNG tool handler. Cloned per request by the stateless service factory;
/// all shared state lives in [`AppContext`].
#[derive(Clone)]
pub struct SearxngTools {
    ctx: Arc<AppContext>,
    static_key: Option<ApiKey>,
    tool_router: ToolRouter<Self>,
}

impl SearxngTools {
    pub fn new(ctx: Arc<AppContext>, static_key: Option<ApiKey>) -> Self {
        Self {
            ctx,
            static_key,
            tool_router: Self::tool_router(),
        }
    }
}

#[tool_router]
impl SearxngTools {
    /// Search the web with a self-hosted SearXNG metasearch instance. Returns
    /// structured results with `title`, `url`, `snippet`, `summary`, `site_name`
    /// (engine name or domain), `date` (`publishedDate` when the engine
    /// provides it), and empty `content` (SearXNG returns snippets, not page
    /// bodies). No API key is required.
    #[tool(name = "web_search")]
    async fn web_search(
        &self,
        Parameters(args): Parameters<SearxngSearchArgs>,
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
            search_lang: args.search_lang,
            freshness: None,
            safesearch: args.safesearch,
            offset: args.offset,
        };
        if let Err(e) = validate_request(&req) {
            return into_tool_result(e);
        }
        if let Err(e) = self.ctx.searxng_search_limiter.acquire(&key).await {
            return into_tool_result(e);
        }
        let use_cache = should_use_cache(self.ctx.cache.enabled(), req.use_cache);
        let fp = params_fingerprint(&req);
        if use_cache
            && let Some(CachedResponse::Search(resp)) =
                self.ctx.cache.get("searxng", &key, &fp).await
        {
            return to_structured(&resp);
        }
        let resp = match self.ctx.searxng.search(&key, &req).await {
            Ok(resp) => resp,
            Err(e) => return into_tool_result(e),
        };
        if use_cache && !resp.results.is_empty() {
            self.ctx
                .cache
                .insert("searxng", &key, &fp, CachedResponse::Search(resp.clone()))
                .await;
        }
        to_structured(&resp)
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for SearxngTools {
    fn get_info(&self) -> ServerConfig {
        let mut info = ServerConfig::new(ServerCapabilities::builder().enable_tools().build());
        info.server_info.name = "web-search-mcp (searxng)".into();
        info.server_info.version = env!("CARGO_PKG_VERSION").into();
        info.instructions = Some(
            "Web search via a self-hosted SearXNG metasearch instance. No API key \
             is required: HTTP clients may omit Authorization for /searxng (stdio \
             uses optional SEARXNG_API_KEY). If provided, `Authorization: Bearer \
             <token>` is forwarded to the instance (for instances behind an auth \
             proxy). The server's SEARXNG_BASE_URL must point at the SearXNG \
             instance, whose settings.yml must enable the `json` format under \
             `search.formats`."
                .into(),
        );
        info
    }
}
