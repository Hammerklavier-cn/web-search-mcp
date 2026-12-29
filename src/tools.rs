//! MCP tool surface for the DeepSeek endpoint (`/deepseek`, stdio `--provider deepseek`).
//!
//! Tools: `web_search`, `image_search`, `web_fetch`.
//!
//! Handler contract (M1 server task implements the bodies):
//! 1. Resolve the API key: HTTP mode reads `Authorization: Bearer <key>` from
//!    the request [`http::request::Parts`] in `ctx.extensions`; stdio mode uses
//!    the static key from env. [`DeepSeekTools::resolve_key`] already does this.
//! 2. Convert args into the unified provider request and `validate()` it.
//! 3. Acquire a rate-limiter token (`search_limiter` for text+image search,
//!    `fetch_limiter` for fetch).
//! 4. Cache: when `cache::should_use_cache(ctx.cache.enabled(), args.use_cache)`,
//!    look up `cache.get("deepseek", &key, &cache::params_fingerprint(&req))`
//!    first; on miss call the provider, then `cache.insert` ONLY successful
//!    NON-EMPTY results.
//! 5. Success → `Ok(CallToolResult::structured(serde_json::to_value(resp)?))`.
//! 6. Failure → [`into_tool_result`]: invalid params / missing key are protocol
//!    errors (`Err(ErrorData)`); upstream failures are tool-level errors
//!    (`CallToolResult::structured_error`) so the model can read the message.
//!
//! Never log keys or request bodies (image base64 can be 32 MiB).

use std::sync::Arc;

use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ErrorData, ServerCapabilities, ServerConfig};
use rmcp::service::RequestContext;
use rmcp::{tool, tool_handler, tool_router, RoleServer, ServerHandler};
use schemars::JsonSchema;
use serde::Deserialize;

use crate::cache::{params_fingerprint, should_use_cache, CachedResponse};
use crate::context::AppContext;
use crate::credentials::ApiKey;
use crate::error::Error;
use crate::provider::{
    FetchProvider, FetchRequest, ImageQuery, ImageRegion, ImageSearchMode, ImageSearchProvider,
    ImageSearchRequest, SearchProvider, SearchRequest,
};

/// Search query arguments. Field docs become the JSON schema descriptions.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct WebSearchArgs {
    /// Search query, 1-10000 characters. Supports operators: `site:example.com`,
    /// `-site:example.com`, `"exact phrase"`, `-keyword`, `lang:zh,en`,
    /// `after:2025-01-01`, `before:2026-06-01`.
    pub query: String,
    /// Number of results to return, 1-50 (default 10).
    pub count: Option<u32>,
    /// The original user question that triggered this search; helps the
    /// engine understand intent.
    pub ori_question: Option<String>,
    /// An IP address used to prefer localized results.
    pub localization: Option<String>,
    /// Also return full page body in each result's `content` field (large).
    #[serde(default)]
    pub need_content: bool,
    /// Use the server-side result cache for this request (when enabled on the
    /// server). `false` forces a fresh upstream search. Omit for server default.
    pub use_cache: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct WebFetchArgs {
    /// HTTP/HTTPS URL of the page to fetch (no credentials in the URL).
    pub url: String,
    /// Use the server-side result cache for this request (when enabled).
    pub use_cache: Option<bool>,
}

/// Image search mode.
#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ImageSearchModeArg {
    /// Search images by text query.
    TextToImage,
    /// Search similar images by a query image (url or base64).
    ImageToImage,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ImageSearchArgs {
    /// Search mode: `text_to_image` or `image_to_image`.
    pub mode: ImageSearchModeArg,
    /// Text query. Required for text_to_image; optional helper text for
    /// image_to_image.
    pub query: Option<String>,
    /// Query image URL (image_to_image; exactly one of image_url/image_base64).
    pub image_url: Option<String>,
    /// Query image as pure standard base64, NO `data:` prefix, <= 32 MiB
    /// decoded (image_to_image; exactly one of image_url/image_base64).
    pub image_base64: Option<String>,
    /// Optional crop region of the query image, relative coords in [0,1].
    pub region: Option<ImageRegion>,
    /// Number of results, 1-50 (default 10).
    pub count: Option<u32>,
    /// The original user question that triggered this search.
    pub ori_question: Option<String>,
    /// An IP address used to prefer localized results.
    pub localization: Option<String>,
    /// Also return interleaved text/image page content blocks (large).
    #[serde(default)]
    pub need_content: bool,
    /// Use the server-side result cache for this request (when enabled).
    pub use_cache: Option<bool>,
}

