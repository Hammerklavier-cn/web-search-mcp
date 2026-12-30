//! Serper.dev (Google Search SERP API) adapter. Implements `SearchProvider`
//! (web search) and `ImageSearchProvider` (text-to-image only).
//!
//! # API spec (verified 2026-12-30 from <https://serper.dev>, the public
//! Playground, APIs.io's OpenAPI artifacts for `serper-search-api` /
//! `serper-images-api`, and an independently observed reference of the
//! Playground from 2026-08-08)
//!
//! Base URL: `https://google.serper.dev` (injectable via `SERPER_BASE_URL`).
//!
//! Auth (POST):
//! - Header `X-API-KEY: <key>` (REQUIRED). Clients of this server send
//!   `Authorization: Bearer <key>`; the MCP tool layer extracts the key and
//!   this adapter converts it to `X-API-KEY`. Never log the key.
//! - `Content-Type: application/json` (set by reqwest `.json()`).
//!
//! ## POST {base}/search (web search)
//!
//! Request body:
//! ```json
//! {"q":"apple inc","num":10,"gl":"us","hl":"en","page":1}
//! ```
//! - `q` (string, REQUIRED): query text. Serper publishes no hard character
//!   limit; locally capped at 1..=2000 Unicode chars (non-blank) to match the
//!   other providers.
//! - `num` (int, default 10): 1..=100 per the OpenAPI artifacts. The unified
//!   `SearchRequest.count` contract is 1..=50, so the local cap is **1..=50**.
//! - `gl` (string, default `us`): 2-letter ISO 3166-1 alpha-2 country code,
//!   lowercase (e.g. `us`, `cn`). Mapped from `req.country`.
//! - `hl` (string, default `en`): interface language code, lowercase (e.g.
//!   `en`, `zh-cn`). Mapped from `req.search_lang`.
//! - `page` (int, default 1): 1-based result page. Mapped from
//!   `SearchRequest.offset` (zero-based) as `page = offset + 1`; locally
//!   `offset` is 0..=9 (page 1..=10).
//! - Other Serper parameters (`tbs`, `location`, `autocorrect`, ...) are not
//!   exposed. `SearchRequest` fields `freshness`, `safesearch`, `ori_question`,
//!   `localization` and `need_content` are ignored (Serper web search returns
//!   no full page body, so `content` is always empty).
//!
//! Response 200 shape (fields not used here are ignored; `organic` may be
//! absent and defaults to an empty array):
//! ```json
//! {"searchParameters":{"q":"apple inc","gl":"us","hl":"en","num":10},
//!  "organic":[{"title":"...","link":"https://...","snippet":"...",
//!              "date":"1 day ago","position":1,"sitelinks":[...]}],
//!  "peopleAlsoAsk":[...],"relatedSearches":[...],"credits":1}
//! ```
//!
//! Mapping to unified [`SearchResult`]:
//! - `title` <- `organic[].title`
//! - `url` <- `organic[].link`
//! - `snippet` <- `organic[].snippet` (empty string if absent)
//! - `summary` <- `organic[].snippet` (same text; Serper provides no longer
//!   summary)
//! - `content` <- `""` (Serper returns no full page body)
//! - `site_name` <- host/domain of `organic[].link` (leading `www.` stripped),
//!   `None` when `link` is missing/unparseable
//! - `site_icon` <- `None`
//! - `date` <- `organic[].date` (opaque relative string such as `"1 day ago"`)
//! - `rerank_score` <- `None`, `authority` <- `None`
//!
//! ## POST {base}/images (text-to-image search only)
//!
//! Request body: `{"q":"lion","num":10,"gl":"us","hl":"en"}` — same parameter
//! rules as `/search` (`q` 1..=2000 local, `num` 1..=50 local / 1..=100
//! upstream, `gl`/`hl` lowercased). Serper has NO image-to-image endpoint
//! exposed here (`/lens` takes an image URL but is out of scope), so
//! `ImageSearchMode::ImageToImage` is rejected locally with
//! `Error::InvalidParam("Serper only supports text-to-image search")`.
//!
//! Response 200 shape (`images` may be absent and defaults to an empty array):
//! ```json
//! {"images":[{"title":"Apple Inc. - Wikipedia",
//!   "imageUrl":"https://upload.wikimedia.org/...","imageWidth":814,
//!   "imageHeight":1000,"thumbnailUrl":"https://encrypted-tbn0.gstatic.com/...",
//!   "thumbnailWidth":403,"thumbnailHeight":496,
//!   "source":"Wikipedia","domain":"en.wikipedia.org",
//!   "link":"https://en.wikipedia.org/wiki/Apple_Inc.","position":1}]}
//! ```
//!
//! Mapping to unified [`ImageSearchResult`]:
//! - `image.originurl` <- `images[].imageUrl` (direct image URL; `None` if
//!   empty)
//! - `image.url` <- `images[].imageUrl` (Serper returns DIRECT source-site
//!   image URLs, NOT expiring temporary links like DeepSeek; the same URL is
//!   placed in both `originurl` and `url` so the field is always usable)
//! - `image.thumbnail_url` <- `images[].thumbnailUrl` (direct Google
//!   thumbnail URL; `None` if empty)
//! - `image.image_alt` <- `title` (fallback `source`, `domain`, `link`)
//! - `title` <- `images[].title`
//! - `url` <- `images[].link` (URL of the page containing the image, NOT the
//!   image URL)
//! - `snippet` <- `source` (fallback `title`)
//! - `summary` <- `"source — title"` when both are non-empty, else `source` /
//!   `title` / `domain` / `link`
//! - `content` <- `[]`
//! - `site_name` <- `source` (fallback `domain`), `None` if both empty
//! - `site_icon` <- `None`, `date` <- `None`
//! - `rerank_score` <- `None`, `authority` <- `None`
//!
//! ## Errors & retry behavior
//! Non-2xx bodies use a flat envelope, e.g. `403` invalid/missing key:
//! ```json
//! {"message":"Unauthorized. Sign up for a free account.","statusCode":403}
//! ```
//! `Error::from_upstream` ALREADY extracts the top-level `message` (and any
//! `code`). Status policy from [`Error::is_retryable`]:
//! - `403` (invalid key) is NOT retryable and fails after one attempt.
//! - `429` (QPS limit exceeded OR credit balance exhausted; Serper publishes
//!   no `Retry-After`/`RateLimit-*` headers) IS retried by the default policy
//!   (408/429/5xx up to `max_retries`), as are 5xx and transport/timeouts.
//! - `400`/`401` are NOT retried.
//!
//! Batch requests are not used (single objects only, so a 200 response never
//! carries a per-item error envelope).

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::credentials::ApiKey;
use crate::error::Error;
use crate::provider::{
    ImageInfo, ImageSearchMode, ImageSearchProvider, ImageSearchRequest, ImageSearchResponse,
    ImageSearchResult, SearchProvider, SearchRequest, SearchResponse, SearchResult,
};
use crate::upstream::UpstreamClient;

