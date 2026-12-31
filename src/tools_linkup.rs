//! MCP tool surface for the Linkup endpoint (`/linkup`, stdio `--provider linkup`).
//!
//! Tools: `web_search` (`POST {base}/v1/search`) and `web_fetch`
//! (`POST {base}/v1/fetch`). `web_fetch` returns cleaned page Markdown in
//! `FetchResponse.content`; upstream does not return a page title, so `title`
//! is always the empty string. API key source is unchanged: HTTP
//! `Authorization: Bearer <key>` forwarded upstream, stdio `LINKUP_API_KEY`.
//!
//! Handler contract:
//! 1. Resolve the key: `crate::tools_common::resolve_key(&self.static_key, &ctx)`
//!    (HTTP: `Authorization: Bearer <key>` header from clients; Linkup also
//!    uses `Authorization: Bearer <key>` upstream). stdio: static env key
//!    `LINKUP_API_KEY`. Errors → `into_tool_result`.
//! 2. Build `SearchRequest` + `LinkupSearchOptions` (or `FetchRequest` +
//!    `LinkupFetchOptions`) and validate locally BEFORE rate limit / cache
//!    (invalid params fail fast as protocol errors).
//! 3. Rate limit with `self.ctx.linkup_search_limiter.acquire(&key)` for
//!    `web_search`, `self.ctx.linkup_fetch_limiter.acquire(&key)` for
//!    `web_fetch`.
//! 4. Cache via `self.ctx.cache` using provider name `"linkup"` and
//!    `params_fingerprint(&(&req, &opts))` — for fetch the fingerprint includes
//!    `render_js`/`mode` options; only non-empty results/content cached.
//! 5. Call `self.ctx.linkup.search_with_options` / `fetch_with_options`.
//! 6. Success → `crate::tools_common::to_structured(&resp)`.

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
use crate::provider::linkup::{LinkupFetchOptions, LinkupSearchOptions};
use crate::provider::{FetchRequest, SearchRequest};
use crate::tools_common::{into_tool_result, resolve_key, to_structured};

/// Linkup web-search arguments. Field docs become the JSON schema descriptions.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct LinkupSearchArgs {
    /// Natural-language search query or instruction, 1-10000 characters and
    /// not all whitespace. For `standard`/`deep`, instruction-style prompts
    /// (e.g. "Find the official docs page and scrape its pricing") work best;
    /// `flash`/`fast` pass keyword-style queries to the index as written.
    pub query: String,
    /// Number of results to return (`maxResults`), 1-20. Linkup default is 10.
    pub count: Option<u32>,
    /// Search depth: `flash` (alpha, lowest latency <200ms, keyword-only),
    /// `fast` (~1s one-shot keyword lookup), `standard` (default, single-pass
    /// agentic search, 1-3s, can scrape one URL in the query), or `deep`
    /// (multi-iteration search-and-scrape, 5-30s, highest cost).
    pub depth: Option<String>,
    /// Only include results published on or after this date, ISO 8601
    /// `YYYY-MM-DD` (e.g. `2026-01-01`). Results without a known publication
    /// date are dropped when a date filter is set.
    pub from_date: Option<String>,
    /// Only include results published on or before this date, ISO 8601
    /// `YYYY-MM-DD` (e.g. `2026-12-31`). Must be later than `from_date` when
    /// both are provided.
    pub to_date: Option<String>,
    /// Restrict results to these bare domains (e.g. `["microsoft.com"]`), up
    /// to 100 entries. Do not include scheme or path.
    pub include_domains: Option<Vec<String>>,
    /// Exclude results from these bare domains (e.g. `["reddit.com"]`). Do not
    /// include scheme or path.
    pub exclude_domains: Option<Vec<String>>,
    /// Best-effort upper bound on the approximate number of tokens returned
    /// per result snippet (positive integer, minimum 1). Omit to let Linkup
    /// select all relevant passages automatically.
    pub max_tokens_per_snippet: Option<u32>,
    /// When `true`, also copy Linkup's extracted content text into the
    /// unified `content` field. Linkup `content` is a query-relevant page
    /// excerpt (not guaranteed to be the full page body; use `web_fetch` for
    /// full-page Markdown extraction); `summary` always contains it
    /// regardless. Default `false` leaves `content` empty.
    pub need_content: Option<bool>,
    /// Use the server-side result cache for this request (when enabled on the
    /// server). `false` forces a fresh upstream search. Omit for server default.
    pub use_cache: Option<bool>,
}

/// Linkup web-fetch arguments. Field docs become the JSON schema descriptions.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct LinkupFetchArgs {
    /// HTTP/HTTPS URL of the page to fetch, at most 8192 characters and
    /// without username/password in the URL.
    pub url: String,
    /// Render the page with JavaScript before extracting Markdown. Default
    /// `false`.
    pub render_js: Option<bool>,
    /// Fetch mode: `standard` (default) or `pro` (higher success rate on
    /// hard-to-scrape pages).
    pub mode: Option<String>,
    /// Use the server-side result cache for this request (when enabled on the
    /// server). `false` forces a fresh upstream fetch. Omit for server default.
    pub use_cache: Option<bool>,
}

