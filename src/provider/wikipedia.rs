//! Wikipedia adapter using the official MediaWiki REST API.
//!
//! Implements `SearchProvider` only (Wikipedia search returns encyclopedia
//! entries; there is no page-fetch endpoint exposed here).
//!
//! # Endpoint
//!
//! `GET {base}/w/rest.php/v1/search/page?q=<query>&limit=<n>`
//!
//! `base_url` is the wiki origin/root (e.g. `https://en.wikipedia.org`) and may
//! contain a `{lang}` placeholder (default `https://{lang}.wikipedia.org`). The
//! effective per-request language is validated strictly (2..=12 lowercase ASCII
//! letters or `-`, starting with a letter) before being substituted, so a
//! client-supplied `lang` cannot rewrite the URL path or host with dots/slashes.
//!
//! # Authentication
//!
//! Wikipedia's MediaWiki REST API is keyless. The adapter NEVER sends an API key
//! or `Authorization` header upstream (the tool layer substitutes a local
//! anonymous sentinel key for rate-limit/cache bucketing only). A descriptive
//! `User-Agent` header is sent as Wikimedia requests one.
//!
//! # Query parameters
//!
//! - `q`: 1..=300 Unicode chars, not all whitespace (validated locally).
//! - `limit`: `SearchRequest::count` (1..=50, default 10).
//! - Pagination: `/v1/search/page` has no offset/continuation support, so
//!   `SearchRequest::offset` is only accepted as `None` or `Some(0)` and is
//!   never sent upstream; any other value is rejected locally.
//!
//! # Response 200
//!
//! ```json
//! {"pages":[{"id":29414838,"key":"Rust_(programming_language)",
//!   "title":"Rust (programming language)",
//!   "excerpt":"<span class=\"searchmatch\">Rust</span> is ...",
//!   "matched_title":null,"anchor":null,
//!   "description":"General-purpose programming language",
//!   "thumbnail":{...}}]}
//! ```
//!
//! `pages` defaults to empty and every item field is optional. Items with an
//! empty `key` are skipped; `title` falls back to `key.replace('_', " ")`.
//!
//! # Mapping to unified [`SearchResult`]
//!
//! - `url`: `<base>/wiki/<key>` built via `url::Url` so `key` is percent-encoded.
//! - `snippet`: MediaWiki `excerpt` with HTML tags stripped and common HTML
//!   entities decoded (pure-Rust [`clean_excerpt`]).
//! - `summary`: `<description> — <snippet>` when both are non-empty, otherwise
//!   whichever is available.
//! - `content`: empty (search returns excerpts, not page bodies).
//! - `site_name`: `"Wikipedia"`; `site_icon`/`date`/`rerank_score`/`authority`:
//!   `None` (thumbnail is a page preview, not a favicon).

use async_trait::async_trait;
use serde::Deserialize;

use crate::credentials::ApiKey;
use crate::error::Error;
use crate::provider::{SearchProvider, SearchRequest, SearchResponse, SearchResult};
use crate::upstream::UpstreamClient;

/// Sentinel key used locally (rate limiter + cache only) for keyless requests.
/// NEVER sent to the Wikipedia upstream.
pub const ANONYMOUS_KEY: &str = "wikipedia-anonymous";

