//! DeepSeek adapter: Search (text + image) and Fetch.
//!
//! # API spec (from <https://api-docs.deepseek.com/zh-cn/guides/search/> and
//! `.../guides/fetch/`, fetched 2026-12-29)
//!
//! Auth: `Authorization: Bearer <key>`, `Content-Type: application/json`.
//!
//! ## POST {base}/v1/tools/search
//!
//! Text request body (unknown fields are ignored by the server):
//! ```json
//! {"type":"text","query":"...","count":10,"ori_question":"...",
//!  "localization":"<ip>","need_content":false}
//! ```
//! - `type` defaults to `text`; `count` 1..=50 default 10; `ori_question`
//!   optional (null = absent); `localization` optional IP string.
//! - Text response: `{"type":"text","results":[{rerank_score,title,url,
//!   snippet,summary,content,site_name,site_icon,date,authority}]}`.
//!   `content` is "" unless need_content; site_name/site_icon/date may be null;
//!   date is RFC 3339 +08:00; authority -1 means unknown.
//!
//! Image request body:
//! - text_to_image: `{"type":"text_to_image","query":"...","count":N,...}` —
//!   MUST NOT include `image` (server returns 400).
//! - image_to_image: `{"type":"image_to_image","image":{"url":"..."} |
//!   {"base64":"..."},"region":{x_min,y_min,x_max,y_max}?,"query"?,"count",...}`
//!   region uses relative coords [0,1], defaults 0/0/1/1.
//! - Image response: same envelope, `results[].image = {originurl?, image_alt,
//!   url|null, thumbnail_url|null}` and `content` is an ARRAY of
//!   `{"type":"text","text":"..."}` / `{"type":"image","img_url":"...","img_alt":"..."}`
//!   (empty array when need_content=false). `originurl` may be absent.
//!   Image links are opaque temporary URLs — pass through unchanged.
//!
//! ## POST {base}/v1/tools/fetch
//! Request `{"url":"..."}`; response `{"title":"...","content":"<markdown>"}`.
//!
//! ## Errors
//! OpenAI-compatible body `{"error":{message,type,param:null,code}}`.
//! Retryable: 408/429/5xx (handled by `UpstreamClient`); 402 = insufficient
//! balance; 401 = bad key; fetch 403 = security policy, 404 = no content.
//!
//! ## Limits
//! Search QPS 100/account (text+image share it), Fetch QPS 25/account plus
//! per-target-domain limits. Billing: per successful non-empty request.
//!
//! # Implementation notes
//! - Use [`UpstreamClient::post_json`] for ALL calls (it owns retry/timeouts).
//! - Validate requests via the `validate()` methods BEFORE calling upstream.
//! - Map upstream JSON with private serde structs local to this module, then
//!   convert into the unified types from `provider/mod.rs`. Do NOT expose
//!   vendor serde types publicly.
//! - `base_url` is injectable so tests can point at a wiremock server.

use async_trait::async_trait;

use crate::credentials::ApiKey;
use crate::error::Error;
use crate::provider::{
    FetchProvider, FetchRequest, FetchResponse, ImageSearchProvider, ImageSearchRequest,
    ImageSearchResponse, SearchProvider, SearchRequest, SearchResponse,
};
use crate::upstream::UpstreamClient;

/// DeepSeek Search + Fetch adapter. Cheap to clone (shared HTTP client).
#[derive(Clone)]
#[allow(dead_code)] // TODO(M1 provider task): remove when implemented
pub struct DeepSeekProvider {
    client: UpstreamClient,
    base_url: String,
}

impl DeepSeekProvider {
    /// `base_url` is normally `https://api.deepseek.com` (no trailing slash).
    pub fn new(client: UpstreamClient, base_url: impl Into<String>) -> Self {
        Self {
            client,
            base_url: base_url.into().trim_end_matches('/').to_string(),
        }
    }

    fn search_url(&self) -> String {
        format!("{}/v1/tools/search", self.base_url)
    }

    fn fetch_url(&self) -> String {
        format!("{}/v1/tools/fetch", self.base_url)
    }
}

#[async_trait]
impl SearchProvider for DeepSeekProvider {
    async fn search(&self, key: &ApiKey, req: &SearchRequest) -> Result<SearchResponse, Error> {
        // TODO(M1 provider task): validate, build text-search body, POST, map response.
        let _ = (key, req, self.search_url());
        todo!("DeepSeek text search")
    }
}

#[async_trait]
impl ImageSearchProvider for DeepSeekProvider {
    async fn image_search(
        &self,
        key: &ApiKey,
        req: &ImageSearchRequest,
    ) -> Result<ImageSearchResponse, Error> {
        // TODO(M1 provider task): validate, build text_to_image/image_to_image
        // body (include region only when set), POST, map response incl. content blocks.
        let _ = (key, req, self.search_url());
        todo!("DeepSeek image search")
    }
}

#[async_trait]
impl FetchProvider for DeepSeekProvider {
    async fn fetch(&self, key: &ApiKey, req: &FetchRequest) -> Result<FetchResponse, Error> {
        // TODO(M1 provider task): validate, POST {"url": ...}, map {title, content}.
        let _ = (key, req, self.fetch_url());
        todo!("DeepSeek fetch")
    }
}