/// Local query length cap (Unicode characters). Serper documents no explicit
/// maximum; 2000 matches common SERP limits while rejecting empty/abusive input.
pub const MAX_QUERY_CHARS: usize = 2000;
/// Local result-count cap. Serper's `num` accepts 1..=100; this server's
/// unified search contract is 1..=50, so requests above 50 are rejected.
pub const MAX_COUNT: u32 = 50;
/// Maximum 1-based page number (`SearchRequest.offset` 0..=9 maps to page
/// 1..=10).
pub const MAX_PAGE: u32 = 10;

#[derive(Debug, Default, Serialize)]
struct SearchBody<'a> {
    q: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    num: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    gl: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    hl: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    page: Option<u32>,
}

#[derive(Debug, Serialize)]
struct ImageBody<'a> {
    q: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    num: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    gl: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    hl: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct VendorSearchResponse {
    #[serde(default)]
    organic: Vec<VendorOrganic>,
}

#[derive(Debug, Default, Deserialize)]
struct VendorOrganic {
    #[serde(default)]
    title: String,
    #[serde(default)]
    link: String,
    #[serde(default)]
    snippet: String,
    #[serde(default)]
    date: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct VendorImagesResponse {
    #[serde(default)]
    images: Vec<VendorImage>,
}

#[derive(Debug, Default, Deserialize)]
struct VendorImage {
    #[serde(default)]
    title: String,
    #[serde(rename = "imageUrl", default)]
    image_url: String,
    #[serde(rename = "thumbnailUrl", default)]
    thumbnail_url: String,
    #[serde(default)]
    source: String,
    #[serde(default)]
    domain: String,
    #[serde(default)]
    link: String,
}

/// Serper.dev adapter (web search + text-to-image image search). Cheap to
/// clone (shared HTTP client).
#[derive(Clone)]
pub struct SerperProvider {
    client: UpstreamClient,
    base_url: String,
}

impl SerperProvider {
    /// `base_url` is normally `https://google.serper.dev` (no trailing slash).
    pub fn new(client: UpstreamClient, base_url: impl Into<String>) -> Self {
        Self {
            client,
            base_url: base_url.into().trim_end_matches('/').to_string(),
        }
    }

    fn search_url(&self) -> String {
        format!("{}/search", self.base_url)
    }

