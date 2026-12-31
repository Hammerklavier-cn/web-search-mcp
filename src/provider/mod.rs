//! Provider abstraction: unified request/response types and capability traits.
//!
//! Every search & fetch vendor (DeepSeek first, Brave later) implements the
//! traits below with its own adapter under `provider::<vendor>`. The MCP tool
//! layer (`tools.rs`) only talks to these types, never to vendor JSON directly.
//!
//! Vendor-specific quality signals (DeepSeek `rerank_score`, `authority`, ...)
//! are preserved as optional fields so clients can use them when present.

pub mod bocha;
pub mod brave;
pub mod deepseek;
pub mod exa;
pub mod firecrawl;
pub mod jina;
pub mod kagi;
pub mod linkup;
pub mod marginalia;
pub mod ollama;
pub mod searxng;
pub mod serper;
pub mod staan;
pub mod tavily;
pub mod wikipedia;
pub mod youcom;
pub mod zhipu;

use async_trait::async_trait;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::credentials::ApiKey;
use crate::error::Error;

// ---------------------------------------------------------------------------
// Text search
// ---------------------------------------------------------------------------

/// Unified text-search request. Field semantics follow the DeepSeek Search API
/// (<https://api-docs.deepseek.com/zh-cn/guides/search/>); other providers map
/// their own parameters onto this shape.
#[derive(Debug, Clone, serde::Serialize)]
pub struct SearchRequest {
    /// 1..=10000 Unicode chars, not all whitespace. Search operators
    /// (`site:`, `-site:`, `"phrase"`, `lang:`, `after:`, `before:`, `-kw`)
    /// are passed through to the provider verbatim.
    pub query: String,
    /// 1..=50. `None` means provider default (DeepSeek: 10).
    pub count: Option<u32>,
    /// Original user question that triggered the search (helps intent). 1..=10000 chars.
    pub ori_question: Option<String>,
    /// IP address used to localize results.
    pub localization: Option<String>,
    /// Return full page body in `content` (DeepSeek `need_content`).
    pub need_content: bool,
    /// Per-request cache opt-in/out; `None` = server default. See `cache.rs`.
    pub use_cache: Option<bool>,
    // ---- Optional provider-specific parameters (Brave; DeepSeek ignores) ----
    /// Brave `country`: 2-letter ISO 3166-1 alpha-2 code or `ALL` (Brave default `us`).
    /// DeepSeek ignores this (use `site:`/`lang:` query operators there).
    pub country: Option<String>,
    /// Brave `search_lang`: language code such as `en`, `zh-hans` (Brave default `en`).
    pub search_lang: Option<String>,
    /// Brave `freshness`: `pd` (24h), `pw` (7d), `pm` (31d), `py` (365d) or a date
    /// range `YYYY-MM-DDtoYYYY-MM-DD`. DeepSeek ignores this.
    pub freshness: Option<String>,
    /// Brave `safesearch`: `off` | `moderate` (default) | `strict`. DeepSeek ignores.
    pub safesearch: Option<String>,
    /// Brave `offset`: zero-based page index 0..=9 (for pagination with `count`).
    pub offset: Option<u32>,
}

/// One text-search result.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SearchResult {
    pub title: String,
    pub url: String,
    /// Short query-relevant excerpt (~100-200 chars), good for display.
    pub snippet: String,
    /// Long query-relevant summary (~600-800 chars), good for model reading.
    pub summary: String,
    /// Full page body; empty unless `need_content` was set and body was available.
    pub content: String,
    pub site_name: Option<String>,
    pub site_icon: Option<String>,
    /// Publish time, RFC 3339 with +08:00 offset (DeepSeek); opaque string.
    pub date: Option<String>,
    /// DeepSeek rerank score 0..=3; >= 1.5 is a quality result.
    pub rerank_score: Option<f64>,
    /// DeepSeek authority 0..=4 (-1 = unknown); >= 3 is highly authoritative.
    pub authority: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SearchResponse {
    pub results: Vec<SearchResult>,
}

// ---------------------------------------------------------------------------
// Fetch
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, serde::Serialize)]
pub struct FetchRequest {
    /// HTTP/HTTPS URL with a host, no userinfo, <= 8192 chars.
    pub url: String,
    pub use_cache: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct FetchResponse {
    /// Page title; empty when missing.
    pub title: String,
    /// Page body converted to Markdown.
    pub content: String,
}

// ---------------------------------------------------------------------------
// Image search (DeepSeek text_to_image / image_to_image)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageSearchMode {
    TextToImage,
    ImageToImage,
}

