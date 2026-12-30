//! MCP tool surface for the Exa endpoint (`/exa`, stdio `--provider exa`).
//!
//! Tools: `web_search` and `web_fetch` (Exa implements both `SearchProvider`
//! and `FetchProvider`).
//!
//! Handler contract:
//! 1. Resolve the key via `tools_common::resolve_key`: HTTP reads
//!    `Authorization: Bearer <key>` from the client; the provider converts it
//!    to Exa's `x-api-key` header. stdio uses `EXA_API_KEY`.
//! 2. Map args to the unified request + [`ExaSearchOptions`] and validate
//!    locally (`provider::exa::validate_request_with_options` /
//!    `validate_fetch_request`) BEFORE rate limit / cache / HTTP.
//! 3. Acquire a token from `ctx.exa_search_limiter` / `ctx.exa_fetch_limiter`.
//! 4. Cache under provider name `"exa"`. Search fingerprint includes both the
//!    unified request and the Exa options (`params_fingerprint(&(&req, &opts))`)
//!    so different `type`/`category`/domain/content options never collide.
//!    Only successful non-empty results are cached.
//! 5. Call the provider; errors go through `into_tool_result` (invalid params
//!    and missing key are protocol errors; upstream failures are tool-level
//!    errors). Success → `to_structured`.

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
use crate::provider::exa::{self, ExaSearchOptions};
use crate::provider::{FetchProvider, FetchRequest, SearchRequest};
use crate::tools_common::{into_tool_result, resolve_key, to_structured};

/// Exa web-search arguments. Field docs become the JSON schema descriptions.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct ExaSearchArgs {
    /// Search query in natural language (keywords also work), 1-10000
    /// characters. Exa understands full questions and intent.
    pub query: String,
    /// Number of results to return, 1-100 (Exa default 10). Search has no
    /// pagination; run narrower searches to get more results.
    pub count: Option<u32>,
    /// Exa search mode: `auto` (default, balanced quality/speed), `lite`
    /// (low-cost, low-latency; does not support `summary`), `deep-lite`,
    /// `deep`, or legacy `instant` / `fast` / `deep-reasoning`.
    pub search_type: Option<String>,
    /// Legacy page category filter: `company`, `publication`, `news`,
    /// `personal site`, `financial report` or `people`.
    pub category: Option<String>,
    /// Only return results from these domains or path prefixes, e.g.
    /// `["example.com", "example.com/docs", "*.example.com"]` (max 1200).
    pub include_domains: Option<Vec<String>>,
    /// Exclude results from these domains or path prefixes (max 1200).
    pub exclude_domains: Option<Vec<String>>,
    /// Only include results published at/after this ISO 8601 date or date-time
    /// (e.g. `2025-01-01` or `2025-01-01T00:00:00Z`).
    pub start_published_date: Option<String>,
    /// Only include results published at/before this ISO 8601 date or
    /// date-time.
    pub end_published_date: Option<String>,
    /// Two-letter ISO 3166-1 country code (e.g. `US`) used to localize results
    /// via Exa `userLocation`.
    pub country: Option<String>,
    /// Request query-relevant highlight excerpts (default true). Highlights
    /// populate `snippet` and `summary`.
    pub highlights: Option<bool>,
    /// Maximum characters of highlight text per result, 1-1000000 (only with
    /// highlights enabled).
    pub highlights_max_characters: Option<u32>,
    /// Also return full page text in each result's `content` field (large).
    #[serde(default)]
    pub need_content: bool,
    /// Maximum characters of full page text per result when `need_content` is
    /// true, 1-1000000 (default 20000).
    pub text_max_characters: Option<u32>,
    /// Generate an LLM summary for each result (extra cost at Exa; not
    /// supported with `search_type: "lite"`).
    pub summary: Option<bool>,
    /// Custom query guiding the generated summary; implies summary is enabled.
    pub summary_query: Option<String>,
    /// Use the server-side result cache for this request (when enabled on the
    /// server). `false` forces a fresh upstream search. Omit for server default.
    pub use_cache: Option<bool>,
}

/// Exa web-fetch arguments. Field docs become the JSON schema descriptions.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct ExaFetchArgs {
    /// HTTP/HTTPS URL of the page to fetch (max 2048 characters, no
    /// credentials in the URL).
    pub url: String,
    /// Use the server-side result cache for this request (when enabled on the
    /// server). `false` forces a fresh upstream fetch. Omit for server default.
    pub use_cache: Option<bool>,
}