/// DeepSeek tool handler. Cloned per request by the stateless service factory;
/// all shared state lives in [`AppContext`].
#[derive(Clone)]
pub struct DeepSeekTools {
    ctx: Arc<AppContext>,
    /// Static key for stdio mode; `None` in HTTP mode (key comes per request).
    static_key: Option<ApiKey>,
    tool_router: ToolRouter<Self>,
}

impl DeepSeekTools {
    pub fn new(ctx: Arc<AppContext>, static_key: Option<ApiKey>) -> Self {
        Self {
            ctx,
            static_key,
            tool_router: Self::tool_router(),
        }
    }

    /// HTTP: `Authorization: Bearer <key>` from the request parts injected by
    /// the streamable HTTP transport. stdio: the static env key.
    fn resolve_key(&self, ctx: &RequestContext<RoleServer>) -> Result<ApiKey, Error> {
        resolve_key(&self.static_key, ctx)
    }
}

/// Shared key resolution for provider tool handlers (HTTP Bearer header, else
/// the static stdio key).
pub(crate) fn resolve_key(
    static_key: &Option<ApiKey>,
    ctx: &RequestContext<RoleServer>,
) -> Result<ApiKey, Error> {
    if let Some(parts) = ctx.extensions.get::<http::request::Parts>() {
        if let Some(value) = parts.headers.get(http::header::AUTHORIZATION) {
            if let Some(key) = ApiKey::from_bearer_header(value.to_str().unwrap_or("")) {
                return Ok(key);
            }
        }
    }
    static_key.clone().ok_or(Error::MissingCredentials)
}

/// Map crate errors onto MCP failure modes (see module docs, step 6).
pub(crate) fn into_tool_result(e: Error) -> Result<CallToolResult, ErrorData> {
    match e {
        Error::InvalidParam(msg) => Err(ErrorData::invalid_params(msg, None)),
        Error::MissingCredentials => Err(ErrorData::invalid_params(e.to_string(), None)),
        other => Ok(CallToolResult::structured_error(
            serde_json::json!({ "message": other.to_string() }),
        )),
    }
}

/// Serialize a provider response into a structured MCP tool result.
pub(crate) fn to_structured<T: serde::Serialize>(resp: &T) -> Result<CallToolResult, ErrorData> {
    let value =
        serde_json::to_value(resp).map_err(|e| ErrorData::internal_error(e.to_string(), None))?;
    Ok(CallToolResult::structured(value))
}

#[tool_router]
impl DeepSeekTools {
    /// Search the web with DeepSeek. Returns structured results with `title`,
    /// `url`, `snippet` (short), `summary` (long, best for reading), and
    /// quality signals `rerank_score` (0-3, >=1.5 is good) and `authority`
    /// (0-4, >=3 is highly authoritative).
    #[tool(name = "web_search")]
    async fn web_search(
        &self,
        Parameters(args): Parameters<WebSearchArgs>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let key = match self.resolve_key(&ctx) {
            Ok(k) => k,
            Err(e) => return into_tool_result(e),
        };
        let req = SearchRequest {
            query: args.query,
            count: args.count,
            ori_question: args.ori_question,
            localization: args.localization,
            need_content: args.need_content,
            use_cache: args.use_cache,
            country: None,
            search_lang: None,
            freshness: None,
            safesearch: None,
            offset: None,
        };
        if let Err(e) = req.validate() {
            return into_tool_result(e);
        }
        if let Err(e) = self.ctx.search_limiter.acquire(&key).await {
            return into_tool_result(e);
        }
        let use_cache = should_use_cache(self.ctx.cache.enabled(), req.use_cache);
        let fp = params_fingerprint(&req);
        if use_cache {
            if let Some(CachedResponse::Search(resp)) =
                self.ctx.cache.get("deepseek", &key, &fp).await
            {
                return to_structured(&resp);
            }
        }
        let resp = match self.ctx.deepseek.search(&key, &req).await {
            Ok(resp) => resp,
            Err(e) => return into_tool_result(e),
        };
        if use_cache && !resp.results.is_empty() {
            self.ctx
                .cache
                .insert("deepseek", &key, &fp, CachedResponse::Search(resp.clone()))
                .await;
        }
        to_structured(&resp)
    }