    fn images_url(&self) -> String {
        format!("{}/images", self.base_url)
    }

    /// Text-to-image search with optional Serper `gl` (country) / `hl`
    /// (language) parameters, which are not part of the unified
    /// [`ImageSearchRequest`]. `country` and `search_lang` are validated and
    /// lowercased before being sent. Also called by the
    /// [`ImageSearchProvider`] trait impl with `None`/`None`.
    pub async fn image_search_with_options(
        &self,
        key: &ApiKey,
        req: &ImageSearchRequest,
        country: Option<&str>,
        search_lang: Option<&str>,
    ) -> Result<ImageSearchResponse, Error> {
        validate_image_options(req, country, search_lang)?;
        let Some(query) = req.query.as_deref() else {
            return Err(Error::InvalidParam(
                "query is required for text_to_image".into(),
            ));
        };
        let body = ImageBody {
            q: query,
            num: req.count,
            gl: country.map(str::to_lowercase),
            hl: search_lang.map(str::to_lowercase),
        };
        let headers = [(
            reqwest::header::HeaderName::from_static("x-api-key"),
            key.secret().to_string(),
        )];
        let vendor: VendorImagesResponse = self
            .client
            .post_json_headers(&self.images_url(), &headers, &body)
            .await?;
        Ok(ImageSearchResponse {
            results: vendor.images.into_iter().map(map_image).collect(),
        })
    }
}

fn validate_query(query: &str) -> Result<(), Error> {
    let chars = query.chars().count();
    if chars == 0 || chars > MAX_QUERY_CHARS || query.trim().is_empty() {
        return Err(Error::InvalidParam(format!(
            "query must be 1..={MAX_QUERY_CHARS} Unicode characters and not all whitespace"
        )));
    }
    Ok(())
}

fn validate_count(count: Option<u32>) -> Result<(), Error> {
    if let Some(c) = count
        && !(1..=MAX_COUNT).contains(&c)
    {
        return Err(Error::InvalidParam(format!(
            "count must be between 1 and {MAX_COUNT} for Serper"
        )));
    }
    Ok(())
}

fn validate_country(country: Option<&str>) -> Result<(), Error> {
    if let Some(c) = country {
        let valid = c.chars().count() == 2 && c.chars().all(|ch| ch.is_ascii_alphabetic());
        if !valid {
            return Err(Error::InvalidParam(
                "country must be a 2-letter ISO 3166-1 alpha-2 code, e.g. US or CN".into(),
            ));
        }
    }
    Ok(())
}

fn validate_search_lang(lang: Option<&str>) -> Result<(), Error> {
    if let Some(l) = lang {
        let n = l.chars().count();
        let valid =
            (2..=8).contains(&n) && l.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '-');
        if !valid {
            return Err(Error::InvalidParam(
                "search_lang must be 2..=8 characters (ASCII letters, digits or '-'), e.g. en or zh-cn"
                    .into(),
            ));
        }
    }
    Ok(())
}

/// Validate Serper `country` (`gl`) and `search_lang` (`hl`) options locally,
/// before any rate-limit/cache/HTTP work.
pub fn validate_locale(country: Option<&str>, search_lang: Option<&str>) -> Result<(), Error> {
    validate_country(country)?;
    validate_search_lang(search_lang)?;
    Ok(())
}

/// Validate a Serper web-search request locally, before any cache, rate-limit
/// or HTTP work.
///
/// Rules (return `Error::InvalidParam` on violation; also used by `search()`):
/// - `query`: 1..=2000 Unicode chars, not all whitespace.
/// - `count` (when Some): 1..=50 (local cap; Serper's upstream `num` max is 100).
/// - `offset` (when Some): 0..=9 (mapped to Serper `page = offset + 1`, max 10).
/// - `country` (when Some): 2 ASCII letters (sent lowercased as `gl`).
/// - `search_lang` (when Some): 2..=8 chars of ASCII letters, digits or `-`
///   (sent lowercased as `hl`).
pub fn validate_request(req: &SearchRequest) -> Result<(), Error> {
    validate_query(&req.query)?;
    validate_count(req.count)?;
    if let Some(o) = req.offset
        && !(0..MAX_PAGE).contains(&o)
    {
        return Err(Error::InvalidParam(format!(
            "offset must be between 0 and {} (page 1..={MAX_PAGE})",
            MAX_PAGE - 1
        )));
    }
    validate_locale(req.country.as_deref(), req.search_lang.as_deref())
}

