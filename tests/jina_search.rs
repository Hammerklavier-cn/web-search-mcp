#![cfg(feature = "jina")]
//! Jina Search adapter (provider-level, wiremock upstream).

mod common;

use serde_json::json;
use web_search_mcp::credentials::ApiKey;
use web_search_mcp::error::Error;
use web_search_mcp::provider::jina::{JinaProvider, validate_request};
use web_search_mcp::provider::{SearchProvider, SearchRequest};
use web_search_mcp::upstream::{UpstreamClient, UpstreamConfig};
use wiremock::matchers::{header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn provider(base_url: &str) -> JinaProvider {
    let _ = web_search_mcp::tls::install();
    JinaProvider::new(
        UpstreamClient::new(&UpstreamConfig::default()).unwrap(),
        "https://r.jina.ai",
    )
    .with_search_base_url(base_url)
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

fn jina_key() -> ApiKey {
    ApiKey::new("jina-test-key")
}

#[tokio::test]
async fn search_without_content_maps_fields_and_requests_no_content() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/rust%20async"))
        .and(query_param("num", "5"))
        .and(header("authorization", "Bearer jina-test-key"))
        .and(header("accept", "application/json"))
        .and(header("x-respond-with", "no-content"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "code": 200,
            "status": 20000,
            "data": [{
                "title": "Asynchronous programming in Rust",
                "description": "Learn async Rust from the official book.",
                "url": "https://rust-lang.github.io/async-book/",
                "finalUrl": "https://rust-lang.github.io/async-book/",
                "content": "",
                "publishedTime": "2026-12-26T00:00:00Z"
            }]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let mut r = req("rust async");
    r.count = Some(5);
    let resp = provider(&server.uri())
        .search(&jina_key(), &r)
        .await
        .unwrap();
    assert_eq!(resp.results.len(), 1);
    let hit = &resp.results[0];
    assert_eq!(hit.title, "Asynchronous programming in Rust");
    assert_eq!(hit.url, "https://rust-lang.github.io/async-book/");
    assert_eq!(hit.snippet, "Learn async Rust from the official book.");
    assert_eq!(hit.summary, "Learn async Rust from the official book.");
    assert!(
        hit.content.is_empty(),
        "need_content=false must give empty content"
    );
    assert_eq!(hit.date.as_deref(), Some("2026-12-26T00:00:00Z"));
    assert!(hit.site_name.is_none());
    assert!(hit.site_icon.is_none());
    assert!(hit.rerank_score.is_none());
    assert!(hit.authority.is_none());
}

#[tokio::test]
async fn need_content_returns_page_markdown_without_no_content_header() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/rust"))
        .and(query_param("num", "3"))
        .and(header("authorization", "Bearer jina-test-key"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "code": 200,
            "status": 20000,
            "data": [{
                "title": "Rust",
                "description": "A short description.",
                "url": "https://www.rust-lang.org/",
                "content": "# Rust\n\nFull page markdown."
            }]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let mut r = req("rust");
    r.count = Some(3);
    r.need_content = true;
    let resp = provider(&server.uri())
        .search(&jina_key(), &r)
        .await
        .unwrap();
    let hit = &resp.results[0];
    assert_eq!(hit.snippet, "A short description.");
    assert_eq!(hit.summary, "# Rust\n\nFull page markdown.");
    assert_eq!(hit.content, "# Rust\n\nFull page markdown.");

    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 1);
    assert!(
        !requests[0].headers.contains_key("x-respond-with"),
        "need_content=true must not send X-Respond-With: no-content"
    );
}

#[tokio::test]
async fn optional_params_and_special_query_encoding() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(header("authorization", "Bearer jina-test-key"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "code": 200,
            "data": [{
                "title": "Fallback title",
                "description": "",
                "finalUrl": "https://fallback.example/page",
                "content": "Fallback content body"
            }]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let query = "site:example.com/a?b=1#c 中文";
    let mut r = req(query);
    r.count = Some(20);
    r.country = Some("CN".into());
    r.search_lang = Some("zh".into());
    let resp = provider(&server.uri())
        .search(&jina_key(), &r)
        .await
        .unwrap();
    let hit = &resp.results[0];
    assert_eq!(hit.url, "https://fallback.example/page");
    assert_eq!(hit.snippet, "Fallback content body");
    assert_eq!(hit.summary, "Fallback content body");
    assert!(hit.content.is_empty());

    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 1);
    let url = &requests[0].url;
    assert_eq!(url.query(), Some("num=20&gl=CN&hl=zh"));
    let encoded_path = url.path();
    assert!(encoded_path.starts_with('/'));
    assert!(
        !encoded_path.contains('?'),
        "raw '?' leaked: {encoded_path}"
    );
    assert!(
        !encoded_path.contains('#'),
        "raw '#' leaked: {encoded_path}"
    );
    assert!(
        encoded_path.contains("%2F"),
        "slash not encoded: {encoded_path}"
    );
    assert!(
        encoded_path.contains("%3F"),
        "question mark not encoded: {encoded_path}"
    );
    assert!(
        encoded_path.contains("%23"),
        "hash not encoded: {encoded_path}"
    );
    assert!(
        encoded_path.contains("%E4%B8%AD%E6%96%87"),
        "unicode not encoded: {encoded_path}"
    );
}

#[tokio::test]
async fn long_content_excerpt_is_char_safe() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/long"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "code": 200,
            "data": [{
                "title": "Long",
                "url": "https://example.com/long",
                "description": "",
                "content": "é".repeat(300)
            }]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let resp = provider(&server.uri())
        .search(&jina_key(), &req("long"))
        .await
        .unwrap();
    let hit = &resp.results[0];
    assert_eq!(hit.snippet.chars().count(), 200);
    assert!(hit.snippet.chars().all(|c| c == 'é'));
    assert_eq!(hit.summary.chars().count(), 300);
    assert!(hit.content.is_empty());
}

#[tokio::test]
async fn missing_fields_and_null_data_are_tolerated() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/partial"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "code": 200,
            "data": [{"title": "Only title"}]
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/nothing"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "code": 200,
            "data": null
        })))
        .expect(1)
        .mount(&server)
        .await;

    let p = provider(&server.uri());
    let resp = p.search(&jina_key(), &req("partial")).await.unwrap();
    assert_eq!(resp.results.len(), 1);
    let hit = &resp.results[0];
    assert_eq!(hit.title, "Only title");
    assert_eq!(hit.url, "");
    assert_eq!(hit.snippet, "");
    assert_eq!(hit.summary, "");
    assert_eq!(hit.content, "");
    assert!(hit.date.is_none());

    let resp = p.search(&jina_key(), &req("nothing")).await.unwrap();
    assert!(resp.results.is_empty());
}

