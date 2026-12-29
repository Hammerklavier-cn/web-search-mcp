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
use serde::{Deserialize, Serialize};

use crate::credentials::ApiKey;
use crate::error::Error;
use crate::provider::{
    ContentBlock, FetchProvider, FetchRequest, FetchResponse, ImageInfo, ImageSearchMode,
    ImageSearchProvider, ImageSearchRequest, ImageSearchResponse, ImageSearchResult,
    SearchProvider, SearchRequest, SearchResponse, SearchResult,
};
use crate::upstream::UpstreamClient;

/// DeepSeek Search + Fetch adapter. Cheap to clone (shared HTTP client).
#[derive(Clone)]
pub struct DeepSeekProvider {
    client: UpstreamClient,
    base_url: String,
}

// ---------------------------------------------------------------------------
// Vendor wire types (private to this module)
// ---------------------------------------------------------------------------

#[derive(Serialize)]
struct TextSearchBody<'a> {
    #[serde(rename = "type")]
    kind: &'static str,
    query: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    count: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ori_question: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    localization: Option<&'a str>,
    need_content: bool,
}

#[derive(Serialize)]
struct ImageSearchBody<'a> {
    #[serde(rename = "type")]
    kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    query: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    image: Option<ImageBody<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    count: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ori_question: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    localization: Option<&'a str>,
    need_content: bool,
}

#[derive(Serialize)]
struct ImageBody<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    url: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    base64: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    region: Option<RegionBody>,
}

#[derive(Serialize)]
struct RegionBody {
    #[serde(skip_serializing_if = "Option::is_none")]
    x_min: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    y_min: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    x_max: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    y_max: Option<f64>,
}

#[derive(Serialize)]
struct FetchBody<'a> {
    url: &'a str,
}

#[derive(Deserialize)]
struct TextSearchResponse {
    #[serde(default)]
    results: Vec<TextResult>,
}

#[derive(Deserialize)]
struct TextResult {
    #[serde(default)]
    title: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    snippet: String,
    #[serde(default)]
    summary: String,
    #[serde(default)]
    content: String,
    #[serde(default)]
    site_name: Option<String>,
    #[serde(default)]
    site_icon: Option<String>,
    #[serde(default)]
    date: Option<String>,
    #[serde(default)]
    rerank_score: Option<f64>,
    #[serde(default)]
    authority: Option<i32>,
}

#[derive(Deserialize)]
struct ImageSearchResponseBody {
    #[serde(default)]
    results: Vec<ImageResult>,
}

#[derive(Deserialize)]
struct ImageResult {
    #[serde(default)]
    image: ImageInfoBody,
    #[serde(default)]
    title: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    snippet: String,
    #[serde(default)]
    summary: String,
    #[serde(default)]
    content: Vec<ContentBlockBody>,
    #[serde(default)]
    site_name: Option<String>,
    #[serde(default)]
    site_icon: Option<String>,
    #[serde(default)]
    date: Option<String>,
    #[serde(default)]
    rerank_score: Option<f64>,
    #[serde(default)]
    authority: Option<i32>,
}

#[derive(Deserialize, Default)]
struct ImageInfoBody {
    #[serde(default)]
    originurl: Option<String>,
    #[serde(default)]
    image_alt: String,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    thumbnail_url: Option<String>,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum ContentBlockBody {
    Text {
        #[serde(default)]
        text: String,
    },
    Image {
        #[serde(default)]
        img_url: String,
        #[serde(default)]
        img_alt: String,
    },
}

#[derive(Deserialize)]
struct FetchResponseBody {
    #[serde(default)]
    title: String,
    #[serde(default)]
    content: String,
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
        req.validate()?;
        let body = TextSearchBody {
            kind: "text",
            query: &req.query,
            count: req.count,
            ori_question: req.ori_question.as_deref(),
            localization: req.localization.as_deref(),
            need_content: req.need_content,
        };
        let vendor: TextSearchResponse = self
            .client
            .post_json(&self.search_url(), key, &body)
            .await?;
        let results = vendor
            .results
            .into_iter()
            .map(|r| SearchResult {
                title: r.title,
                url: r.url,
                snippet: r.snippet,
                summary: r.summary,
                content: r.content,
                site_name: r.site_name,
                site_icon: r.site_icon,
                date: r.date,
                rerank_score: r.rerank_score,
                authority: r.authority,
            })
            .collect();
        Ok(SearchResponse { results })
    }
}

#[async_trait]
impl ImageSearchProvider for DeepSeekProvider {
    async fn image_search(
        &self,
        key: &ApiKey,
        req: &ImageSearchRequest,
    ) -> Result<ImageSearchResponse, Error> {
        req.validate()?;
        let kind = match req.mode {
            ImageSearchMode::TextToImage => "text_to_image",
            ImageSearchMode::ImageToImage => "image_to_image",
        };
        let image = req.image.as_ref().map(|img| ImageBody {
            url: img.url.as_deref(),
            base64: img.base64.as_deref(),
            region: img.region.as_ref().map(|r| RegionBody {
                x_min: r.x_min,
                y_min: r.y_min,
                x_max: r.x_max,
                y_max: r.y_max,
            }),
        });
        let body = ImageSearchBody {
            kind,
            query: req.query.as_deref(),
            image,
            count: req.count,
            ori_question: req.ori_question.as_deref(),
            localization: req.localization.as_deref(),
            need_content: req.need_content,
        };
        let vendor: ImageSearchResponseBody = self
            .client
            .post_json(&self.search_url(), key, &body)
            .await?;
        let results = vendor
            .results
            .into_iter()
            .map(|r| ImageSearchResult {
                image: ImageInfo {
                    originurl: r.image.originurl,
                    image_alt: r.image.image_alt,
                    url: r.image.url,
                    thumbnail_url: r.image.thumbnail_url,
                },
                title: r.title,
                url: r.url,
                snippet: r.snippet,
                summary: r.summary,
                content: r
                    .content
                    .into_iter()
                    .map(|b| match b {
                        ContentBlockBody::Text { text } => ContentBlock::Text { text },
                        ContentBlockBody::Image { img_url, img_alt } => {
                            ContentBlock::Image { img_url, img_alt }
                        }
                    })
                    .collect(),
                site_name: r.site_name,
                site_icon: r.site_icon,
                date: r.date,
                rerank_score: r.rerank_score,
                authority: r.authority,
            })
            .collect();
        Ok(ImageSearchResponse { results })
    }
}

#[async_trait]
impl FetchProvider for DeepSeekProvider {
    async fn fetch(&self, key: &ApiKey, req: &FetchRequest) -> Result<FetchResponse, Error> {
        req.validate()?;
        let body = FetchBody { url: &req.url };
        let vendor: FetchResponseBody =
            self.client.post_json(&self.fetch_url(), key, &body).await?;
        Ok(FetchResponse {
            title: vendor.title,
            content: vendor.content,
        })
    }
}
