//! MCP tool surface for the Kagi endpoint (`/kagi`, stdio `--provider kagi`).
//!
//! Tools: `web_search` (Kagi Search API v1) and `web_fetch` (Kagi Extract API
//! v1, returns page Markdown).
//!
//! Handler pipeline:
//! 1. Resolve the key via `tools_common::resolve_key` (HTTP `Authorization:
//!    Bearer`, stdio `KAGI_API_KEY`).
//! 2. Build the unified request + Kagi options, then validate locally BEFORE
//!    rate limit / cache / HTTP.
//! 3. Acquire `ctx.kagi_search_limiter` / `ctx.kagi_fetch_limiter`.
//! 4. Cache lookup with provider name `"kagi"` and a fingerprint covering the
//!    unified request AND Kagi-specific options.
//! 5. Call the adapter, then insert into cache only successful, non-empty
//!    responses.
//! 6. Success -> `to_structured`; failure -> `into_tool_result`. Never log keys
//!    or request bodies.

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
use crate::provider::kagi::{KagiSearchOptions, KagiWorkflow, validate_options, validate_request};
use crate::provider::{FetchProvider, FetchRequest, SearchRequest};
use crate::tools_common::{into_tool_result, resolve_key, to_structured};

/// Kagi result vertical (`workflow`).
#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum KagiWorkflowArg {
    /// Web results (default).
    Search,
    Images,
    Videos,
    News,
    Podcasts,
}

impl From<KagiWorkflowArg> for KagiWorkflow {
    fn from(value: KagiWorkflowArg) -> Self {
        match value {
            KagiWorkflowArg::Search => Self::Search,
            KagiWorkflowArg::Images => Self::Images,
            KagiWorkflowArg::Videos => Self::Videos,
            KagiWorkflowArg::News => Self::News,
            KagiWorkflowArg::Podcasts => Self::Podcasts,
        }
    }
}

/// Kagi web-search arguments. Field docs become the JSON schema descriptions.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct KagiSearchArgs {
    /// Search query, 1-10000 characters and not blank. Kagi search operators
    /// such as `site:example.com` or `"exact phrase"` are passed through.
    pub query: String,
    /// Maximum number of results to return, 1-1024 (Kagi default: as many as
    /// available in a single pass). Kagi's maximum is 1024.
    pub count: Option<u32>,
    /// 2-letter ISO 3166-1 alpha-2 country code (e.g. `US`, `CN`, `GB`;
    /// case-insensitive, sent uppercase as `filters.region`).
    pub country: Option<String>,
    /// Search language code, e.g. `en`, `zh-hans` (2-8 characters). Accepted
    /// for compatibility; Kagi v1 has no language parameter and ignores it.
    pub search_lang: Option<String>,
    /// Results published/updated within: `pd` (past day), `pw` (past week),
    /// `pm` (past month), `py` (past year), or an explicit date range
    /// `YYYY-MM-DDtoYYYY-MM-DD`. Mapped to Kagi `filters.after`/`before`.
    pub freshness: Option<String>,
    /// Safe search: `off`, `moderate` (default) or `strict`. Mapped to Kagi
    /// `filters.safe_search` (`off` -> false, others -> true).
    pub safesearch: Option<String>,
    /// Zero-based page index 0-9 (Kagi `page` = offset + 1, 1-10).
    pub offset: Option<u32>,
    /// Result vertical: `search` (web, default), `news`, `images`, `videos`
    /// or `podcasts`.
    pub workflow: Option<KagiWorkflowArg>,
    /// Collection timeout in seconds, 0.5-4 (omit for Kagi's default).
    pub timeout: Option<f64>,
    /// Optional Kagi Lens identifier or shareable lens ID / URL to apply.
    pub lens_id: Option<String>,
    /// Use the server-side result cache for this request (when enabled on the
    /// server). `false` forces a fresh upstream search. Omit for server default.
    pub use_cache: Option<bool>,
}

/// Kagi page-extraction arguments.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct KagiFetchArgs {
    /// HTTPS URL of the page to extract as Markdown (no credentials in the
    /// URL; Kagi Extract requires the HTTPS scheme).
    pub url: String,
    /// Use the server-side result cache for this request (when enabled).
    pub use_cache: Option<bool>,
}

