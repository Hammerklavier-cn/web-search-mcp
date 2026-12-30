#![cfg(feature = "youcom")]
//! You.com Web Search adapter (provider-level, wiremock upstream).

mod common;

use serde_json::json;
use web_search_mcp::credentials::ApiKey;
use web_search_mcp::error::Error;
use web_search_mcp::provider::youcom::{YoucomProvider, validate_request};
use web_search_mcp::provider::{SearchProvider, SearchRequest};
use web_search_mcp::upstream::{UpstreamClient, UpstreamConfig};
use wiremock::matchers::{header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const YOUCOM_PATH: &str = "/v1/search";

fn provider(base_url: &str) -> YoucomProvider {
    let _ = web_search_mcp::tls::install();
    YoucomProvider::new(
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

fn youcom_key() -> ApiKey {
    ApiKey::new("youcom-test-key")
}

fn sample_response() -> serde_json::Value {
    json!({
        "results": {
            "web": [{
                "url": "https://rust-lang.github.io/async-book/",
                "title": "Asynchronous programming in Rust",
                "description": "Learn async Rust from the official book.",
                "snippets": [
                    "Futures, tasks, executors and async/await explained.",
                    "Ownership and borrowing in async blocks."
                ],
                "thumbnail_url": "https://rust-lang.github.io/thumb.png",
                "page_age": "2026-12-26T08:00:00",
                "favicon_url": "https://rust-lang.github.io/favicon.png"
            }]
        },
        "metadata": {
            "search_uuid": "f346c221-fb4c-44b2-9e78-e44df602cfab",
            "query": "rust async",
            "latency": 0.3
        }
    })
}

#[tokio::test]
async fn get_with_api_key_header_and_mapping() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(YOUCOM_PATH))
        .and(header("x-api-key", "youcom-test-key"))
        .and(query_param("query", "rust async"))
        .and(query_param("count", "5"))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_response()))
        .expect(1)
        .mount(&server)
        .await;

    let mut r = req("rust async");
    r.count = Some(5);
    let resp = provider(&server.uri())
        .search(&youcom_key(), &r)
        .await
        .unwrap();

    assert_eq!(resp.results.len(), 1);
    let hit = &resp.results[0];
    assert_eq!(hit.title, "Asynchronous programming in Rust");
    assert_eq!(hit.url, "https://rust-lang.github.io/async-book/");
    assert_eq!(hit.snippet, "Learn async Rust from the official book.");
    assert!(
        hit.summary.contains("Learn async Rust"),
        "summary includes description: {}",
        hit.summary
    );
    assert!(
        hit.summary.contains("Futures, tasks, executors"),
        "summary includes snippets: {}",
        hit.summary
    );
    assert!(hit.content.is_empty(), "You.com GET has no full content");
    assert!(hit.site_name.is_none());
    assert_eq!(
        hit.site_icon.as_deref(),
        Some("https://rust-lang.github.io/favicon.png")
    );
    assert_eq!(hit.date.as_deref(), Some("2026-12-26T08:00:00"));
    assert!(hit.rerank_score.is_none());
    assert!(hit.authority.is_none());
    server.verify().await;
}

#[tokio::test]
async fn optional_params_forwarded_and_missing_fields_tolerated() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(YOUCOM_PATH))
        .and(query_param("country", "CN"))
        .and(query_param("language", "ZH-HANS"))
        .and(query_param("freshness", "week"))
        .and(query_param("safesearch", "strict"))
        .and(query_param("offset", "2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(&server)
        .await;

    let mut r = req("q");
    r.country = Some("cn".into()); // lower-case locally, upper-cased to "CN" upstream
    r.search_lang = Some("zh-hans".into()); // uppercased to "ZH-HANS"
    r.freshness = Some("week".into());
    r.safesearch = Some("strict".into());
    r.offset = Some(2);
    let resp = provider(&server.uri())
        .search(&youcom_key(), &r)
        .await
        .unwrap();
    assert!(resp.results.is_empty(), "missing results defaults to empty");

    // Missing `results.web` and missing `results` also decode to empty.
    let server2 = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(YOUCOM_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"results": {"web": []}})))
        .expect(1)
        .mount(&server2)
        .await;
    let resp = provider(&server2.uri())
        .search(&youcom_key(), &req("q"))
        .await
        .unwrap();
    assert!(resp.results.is_empty());

    let server3 = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(YOUCOM_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"results": {}})))
        .expect(1)
        .mount(&server3)
        .await;
    let resp = provider(&server3.uri())
        .search(&youcom_key(), &req("q"))
        .await
        .unwrap();
    assert!(resp.results.is_empty());
}

