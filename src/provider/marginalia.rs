//! Marginalia adapter. Marginalia implements `SearchProvider` ONLY — there is
//! no page-fetch endpoint, so `/marginalia` exposes just `web_search`.
//!
//! # Keyless auth model
//!
//! Marginalia's public API accepts the literal `API-Key: public` header, which
//! shares a global QPM quota. Clients of `/marginalia` may omit `Authorization`
//! entirely: the tool layer substitutes [`ANONYMOUS_KEY`] for local rate-limiter
//! bucketing and cache fingerprinting only. This adapter NEVER sends that
//! sentinel upstream; when the key is the sentinel it sends `API-Key: public`.
//! When the client (or stdio `MARGINALIA_API_KEY`) supplies a real key, it is
//! forwarded verbatim in the `API-Key` header (not `Authorization: Bearer`).
//! Never log keys.
//!
//! # API spec (from <https://about.marginalia-search.com/article/api>,
//! # retrieved 2026-12-31)
//!
//! Endpoint: `GET {base}/search` (query-string parameters). Default base URL is
//! `https://api2.marginalia-search.com` (NOT the old `api.marginalia.nu`).
//!
//! Headers:
//! - `API-Key: public` for keyless/anonymous requests (shared global QPM quota).
//! - `API-Key: <key>` for personal keys. Never log the key.
//!
//! Query parameters sent:
//! - `query` (string, REQUIRED; note the upstream parameter is `query`, not `q`):
//!   the search query, 1..=1000 Unicode chars, not all whitespace.
//! - `count` (integer, optional): number of results, from `req.count`; validated
//!   locally to 1..=50 (server unified cap; upstream allows 1..=100). Omitted
//!   when `req.count` is `None` so the upstream default applies.
//! - `page` (integer, 1-based): sent as `req.offset.unwrap_or(0) + 1` whenever
//!   `req.offset` is `Some`; `offset` is validated locally to 0..=99.
//! - `dc` (integer, optional): maximum results per domain, from
//!   [`MarginaliaSearchOptions::max_per_domain`]; validated locally to 1..=100.
//! - `nsfw` (integer, optional): mapped from `req.safesearch` — `"off"` -> `"0"`,
//!   `"moderate"` / `"strict"` -> `"1"`; omitted when `None`. Upstream `nsfw=1`
//!   is an experimental reduction of extreme results, not strict safe search.
//!
//! Deliberately ignored request fields: `need_content` (content is always `""`),
//! `country`, `search_lang`, `freshness`, `localization`, `ori_question`.
//!
//! ## Response 200 shape
//!
//! ```json
//! {"query":"...","license":"...","results":[{
//!   "url":"https://example.com/","title":"Example","description":"Snippet..."
//! }]}
//! ```
//! `results` and all fields are optional (`#[serde(default)]`). Results with an
//! empty `url` are skipped.
//!
//! ## Mapping to unified [`SearchResult`]
//! - `title` <- `title` (or `""`), `url` <- `url`
//! - `snippet` <- `description` (or `""`), `summary` <- `description` (or `""`)
//! - `content` <- `""` (Marginalia returns snippets, not page bodies)
//! - `site_name` <- host of `url` (best effort via `url::Url::parse`)
//! - `site_icon` / `date` / `rerank_score` / `authority` <- `None`
//!
//! ## Rate limits
//! Anonymous/shared requests are made with `retry_rate_limit = false`: a 429 or
//! quota/QPM 503 is returned after a single attempt with a non-retryable
//! [`Error::Upstream`] carrying a hint about the shared quota and personal keys.
//! Personal-key requests use the standard retry policy.

use async_trait::async_trait;
use reqwest::header::HeaderName;
use serde::{Deserialize, Serialize};

use crate::credentials::ApiKey;
use crate::error::Error;
use crate::provider::{SearchProvider, SearchRequest, SearchResponse, SearchResult};
use crate::upstream::UpstreamClient;

