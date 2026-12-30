//! MCP tool surface for the Tavily endpoint (`/tavily`, stdio `--provider tavily`).
//!
//! Tools: `web_search` (`POST {base}/search`) and `web_fetch` (`POST {base}/extract`).
//!
//! # Keyless access
//!
//! An API key is optional. Key resolution uses `Authorization: Bearer` (HTTP)
//! or the static env key `TAVILY_API_KEY` (stdio); when neither is present,
//! [`Error::MissingCredentials`] is mapped to Tavily's keyless sentinel
//! [`crate::provider::tavily::KEYLESS_KEY`] for local rate-limiter/cache
//! bucketing only. The adapter then omits `Authorization` and sends
//! `X-Tavily-Access-Mode: keyless` upstream. Anonymous requests share one
//! local rate-limit and cache bucket; keyed requests are isolated per key and
//! consume the key's account quota.
//!
//! Handler pipeline: resolve key (with keyless fallback above) -> build
//! request/options and validate locally -> acquire the per-key rate-limiter
//! token (before cache) -> cache lookup/instrument using provider name
//! `"tavily"` -> provider adapter call -> cache insert ONLY on non-empty
//! success -> structured result. Errors map through
//! `tools_common::into_tool_result` (invalid params are protocol errors;
//! upstream failures are tool-level errors). Never log keys or bodies.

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
use crate::provider::tavily::{
    KEYLESS_KEY, TavilySearchOptions, validate_options, validate_request,
};
use crate::provider::{FetchProvider, FetchRequest, SearchRequest};
use crate::tools_common::{into_tool_result, resolve_key, to_structured};

/// Tavily web-search arguments. Field docs become the JSON schema descriptions.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct TavilySearchArgs {
    /// Search query, 1-10000 characters. Keep it under ~400 characters for
    /// best results.
    pub query: String,
    /// Number of results to return, 1-20 (Tavily default 10). Maximum is 20.
    pub count: Option<u32>,
    /// Also return the full cleaned page content (Markdown) in each result's
    /// `content` field (large).
    #[serde(default)]
    pub need_content: bool,
    /// Controls latency vs. relevance and cost: `basic` (default, 1 credit),
    /// `fast` (1 credit), `ultra-fast` (1 credit), or `advanced` (2 credits,
    /// deeper crawling).
    pub search_depth: Option<String>,
    /// Search category: `general` (default), `news` (adds `published_date`),
    /// or `finance`.
    pub topic: Option<String>,
    /// Only include results published within this range of now: `day`, `week`,
    /// `month` or `year` (shorthands `d`, `w`, `m`, `y` also accepted).
    pub time_range: Option<String>,
    /// Restrict results to these domains (e.g. `["docs.rs", "github.com"]`),
    /// maximum 300 entries.
    pub include_domains: Option<Vec<String>>,
    /// Exclude results from these domains, maximum 150 entries.
    pub exclude_domains: Option<Vec<String>>,
    /// Use the server-side result cache for this request (when enabled on the
    /// server). `false` forces a fresh upstream search. Omit for server default.
    pub use_cache: Option<bool>,
}

/// Tavily web-fetch (extract) arguments. Field docs become the JSON schema
/// descriptions.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct TavilyFetchArgs {
    /// HTTP/HTTPS URL of the page to extract (no username/password in the URL).
    pub url: String,
    /// Use the server-side result cache for this request (when enabled).
    pub use_cache: Option<bool>,
}

/// Tavily tool handler. Cloned per request by the stateless service factory;
/// all shared state lives in [`AppContext`].
#[derive(Clone)]
pub struct TavilyTools {
    ctx: Arc<AppContext>,
    static_key: Option<ApiKey>,
    tool_router: ToolRouter<Self>,
}

impl TavilyTools {
    pub fn new(ctx: Arc<AppContext>, static_key: Option<ApiKey>) -> Self {
        Self {
            ctx,
            static_key,
            tool_router: Self::tool_router(),
        }
    }
}

