//! SearXNG adapter (provider-level, wiremock upstream): keyless requests send
//! NO Authorization header, optional real tokens are forwarded as Bearer,
//! results are mapped and locally truncated to `count`.

#![cfg(feature = "searxng")]

mod common;

use serde_json::json;
use web_search_mcp::credentials::ApiKey;
use web_search_mcp::error::Error;
use web_search_mcp::provider::searxng::{ANONYMOUS_KEY, SearxngProvider, validate_request};
use web_search_mcp::provider::{SearchProvider, SearchRequest};
use web_search_mcp::upstream::{UpstreamClient, UpstreamConfig};
use wiremock::matchers::{header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const SEARXNG_SEARCH_PATH: &str = "/search";

fn provider(base_url: &str) -> SearxngProvider {
    let _ = web_search_mcp::tls::install();
    SearxngProvider::new(
        UpstreamClient::new(&UpstreamConfig::default()).unwrap(),
        base_url,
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

fn anonymous_key() -> ApiKey {
    ApiKey::new(ANONYMOUS_KEY)
}

fn sample_searxng_response() -> serde_json::Value {
    json!({
        "query": "rust",
        "number_of_results": 0,
        "results": [
            {
                "title": "Rust Programming Language",
                "url": "https://www.rust-lang.org/",
                "content": "A language empowering everyone to build reliable software.",
                "engine": "google",
                "category": "general",
                "publishedDate": "2026-01-01T00:00:00"
            },
            {
                "title": "Asynchronous Programming in Rust",
                "url": "https://rust-lang.github.io/async-book/",
                "engines": ["", "bing", "duckduckgo"],
                "img_src": "https://example.com/preview.jpg"
            },
            {
                "title": "No Engine Field",
                "url": "https://example.com/page",
                "content": "Snippet from an engine without a name."
            },
            {
                "title": "Empty URL Should Be Skipped",
                "url": "",
                "content": "ignored"
            }
        ]
    })
}

#[tokio::test]
async fn keyless_get_sends_no_authorization_and_maps_results() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(SEARXNG_SEARCH_PATH))
        .and(query_param("q", "rust"))
        .and(query_param("format", "json"))
        .and(query_param("pageno", "3"))
        .and(query_param("language", "zh-CN"))
        .and(query_param("safesearch", "2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_searxng_response()))
        .expect(1)
        .mount(&server)
        .await;

    let mut r = req("rust");
    r.offset = Some(2); // 0-based offset 2 -> 1-based pageno 3
    r.search_lang = Some("zh-CN".into());
    r.safesearch = Some("strict".into());
    let resp = provider(&server.uri())
        .search(&anonymous_key(), &r)
        .await
        .unwrap();

    // Empty-URL item skipped: 3 mapped results remain.
    assert_eq!(resp.results.len(), 3);

    let first = &resp.results[0];
    assert_eq!(first.title, "Rust Programming Language");
    assert_eq!(first.url, "https://www.rust-lang.org/");
    assert_eq!(
        first.snippet,
        "A language empowering everyone to build reliable software."
    );
    assert_eq!(first.summary, first.snippet);
    assert!(first.content.is_empty(), "SearXNG has no page body");
    assert_eq!(first.site_name.as_deref(), Some("google"));
    assert!(first.site_icon.is_none());
    assert_eq!(first.date.as_deref(), Some("2026-01-01T00:00:00"));
    assert!(first.rerank_score.is_none());
    assert!(first.authority.is_none());

    // Missing `content` tolerated, first non-empty `engines` element used.
    let second = &resp.results[1];
    assert_eq!(second.snippet, "");
    assert_eq!(second.summary, "");
    assert_eq!(second.site_name.as_deref(), Some("bing"));
    assert!(
        second.site_icon.is_none(),
        "img_src is a preview thumbnail, not a site icon"
    );
    assert!(second.date.is_none());

    // No engine/engines -> domain fallback.
    let third = &resp.results[2];
    assert_eq!(third.site_name.as_deref(), Some("example.com"));

    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 1);
    assert!(
        requests[0].headers.get("authorization").is_none(),
        "anonymous requests must NOT send Authorization upstream"
    );
}

#[tokio::test]
async fn real_token_is_forwarded_as_bearer() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(SEARXNG_SEARCH_PATH))
        .and(header("authorization", "Bearer proxy-token"))
        .and(query_param("q", "rust"))
        .and(query_param("format", "json"))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_searxng_response()))
        .expect(1)
        .mount(&server)
        .await;

    let key = ApiKey::new("proxy-token");
    let resp = provider(&server.uri())
        .search(&key, &req("rust"))
        .await
        .unwrap();
    assert_eq!(resp.results.len(), 3);
}