/// Relative crop region in [0, 1]; defaults are the full image.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
pub struct ImageRegion {
    pub x_min: Option<f64>,
    pub y_min: Option<f64>,
    pub x_max: Option<f64>,
    pub y_max: Option<f64>,
}

/// Query image: exactly one of `url` / `base64` must be set.
#[derive(Debug, Clone, serde::Serialize)]
pub struct ImageQuery {
    /// HTTP/HTTPS URL with host, no userinfo, <= 8192 chars.
    pub url: Option<String>,
    /// Pure standard-alphabet Base64, NO `data:` prefix; decoded <= 32 MiB.
    pub base64: Option<String>,
    pub region: Option<ImageRegion>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct ImageSearchRequest {
    pub mode: ImageSearchMode,
    /// Optional辅助 text for image_to_image; required for text_to_image.
    pub query: Option<String>,
    /// Required for image_to_image; must be `None` for text_to_image.
    pub image: Option<ImageQuery>,
    pub count: Option<u32>,
    pub ori_question: Option<String>,
    pub localization: Option<String>,
    pub need_content: bool,
    pub use_cache: Option<bool>,
}

/// Best-matching image of a result page. Temporary links (`url`,
/// `thumbnail_url`) are opaque, valid ~7 days, and need no API key.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ImageInfo {
    /// Original image URL on the source site; may be absent/unreachable.
    pub originurl: Option<String>,
    pub image_alt: String,
    /// Temporary full-size link (DeepSeek image service); null when unavailable.
    pub url: Option<String>,
    /// Temporary thumbnail link; null when unavailable.
    pub thumbnail_url: Option<String>,
}

/// Interleaved page content block (image search `content` array).
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum ContentBlock {
    Text { text: String },
    Image { img_url: String, img_alt: String },
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ImageSearchResult {
    pub image: ImageInfo,
    pub title: String,
    /// Source page URL (not the image URL).
    pub url: String,
    pub snippet: String,
    pub summary: String,
    /// Empty unless `need_content`; interleaved text/image blocks.
    pub content: Vec<ContentBlock>,
    pub site_name: Option<String>,
    pub site_icon: Option<String>,
    pub date: Option<String>,
    pub rerank_score: Option<f64>,
    pub authority: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ImageSearchResponse {
    pub results: Vec<ImageSearchResult>,
}

// ---------------------------------------------------------------------------
// Capability traits
// ---------------------------------------------------------------------------

#[async_trait]
pub trait SearchProvider: Send + Sync {
    async fn search(&self, key: &ApiKey, req: &SearchRequest) -> Result<SearchResponse, Error>;
}

#[async_trait]
pub trait FetchProvider: Send + Sync {
    async fn fetch(&self, key: &ApiKey, req: &FetchRequest) -> Result<FetchResponse, Error>;
}

#[async_trait]
pub trait ImageSearchProvider: Send + Sync {
    async fn image_search(
        &self,
        key: &ApiKey,
        req: &ImageSearchRequest,
    ) -> Result<ImageSearchResponse, Error>;
}

// ---------------------------------------------------------------------------
// Provider UI / metadata registry (feature-gated, non-sensitive)
// ---------------------------------------------------------------------------

/// Non-sensitive provider metadata for `/api/info` and the embedded web UI.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct ProviderMeta {
    pub id: &'static str,
    pub display_name: &'static str,
    pub path: &'static str,
    pub tools: &'static [&'static str],
    pub key_env: &'static str,
    pub auth_label: &'static str,
    pub description: &'static str,
}

