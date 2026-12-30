//! SearXNG adapter. SearXNG is a self-hosted metasearch engine that implements
//! `SearchProvider` ONLY — there is no page-fetch endpoint, so `/searxng`
//! exposes just `web_search`.
//!
//! # Keyless auth model
//!
//! SearXNG normally requires **no API key**. Clients of `/searxng` may omit
//! `Authorization` entirely: the tool layer substitutes [`ANONYMOUS_KEY`] for
//! local rate-limiter bucketing and cache fingerprinting only, and this adapter
//! MUST NOT send that sentinel upstream. When the client (or stdio
//! `SEARXNG_API_KEY`) supplies a real non-sentinel token, it is forwarded as
//! `Authorization: Bearer <token>` so a SearXNG instance behind an auth proxy
//! (e.g. OAuth2 proxy / reverse proxy basic auth shim) can be used.
//!
//! # API spec (from <https://docs.searxng.org/dev/search_api.html>, retrieved
//! # 2026-12-30)
//!
//! Endpoint: `GET {base}/search` (query-string parameters). The instance's
//! `settings.yml` MUST enable `json` under `search.formats`:
//!
//! ```yaml
//! search:
//!   formats:
//!     - html
//!     - json
//! ```
//!
//! Without that, `/search?format=json` returns HTTP 403 (or HTML) and the
//! adapter surfaces `Error::Upstream` / `Error::Decode` as a model-readable
//! tool error instead of results.
//!
//! Headers:
//! - None when anonymous (an empty header slice is passed to
//!   `UpstreamClient::get_json_headers`, which only adds `Accept: application/json`).
//! - `Authorization: Bearer <key>` ONLY when `key.secret() != ANONYMOUS_KEY`.
//!   Never log the token.
//!
//! Query parameters sent:
//! - `q` (string, REQUIRED): the search query (1..=10_000 Unicode chars, not
//!   blank). SearXNG passes it through to its engines, so operators work when
//!   the underlying engines support them.
//! - `format` = `json` (REQUIRED).
//! - `pageno` (1-based page number, default 1): sent as
//!   `req.offset.unwrap_or(0) + 1` when `req.offset` is set. `offset` is
//!   validated locally to 0..=99.
//! - `language`: from `req.search_lang` when set; validated locally to 2..=10
//!   non-blank chars (e.g. `en`, `zh-CN`).
//! - `safesearch`: mapped from `req.safesearch`: `off` -> `0`, `moderate` -> `1`,
//!   `strict` -> `2` (validated locally; SearXNG's defaults are used when absent).
//!
//! Deliberately ignored request fields: `country`, `freshness`, `ori_question`,
//! `localization`, `need_content`.
//!
//! ## Count handling
//!
//! SearXNG's `/search` endpoint has no uniform `count` parameter across all
//! engines, so the adapter fetches the engine's default page and **truncates
//! `results` to `req.count` locally** after mapping. `count` is validated
//! locally to 1..=50 before any HTTP call (shared `SearchRequest::validate`
//! bound). If the upstream returns fewer results than requested, fewer are
//! returned.
//!
//! ## Response 200 shape
//!
//! ```json
//! {"query":"...","number_of_results":0,"results":[{
//!   "url":"https://example.com/",
//!   "title":"Example",
//!   "content":"A short snippet (may be absent).",
//!   "engine":"google",
//!   "engines":["google","bing"],
//!   "category":"general",
//!   "parsed_url":["https","example.com","/",...],
//!   "img_src":"https://.../thumb.jpg",
//!   "thumbnail":"https://.../thumb.jpg",
//!   "publishedDate":"2026-01-01T00:00:00"
//! }]}
//! ```
//! `results` and every field inside a result may be ABSENT — all vendor
//! fields are `Option` / `#[serde(default)]`. Results with an empty `url` are
//! skipped.
//!
//! ## Mapping to unified [`SearchResult`]
//! - `title` ← `title` (empty string if absent), `url` ← `url`
//! - `snippet` ← `content` (or `""`)
//! - `summary` ← `content` (SearXNG snippets are short; same text is used for
//!   both snippet and summary)
//! - `content` ← `""` (SearXNG returns snippets, not page bodies)
//! - `site_name` ← `engine`, else the first non-empty element of `engines`,
//!   else the URL host (domain)
//! - `site_icon` ← `None` (`img_src`/`thumbnail` are result preview thumbnails,
//!   not site icons — deliberately not mapped)
//! - `date` ← `publishedDate` (string or number passthrough; other JSON types
//!   ignored)
//! - `rerank_score` ← `None`, `authority` ← `None` (SearXNG doesn't provide them)

use async_trait::async_trait;
use serde::Deserialize;

use crate::credentials::ApiKey;
use crate::error::Error;
use crate::provider::{SearchProvider, SearchRequest, SearchResponse, SearchResult};
use crate::upstream::UpstreamClient;

/// Sentinel key used locally (rate limiter + cache only) for keyless requests.
/// NEVER sent to the SearXNG upstream as `Authorization`.
pub const ANONYMOUS_KEY: &str = "searxng-anonymous";

