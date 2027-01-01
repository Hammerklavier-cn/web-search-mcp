//! Wikipedia adapter (provider-level, wiremock upstream): MediaWiki REST search
//! request shape, strict language validation, `{lang}` base-URL templating,
//! excerpt cleaning and error translation.

#![cfg(feature = "wikipedia")]

use serde_json::json;
use web_search_mcp::credentials::ApiKey;
use web_search_mcp::error::Error;
use web_search_mcp::provider::wikipedia::{
    ANONYMOUS_KEY, WikipediaProvider, WikipediaSearchOptions, validate_request,
};
use web_search_mcp::provider::{SearchProvider, SearchRequest};
use web_search_mcp::upstream::{UpstreamClient, UpstreamConfig};
use wiremock::matchers::{header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const WIKI_SEARCH_PATH: &str = "/w/rest.php/v1/search/page";
const TEST_UA: &str = "web-search-mcp-test/1.0 (https://example.test)";

fn provider(base_url: &str, default_lang: &str) -> WikipediaProvider {
    let _ = web_search_mcp::tls::install();
    WikipediaProvider::new(
        UpstreamClient::new(&UpstreamConfig::default()).unwrap(),
        base_url,
        default_lang,
        TEST_UA,
    )
}

fn req(query: &str) -> SearchRequest {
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

fn opts(lang: Option<&str>) -> WikipediaSearchOptions {
    WikipediaSearchOptions {
        lang: lang.map(str::to_string),
    }
}

fn anonymous_key() -> ApiKey {
    ApiKey::new(ANONYMOUS_KEY)
}

fn sample_wikipedia_response() -> serde_json::Value {
    json!({
        "pages": [
            {
                "id": 29414838,
                "key": "Rust_(programming_language)",
                "title": "Rust (programming language)",
                "excerpt": "<span class=\"searchmatch\">Rust</span> is a &quot;systems&quot; programming language &amp; it&#39;s fast &#x2014; see &lt;docs&gt;.",
                "matched_title": null,
                "anchor": null,
                "description": "General-purpose programming language",
                "thumbnail": {
                    "url": "https://upload.wikimedia.org/thumb.png",
                    "width": 80,
                    "height": 60
                }
            },
            {
                "id": 1,
                "key": "Some_Topic",
                "excerpt": "<span class=\"searchmatch\">Topic</span> excerpt",
                "description": null
            },
            {
                "id": 2,
                "key": "Description_Only",
                "title": null,
                "excerpt": null,
                "description": "Only description"
            },
            {
                "id": 3,
                "key": "",
                "title": "Should Be Skipped",
                "excerpt": "ignored",
                "description": "ignored"
            },
            {
                "id": 4,
                "title": "Missing Key Should Be Skipped"
            }
        ]
    })
}

#[tokio::test]
async fn basic_search_sends_expected_request_and_maps_results() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(WIKI_SEARCH_PATH))
        .and(query_param("q", "rust"))
        .and(query_param("limit", "5"))
        .and(header("user-agent", TEST_UA))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_wikipedia_response()))
        .expect(1)
        .mount(&server)
        .await;

    let mut r = req("rust");
    r.count = Some(5);
    r.offset = Some(0); // 0 is accepted (no offset sent upstream)
    let resp = provider(&server.uri(), "en")
        .search_with_options(
            // A caller key must never be forwarded upstream.
            &ApiKey::new("real-key-should-never-leak"),
            &r,
            &opts(None),
        )
        .await
        .unwrap();

    assert_eq!(resp.results.len(), 3, "empty/missing key items are skipped");

    let first = &resp.results[0];
    assert_eq!(first.title, "Rust (programming language)");
    assert!(
        first.url.starts_with(&format!("{}/wiki/", server.uri())),
        "{}",
        first.url
    );
    assert!(
        first.url.contains("/wiki/Rust_(programming_language)"),
        "{}",
        first.url
    );
    assert_eq!(
        first.snippet,
        "Rust is a \"systems\" programming language & it's fast — see <docs>."
    );
    assert_eq!(
        first.summary,
        "General-purpose programming language — Rust is a \"systems\" programming language & it's fast — see <docs>."
    );
    assert!(first.content.is_empty());
    assert_eq!(first.site_name.as_deref(), Some("Wikipedia"));
    assert!(first.site_icon.is_none());
    assert!(first.date.is_none());
    assert!(first.rerank_score.is_none());
    assert!(first.authority.is_none());

    // Missing title falls back to key with underscores replaced by spaces.
    let second = &resp.results[1];
    assert_eq!(second.title, "Some Topic");
    assert_eq!(second.snippet, "Topic excerpt");
    assert_eq!(second.summary, "Topic excerpt");
    assert!(second.url.contains("/wiki/Some_Topic"));

    // Empty excerpt falls back to description for summary.
    let third = &resp.results[2];
    assert_eq!(third.title, "Description Only");
    assert_eq!(third.snippet, "");
    assert_eq!(third.summary, "Only description");

    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 1);
    assert!(
        requests[0].headers.get("authorization").is_none(),
        "Wikipedia requests must NEVER send Authorization"
    );
    assert_eq!(
        requests[0]
            .headers
            .get("user-agent")
            .unwrap()
            .to_str()
            .unwrap(),
        TEST_UA
    );
    let query_pairs: Vec<(String, String)> = requests[0]
        .url
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    assert_eq!(query_pairs.len(), 2, "{query_pairs:?}");
    assert!(query_pairs.contains(&("q".into(), "rust".into())));
    assert!(query_pairs.contains(&("limit".into(), "5".into())));
    assert!(
        !query_pairs.iter().any(|(k, _)| k == "offset"),
        "offset must not be sent upstream: {query_pairs:?}"
    );
}