#[test]
fn local_validation_boundaries() {
    assert!(validate_request(&req("rust")).is_ok());
    assert!(validate_request(&req(&"x".repeat(10_000))).is_ok());
    assert!(validate_request(&req("")).is_err());
    assert!(validate_request(&req("   ")).is_err());
    assert!(validate_request(&req(&"x".repeat(10_001))).is_err());

    let mut r = req("rust");
    r.count = Some(1);
    assert!(validate_request(&r).is_ok());
    r.count = Some(20);
    assert!(validate_request(&r).is_ok());
    r.count = Some(0);
    assert!(validate_request(&r).is_err());
    r.count = Some(21);
    assert!(validate_request(&r).is_err());
    r.count = Some(50);
    assert!(validate_request(&r).is_err());
}

#[tokio::test]
async fn invalid_request_rejected_before_any_http_call() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&server)
        .await;

    let p = provider(&server.uri());
    let bad = vec![
        req(""),
        req("   "),
        req(&"x".repeat(10_001)),
        SearchRequest {
            count: Some(21), // Jina max is 20
            ..req("ok")
        },
        SearchRequest {
            count: Some(0),
            ..req("ok")
        },
    ];
    for case in bad {
        let err = p.search(&jina_key(), &case).await.unwrap_err();
        assert!(
            matches!(err, Error::InvalidParam(_)),
            "expected InvalidParam, got {err:?}"
        );
    }
    server.verify().await;
}

#[tokio::test]
async fn upstream_401_and_200_error_envelope_surface_cleanly() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/denied"))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({
            "data": null,
            "code": 401,
            "name": "AuthenticationRequiredError",
            "status": 40103,
            "message": "Authentication is required to use this endpoint."
        })))
        .expect(1) // 401 is not retried
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/envelope-error"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": null,
            "code": 422,
            "name": "ValidationError",
            "status": 42201,
            "message": "query is invalid"
        })))
        .expect(1)
        .mount(&server)
        .await;

    let p = provider(&server.uri());
    let err = p.search(&jina_key(), &req("denied")).await.unwrap_err();
    match &err {
        Error::Upstream {
            status,
            code,
            message,
            ..
        } => {
            assert_eq!(*status, 401);
            assert_eq!(code.as_deref(), Some("401"));
            assert!(message.contains("Authentication is required"), "{message}");
        }
        other => panic!("unexpected: {other:?}"),
    }
    let text = format!("{err:?}");
    assert!(!text.contains("jina-test-key"), "key leaked: {text}");

    let err = p
        .search(&jina_key(), &req("envelope-error"))
        .await
        .unwrap_err();
    match err {
        Error::Upstream {
            status,
            code,
            message,
            ..
        } => {
            assert_eq!(status, 422);
            assert_eq!(code.as_deref(), Some("ValidationError"));
            assert_eq!(message, "query is invalid");
        }
        other => panic!("unexpected: {other:?}"),
    }
}