#[derive(Debug, Deserialize)]
struct VendorResponse {
    #[serde(default)]
    results: Vec<VendorResult>,
}

#[derive(Debug, Deserialize)]
struct VendorResult {
    #[serde(default)]
    title: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    content: Option<String>,
    #[serde(default)]
    engine: Option<String>,
    #[serde(default)]
    engines: Option<Vec<String>>,
    #[serde(default, rename = "publishedDate")]
    published_date: Option<serde_json::Value>,
}

/// SearXNG search adapter. Cheap to clone (shared HTTP client).
#[derive(Clone)]
pub struct SearxngProvider {
    client: UpstreamClient,
    base_url: String,
}

impl SearxngProvider {
    /// `base_url` is normally `http://127.0.0.1:8888` (no trailing slash).
    pub fn new(client: UpstreamClient, base_url: impl Into<String>) -> Self {
        Self {
            client,
            base_url: base_url.into().trim_end_matches('/').to_string(),
        }
    }

    fn search_url(&self) -> String {
        format!("{}/search", self.base_url)
    }
}

/// Validate a SearXNG search request locally, before any cache/rate-limit/HTTP
/// work.
///
/// Rules (return `Error::InvalidParam` on violation; also used by `search()`):
/// - `query`: 1..=10_000 Unicode chars, not all whitespace (via
///   [`SearchRequest::validate`]).
/// - `count` (when Some): 1..=50 (via [`SearchRequest::validate`]); count is
///   applied locally by truncation because SearXNG has no uniform count param.
/// - `offset` (when Some): 0..=99 (converted to 1-based `pageno`).
/// - `search_lang` (when Some): 2..=10 chars and not blank.
/// - `safesearch` (when Some): `"off"` | `"moderate"` | `"strict"`.
pub fn validate_request(req: &SearchRequest) -> Result<(), Error> {
    req.validate()?;
    if let Some(o) = req.offset
        && o > 99
    {
        return Err(Error::InvalidParam(
            "offset must be between 0 and 99".into(),
        ));
    }
    if let Some(lang) = &req.search_lang {
        let n = lang.chars().count();
        if !(2..=10).contains(&n) || lang.trim().is_empty() {
            return Err(Error::InvalidParam(
                "search_lang must be 2..=10 non-blank characters".into(),
            ));
        }
    }
    if let Some(safe) = &req.safesearch
        && !matches!(safe.as_str(), "off" | "moderate" | "strict")
    {
        return Err(Error::InvalidParam(
            "safesearch must be one of off, moderate, strict".into(),
        ));
    }
    Ok(())
}

fn safesearch_param(value: &str) -> &'static str {
    match value {
        "off" => "0",
        "moderate" => "1",
        "strict" => "2",
        _ => "1",
    }
}

fn domain_of(url: &str) -> Option<String> {
    url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_string))
        .filter(|h| !h.is_empty())
}

fn date_string(value: Option<serde_json::Value>) -> Option<String> {
    match value {
        Some(serde_json::Value::String(s)) if !s.is_empty() => Some(s),
        Some(serde_json::Value::Number(n)) => Some(n.to_string()),
        _ => None,
    }
}

#[async_trait]
impl SearchProvider for SearxngProvider {
    async fn search(&self, key: &ApiKey, req: &SearchRequest) -> Result<SearchResponse, Error> {
        validate_request(req)?;
        let mut query: Vec<(String, String)> = vec![
            ("q".into(), req.query.clone()),
            ("format".into(), "json".into()),
        ];
        if let Some(o) = req.offset {
            query.push(("pageno".into(), (o + 1).to_string()));
        }
        if let Some(lang) = &req.search_lang {
            query.push(("language".into(), lang.clone()));
        }
        if let Some(safe) = &req.safesearch {
            query.push(("safesearch".into(), safesearch_param(safe).into()));
        }
        let headers: Vec<(reqwest::header::HeaderName, String)> = if key.secret() == ANONYMOUS_KEY {
            Vec::new()
        } else {
            vec![(
                reqwest::header::AUTHORIZATION,
                format!("Bearer {}", key.secret()),
            )]
        };
        let vendor: VendorResponse = self
            .client
            .get_json_headers(&self.search_url(), &headers, &query)
            .await?;
        let mut results: Vec<SearchResult> = vendor
            .results
            .into_iter()
            .filter(|r| !r.url.trim().is_empty())
            .map(|r| {
                let content = r.content.unwrap_or_default();
                let engine = r.engine.filter(|s| !s.is_empty()).or_else(|| {
                    r.engines
                        .and_then(|es| es.into_iter().find(|e| !e.is_empty()))
                });
                let site_name = engine.or_else(|| domain_of(&r.url));
                let date = date_string(r.published_date);
                SearchResult {
                    title: r.title,
                    url: r.url,
                    snippet: content.clone(),
                    summary: content,
                    content: String::new(),
                    site_name,
                    site_icon: None,
                    date,
                    rerank_score: None,
                    authority: None,
                }
            })
            .collect();
        if let Some(c) = req.count {
            results.truncate(c as usize);
        }
        Ok(SearchResponse { results })
    }
}