#[tool_router]
impl TavilyTools {
    /// Search the web with Tavily. Returns structured results with `title`,
    /// `url`, `snippet` (short query-relevant excerpt), `summary` (excerpt for
    /// reading; falls back to raw content when the excerpt is empty),
    /// `site_name`, `site_icon` and `date`. Set `need_content` to also receive
    /// the full cleaned page content (Markdown) in `content`. API key is
    /// optional: without one the request uses Tavily's rate-limited keyless
    /// mode (omits `Authorization` and sends `X-Tavily-Access-Mode: keyless`).
    #[tool(name = "web_search")]
    async fn web_search(
        &self,
        Parameters(args): Parameters<TavilySearchArgs>,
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
            country: None,
            search_lang: None,
            freshness: None,
            safesearch: None,
            offset: None,
        };
        let opts = TavilySearchOptions {
            search_depth: args.search_depth,
            topic: args.topic,
            time_range: args.time_range,
            include_domains: args.include_domains,
            exclude_domains: args.exclude_domains,
        };
        if let Err(e) = validate_request(&req).and_then(|()| validate_options(&opts)) {
            return into_tool_result(e);
        }
        if let Err(e) = self.ctx.tavily_search_limiter.acquire(&key).await {
            return into_tool_result(e);
        }
        let use_cache = should_use_cache(self.ctx.cache.enabled(), req.use_cache);
        let fp = params_fingerprint(&(&req, &opts));
        if use_cache
            && let Some(CachedResponse::Search(resp)) =
                self.ctx.cache.get("tavily", &key, &fp).await
        {
            return to_structured(&resp);
        }
        let resp = match self.ctx.tavily.search_with_options(&key, &req, &opts).await {
            Ok(resp) => resp,
            Err(e) => return into_tool_result(e),
        };
        if use_cache && !resp.results.is_empty() {
            self.ctx
                .cache
                .insert("tavily", &key, &fp, CachedResponse::Search(resp.clone()))
                .await;
        }
        to_structured(&resp)
    }

    /// Fetch (extract) a web page with Tavily and return its title and cleaned
    /// body content as Markdown. API key is optional: without one the request
    /// uses Tavily's rate-limited keyless mode.
    #[tool(name = "web_fetch")]
    async fn web_fetch(
        &self,
        Parameters(args): Parameters<TavilyFetchArgs>,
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
        if let Err(e) = self.ctx.tavily_fetch_limiter.acquire(&key).await {
            return into_tool_result(e);
        }
        let use_cache = should_use_cache(self.ctx.cache.enabled(), req.use_cache);
        let fp = params_fingerprint(&req);
        if use_cache
            && let Some(CachedResponse::Fetch(resp)) = self.ctx.cache.get("tavily", &key, &fp).await
        {
            return to_structured(&resp);
        }
        let resp = match self.ctx.tavily.fetch(&key, &req).await {
            Ok(resp) => resp,
            Err(e) => return into_tool_result(e),
        };
        if use_cache && !resp.content.is_empty() {
            self.ctx
                .cache
                .insert("tavily", &key, &fp, CachedResponse::Fetch(resp.clone()))
                .await;
        }
        to_structured(&resp)
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for TavilyTools {
    fn get_info(&self) -> ServerConfig {
        let mut info = ServerConfig::new(ServerCapabilities::builder().enable_tools().build());
        info.server_info.name = "web-search-mcp (tavily)".into();
        info.server_info.version = env!("CARGO_PKG_VERSION").into();
        info.instructions = Some(
            "Web search and page extraction via Tavily. API key is optional: keyed \
             requests take it per request from the Authorization: Bearer header (HTTP) \
             or TAVILY_API_KEY (stdio) and use that account's quota; requests without a \
             key use Tavily's official keyless mode (rate-limited per server egress IP). \
             Anonymous requests share one local rate-limit/cache bucket, while keyed \
             requests are isolated per key."
                .into(),
        );
        info
    }
}