/// Sentinel key used locally (rate limiter + cache only) for keyless requests.
/// NEVER sent to the Marginalia upstream; the literal `public` header value is
/// sent instead.
pub const ANONYMOUS_KEY: &str = "marginalia-anonymous";

/// Literal upstream `API-Key` value for keyless/shared-quota requests.
const PUBLIC_API_KEY: &str = "public";

/// Maximum query length accepted locally (Marginalia's upstream limit).
const MAX_QUERY_CHARS: usize = 1000;

/// Maximum `max_per_domain` (`dc`) accepted locally (upstream range 1..=100).
const MAX_PER_DOMAIN: u32 = 100;

/// Hint appended to rate-limit errors for anonymous/shared-key calls.
const SHARED_QUOTA_HINT: &str = "Marginalia rate limit hit (the public key shares a global QPM quota); retry in about 60s or provide a personal API key via Authorization: Bearer / MARGINALIA_API_KEY.";

/// Hint appended to rate-limit errors for personal-key calls.
const PERSONAL_QUOTA_HINT: &str =
    "Marginalia rate limit hit; retry later or check your plan's QPM quota.";

#[derive(Debug, Default, Deserialize)]
struct VendorResponse {
    #[serde(default)]
    #[allow(dead_code)]
    query: Option<String>,
    #[serde(default)]
    #[allow(dead_code)]
    license: Option<String>,
    #[serde(default)]
    results: Vec<VendorResult>,
}

#[derive(Debug, Default, Deserialize)]
struct VendorResult {
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    description: Option<String>,
}

/// Optional provider-specific Marginalia search parameters.
///
/// `None` fields are omitted from the upstream request so Marginalia's defaults
/// apply. Serialized into the cache fingerprint together with [`SearchRequest`]
/// by the tool layer.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MarginaliaSearchOptions {
    /// Maximum results per domain (upstream `dc`), 1..=100 when set.
    pub max_per_domain: Option<u32>,
}

/// Marginalia search adapter. Cheap to clone (shared HTTP client).
#[derive(Clone)]
pub struct MarginaliaProvider {
    client: UpstreamClient,
    base_url: String,
}

impl MarginaliaProvider {
    /// `base_url` is normally `https://api2.marginalia-search.com` (trailing `/`
    /// is trimmed).
    pub fn new(client: UpstreamClient, base_url: impl Into<String>) -> Self {
        Self {
            client,
            base_url: base_url.into().trim_end_matches('/').to_string(),
        }
    }

    fn search_url(&self) -> String {
        format!("{}/search", self.base_url)
    }

    /// Search with optional Marginalia-specific options (used by the tool
    /// layer; `SearchProvider::search` calls this with default options).
    pub async fn search_with_options(
        &self,
        key: &ApiKey,
        req: &SearchRequest,
        opts: &MarginaliaSearchOptions,
    ) -> Result<SearchResponse, Error> {
        validate_request(req)?;
        validate_options(opts)?;

        let anonymous = key.secret() == ANONYMOUS_KEY;
        let api_key_value = if anonymous {
            PUBLIC_API_KEY.to_string()
        } else {
            key.secret().to_string()
        };
        let headers = vec![(HeaderName::from_static("api-key"), api_key_value)];

        let mut query: Vec<(String, String)> = vec![("query".into(), req.query.clone())];
        if let Some(c) = req.count {
            query.push(("count".into(), c.to_string()));
        }
        if let Some(o) = req.offset {
            query.push(("page".into(), (o + 1).to_string()));
        }
        if let Some(dc) = opts.max_per_domain {
            query.push(("dc".into(), dc.to_string()));
        }
        if let Some(safe) = &req.safesearch {
            query.push(("nsfw".into(), nsfw_param(safe).into()));
        }

        let retry_rate_limit = !anonymous;
        let vendor: VendorResponse = self
            .client
            .get_json_headers_policy(&self.search_url(), &headers, &query, retry_rate_limit)
            .await
            .map_err(|err| enrich_rate_limit_error(err, anonymous))?;

        let results = vendor
            .results
            .into_iter()
            .filter(|r| r.url.as_deref().is_some_and(|u| !u.trim().is_empty()))
            .map(|r| {
                let url = r.url.unwrap_or_default();
                let description = r.description.unwrap_or_default();
                let site_name = url::Url::parse(&url)
                    .ok()
                    .and_then(|u| u.host_str().map(str::to_string))
                    .filter(|h| !h.is_empty());
                SearchResult {
                    title: r.title.unwrap_or_default(),
                    url,
                    snippet: description.clone(),
                    summary: description,
                    content: String::new(),
                    site_name,
                    site_icon: None,
                    date: None,
                    rerank_score: None,
                    authority: None,
                }
            })
            .collect();
        Ok(SearchResponse { results })
    }
}