/// Cache fingerprint covering both the unified request and Kagi options.
#[derive(serde::Serialize)]
struct SearchFingerprint<'a> {
    request: &'a SearchRequest,
    options: &'a KagiSearchOptions,
}

/// Kagi tool handler. Cloned per request by the stateless service factory;
/// all shared state lives in [`AppContext`].
#[derive(Clone)]
pub struct KagiTools {
    ctx: Arc<AppContext>,
    static_key: Option<ApiKey>,
    tool_router: ToolRouter<Self>,
}

impl KagiTools {
    pub fn new(ctx: Arc<AppContext>, static_key: Option<ApiKey>) -> Self {
        Self {
            ctx,
            static_key,
            tool_router: Self::tool_router(),
        }
    }
}

#[tool_router]
impl KagiTools {
    /// Search the web with Kagi. Returns structured results with `title`,
    /// `url`, `snippet` (short excerpt), `summary` (same excerpt — Kagi v1 has
    /// no separate long summary), `site_name`, `date`; `content` is empty and
    /// `site_icon`, `rerank_score`, `authority` are null.
    #[tool(name = "web_search")]
    async fn web_search(
        &self,
        Parameters(args): Parameters<KagiSearchArgs>,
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
        let opts = KagiSearchOptions {
            workflow: args.workflow.map(Into::into),
            timeout: args.timeout,
            lens_id: args.lens_id,
        };
        if let Err(e) = validate_request(&req).and_then(|()| validate_options(&opts)) {
            return into_tool_result(e);
        }
        if let Err(e) = self.ctx.kagi_search_limiter.acquire(&key).await {
            return into_tool_result(e);
        }
        let use_cache = should_use_cache(self.ctx.cache.enabled(), req.use_cache);
        let fp = params_fingerprint(&SearchFingerprint {
            request: &req,
            options: &opts,
        });
        if use_cache
            && let Some(CachedResponse::Search(resp)) = self.ctx.cache.get("kagi", &key, &fp).await
        {
            return to_structured(&resp);
        }
        let resp = match self.ctx.kagi.search_with_options(&key, &req, &opts).await {
            Ok(resp) => resp,
            Err(e) => return into_tool_result(e),
        };
        if use_cache && !resp.results.is_empty() {
            self.ctx
                .cache
                .insert("kagi", &key, &fp, CachedResponse::Search(resp.clone()))
                .await;
        }
        to_structured(&resp)
    }

    /// Extract a web page with Kagi Extract and return its title and body as
    /// Markdown.
    #[tool(name = "web_fetch")]
    async fn web_fetch(
        &self,
        Parameters(args): Parameters<KagiFetchArgs>,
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
        if let Err(e) = self.ctx.kagi_fetch_limiter.acquire(&key).await {
            return into_tool_result(e);
        }
        let use_cache = should_use_cache(self.ctx.cache.enabled(), req.use_cache);
        let fp = params_fingerprint(&req);
        if use_cache
            && let Some(CachedResponse::Fetch(resp)) = self.ctx.cache.get("kagi", &key, &fp).await
        {
            return to_structured(&resp);
        }
        let resp = match self.ctx.kagi.fetch(&key, &req).await {
            Ok(resp) => resp,
            Err(e) => return into_tool_result(e),
        };
        if use_cache && !resp.content.is_empty() {
            self.ctx
                .cache
                .insert("kagi", &key, &fp, CachedResponse::Fetch(resp.clone()))
                .await;
        }
        to_structured(&resp)
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for KagiTools {
    fn get_info(&self) -> ServerConfig {
        let mut info = ServerConfig::new(ServerCapabilities::builder().enable_tools().build());
        info.server_info.name = "web-search-mcp (kagi)".into();
        info.server_info.version = env!("CARGO_PKG_VERSION").into();
        info.instructions = Some(
            "Web search & page extraction (Markdown) via Kagi Search/Extract v1. \
             API key is taken per request from the Authorization: Bearer header \
             (HTTP) or KAGI_API_KEY (stdio)."
                .into(),
        );
        info
    }
}