/// Providers compiled into this binary, in display order.
pub fn enabled_providers_meta() -> Vec<ProviderMeta> {
    vec![
        #[cfg(feature = "deepseek")]
        ProviderMeta {
            id: "deepseek",
            display_name: "DeepSeek",
            path: "/deepseek",
            tools: &["web_search", "image_search", "web_fetch"],
            key_env: "DEEPSEEK_API_KEY",
            auth_label: "Bearer",
            description: "网页搜索、文生图/以图搜图与网页抓取，附相关性评分与权威度。",
        },
        #[cfg(feature = "brave")]
        ProviderMeta {
            id: "brave",
            display_name: "Brave Search",
            path: "/brave",
            tools: &["web_search"],
            key_env: "BRAVE_API_KEY",
            auth_label: "X-Subscription-Token",
            description: "独立索引网页搜索（X-Subscription-Token 鉴权），无公开抓取端点。",
        },
        #[cfg(feature = "tavily")]
        ProviderMeta {
            id: "tavily",
            display_name: "Tavily",
            path: "/tavily",
            tools: &["web_search", "web_fetch"],
            key_env: "TAVILY_API_KEY",
            auth_label: "可选（Keyless 或 Bearer Key）",
            description: "面向 LLM 的网页搜索与网页正文提取（Search + Extract），支持 Keyless 免密钥模式。",
        },
        #[cfg(feature = "kagi")]
        ProviderMeta {
            id: "kagi",
            display_name: "Kagi",
            path: "/kagi",
            tools: &["web_search", "web_fetch"],
            key_env: "KAGI_API_KEY",
            auth_label: "Bearer",
            description: "Kagi 高质量搜索与正文提取（Search API + Extract）。",
        },
        #[cfg(feature = "firecrawl")]
        ProviderMeta {
            id: "firecrawl",
            display_name: "Firecrawl",
            path: "/firecrawl",
            tools: &["web_search", "web_fetch"],
            key_env: "FIRECRAWL_API_KEY",
            auth_label: "可选（Keyless 或 Bearer Key）",
            description: "Firecrawl 网页搜索与网页转 Markdown 抓取，支持 Keyless 免密钥模式。",
        },
        #[cfg(feature = "exa")]
        ProviderMeta {
            id: "exa",
            display_name: "Exa",
            path: "/exa",
            tools: &["web_search", "web_fetch"],
            key_env: "EXA_API_KEY",
            auth_label: "x-api-key",
            description: "Exa 语义/神经搜索与网页内容获取（客户端 Bearer Key 转为 x-api-key 头）。",
        },
        #[cfg(feature = "bocha")]
        ProviderMeta {
            id: "bocha",
            display_name: "Bocha",
            path: "/bocha",
            tools: &["web_search"],
            key_env: "BOCHA_API_KEY",
            auth_label: "Bearer",
            description: "博查 AI 网页搜索，支持长摘要（summary）。",
        },
        #[cfg(feature = "zhipu")]
        ProviderMeta {
            id: "zhipu",
            display_name: "智谱 Web Search",
            path: "/zhipu",
            tools: &["web_search"],
            key_env: "ZHIPU_API_KEY",
            auth_label: "Bearer",
            description: "智谱 AI 网页搜索（open.bigmodel.cn web_search 接口）。",
        },
        #[cfg(feature = "serper")]
        ProviderMeta {
            id: "serper",
            display_name: "Serper (Google)",
            path: "/serper",
            tools: &["web_search", "image_search"],
            key_env: "SERPER_API_KEY",
            auth_label: "X-API-KEY",
            description: "Serper.dev Google 网页搜索与图片搜索（X-API-KEY 鉴权）。",
        },
        #[cfg(feature = "youcom")]
        ProviderMeta {
            id: "youcom",
            display_name: "You.com",
            path: "/youcom",
            tools: &["web_search"],
            key_env: "YOUCOM_API_KEY",
            auth_label: "X-API-Key",
            description: "You.com Search API（X-API-Key 头，GET 请求）。",
        },
        #[cfg(feature = "linkup")]
        ProviderMeta {
            id: "linkup",
            display_name: "Linkup",
            path: "/linkup",
            tools: &["web_search", "web_fetch"],
            key_env: "LINKUP_API_KEY",
            auth_label: "Bearer",
            description: "Linkup 搜索 API（支持长正文片段与 depth 深度调节）与网页正文抓取（Markdown）。",
        },
        #[cfg(feature = "jina")]
        ProviderMeta {
            id: "jina",
            display_name: "Jina Reader / Search",
            path: "/jina",
            tools: &["web_search", "web_fetch"],
            key_env: "JINA_API_KEY",
            auth_label: "Bearer",
            description: "Jina Reader 网页抓取转 Markdown（r.jina.ai）与 Jina 搜索（s.jina.ai）。",
        },
        #[cfg(feature = "searxng")]
        ProviderMeta {
            id: "searxng",
            display_name: "SearXNG",
            path: "/searxng",
            tools: &["web_search"],
            key_env: "SEARXNG_API_KEY",
            auth_label: "可选（无需 Key）",
            description: "自托管 SearXNG 元搜索，无需 API Key 也可调用。",
        },
        #[cfg(feature = "staan")]
        ProviderMeta {
            id: "staan",
            display_name: "Staan",
            path: "/staan",
            tools: &["web_search"],
            key_env: "STAAN_API_KEY",
            auth_label: "Bearer",
            description: "Staan 欧洲搜索索引（Qwant/Ecosia），支持英/法/德市场，每月有免费额度。",
        },
        #[cfg(feature = "marginalia")]
        ProviderMeta {
            id: "marginalia",
            display_name: "Marginalia",
            path: "/marginalia",
            tools: &["web_search"],
            key_env: "MARGINALIA_API_KEY",
            auth_label: "可选（public 共享 Key 或个人 API-Key）",
            description: "独立小站索引（博客、个人站点、纯 HTML 文档），免 Key 使用共享 public Key；public 结果适用 CC-BY-NC-SA 4.0 非商用许可。",
        },
        #[cfg(feature = "ollama")]
        ProviderMeta {
            id: "ollama",
            display_name: "Ollama Web Search",
            path: "/ollama",
            tools: &["web_search", "web_fetch"],
            key_env: "OLLAMA_API_KEY",
            auth_label: "Bearer",
            description: "Ollama 官方云端网页搜索与网页抓取（ollama.com REST API），需免费 Ollama 账号 API Key，单次最多 10 条结果。",
        },
        #[cfg(feature = "wikipedia")]
        ProviderMeta {
            id: "wikipedia",
            display_name: "Wikipedia",
            path: "/wikipedia",
            tools: &["web_search"],
            key_env: "",
            auth_label: "无需 Key",
            description: "维基百科官方 MediaWiki REST API，多语言维基百科条目检索，支持 lang 参数。",
        },
    ]
}