    /// Search images with DeepSeek: `text_to_image` (by query) or
    /// `image_to_image` (by query image url/base64, optional crop region).
    /// Results include the source page and image links; `image.url` /
    /// `image.thumbnail_url` are temporary links (~7 days) usable without a key.
    #[tool(name = "image_search")]
    async fn image_search(
        &self,
        Parameters(args): Parameters<ImageSearchArgs>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let key = match self.resolve_key(&ctx) {
            Ok(k) => k,
            Err(e) => return into_tool_result(e),
        };
        let mode = match args.mode {
            ImageSearchModeArg::TextToImage => ImageSearchMode::TextToImage,
            ImageSearchModeArg::ImageToImage => ImageSearchMode::ImageToImage,
        };
        let image = if args.image_url.is_some() || args.image_base64.is_some() {
            Some(ImageQuery {
                url: args.image_url,
                base64: args.image_base64,
                region: args.region,
            })
        } else {
            None
        };
        let req = ImageSearchRequest {
            mode,
            query: args.query,
            image,
            count: args.count,
            ori_question: args.ori_question,
            localization: args.localization,
            need_content: args.need_content,
            use_cache: args.use_cache,
        };
        if let Err(e) = req.validate() {
            return into_tool_result(e);
        }
        if let Err(e) = self.ctx.search_limiter.acquire(&key).await {
            return into_tool_result(e);
        }
        let use_cache = should_use_cache(self.ctx.cache.enabled(), req.use_cache);
        let fp = params_fingerprint(&req);
        if use_cache {
            if let Some(CachedResponse::Image(resp)) =
                self.ctx.cache.get("deepseek", &key, &fp).await
            {
                return to_structured(&resp);
            }
        }
        let resp = match self.ctx.deepseek.image_search(&key, &req).await {
            Ok(resp) => resp,
            Err(e) => return into_tool_result(e),
        };
        if use_cache && !resp.results.is_empty() {
            self.ctx
                .cache
                .insert("deepseek", &key, &fp, CachedResponse::Image(resp.clone()))
                .await;
        }
        to_structured(&resp)
    }

    /// Fetch a web page with DeepSeek and return its title and body as
    /// Markdown.
    #[tool(name = "web_fetch")]
    async fn web_fetch(
        &self,
        Parameters(args): Parameters<WebFetchArgs>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let key = match self.resolve_key(&ctx) {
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
        if let Err(e) = self.ctx.fetch_limiter.acquire(&key).await {
            return into_tool_result(e);
        }
        let use_cache = should_use_cache(self.ctx.cache.enabled(), req.use_cache);
        let fp = params_fingerprint(&req);
        if use_cache {
            if let Some(CachedResponse::Fetch(resp)) =
                self.ctx.cache.get("deepseek", &key, &fp).await
            {
                return to_structured(&resp);
            }
        }
        let resp = match self.ctx.deepseek.fetch(&key, &req).await {
            Ok(resp) => resp,
            Err(e) => return into_tool_result(e),
        };
        if use_cache && !resp.content.is_empty() {
            self.ctx
                .cache
                .insert("deepseek", &key, &fp, CachedResponse::Fetch(resp.clone()))
                .await;
        }
        to_structured(&resp)
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for DeepSeekTools {
    fn get_info(&self) -> ServerConfig {
        let mut info = ServerConfig::new(ServerCapabilities::builder().enable_tools().build());
        info.server_info.name = "web-search-mcp (deepseek)".into();
        info.server_info.version = env!("CARGO_PKG_VERSION").into();
        info.instructions = Some(
            "Web search & fetch via DeepSeek. API key is taken per request from \
             the Authorization: Bearer header (HTTP) or DEEPSEEK_API_KEY (stdio)."
                .into(),
        );
        info
    }
}