/// Linkup tool handler. Cloned per request by the stateless service factory;
/// all shared state lives in [`AppContext`].
#[derive(Clone)]
pub struct LinkupTools {
    ctx: Arc<AppContext>,
    static_key: Option<ApiKey>,
    tool_router: ToolRouter<Self>,
}

impl LinkupTools {
    pub fn new(ctx: Arc<AppContext>, static_key: Option<ApiKey>) -> Self {
        Self {
            ctx,
            static_key,
            tool_router: Self::tool_router(),
        }
    }
}

#[tool_router]
impl LinkupTools {
    /// Search the web with Linkup. Returns structured results with `title`,
    /// `url`, `snippet` (short excerpt), `summary` (full Linkup extracted
    /// content — best for reading), `site_name` (domain), `site_icon`, and
    /// `date` (publication date when known). `content` is empty unless
    /// `need_content` is true. Supports `depth` (`flash`/`fast`/`standard`/
    /// `deep`), result count 1-20, date range and include/exclude domain
    /// filters. Linkup's `content` is query-relevant extracted text, not
    /// guaranteed to be the whole page; use `web_fetch` for full-page
    /// Markdown extraction.
    #[tool(name = "web_search")]
    async fn web_search(
        &self,
        Parameters(args): Parameters<LinkupSearchArgs>,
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
            need_content: args.need_content.unwrap_or(false),
            use_cache: args.use_cache,
            country: None,
            search_lang: None,
            freshness: None,
            safesearch: None,
            offset: None,
        };
        let opts = LinkupSearchOptions {
            depth: args.depth,
            from_date: args.from_date,
            to_date: args.to_date,
            include_domains: args.include_domains.unwrap_or_default(),
            exclude_domains: args.exclude_domains.unwrap_or_default(),
            max_tokens_per_snippet: args.max_tokens_per_snippet,
        };
        if let Err(e) = crate::provider::linkup::validate_request(&req) {
            return into_tool_result(e);
        }
        if let Err(e) = opts.validate() {
            return into_tool_result(e);
        }
        if let Err(e) = self.ctx.linkup_search_limiter.acquire(&key).await {
            return into_tool_result(e);
        }
        let use_cache = should_use_cache(self.ctx.cache.enabled(), req.use_cache);
        let fp = params_fingerprint(&(&req, &opts));
        if use_cache
            && let Some(CachedResponse::Search(resp)) =
                self.ctx.cache.get("linkup", &key, &fp).await
        {
            return to_structured(&resp);
        }
        let resp = match self.ctx.linkup.search_with_options(&key, &req, &opts).await {
            Ok(resp) => resp,
            Err(e) => return into_tool_result(e),
        };
        if use_cache && !resp.results.is_empty() {
            self.ctx
                .cache
                .insert("linkup", &key, &fp, CachedResponse::Search(resp.clone()))
                .await;
        }
        to_structured(&resp)
    }

    /// Fetch a web page with Linkup and return its cleaned Markdown body in
    /// `content`. Supports `render_js` (render JavaScript before extraction,
    /// default false) and `mode` (`standard` default or `pro` for
    /// hard-to-scrape pages). Upstream does not return a page title, so
    /// `title` is always empty.
    #[tool(name = "web_fetch")]
    async fn web_fetch(
        &self,
        Parameters(args): Parameters<LinkupFetchArgs>,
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
        let opts = LinkupFetchOptions {
            render_js: args.render_js,
            mode: args.mode,
        };
        if let Err(e) = req.validate() {
            return into_tool_result(e);
        }
        if let Err(e) = opts.validate() {
            return into_tool_result(e);
        }
        if let Err(e) = self.ctx.linkup_fetch_limiter.acquire(&key).await {
            return into_tool_result(e);
        }
        let use_cache = should_use_cache(self.ctx.cache.enabled(), req.use_cache);
        let fp = params_fingerprint(&(&req, &opts));
        if use_cache
            && let Some(CachedResponse::Fetch(resp)) = self.ctx.cache.get("linkup", &key, &fp).await
        {
            return to_structured(&resp);
        }
        let resp = match self.ctx.linkup.fetch_with_options(&key, &req, &opts).await {
            Ok(resp) => resp,
            Err(e) => return into_tool_result(e),
        };
        if use_cache && !resp.content.is_empty() {
            self.ctx
                .cache
                .insert("linkup", &key, &fp, CachedResponse::Fetch(resp.clone()))
                .await;
        }
        to_structured(&resp)
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for LinkupTools {
    fn get_info(&self) -> ServerConfig {
        let mut info = ServerConfig::new(ServerCapabilities::builder().enable_tools().build());
        info.server_info.name = "web-search-mcp (linkup)".into();
        info.server_info.version = env!("CARGO_PKG_VERSION").into();
        info.instructions = Some(
            "Web search and page fetch via Linkup: web_search (POST /v1/search) \
             and web_fetch (POST /v1/fetch, returns cleaned page Markdown in \
             content; upstream does not return a page title, so title is empty). \
             API key is taken per request from the Authorization: Bearer header \
             (HTTP; forwarded to Linkup as Bearer) or LINKUP_API_KEY (stdio)."
                .into(),
        );
        info
    }
}
