//! Staan adapter: implements `SearchProvider` ONLY (`POST /v2/search/web`).
//! There is no page-fetch endpoint exposed (Staan `/v1/fetch` is beta and
//! allowlist-only), so `/staan` exposes just `web_search`.
//!
//! # API spec (from <https://docs.staan.ai>, verified)
//!
//! Endpoint (default base URL `https://api.staan.ai`):
//! - `POST {base}/v2/search/web` — web search over Staan's European index
//!   (Qwant/Ecosia stack).
//!
//! Auth: `Authorization: Bearer <key>` on every request, sent by
//! `UpstreamClient::post_json` (which also sets `Content-Type: application/json`
//! and `Accept: application/json`). Never log the key or request bodies.
//!
//! ## Request body (verified)
//! - `q` (string, required): the search query. Local limit: 1..=400 Unicode
//!   chars and not all whitespace.
//! - `market` (string, default `en-us`): only `fr-fr`, `en-us`, `de-de` are
//!   supported (English/French/German markets; Staan does NOT support Chinese
//!   markets). Comes from [`StaanSearchOptions::market`].
//! - `offset` (integer): upstream result offset. `SearchRequest.offset` is a
//!   0-based page index validated locally to 0..=3 and sent as
//!   `page_index * 10` (10 results per page). Omitted for page 0.
//! - `safesearch` (string): upstream accepts only `off` or `strict`. Local
//!   values `off` | `moderate` | `strict`; `moderate` maps to `strict`.
//!   Omitted when absent.
//! - `include_domains` / `exclude_domains` (string[], max 20 each): mutually
//!   exclusive (must not both be non-empty). Each entry is a lowercase bare
//!   domain or `domain/path` without whitespace, scheme (`://`) or a leading
//!   `www.`, using only ASCII lowercase letters, digits, `.`, `-`, `_`, `/`.
//! - `count`: NOT sent. Staan returns a fixed 10 results per call;
//!   `SearchRequest.count` is validated locally to 1..=10 and applied by
//!   truncating the mapped results.
//!
//! Other unified request fields (`ori_question`, `localization`,
//! `need_content`, `country`, `search_lang`, `freshness`) are ignored.
//!
//! ## Response 200 (verified)
//! ```json
//! {"search_id":"...","query":{...},"web":{"results":[{
//!    "title":"...","url":"...","snippet":"...",
//!    "display_url":"...","hostname":"...","favicon_url":"..."
//! }]}}
//! ```
//! `web`, `results` and every per-result field are tolerant (`#[serde(default)]`
//! / `Option`). Results with an empty/whitespace `url` are skipped.
//!
//! Mapping to unified [`SearchResult`]:
//! - `title` <- `title` (default `""`), `url` <- `url`
//! - `snippet` <- `snippet`, `summary` <- same `snippet`
//! - `content` <- `""` (search only)
//! - `site_name` <- non-empty `hostname`, else the URL host
//! - `site_icon` <- non-empty `favicon_url`
//! - `date`, `rerank_score`, `authority` <- `None`
//!
//! ## Errors and retries
//! Non-2xx responses go through `Error::from_upstream`; 408/429/5xx and
//! transport/timeout errors are retried by `UpstreamClient`, while 400/401/403
//! are not retried. Error messages never contain the API key.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::credentials::ApiKey;
use crate::error::Error;
use crate::provider::{SearchProvider, SearchRequest, SearchResponse, SearchResult};
use crate::upstream::UpstreamClient;

/// Maximum query length accepted locally (Staan limit).
const MAX_QUERY_CHARS: usize = 400;
/// Staan returns 10 results per call.
const PAGE_SIZE: u32 = 10;
/// Maximum page index (0-based); 4 pages = up to 40 results.
const MAX_PAGE_INDEX: u32 = 3;
/// Maximum entries in each domain filter.
const MAX_DOMAINS: usize = 20;
/// Default market when none is supplied.
const DEFAULT_MARKET: &str = "en-us";
/// Allowed Staan markets (English, French, German only — no Chinese market).
const ALLOWED_MARKETS: &[&str] = &["fr-fr", "en-us", "de-de"];

#[derive(Debug, Default, Deserialize)]
struct VendorSearchResponse {
    #[serde(default)]
    web: VendorWeb,
}

#[derive(Debug, Default, Deserialize)]
struct VendorWeb {
    #[serde(default)]
    results: Vec<VendorSearchResult>,
}