#[tokio::test]
async fn lang_template_is_substituted_and_default_lang_used() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/zh/w/rest.php/v1/search/page"))
        .and(query_param("q", "rust"))
        .and(query_param("limit", "10"))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_wikipedia_response()))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/en/w/rest.php/v1/search/page"))
        .and(query_param("q", "default"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"pages": []})))
        .expect(1)
        .mount(&server)
        .await;

    let base = format!("{}/{{lang}}", server.uri());
    let p = provider(&base, "en");

    let resp = p
        .search_with_options(&anonymous_key(), &req("rust"), &opts(Some("zh")))
        .await
        .unwrap();
    assert_eq!(resp.results.len(), 3);
    assert!(
        resp.results[0]
            .url
            .starts_with(&format!("{}/zh/wiki/", server.uri())),
        "{}",
        resp.results[0].url
    );

    // Trait `search` uses the configured default lang ("en").
    let resp = p.search(&anonymous_key(), &req("default")).await.unwrap();
    assert!(resp.results.is_empty());

    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].url.path(), "/zh/w/rest.php/v1/search/page");
    assert_eq!(requests[1].url.path(), "/en/w/rest.php/v1/search/page");
}

#[tokio::test]
async fn local_validation_rejects_before_any_http_call() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&server)
        .await;

    let base_req = req("ok");
    let cases: Vec<(SearchRequest, WikipediaSearchOptions)> = vec![
        (req(""), opts(None)),
        (req("   "), opts(None)),
        (req(&"x".repeat(301)), opts(None)),
        (
            SearchRequest {
                count: Some(0),
                ..base_req.clone()
            },
            opts(None),
        ),
        (
            SearchRequest {
                count: Some(51),
                ..base_req.clone()
            },
            opts(None),
        ),
        (
            SearchRequest {
                offset: Some(1),
                ..base_req.clone()
            },
            opts(None),
        ),
        (req("ok"), opts(Some("EN"))),
        (req("ok"), opts(Some("en_US"))),
        (req("ok"), opts(Some("../evil"))),
        (req("ok"), opts(Some("a"))),
        (req("ok"), opts(Some("en.com"))),
        (req("ok"), opts(Some("abcdefghijklm"))),
        (req("ok"), opts(Some("en us"))),
        (req("ok"), opts(Some("en%2F"))),
        (req("ok"), opts(Some("zh123"))),
        (req("ok"), opts(Some("-en"))),
    ];

    let p = provider(&server.uri(), "en");
    for (req, opts) in cases {
        let err = p
            .search_with_options(&anonymous_key(), &req, &opts)
            .await
            .unwrap_err();
        assert!(
            matches!(err, Error::InvalidParam(_)),
            "expected InvalidParam for query={:?} opts={:?}, got {err:?}",
            req.query,
            opts
        );
    }

    server.verify().await;
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn boundary_values_are_accepted() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(WIKI_SEARCH_PATH))
        .and(query_param("q", "ok"))
        .and(query_param("limit", "50"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"pages": []})))
        .expect(1)
        .mount(&server)
        .await;

    let mut r = req("ok");
    r.count = Some(50);
    r.offset = Some(0);
    let resp = provider(&server.uri(), "en")
        .search_with_options(&anonymous_key(), &r, &opts(Some("zh-yue")))
        .await
        .unwrap();
    assert!(resp.results.is_empty());

    // 300 Unicode chars, count bounds, offset 0, and valid language shapes.
    let long = SearchRequest {
        query: "测".repeat(300),
        ..req("x")
    };
    assert!(validate_request(&long, &opts(Some("simple"))).is_ok());
    let too_long = SearchRequest {
        query: "测".repeat(301),
        ..req("x")
    };
    assert!(validate_request(&too_long, &opts(None)).is_err());

    for c in [1u32, 50] {
        let mut r = req("x");
        r.count = Some(c);
        assert!(validate_request(&r, &opts(None)).is_ok());
    }
    let mut r = req("x");
    r.offset = Some(0);
    assert!(validate_request(&r, &opts(None)).is_ok());
    for lang in ["en", "zh", "simple", "zh-yue", "abcdefghijkl"] {
        assert!(
            validate_request(&req("x"), &opts(Some(lang))).is_ok(),
            "{lang}"
        );
    }
}

#[tokio::test]
async fn mediawiki_400_error_uses_english_translation_and_is_not_retried() {
    let server = MockServer::start().await;
    let body = json!({
        "error": "parameter-validation-failed",
        "name": "limit",
        "value": "101",
        "failureCode": "outofrange",
        "errorKey": "outofrange",
        "messageTranslations": {
            "en": "The value \"101\" for parameter \"limit\" must be between 1 and 100."
        },
        "httpCode": 400,
        "httpReason": "Bad Request"
    });
    Mock::given(method("GET"))
        .and(path(WIKI_SEARCH_PATH))
        .respond_with(ResponseTemplate::new(400).set_body_json(body))
        .expect(1) // 400 is non-retryable
        .mount(&server)
        .await;

    let err = provider(&server.uri(), "en")
        .search(&anonymous_key(), &req("rust"))
        .await
        .unwrap_err();
    assert!(!err.is_retryable(), "400 must not be retried");
    match &err {
        Error::Upstream {
            status, message, ..
        } => {
            assert_eq!(*status, 400);
            assert!(
                message.contains("The value"),
                "expected translated message, got {message:?}"
            );
            assert_ne!(message, "parameter-validation-failed");
        }
        other => panic!("unexpected error: {other:?}"),
    }

    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 1, "400 must not be retried");
}