#[tokio::test]
async fn snippet_falls_back_when_description_missing() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(YOUCOM_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "results": {"web": [{
                "title": "Only snippet",
                "url": "https://example.com",
                "snippets": ["", "Relevant passage"]
            }]}
        })))
        .expect(1)
        .mount(&server)
        .await;

    let resp = provider(&server.uri())
        .search(&youcom_key(), &req("q"))
        .await
        .unwrap();
    assert_eq!(resp.results.len(), 1);
    assert_eq!(resp.results[0].snippet, "Relevant passage");
    assert_eq!(resp.results[0].summary, "Relevant passage");
    assert!(resp.results[0].date.is_none());
    assert!(resp.results[0].site_icon.is_none());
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
            count: Some(101), // You.com max count is 100
            ..req("ok")
        },
        SearchRequest {
            count: Some(0),
            ..req("ok")
        },
        SearchRequest {
            offset: Some(10), // max 9
            ..req("ok")
        },
        SearchRequest {
            country: Some("USA".into()), // exactly 2 letters
            ..req("ok")
        },
        SearchRequest {
            country: Some("ALL".into()), // no ALL value in You.com
            ..req("ok")
        },
        SearchRequest {
            safesearch: Some("bogus".into()),
            ..req("ok")
        },
        SearchRequest {
            freshness: Some("pd".into()), // Brave code, not You.com's "day"
            ..req("ok")
        },
        SearchRequest {
            freshness: Some("sometime".into()),
            ..req("ok")
        },
        SearchRequest {
            search_lang: Some("e".into()),
            ..req("ok")
        },
        SearchRequest {
            search_lang: Some("en!".into()),
            ..req("ok")
        },
    ];

    let p = provider(&server.uri());
    for case in bad {
        let err = p.search(&youcom_key(), &case).await.unwrap_err();
        assert!(
            matches!(err, Error::InvalidParam(_)),
            "expected InvalidParam, got {err:?}"
        );
    }

    // All invalid cases were rejected before any HTTP call.
    server.verify().await;
    server.reset().await;

    // Valid boundary values must pass local validation (not InvalidParam).
    let mut ok = req("q");
    ok.count = Some(100);
    ok.offset = Some(9);
    ok.country = Some("us".into());
    ok.search_lang = Some("zh-hans".into());
    ok.freshness = Some("2026-01-01to2026-12-31".into());
    let err = p.search(&youcom_key(), &ok).await.unwrap_err();
    assert!(
        !matches!(err, Error::InvalidParam(_)),
        "valid params rejected: {err}"
    );

    let boundary = SearchRequest {
        query: "测".repeat(10_000),
        ..req("ok")
    };
    assert!(validate_request(&boundary).is_ok());
}

#[tokio::test]
async fn invalid_key_401_is_not_retried_and_has_no_key() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(YOUCOM_PATH))
        .respond_with(
            ResponseTemplate::new(401)
                .set_body_json(json!({"detail": "Invalid or expired API key"})),
        )
        .expect(1) // MUST NOT retry
        .mount(&server)
        .await;

    let err = provider(&server.uri())
        .search(&youcom_key(), &req("q"))
        .await
        .unwrap_err();
    match &err {
        Error::Upstream {
            status, message, ..
        } => {
            assert_eq!(*status, 401);
            assert!(message.contains("Invalid or expired API key"), "{message}");
        }
        other => panic!("unexpected: {other:?}"),
    }
    assert!(!err.is_retryable());
    assert!(!err.to_string().contains("youcom-test-key"));
    server.verify().await;
}

#[tokio::test]
async fn rate_limited_429_is_retried() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(YOUCOM_PATH))
        .respond_with(
            ResponseTemplate::new(429)
                .insert_header("retry-after", "0")
                .set_body_json(json!({"detail": "Too many requests"})),
        )
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(YOUCOM_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_response()))
        .expect(1)
        .mount(&server)
        .await;

    let resp = provider(&server.uri())
        .search(&youcom_key(), &req("q"))
        .await
        .unwrap();
    assert_eq!(resp.results.len(), 1);
    server.verify().await;
}

#[tokio::test]
async fn error_envelopes_map_cleanly_without_key() {
    // 402 shape: {"error","message","upgrade_url"}
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(YOUCOM_PATH))
        .respond_with(ResponseTemplate::new(402).set_body_json(json!({
            "error": "insufficient_credits",
            "message": "Insufficient credits",
            "upgrade_url": "https://you.com/pricing"
        })))
        .expect(1)
        .mount(&server)
        .await;
    let err = provider(&server.uri())
        .search(&youcom_key(), &req("q"))
        .await
        .unwrap_err();
    assert!(
        matches!(err, Error::Upstream { status: 402, .. }),
        "{err:?}"
    );
    assert!(!err.is_retryable());
    assert!(!err.to_string().contains("youcom-test-key"));
    server.verify().await;

    // 422 shape: {"error":"..."}
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(YOUCOM_PATH))
        .respond_with(
            ResponseTemplate::new(422).set_body_json(json!({"error": "invalid parameter"})),
        )
        .expect(1)
        .mount(&server)
        .await;
    let err = provider(&server.uri())
        .search(&youcom_key(), &req("q"))
        .await
        .unwrap_err();
    match &err {
        Error::Upstream {
            status, message, ..
        } => {
            assert_eq!(*status, 422);
            assert!(message.contains("invalid parameter"), "{message}");
        }
        other => panic!("unexpected: {other:?}"),
    }
    assert!(!err.to_string().contains("youcom-test-key"));
    server.verify().await;
}