#[tokio::test]
async fn count_truncates_results_locally_and_missing_results_tolerated() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(SEARXNG_SEARCH_PATH))
        .and(query_param("q", "rust"))
        .and(query_param("format", "json"))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_searxng_response()))
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(SEARXNG_SEARCH_PATH))
        .and(query_param("q", "empty"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"query": "empty"})))
        .expect(1)
        .mount(&server)
        .await;

    let mut r = req("rust");
    r.count = Some(1);
    let resp = provider(&server.uri())
        .search(&anonymous_key(), &r)
        .await
        .unwrap();
    assert_eq!(resp.results.len(), 1, "count=1 truncates locally");
    assert_eq!(resp.results[0].title, "Rust Programming Language");

    let resp = provider(&server.uri())
        .search(&anonymous_key(), &req("empty"))
        .await
        .unwrap();
    assert!(
        resp.results.is_empty(),
        "missing results array defaults to empty"
    );

    // `count` must never be sent upstream (SearXNG has no uniform count param).
    let requests = server.received_requests().await.unwrap();
    for request in &requests {
        let query = request.url.query().unwrap_or("");
        assert!(
            !query.split('&').any(|p| p.starts_with("count=")),
            "unexpected count param upstream: {query}"
        );
    }
}

#[tokio::test]
async fn safesearch_maps_to_numeric_values() {
    let server = MockServer::start().await;
    for (level, mapped) in [("off", "0"), ("moderate", "1"), ("strict", "2")] {
        Mock::given(method("GET"))
            .and(path(SEARXNG_SEARCH_PATH))
            .and(query_param("safesearch", mapped))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"results": []})))
            .expect(1)
            .mount(&server)
            .await;

        let mut r = req("q");
        r.safesearch = Some(level.into());
        provider(&server.uri())
            .search(&anonymous_key(), &r)
            .await
            .unwrap();
    }
    server.verify().await;
}

#[tokio::test]
async fn local_validation_rejects_before_any_http_call() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&server)
        .await;

    let bad = vec![
        req(""),
        req("   "),
        req(&"x".repeat(10_001)),
        SearchRequest {
            count: Some(51),
            ..req("ok")
        },
        SearchRequest {
            count: Some(0),
            ..req("ok")
        },
        SearchRequest {
            offset: Some(100),
            ..req("ok")
        },
        SearchRequest {
            search_lang: Some("e".into()),
            ..req("ok")
        },
        SearchRequest {
            search_lang: Some("12345678901".into()),
            ..req("ok")
        },
        SearchRequest {
            safesearch: Some("bogus".into()),
            ..req("ok")
        },
    ];

    let p = provider(&server.uri());
    for case in bad {
        let err = p.search(&anonymous_key(), &case).await.unwrap_err();
        assert!(
            matches!(err, Error::InvalidParam(_)),
            "expected InvalidParam, got {err:?}"
        );
    }

    server.verify().await;

    // Valid boundary values pass local validation.
    let mut ok = req("q");
    ok.count = Some(50);
    ok.offset = Some(99);
    ok.search_lang = Some("zh-Hant".into());
    ok.safesearch = Some("off".into());
    assert!(validate_request(&ok).is_ok());

    let max_chars = SearchRequest {
        query: "测".repeat(10_000),
        ..req("ok")
    };
    assert!(validate_request(&max_chars).is_ok());
}

#[tokio::test]
async fn non_json_2xx_is_decode_error_and_html_4xx_is_upstream_error() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(SEARXNG_SEARCH_PATH))
        .and(query_param("q", "html-ok"))
        .respond_with(
            ResponseTemplate::new(200).set_body_string("<html>json format disabled</html>"),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(SEARXNG_SEARCH_PATH))
        .and(query_param("q", "forbidden"))
        .respond_with(ResponseTemplate::new(403).set_body_string("<html>Forbidden</html>"))
        .expect(1)
        .mount(&server)
        .await;

    let p = provider(&server.uri());
    let err = p
        .search(&anonymous_key(), &req("html-ok"))
        .await
        .unwrap_err();
    assert!(matches!(err, Error::Decode(_)), "{err:?}");

    let err = p
        .search(&anonymous_key(), &req("forbidden"))
        .await
        .unwrap_err();
    assert!(
        matches!(err, Error::Upstream { status: 403, .. }),
        "{err:?}"
    );
}
