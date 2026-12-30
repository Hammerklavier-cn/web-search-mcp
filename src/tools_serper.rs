//! MCP tool surface for the Serper endpoint (`/serper`, stdio `--provider serper`).
//!
//! Tools: `web_search` and `image_search` (text-to-image only). Serper has no
//! web-fetch endpoint wired here, so `web_fetch` is not exposed.
//!
//! Auth: clients send `Authorization: Bearer <Serper key>` (HTTP) or set
//! `SERPER_API_KEY` (stdio). The provider adapter converts the key to
//! Serper's `X-API-KEY` header. Keys are never logged.
//!
//! Handler contract:
//! 1. Resolve the key (`tools_common::resolve_key`).
//! 2. Validate locally with `provider::serper::validate_request` /
//!    `validate_image_options` BEFORE rate limit / cache / HTTP.
//! 3. Acquire `ctx.serper_search_limiter` (shared by text + image search —
//!    same Serper quota).
//! 4. Cache with provider name `"serper"`: `CachedResponse::Search` for web,
//!    `CachedResponse::Image` for image; only non-empty results are cached.
//! 5. Call the adapter and map errors via `tools_common::into_tool_result`.

use std::sync::Arc;

use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ErrorData, ServerCapabilities, ServerConfig};
use rmcp::service::RequestContext;
use rmcp::{RoleServer, ServerHandler, tool, tool_handler, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::cache::{CachedResponse, params_fingerprint, should_use_cache};
use crate::context::AppContext;
use crate::credentials::ApiKey;
use crate::error::Error;
use crate::provider::serper::MAX_PAGE;
use crate::provider::{ImageSearchMode, ImageSearchRequest, SearchProvider, SearchRequest};
use crate::tools_common::{into_tool_result, resolve_key, to_structured};

/// Serper (Google) web-search arguments. Field docs become the JSON schema
/// descriptions.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct SerperSearchArgs {
    /// Search query, 1-2000 characters. Supports Google operators such as
    /// `site:example.com`, `"exact phrase"`, `-word`, `filetype:pdf`.
    pub query: String,
    /// Number of results to return, 1-50 (Serper default 10; Serper's upstream
    /// maximum is 100, this server caps at 50).
    pub count: Option<u32>,
    /// 2-letter country code for geolocation, e.g. `US`, `CN`, `GB`
    /// (case-insensitive; sent lowercase as Serper `gl`). Serper default `us`.
    pub country: Option<String>,
    /// Interface language code, e.g. `en`, `zh-cn` (case-insensitive; sent
    /// lowercase as Serper `hl`). Serper default `en`.
    pub search_lang: Option<String>,
    /// 1-based result page for pagination, 1-10 (default 1). Mapped to
    /// Serper's `page` parameter.
    pub page: Option<u32>,
    /// Use the server-side result cache for this request (when enabled on the
    /// server). `false` forces a fresh upstream search. Omit for server default.
    pub use_cache: Option<bool>,
}

/// Serper (Google) image-search arguments. Serper supports text-to-image
/// search only (no image-to-image mode).
#[derive(Debug, Deserialize, JsonSchema)]
pub struct SerperImageSearchArgs {
    /// Image search query, 1-2000 characters.
    pub query: String,
    /// Number of images to return, 1-50 (Serper default 10).
    pub count: Option<u32>,
    /// 2-letter country code for geolocation, e.g. `US`, `CN`, `GB`
    /// (case-insensitive; sent lowercase as Serper `gl`). Serper default `us`.
    pub country: Option<String>,
    /// Interface language code, e.g. `en`, `zh-cn` (case-insensitive; sent
    /// lowercase as Serper `hl`). Serper default `en`.
    pub search_lang: Option<String>,
    /// Use the server-side result cache for this request (when enabled on the
    /// server). `false` forces a fresh upstream search. Omit for server default.
    pub use_cache: Option<bool>,
}

/// Cache fingerprint wrapper for image search: includes Serper's `gl`/`hl`
/// options which are not fields of `ImageSearchRequest`, so cache keys cannot
/// collide between different locales.
#[derive(Debug, Serialize)]
struct SerperImageCacheKey<'a> {
    request: &'a ImageSearchRequest,
    country: Option<&'a str>,
    search_lang: Option<&'a str>,
}

/// Serper tool handler. Cloned per request by the stateless service factory;
/// all shared state lives in [`AppContext`].
#[derive(Clone)]
pub struct SerperTools {
    ctx: Arc<AppContext>,
    static_key: Option<ApiKey>,
    tool_router: ToolRouter<Self>,
}

impl SerperTools {
    pub fn new(ctx: Arc<AppContext>, static_key: Option<ApiKey>) -> Self {
        Self {
            ctx,
            static_key,
            tool_router: Self::tool_router(),
        }
    }
}