/// Validate a Serper image-search request locally (text-to-image only).
///
/// Rules:
/// - `mode` MUST be `ImageSearchMode::TextToImage`; `ImageToImage` returns
///   `Error::InvalidParam("Serper only supports text-to-image search")`.
/// - `query` MUST be `Some` and 1..=2000 Unicode chars, not all whitespace.
/// - `image` MUST be `None`.
/// - `count` (when Some): 1..=50.
pub fn validate_image_request(req: &ImageSearchRequest) -> Result<(), Error> {
    validate_image_options(req, None, None)
}

/// Like [`validate_image_request`], also validating the Serper `gl`/`hl`
/// options passed separately (they are not fields of `ImageSearchRequest`).
pub fn validate_image_options(
    req: &ImageSearchRequest,
    country: Option<&str>,
    search_lang: Option<&str>,
) -> Result<(), Error> {
    match req.mode {
        ImageSearchMode::ImageToImage => {
            return Err(Error::InvalidParam(
                "Serper only supports text-to-image search".into(),
            ));
        }
        ImageSearchMode::TextToImage => {
            let query = req
                .query
                .as_deref()
                .ok_or_else(|| Error::InvalidParam("query is required for text_to_image".into()))?;
            validate_query(query)?;
            if req.image.is_some() {
                return Err(Error::InvalidParam(
                    "image must not be provided for text_to_image".into(),
                ));
            }
        }
    }
    validate_count(req.count)?;
    validate_locale(country, search_lang)?;
    Ok(())
}

fn non_empty(s: String) -> Option<String> {
    if s.trim().is_empty() { None } else { Some(s) }
}

/// Extract the host/domain of a result link, stripping a leading `www.`.
fn domain_from_link(link: &str) -> Option<String> {
    let parsed = url::Url::parse(link).ok()?;
    let host = parsed.host_str()?;
    if host.is_empty() {
        return None;
    }
    Some(host.strip_prefix("www.").unwrap_or(host).to_string())
}

fn map_organic(r: VendorOrganic) -> SearchResult {
    let site_name = domain_from_link(&r.link);
    let summary = r.snippet.clone();
    SearchResult {
        title: r.title,
        url: r.link,
        snippet: r.snippet,
        summary,
        content: String::new(),
        site_name,
        site_icon: None,
        date: r.date.and_then(non_empty),
        rerank_score: None,
        authority: None,
    }
}

fn map_image(r: VendorImage) -> ImageSearchResult {
    let image_url = non_empty(r.image_url);
    let thumbnail_url = non_empty(r.thumbnail_url);
    let source = non_empty(r.source);
    let domain = non_empty(r.domain);
    let link = r.link;
    let title = r.title;

    let image_alt = if !title.is_empty() {
        title.clone()
    } else if let Some(s) = &source {
        s.clone()
    } else if let Some(d) = &domain {
        d.clone()
    } else if !link.is_empty() {
        link.clone()
    } else {
        String::new()
    };

    let snippet = source.clone().unwrap_or_else(|| title.clone());
    let summary = match (&source, title.is_empty()) {
        (Some(s), false) if *s == title => s.clone(),
        (Some(s), false) => format!("{s} — {title}"),
        (Some(s), true) => s.clone(),
        (None, false) => title.clone(),
        (None, true) => domain
            .clone()
            .or_else(|| non_empty(link.clone()))
            .unwrap_or_default(),
    };
    let site_name = source.or(domain);

    ImageSearchResult {
        image: ImageInfo {
            originurl: image_url.clone(),
            image_alt,
            url: image_url,
            thumbnail_url,
        },
        title,
        url: link,
        snippet,
        summary,
        content: Vec::new(),
        site_name,
        site_icon: None,
        date: None,
        rerank_score: None,
        authority: None,
    }
}

#[async_trait]
impl SearchProvider for SerperProvider {
    async fn search(&self, key: &ApiKey, req: &SearchRequest) -> Result<SearchResponse, Error> {
        validate_request(req)?;
        let body = SearchBody {
            q: &req.query,
            num: req.count,
            gl: req.country.as_deref().map(str::to_lowercase),
            hl: req.search_lang.as_deref().map(str::to_lowercase),
            page: req.offset.map(|o| o + 1),
        };
        let headers = [(
            reqwest::header::HeaderName::from_static("x-api-key"),
            key.secret().to_string(),
        )];
        let vendor: VendorSearchResponse = self
            .client
            .post_json_headers(&self.search_url(), &headers, &body)
            .await?;
        let results = vendor.organic.into_iter().map(map_organic).collect();
        Ok(SearchResponse { results })
    }
}

#[async_trait]
impl ImageSearchProvider for SerperProvider {
    async fn image_search(
        &self,
        key: &ApiKey,
        req: &ImageSearchRequest,
    ) -> Result<ImageSearchResponse, Error> {
        self.image_search_with_options(key, req, None, None).await
    }
}
