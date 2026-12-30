//! MCP tool surface for the Marginalia endpoint (`/marginalia`, stdio
//! `--provider marginalia`).
//!
//! Tools: `web_search` ONLY (Marginalia has no page-fetch endpoint).
//!
//! # Keyless use
//!
//! Marginalia accepts the literal `API-Key: public` header (shared global QPM
//! quota). HTTP clients MAY omit `Authorization` for `/marginalia`; the handler
//! resolves the key with [`crate::tools_common::resolve_key`], and on
//! [`Error::MissingCredentials`](crate::error::Error::MissingCredentials) falls
//! back to [`ANONYMOUS_KEY`] for local rate-limiter bucketing and cache
//! fingerprinting ONLY (the adapter sends `API-Key: public` upstream, never the
//! sentinel). If a client sends `Authorization: Bearer <key>` (or stdio sets
//! `MARGINALIA_API_KEY`), that key is forwarded upstream as `API-Key: <key>`;
//! cache and rate-limit buckets then isolate by that key.
//!
//! # License
//!
//! Results from `public` / free keys are licensed CC-BY-NC-SA 4.0
//! (non-commercial use only, attribution and share-alike required); commercial
//! use requires a commercial key.
//!
//! Handler pipeline:
//! 1. Key resolution with keyless fallback (above).
//! 2. Build `SearchRequest` + [`MarginaliaSearchOptions`] and call
//!    `validate_request` / `validate_options` BEFORE rate limit / cache —
//!    invalid params fail fast as a protocol error (`InvalidParam`).
//! 3. Rate limit with `self.ctx.marginalia_search_limiter.acquire(&key)`.
//! 4. Cache via `self.ctx.cache` with provider name `"marginalia"`
//!    (`should_use_cache`, `params_fingerprint`, `CachedResponse::Search`,
//!    only non-empty results cached).
//! 5. Call `self.ctx.marginalia.search_with_options(&key, &req, &opts)`.
//! 6. Success -> `crate::tools_common::to_structured`; errors ->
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
use crate::provider::SearchRequest;
use crate::provider::marginalia::{
    ANONYMOUS_KEY, MarginaliaSearchOptions, validate_options, validate_request,
};
use crate::tools_common::{into_tool_result, resolve_key, to_structured};

/// Marginalia web-search arguments. Field docs become the JSON schema
/// descriptions.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct MarginaliaSearchArgs {
    /// Search query, 1-1000 characters. Searches Marginalia's independent
    /// non-commercial / small-web index (blogs, personal sites, plain HTML docs
    /// — not a general web index replacement).
    pub query: String,
    /// Number of results to return, 1-50 (upstream default when omitted).
    pub count: Option<u32>,
    /// Zero-based page offset, 0-99. Converted to Marginalia's 1-based `page`
    /// (`offset + 1`). Omit for page 1.
    pub offset: Option<u32>,
    /// SafeSearch level: `off` (sent as `nsfw=0`) or `moderate` / `strict`
    /// (sent as `nsfw=1`). Note: upstream `nsfw=1` is an experimental reduction
    /// of extreme results, not strict safe search. Omit to use upstream default.
    pub safesearch: Option<String>,
    /// Maximum results per domain (upstream `dc`), 1-100. Omit to use upstream
    /// default.
    pub max_per_domain: Option<u32>,
    /// Use the server-side result cache for this request (when enabled on the
    /// server). `false` forces a fresh upstream search. Omit for server default.
    pub use_cache: Option<bool>,
}

/// Marginalia tool handler. Cloned per request by the stateless service factory;
/// all shared state lives in [`AppContext`].
#[derive(Clone)]
pub struct MarginaliaTools {
    ctx: Arc<AppContext>,
    static_key: Option<ApiKey>,
    tool_router: ToolRouter<Self>,
}

impl MarginaliaTools {
    pub fn new(ctx: Arc<AppContext>, static_key: Option<ApiKey>) -> Self {
        Self {
            ctx,
            static_key,
            tool_router: Self::tool_router(),
        }
    }
}

#[tool_router]
impl MarginaliaTools {
    /// Search Marginalia's independent non-commercial / small-web index (blogs,
    /// personal sites, plain HTML docs — not a general web index replacement).
    /// Returns structured results with `title`, `url`, `snippet` / `summary`
    /// (from `description`) and `site_name` (URL host); `content` is always
    /// empty. Results from `public` / free keys are licensed CC-BY-NC-SA 4.0
    /// (non-commercial use only, attribution and share-alike required);
    /// commercial use requires a commercial key. Keyless HTTP calls omit
    /// `Authorization` and use the shared `API-Key: public` with a global QPM
    /// quota; a personal key via `Authorization: Bearer` / `MARGINALIA_API_KEY`
    /// is sent upstream as `API-Key`.
    #[tool(name = "web_search")]
    async fn web_search(
        &self,
        Parameters(args): Parameters<MarginaliaSearchArgs>,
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
            safesearch: args.safesearch,
            offset: args.offset,
        };
        let opts = MarginaliaSearchOptions {
            max_per_domain: args.max_per_domain,
        };
        if let Err(e) = validate_request(&req).and_then(|()| validate_options(&opts)) {
            return into_tool_result(e);
        }
        if let Err(e) = self.ctx.marginalia_search_limiter.acquire(&key).await {
            return into_tool_result(e);
        }
        let use_cache = should_use_cache(self.ctx.cache.enabled(), req.use_cache);
        let fp = params_fingerprint(&(&req, &opts));
        if use_cache
            && let Some(CachedResponse::Search(resp)) =
                self.ctx.cache.get("marginalia", &key, &fp).await
        {
            return to_structured(&resp);
        }
        let resp = match self
            .ctx
            .marginalia
            .search_with_options(&key, &req, &opts)
            .await
        {
            Ok(resp) => resp,
            Err(e) => return into_tool_result(e),
        };
        if use_cache && !resp.results.is_empty() {
            self.ctx
                .cache
                .insert(
                    "marginalia",
                    &key,
                    &fp,
                    CachedResponse::Search(resp.clone()),
                )
                .await;
        }
        to_structured(&resp)
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for MarginaliaTools {
    fn get_info(&self) -> ServerConfig {
        let mut info = ServerConfig::new(ServerCapabilities::builder().enable_tools().build());
        info.server_info.name = "web-search-mcp (marginalia)".into();
        info.server_info.version = env!("CARGO_PKG_VERSION").into();
        info.instructions = Some(
            "Web search via Marginalia's independent non-commercial / small-web \
             index (blogs, personal sites, plain HTML docs — not a general web \
             index replacement). Results from public/free keys are licensed \
             CC-BY-NC-SA 4.0 (non-commercial use only; attribution and \
             share-alike required); commercial use requires a commercial key. \
             Keyless HTTP calls to /marginalia omit Authorization and use the \
             shared API-Key: public with a global QPM quota (stdio uses the \
             optional MARGINALIA_API_KEY). A personal key supplied via \
             `Authorization: Bearer <key>` (HTTP) or MARGINALIA_API_KEY (stdio) \
             is forwarded upstream as the `API-Key` header."
                .into(),
        );
        info
    }
}