/// Per-request Wikipedia search options. `lang` overrides the provider's
/// configured default language when present.
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct WikipediaSearchOptions {
    pub lang: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
struct VendorResponse {
    #[serde(default)]
    pages: Vec<VendorPage>,
}

#[derive(Debug, Deserialize)]
struct VendorPage {
    #[serde(default)]
    key: Option<String>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    excerpt: Option<String>,
    #[serde(default)]
    description: Option<String>,
}

/// Wikipedia search adapter. Cheap to clone (shared HTTP client).
#[derive(Clone)]
pub struct WikipediaProvider {
    client: UpstreamClient,
    base_url: String,
    default_lang: String,
    user_agent: String,
}

impl WikipediaProvider {
    /// `base_url` is the wiki origin/root, optionally containing `{lang}`
    /// (e.g. `https://{lang}.wikipedia.org`), without a trailing slash.
    pub fn new(
        client: UpstreamClient,
        base_url: impl Into<String>,
        default_lang: impl Into<String>,
        user_agent: impl Into<String>,
    ) -> Self {
        Self {
            client,
            base_url: base_url.into().trim_end_matches('/').to_string(),
            default_lang: default_lang.into(),
            user_agent: user_agent.into(),
        }
    }

    fn effective_base(&self, lang: &str) -> String {
        let raw = if self.base_url.contains("{lang}") {
            self.base_url.replace("{lang}", lang)
        } else {
            self.base_url.clone()
        };
        raw.trim_end_matches('/').to_string()
    }

    fn search_url(&self, lang: &str) -> String {
        format!("{}/w/rest.php/v1/search/page", self.effective_base(lang))
    }

    /// Execute a search with per-request options (language override).
    pub async fn search_with_options(
        &self,
        _key: &ApiKey,
        req: &SearchRequest,
        opts: &WikipediaSearchOptions,
    ) -> Result<SearchResponse, Error> {
        validate_request(req, opts)?;
        let lang = opts.lang.as_deref().unwrap_or(&self.default_lang);
        validate_lang(lang)?;

        let query: Vec<(String, String)> = vec![
            ("q".into(), req.query.clone()),
            ("limit".into(), req.count.unwrap_or(10).to_string()),
        ];
        // Wikipedia is keyless: never forward any caller key. Only send the
        // configured User-Agent (Wikimedia requests a descriptive UA).
        let headers = vec![(reqwest::header::USER_AGENT, self.user_agent.clone())];
        let vendor: VendorResponse = self
            .client
            .get_json_headers(&self.search_url(lang), &headers, &query)
            .await?;

        let base = self.effective_base(lang);
        let mut results = Vec::new();
        for page in vendor.pages {
            let key = page.key.as_deref().unwrap_or("").trim();
            if key.is_empty() {
                continue;
            }
            let Some(url) = article_url(&base, key) else {
                continue;
            };
            let title = match page.title {
                Some(t) if !t.trim().is_empty() => t,
                _ => key.replace('_', " "),
            };
            let snippet = clean_excerpt(page.excerpt.as_deref().unwrap_or(""));
            let description = page.description.unwrap_or_default();
            let description = description.trim();
            let summary = match (description.is_empty(), snippet.is_empty()) {
                (false, false) => format!("{description} — {snippet}"),
                (false, true) => description.to_string(),
                _ => snippet.clone(),
            };
            results.push(SearchResult {
                title,
                url,
                snippet,
                summary,
                content: String::new(),
                site_name: Some("Wikipedia".into()),
                site_icon: None,
                date: None,
                rerank_score: None,
                authority: None,
            });
        }
        Ok(SearchResponse { results })
    }
}

#[async_trait]
impl SearchProvider for WikipediaProvider {
    async fn search(&self, key: &ApiKey, req: &SearchRequest) -> Result<SearchResponse, Error> {
        self.search_with_options(key, req, &WikipediaSearchOptions::default())
            .await
    }
}

/// Build the article URL `<base>/wiki/<key>` using `url::Url` so the key is
/// percent-encoded as a path segment. Returns `None` if `base` is not a valid
/// hierarchical URL.
fn article_url(base: &str, key: &str) -> Option<String> {
    let mut url = url::Url::parse(base).ok()?;
    {
        let mut segments = url.path_segments_mut().ok()?;
        segments.push("wiki");
        segments.push(key);
    }
    let rendered = url.to_string();
    if rendered.is_empty() {
        None
    } else {
        Some(rendered)
    }
}

/// Strict Wikipedia language-code validation: 2..=12 chars, lowercase ASCII
/// letters or `-`, first char an ASCII lowercase letter (e.g. `en`, `zh`,
/// `simple`, `zh-yue`). Rejects uppercase, digits, dots, slashes, spaces, `%`.
pub fn validate_lang(lang: &str) -> Result<(), Error> {
    let mut chars = lang.chars();
    let first = chars.next();
    let len = lang.chars().count();
    let valid = matches!(first, Some(c) if c.is_ascii_lowercase())
        && (2..=12).contains(&len)
        && lang.chars().all(|c| c.is_ascii_lowercase() || c == '-');
    if !valid {
        return Err(Error::InvalidParam(
            "lang must be 2..=12 lowercase ASCII letters or '-', starting with a letter".into(),
        ));
    }
    Ok(())
}

/// Validate a Wikipedia search request and options locally, before any
/// cache/rate-limit/HTTP work.
///
/// Rules (return `Error::InvalidParam` on violation; also used by `search*`):
/// - `query`: 1..=300 Unicode chars, not all whitespace.
/// - `count` (when Some): 1..=50.
/// - `offset` (when Some): only 0 is accepted (no pagination upstream).
/// - `opts.lang` (when Some): see [`validate_lang`].
pub fn validate_request(req: &SearchRequest, opts: &WikipediaSearchOptions) -> Result<(), Error> {
    let chars = req.query.chars().count();
    if chars == 0 || chars > 300 || req.query.trim().is_empty() {
        return Err(Error::InvalidParam(
            "query must be 1..=300 Unicode characters and not all whitespace".into(),
        ));
    }
    if let Some(c) = req.count
        && !(1..=50).contains(&c)
    {
        return Err(Error::InvalidParam("count must be between 1 and 50".into()));
    }
    if let Some(o) = req.offset
        && o != 0
    {
        return Err(Error::InvalidParam(
            "offset must be 0 (Wikipedia search has no pagination offset)".into(),
        ));
    }
    if let Some(lang) = &opts.lang {
        validate_lang(lang)?;
    }
    Ok(())
}

/// Strip HTML tags from `input`. Handles unclosed `<` safely by keeping it as a
/// literal character.
fn strip_html_tags(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(pos) = rest.find('<') {
        out.push_str(&rest[..pos]);
        let after = &rest[pos + 1..];
        match after.find('>') {
            Some(end) => rest = &after[end + 1..],
            None => {
                out.push('<');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Decode a single HTML entity at the start of `rest` (which begins with `&`).
/// Returns `(decoded char, consumed bytes)` or `None` when not a recognized
/// entity (caller emits the literal `&`).
fn parse_entity(rest: &str) -> Option<(char, usize)> {
    let semi = rest.find(';')?;
    let entity = &rest[1..semi];
    let consumed = semi + 1;
    let named = match entity {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" | "#39" => Some('\''),
        "nbsp" => Some(' '),
        _ => None,
    };
    if let Some(c) = named {
        return Some((c, consumed));
    }
    let numeric = entity.strip_prefix('#')?;
    let (digits, radix) = match numeric.strip_prefix(['x', 'X']) {
        Some(hex) => (hex, 16),
        None => (numeric, 10),
    };
    if digits.is_empty() {
        return None;
    }
    let valid_digits = digits.chars().all(|c| c.is_digit(radix));
    if !valid_digits {
        return None;
    }
    let code = u32::from_str_radix(digits, radix).ok()?;
    let c = char::from_u32(code)?;
    Some((c, consumed))
}

fn decode_entities(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(pos) = rest.find('&') {
        out.push_str(&rest[..pos]);
        rest = &rest[pos..];
        if let Some((decoded, consumed)) = parse_entity(rest) {
            out.push(decoded);
            rest = &rest[consumed..];
        } else {
            out.push('&');
            rest = &rest[1..];
        }
    }
    out.push_str(rest);
    out
}

/// Clean a MediaWiki search excerpt: strip HTML tags, then decode common HTML
/// entities (named + decimal/hex numeric) in a single pass, then trim.
pub fn clean_excerpt(input: &str) -> String {
    let stripped = strip_html_tags(input);
    decode_entities(&stripped).trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_language_codes_strictly() {
        for ok in ["en", "zh", "simple", "zh-yue", "zh-hans", "abcdefghijkl"] {
            assert!(validate_lang(ok).is_ok(), "{ok}");
        }
        for bad in [
            "",
            "a",
            "EN",
            "en_US",
            "../evil",
            "en.com",
            "en/us",
            "en us",
            "en%2F",
            "zh123",
            "abcdefghijklm",
            "e1",
            "-en",
        ] {
            assert!(
                matches!(validate_lang(bad), Err(Error::InvalidParam(_))),
                "{bad}"
            );
        }
    }

    #[test]
    fn strips_tags_and_decodes_entities() {
        assert_eq!(
            clean_excerpt(
                "<span class=\"searchmatch\">Rust</span> is a &quot;systems&quot; language &amp; it&#39;s fast &#x2014; &lt;3&nbsp;!"
            ),
            "Rust is a \"systems\" language & it's fast — <3 !"
        );
        assert_eq!(clean_excerpt("a &apos;b&apos; &amp;lt;"), "a 'b' &lt;");
        assert_eq!(clean_excerpt("  <b>hi</b>  "), "hi");
    }

    #[test]
    fn cleaner_handles_unclosed_tags_and_invalid_entities() {
        assert_eq!(clean_excerpt("a < b"), "a < b");
        assert_eq!(clean_excerpt("<b>bold"), "bold");
        assert_eq!(clean_excerpt("x <span>y"), "x y");
        assert_eq!(
            clean_excerpt("&unknown; &#; &#xZZ; &#x110000;"),
            "&unknown; &#; &#xZZ; &#x110000;"
        );
        assert_eq!(clean_excerpt("&#65;&#x42;"), "AB");
    }
}