// ---------------------------------------------------------------------------
// Validation (shared by all providers; run BEFORE any upstream call)
// ---------------------------------------------------------------------------

const MAX_TEXT_CHARS: usize = 10_000;
const MAX_URL_CHARS: usize = 8192;
/// 32 MiB decoded; base64 expands by 4/3.
const MAX_IMAGE_BASE64_CHARS: usize = 32 * 1024 * 1024 / 3 * 4 + 4;

fn validate_text(field: &str, value: &str) -> Result<(), Error> {
    let chars = value.chars().count();
    if chars == 0 || chars > MAX_TEXT_CHARS || value.trim().is_empty() {
        return Err(Error::InvalidParam(format!(
            "{field} must be 1..={MAX_TEXT_CHARS} Unicode characters and not all whitespace"
        )));
    }
    Ok(())
}

fn validate_count(count: Option<u32>) -> Result<(), Error> {
    if let Some(c) = count
        && !(1..=50).contains(&c)
    {
        return Err(Error::InvalidParam("count must be between 1 and 50".into()));
    }
    Ok(())
}

/// HTTP/HTTPS URL with a host, no username/password, <= 8192 chars.
pub fn validate_http_url(field: &str, value: &str) -> Result<(), Error> {
    if value.chars().count() > MAX_URL_CHARS {
        return Err(Error::InvalidParam(format!(
            "{field} exceeds {MAX_URL_CHARS} characters"
        )));
    }
    let parsed = url::Url::parse(value)
        .map_err(|e| Error::InvalidParam(format!("{field} is not a valid URL: {e}")))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(Error::InvalidParam(format!(
            "{field} must be http or https"
        )));
    }
    if parsed.host_str().is_none_or(|h| h.is_empty()) {
        return Err(Error::InvalidParam(format!("{field} must contain a host")));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(Error::InvalidParam(format!(
            "{field} must not contain username or password"
        )));
    }
    Ok(())
}

impl SearchRequest {
    pub fn validate(&self) -> Result<(), Error> {
        validate_text("query", &self.query)?;
        validate_count(self.count)?;
        if let Some(q) = &self.ori_question {
            validate_text("ori_question", q)?;
        }
        Ok(())
    }
}

impl FetchRequest {
    pub fn validate(&self) -> Result<(), Error> {
        validate_http_url("url", &self.url)
    }
}

impl ImageQuery {
    pub fn validate(&self) -> Result<(), Error> {
        match (&self.url, &self.base64) {
            (Some(_), Some(_)) | (None, None) => {
                return Err(Error::InvalidParam(
                    "image: exactly one of url / base64 must be provided".into(),
                ));
            }
            (Some(url), None) => validate_http_url("image.url", url)?,
            (None, Some(b64)) => {
                if b64.starts_with("data:") {
                    return Err(Error::InvalidParam(
                        "image.base64 must be pure base64 without a data: prefix".into(),
                    ));
                }
                if b64.len() > MAX_IMAGE_BASE64_CHARS {
                    return Err(Error::InvalidParam(
                        "image.base64 exceeds 32 MiB decoded size".into(),
                    ));
                }
            }
        }
        if let Some(r) = &self.region {
            let (x_min, x_max) = (r.x_min.unwrap_or(0.0), r.x_max.unwrap_or(1.0));
            let (y_min, y_max) = (r.y_min.unwrap_or(0.0), r.y_max.unwrap_or(1.0));
            let in_range = [x_min, x_max, y_min, y_max]
                .iter()
                .all(|v| (0.0..=1.0).contains(v));
            if !in_range || x_max <= x_min || y_max <= y_min {
                return Err(Error::InvalidParam(
                    "image.region must satisfy 0 <= min < max <= 1 on both axes".into(),
                ));
            }
        }
        Ok(())
    }
}