/// Exa tool handler. Cloned per request by the stateless service factory; all
/// shared state lives in [`AppContext`].
#[derive(Clone)]
pub struct ExaTools {
    ctx: Arc<AppContext>,
    static_key: Option<ApiKey>,
    tool_router: ToolRouter<Self>,
}

impl ExaTools {
    pub fn new(ctx: Arc<AppContext>, static_key: Option<ApiKey>) -> Self {
        Self {
            ctx,
            static_key,
            tool_router: Self::tool_router(),
        }
    }
}

#[tool_router]
impl ExaTools {
    /// Search the web with Exa semantic search. Returns structured results
    /// with `title`, `url`, `snippet` (highlight excerpts), `summary`
    /// (LLM summary when requested, else highlights + text excerpt — best for
    /// reading), optional full `content` when `need_content` is true,
    /// `site_name` (author or domain), `site_icon` (favicon) and `date`.
    #[tool(name = "web_search")]
    async fn web_search(
        &self,
        Parameters(args): Parameters<ExaSearchArgs>,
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
            search_lang: None,
            freshness: None,
            safesearch: None,
            offset: None,
        };
        let opts = ExaSearchOptions {
            search_type: args.search_type,
            category: args.category,
            include_domains: args.include_domains,
            exclude_domains: args.exclude_domains,
            start_published_date: args.start_published_date,
            end_published_date: args.end_published_date,
            highlights: args.highlights,
            highlights_max_characters: args.highlights_max_characters,
            text_max_characters: args.text_max_characters,
            summary: args.summary,
            summary_query: args.summary_query,
        };
        if let Err(e) = exa::validate_request_with_options(&req, &opts) {
            return into_tool_result(e);
        }
        if let Err(e) = self.ctx.exa_search_limiter.acquire(&key).await {
            return into_tool_result(e);
        }
        let use_cache = should_use_cache(self.ctx.cache.enabled(), req.use_cache);
        let fp = params_fingerprint(&(&req, &opts));
        if use_cache
            && let Some(CachedResponse::Search(resp)) = self.ctx.cache.get("exa", &key, &fp).await
        {
            return to_structured(&resp);
        }
        let resp = match self.ctx.exa.search_with_options(&key, &req, &opts).await {
            Ok(resp) => resp,
            Err(e) => return into_tool_result(e),
        };
        if use_cache && !resp.results.is_empty() {
            self.ctx
                .cache
                .insert("exa", &key, &fp, CachedResponse::Search(resp.clone()))
                .await;
        }
        to_structured(&resp)
    }

    /// Fetch a web page with Exa Contents and return its title and clean page
    /// text in `content`.
    #[tool(name = "web_fetch")]
    async fn web_fetch(
        &self,
        Parameters(args): Parameters<ExaFetchArgs>,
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
        if let Err(e) = exa::validate_fetch_request(&req) {
            return into_tool_result(e);
        }
        if let Err(e) = self.ctx.exa_fetch_limiter.acquire(&key).await {
            return into_tool_result(e);
        }
        let use_cache = should_use_cache(self.ctx.cache.enabled(), req.use_cache);
        let fp = params_fingerprint(&req);
        if use_cache
            && let Some(CachedResponse::Fetch(resp)) = self.ctx.cache.get("exa", &key, &fp).await
        {
            return to_structured(&resp);
        }
        let resp = match self.ctx.exa.fetch(&key, &req).await {
            Ok(resp) => resp,
            Err(e) => return into_tool_result(e),
        };
        if use_cache && !resp.content.is_empty() {
            self.ctx
                .cache
                .insert("exa", &key, &fp, CachedResponse::Fetch(resp.clone()))
                .await;
        }
        to_structured(&resp)
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for ExaTools {
    fn get_info(&self) -> ServerConfig {
        let mut info = ServerConfig::new(ServerCapabilities::builder().enable_tools().build());
        info.server_info.name = "web-search-mcp (exa)".into();
        info.server_info.version = env!("CARGO_PKG_VERSION").into();
        info.instructions = Some(
            "Web search & fetch via Exa. API key is taken per request from the \
             Authorization: Bearer header (HTTP; forwarded to Exa as x-api-key) or \
             EXA_API_KEY (stdio)."
                .into(),
        );
        info
    }
}