#[tool_router]
impl SerperTools {
    /// Search the web with Google via Serper. Returns structured results with
    /// `title`, `url`, `snippet` and `summary` (both the Serper snippet),
    /// `site_name` (domain of the result URL), `date` (when Google shows one),
    /// and empty `content`; `site_icon`, `rerank_score` and `authority` are
    /// always null.
    #[tool(name = "web_search")]
    async fn web_search(
        &self,
        Parameters(args): Parameters<SerperSearchArgs>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let key = match resolve_key(&self.static_key, &ctx) {
            Ok(k) => k,
            Err(e) => return into_tool_result(e),
        };
        if let Some(page) = args.page
            && !(1..=MAX_PAGE).contains(&page)
        {
            return into_tool_result(Error::InvalidParam(format!(
                "page must be between 1 and {MAX_PAGE}"
            )));
        }
        let req = SearchRequest {
            query: args.query,
            count: args.count,
            ori_question: None,
            localization: None,
            need_content: false,
            use_cache: args.use_cache,
            country: args.country,
            search_lang: args.search_lang,
            freshness: None,
            safesearch: None,
            offset: args.page.map(|p| p - 1),
        };
        if let Err(e) = crate::provider::serper::validate_request(&req) {
            return into_tool_result(e);
        }
        if let Err(e) = self.ctx.serper_search_limiter.acquire(&key).await {
            return into_tool_result(e);
        }
        let use_cache = should_use_cache(self.ctx.cache.enabled(), req.use_cache);
        let fp = params_fingerprint(&req);
        if use_cache
            && let Some(CachedResponse::Search(resp)) =
                self.ctx.cache.get("serper", &key, &fp).await
        {
            return to_structured(&resp);
        }
        let resp = match self.ctx.serper.search(&key, &req).await {
            Ok(resp) => resp,
            Err(e) => return into_tool_result(e),
        };
        if use_cache && !resp.results.is_empty() {
            self.ctx
                .cache
                .insert("serper", &key, &fp, CachedResponse::Search(resp.clone()))
                .await;
        }
        to_structured(&resp)
    }

    /// Search images with Google via Serper (text-to-image only). Results
    /// include `image.originurl` / `image.url` (the direct source-site image
    /// URL — not an expiring temporary link), `image.thumbnail_url` (Google
    /// thumbnail URL), `image.image_alt`, `title`, `url` (source page URL),
    /// `snippet`/`summary` and `site_name` (image source).
    #[tool(name = "image_search")]
    async fn image_search(
        &self,
        Parameters(args): Parameters<SerperImageSearchArgs>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let key = match resolve_key(&self.static_key, &ctx) {
            Ok(k) => k,
            Err(e) => return into_tool_result(e),
        };
        let req = ImageSearchRequest {
            mode: ImageSearchMode::TextToImage,
            query: Some(args.query),
            image: None,
            count: args.count,
            ori_question: None,
            localization: None,
            need_content: false,
            use_cache: args.use_cache,
        };
        let country = args.country.as_deref().map(str::to_lowercase);
        let search_lang = args.search_lang.as_deref().map(str::to_lowercase);
        if let Err(e) = crate::provider::serper::validate_image_options(
            &req,
            country.as_deref(),
            search_lang.as_deref(),
        ) {
            return into_tool_result(e);
        }
        if let Err(e) = self.ctx.serper_search_limiter.acquire(&key).await {
            return into_tool_result(e);
        }
        let use_cache = should_use_cache(self.ctx.cache.enabled(), req.use_cache);
        let fp = params_fingerprint(&SerperImageCacheKey {
            request: &req,
            country: country.as_deref(),
            search_lang: search_lang.as_deref(),
        });
        if use_cache
            && let Some(CachedResponse::Image(resp)) = self.ctx.cache.get("serper", &key, &fp).await
        {
            return to_structured(&resp);
        }
        let resp = match self
            .ctx
            .serper
            .image_search_with_options(&key, &req, country.as_deref(), search_lang.as_deref())
            .await
        {
            Ok(resp) => resp,
            Err(e) => return into_tool_result(e),
        };
        if use_cache && !resp.results.is_empty() {
            self.ctx
                .cache
                .insert("serper", &key, &fp, CachedResponse::Image(resp.clone()))
                .await;
        }
        to_structured(&resp)
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for SerperTools {
    fn get_info(&self) -> ServerConfig {
        let mut info = ServerConfig::new(ServerCapabilities::builder().enable_tools().build());
        info.server_info.name = "web-search-mcp (serper)".into();
        info.server_info.version = env!("CARGO_PKG_VERSION").into();
        info.instructions = Some(
            "Google web search and text-to-image search via Serper.dev. API key is \
             taken per request from the Authorization: Bearer header (HTTP) or \
             SERPER_API_KEY (stdio) and sent upstream as X-API-KEY. Tools: \
             web_search, image_search. Results are capped at 50 per request; \
             image_search returns direct image URLs (not temporary links)."
                .into(),
        );
        info
    }
}