impl ImageSearchRequest {
    pub fn validate(&self) -> Result<(), Error> {
        match self.mode {
            ImageSearchMode::TextToImage => {
                let query = self.query.as_deref().ok_or_else(|| {
                    Error::InvalidParam("query is required for text_to_image".into())
                })?;
                validate_text("query", query)?;
                if self.image.is_some() {
                    return Err(Error::InvalidParam(
                        "image must not be provided for text_to_image".into(),
                    ));
                }
            }
            ImageSearchMode::ImageToImage => {
                let image = self.image.as_ref().ok_or_else(|| {
                    Error::InvalidParam("image is required for image_to_image".into())
                })?;
                image.validate()?;
                if let Some(q) = &self.query {
                    validate_text("query", q)?;
                }
            }
        }
        validate_count(self.count)?;
        if let Some(q) = &self.ori_question {
            validate_text("ori_question", q)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn search(query: &str) -> SearchRequest {
        SearchRequest {
            query: query.into(),
            count: None,
            ori_question: None,
            localization: None,
            need_content: false,
            use_cache: None,
            country: None,
            search_lang: None,
            freshness: None,
            safesearch: None,
            offset: None,
        }
    }

    #[test]
    fn query_bounds() {
        assert!(search("rust").validate().is_ok());
        assert!(search("").validate().is_err());
        assert!(search("   ").validate().is_err());
        assert!(search(&"x".repeat(10_001)).validate().is_err());
        assert!(search(&"x".repeat(10_000)).validate().is_ok());
        // Unicode chars, not bytes.
        assert!(search(&"搜".repeat(10_000)).validate().is_ok());
    }

    #[test]
    fn count_bounds() {
        let mut req = search("rust");
        req.count = Some(50);
        assert!(req.validate().is_ok());
        req.count = Some(51);
        assert!(req.validate().is_err());
        req.count = Some(0);
        assert!(req.validate().is_err());
    }

    #[test]
    fn url_rules() {
        assert!(validate_http_url("url", "https://example.com/a").is_ok());
        assert!(validate_http_url("url", "ftp://example.com").is_err());
        assert!(validate_http_url("url", "https://user:pw@example.com").is_err());
        assert!(validate_http_url("url", "https://").is_err());
        assert!(validate_http_url("url", "not a url").is_err());
    }

    #[test]
    fn image_query_xor() {
        let both = ImageQuery {
            url: Some("https://example.com/a.png".into()),
            base64: Some("AAAA".into()),
            region: None,
        };
        assert!(both.validate().is_err());
        let neither = ImageQuery {
            url: None,
            base64: None,
            region: None,
        };
        assert!(neither.validate().is_err());
        let data_uri = ImageQuery {
            url: None,
            base64: Some("data:image/png;base64,AAAA".into()),
            region: None,
        };
        assert!(data_uri.validate().is_err());
    }

    #[test]
    fn region_rules() {
        let img = ImageQuery {
            url: Some("https://example.com/a.png".into()),
            base64: None,
            region: Some(ImageRegion {
                x_min: Some(0.8),
                x_max: Some(0.2),
                y_min: None,
                y_max: None,
            }),
        };
        assert!(img.validate().is_err());
    }

    #[test]
    fn image_mode_rules() {
        let t2i = ImageSearchRequest {
            mode: ImageSearchMode::TextToImage,
            query: Some("poster".into()),
            image: None,
            count: None,
            ori_question: None,
            localization: None,
            need_content: false,
            use_cache: None,
        };
        assert!(t2i.validate().is_ok());
        let mut bad = t2i.clone();
        bad.image = Some(ImageQuery {
            url: Some("https://example.com/a.png".into()),
            base64: None,
            region: None,
        });
        assert!(bad.validate().is_err());
        let i2i = ImageSearchRequest {
            mode: ImageSearchMode::ImageToImage,
            query: None,
            image: Some(ImageQuery {
                url: Some("https://example.com/a.png".into()),
                base64: None,
                region: None,
            }),
            count: None,
            ori_question: None,
            localization: None,
            need_content: false,
            use_cache: None,
        };
        assert!(i2i.validate().is_ok());
    }
}