#[derive(Debug, Default, Deserialize)]
struct VendorSearchResult {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    snippet: Option<String>,
    #[serde(default, rename = "display_url")]
    _display_url: Option<String>,
    #[serde(default)]
    hostname: Option<String>,
    #[serde(default)]
    favicon_url: Option<String>,
}

#[derive(Debug, Serialize)]
struct SearchBody<'a> {
    q: &'a str,
    market: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    offset: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    safesearch: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    include_domains: Option<&'a [String]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    exclude_domains: Option<&'a [String]>,
}

/// Optional provider-specific Staan search parameters.
///
/// Serialized into the cache fingerprint together with [`SearchRequest`] by the
/// tool layer. `None` fields fall back to Staan defaults (`en-us`, no domain
/// filters).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StaanSearchOptions {
    /// `en-us` (default) | `fr-fr` | `de-de`.
    pub market: Option<String>,
    /// Domains to restrict results to (maximum 20 entries, lowercase bare
    /// domains or `domain/path`). Mutually exclusive with `exclude_domains`.
    pub include_domains: Option<Vec<String>>,
    /// Domains to exclude from results (maximum 20 entries, lowercase bare
    /// domains or `domain/path`). Mutually exclusive with `include_domains`.
    pub exclude_domains: Option<Vec<String>>,
}

/// Staan search adapter. Cheap to clone (shared HTTP client).
#[derive(Clone)]
pub struct StaanProvider {
    client: UpstreamClient,
    base_url: String,
}

impl StaanProvider {
    /// `base_url` is normally `https://api.staan.ai` (trailing `/` is trimmed).
    pub fn new(client: UpstreamClient, base_url: impl Into<String>) -> Self {
        Self {
            client,
            base_url: base_url.into().trim_end_matches('/').to_string(),
        }
    }

    fn search_url(&self) -> String {
        format!("{}/v2/search/web", self.base_url)
    }

    /// Search with optional Staan-specific options (used by the tool layer;
    /// `SearchProvider::search` calls this with default options).
    pub async fn search_with_options(
        &self,
        key: &ApiKey,
        req: &SearchRequest,
        opts: &StaanSearchOptions,
    ) -> Result<SearchResponse, Error> {
        validate_request(req)?;
        validate_options(opts)?;
        let market = opts.market.as_deref().unwrap_or(DEFAULT_MARKET);
        let offset = req
            .offset
            .filter(|page| *page > 0)
            .map(|page| page * PAGE_SIZE);
        let safesearch = req.safesearch.as_deref().map(map_safesearch);
        let include_domains = opts
            .include_domains
            .as_deref()
            .filter(|domains| !domains.is_empty());
        let exclude_domains = opts
            .exclude_domains
            .as_deref()
            .filter(|domains| !domains.is_empty());
        let body = SearchBody {
            q: &req.query,
            market,
            offset,
            safesearch,
            include_domains,
            exclude_domains,
        };
        let vendor: VendorSearchResponse = self
            .client
            .post_json(&self.search_url(), key, &body)
            .await?;
        let mut results: Vec<SearchResult> = vendor
            .web
            .results
            .into_iter()
            .filter(|r| r.url.as_deref().is_some_and(|u| !u.trim().is_empty()))
            .map(map_search_result)
            .collect();
        if let Some(c) = req.count {
            results.truncate(c as usize);
        }
        Ok(SearchResponse { results })
    }
}

fn map_search_result(r: VendorSearchResult) -> SearchResult {
    let title = r.title.unwrap_or_default();
    let url = r.url.unwrap_or_default();
    let snippet = r.snippet.unwrap_or_default();
    let site_name = r.hostname.filter(|h| !h.trim().is_empty()).or_else(|| {
        url::Url::parse(&url)
            .ok()
            .and_then(|u| u.host_str().map(str::to_string))
            .filter(|h| !h.is_empty())
    });
    let site_icon = r.favicon_url.filter(|s| !s.trim().is_empty());
    SearchResult {
        title,
        url,
        snippet: snippet.clone(),
        summary: snippet,
        content: String::new(),
        site_name,
        site_icon,
        date: None,
        rerank_score: None,
        authority: None,
    }
}

fn map_safesearch(value: &str) -> &'static str {
    match value {
        "off" => "off",
        "moderate" | "strict" => "strict",
        _ => "strict",
    }
}