/// Validate a Marginalia search request locally, before any cache/rate-limit/
/// HTTP work.
///
/// Rules (return `Error::InvalidParam` on violation; also used by
/// [`MarginaliaProvider::search_with_options`]):
/// - `query`: 1..=1000 Unicode chars, not all whitespace.
/// - `count` (when Some): 1..=50 (shared [`SearchRequest::validate`] bound).
/// - `offset` (when Some): 0..=99 (converted to 1-based `page`).
/// - `safesearch` (when Some): `"off"` | `"moderate"` | `"strict"`.
pub fn validate_request(req: &SearchRequest) -> Result<(), Error> {
    req.validate()?;
    if req.query.chars().count() > MAX_QUERY_CHARS {
        return Err(Error::InvalidParam(
            "query must be 1..=1000 Unicode characters and not all whitespace".into(),
        ));
    }
    if let Some(o) = req.offset
        && o > 99
    {
        return Err(Error::InvalidParam(
            "offset must be between 0 and 99".into(),
        ));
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

/// Validate optional Marginalia search options locally.
///
/// Rules: `max_per_domain` (when Some) must be 1..=100.
pub fn validate_options(opts: &MarginaliaSearchOptions) -> Result<(), Error> {
    if let Some(dc) = opts.max_per_domain
        && !(1..=MAX_PER_DOMAIN).contains(&dc)
    {
        return Err(Error::InvalidParam(
            "max_per_domain must be between 1 and 100".into(),
        ));
    }
    Ok(())
}

fn nsfw_param(value: &str) -> &'static str {
    match value {
        "off" => "0",
        "moderate" | "strict" => "1",
        _ => "1",
    }
}

fn is_quota_message(message: &str) -> bool {
    let lower = message.to_lowercase();
    lower.contains("limit") || lower.contains("quota") || lower.contains("qpm")
}

/// Append a clear rate-limit hint to 429/quota-503 upstream errors, preserving
/// `retry_after`. Anonymous/shared-key rate limits are marked non-retryable
/// (retrying the shared global quota cannot succeed); personal-key errors keep
/// the upstream retry decision.
fn enrich_rate_limit_error(err: Error, anonymous: bool) -> Error {
    let Error::Upstream {
        status,
        code,
        message,
        retry_after,
        retryable,
    } = err
    else {
        return err;
    };
    let rate_limited = status == 429 || (status == 503 && is_quota_message(&message));
    if !rate_limited {
        return Error::Upstream {
            status,
            code,
            message,
            retry_after,
            retryable,
        };
    }
    if anonymous {
        Error::Upstream {
            status,
            code,
            message: format!("{message}; {SHARED_QUOTA_HINT}"),
            retry_after,
            retryable: Some(false),
        }
    } else {
        Error::Upstream {
            status,
            code,
            message: format!("{message}; {PERSONAL_QUOTA_HINT}"),
            retry_after,
            retryable,
        }
    }
}

#[async_trait]
impl SearchProvider for MarginaliaProvider {
    async fn search(&self, key: &ApiKey, req: &SearchRequest) -> Result<SearchResponse, Error> {
        self.search_with_options(key, req, &MarginaliaSearchOptions::default())
            .await
    }
}