/// Validate a Staan search request locally, before any cache/rate-limit/HTTP
/// work.
///
/// Rules (return `Error::InvalidParam` on violation; also used by
/// [`StaanProvider::search_with_options`]):
/// - `query`: 1..=400 Unicode chars, not all whitespace.
/// - `count` (when Some): 1..=10 (Staan returns a fixed page of 10 results;
///   the count is applied locally by truncation). Do NOT use the shared
///   `SearchRequest::validate()` count bound (it allows 50).
/// - `offset` (when Some): 0..=3 (0-based page index; sent as `offset * 10`).
/// - `safesearch` (when Some): `off` | `moderate` | `strict`.
///
/// Provider-specific fields on `SearchRequest` (`ori_question`,
/// `localization`, `need_content`, `country`, `search_lang`, `freshness`) are
/// ignored by Staan and not checked.
pub fn validate_request(req: &SearchRequest) -> Result<(), Error> {
    let query_chars = req.query.chars().count();
    if query_chars == 0 || query_chars > MAX_QUERY_CHARS || req.query.trim().is_empty() {
        return Err(Error::InvalidParam(
            "query must be 1..=400 Unicode characters and not all whitespace".into(),
        ));
    }
    if let Some(c) = req.count
        && !(1..=PAGE_SIZE).contains(&c)
    {
        return Err(Error::InvalidParam(
            "count must be between 1 and 10 for Staan".into(),
        ));
    }
    if let Some(o) = req.offset
        && o > MAX_PAGE_INDEX
    {
        return Err(Error::InvalidParam(
            "offset must be between 0 and 3 (0-based page index)".into(),
        ));
    }
    if let Some(safe) = &req.safesearch
        && !matches!(safe.as_str(), "off" | "moderate" | "strict")
    {
        return Err(Error::InvalidParam(
            "safesearch must be one of off, moderate, strict".into(),
        ));
    }
    // Validate the market default and default options as well.
    validate_options(&StaanSearchOptions::default())?;
    Ok(())
}

/// Validate optional Staan search options locally.
///
/// Rules: `market` (when Some) in `fr-fr`/`en-us`/`de-de` (None defaults to
/// `en-us`); `include_domains` and `exclude_domains` each at most 20 entries,
/// mutually exclusive when both non-empty; every entry must be a non-empty
/// lowercase bare domain or `domain/path` with no whitespace, no `://` scheme,
/// no leading `www.`, and only ASCII lowercase letters, digits, `.`, `-`, `_`,
/// `/`.
pub fn validate_options(opts: &StaanSearchOptions) -> Result<(), Error> {
    if let Some(market) = &opts.market
        && !ALLOWED_MARKETS.contains(&market.as_str())
    {
        return Err(Error::InvalidParam(
            "market must be one of fr-fr, en-us, de-de".into(),
        ));
    }
    if let Some(domains) = &opts.include_domains {
        if domains.len() > MAX_DOMAINS {
            return Err(Error::InvalidParam(
                "include_domains supports at most 20 domains".into(),
            ));
        }
        validate_domains("include_domains", domains)?;
    }
    if let Some(domains) = &opts.exclude_domains {
        if domains.len() > MAX_DOMAINS {
            return Err(Error::InvalidParam(
                "exclude_domains supports at most 20 domains".into(),
            ));
        }
        validate_domains("exclude_domains", domains)?;
    }
    let include_non_empty = opts
        .include_domains
        .as_deref()
        .is_some_and(|domains| !domains.is_empty());
    let exclude_non_empty = opts
        .exclude_domains
        .as_deref()
        .is_some_and(|domains| !domains.is_empty());
    if include_non_empty && exclude_non_empty {
        return Err(Error::InvalidParam(
            "include_domains and exclude_domains are mutually exclusive".into(),
        ));
    }
    Ok(())
}

fn validate_domains(field: &str, domains: &[String]) -> Result<(), Error> {
    for domain in domains {
        let valid_chars = domain
            .bytes()
            .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'.' | b'-' | b'_' | b'/'));
        if domain.is_empty()
            || domain.trim() != domain
            || domain.chars().any(char::is_whitespace)
            || domain.contains("://")
            || domain.starts_with("www.")
            || !valid_chars
        {
            return Err(Error::InvalidParam(format!(
                "{field} entries must be lowercase bare domains (or domain/path) without whitespace, scheme or www. prefix"
            )));
        }
    }
    Ok(())
}

#[async_trait]
impl SearchProvider for StaanProvider {
    async fn search(&self, key: &ApiKey, req: &SearchRequest) -> Result<SearchResponse, Error> {
        self.search_with_options(key, req, &StaanSearchOptions::default())
            .await
    }
}
