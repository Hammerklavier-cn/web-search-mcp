#![cfg(feature = "ollama")]

//! Ollama Web Search adapter (provider-level, wiremock upstream).

mod common;

use std::time::{Duration, Instant};

use serde_json::{Value, json};
use web_search_mcp::credentials::ApiKey;
use web_search_mcp::error::Error;
use web_search_mcp::provider::ollama::{OllamaProvider, validate_request};
use web_search_mcp::provider::{SearchProvider, SearchRequest};
use web_search_mcp::upstream::{UpstreamClient, UpstreamConfig};
use wiremock::matchers::{body_partial_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const SEARCH_PATH: &str = "/api/web_search";

fn provider(base_url: &str) -> OllamaProvider {
    let _ = web_search_mcp::tls::install();
    OllamaProvider::new(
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

fn ollama_key() -> ApiKey {
    ApiKey::new("ollama-test-key")
}

fn sample_ollama_response() -> Value {
    json!({
        "results": [{
            "title": "Asynchronous programming in Rust",
            "url": "https://www.rust-lang.github.io/async-book/",
            "content": "Learn async Rust from the official book."
        }]
    })
}

#[tokio::test]
async fn post_search_with_bearer_and_mapping() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH_PATH))
        .and(header("authorization", "Bearer ollama-test-key"))
        .and(header("accept", "application/json"))
        .and(body_partial_json(json!({
            "query": "rust async",
            "max_results": 5
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_ollama_response()))
        .expect(1)
        .mount(&server)
        .await;

    let mut r = req("rust async");
    r.count = Some(5);
    let resp = provider(&server.uri())
        .search(&ollama_key(), &r)
        .await
        .unwrap();

    assert_eq!(resp.results.len(), 1);
    let hit = &resp.results[0];
    assert_eq!(hit.title, "Asynchronous programming in Rust");
    assert_eq!(hit.url, "https://www.rust-lang.github.io/async-book/");
    assert_eq!(hit.snippet, "Learn async Rust from the official book.");
    assert_eq!(hit.summary, "Learn async Rust from the official book.");
    assert!(hit.content.is_empty(), "content only when need_content");
    assert_eq!(hit.site_name.as_deref(), Some("rust-lang.github.io"));
    assert!(hit.site_icon.is_none());
    assert!(hit.date.is_none());
    assert!(hit.rerank_score.is_none());
    assert!(hit.authority.is_none());

    server.verify().await;
}

#[tokio::test]
async fn omits_max_results_when_none_and_copies_content_on_need_content() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH_PATH))
        .and(header("authorization", "Bearer ollama-test-key"))
        .and(body_partial_json(json!({"query": "ai news"})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "results": [
                {
                    "title": "With content",
                    "url": "https://www.example.com/a",
                    "content": "Relevant chunk text"
                },
                {
                    "title": "Empty URL skipped",
                    "url": "",
                    "content": "should be skipped"
                },
                {
                    "title": "Missing URL skipped",
                    "content": "should be skipped too"
                },
                {
                    "title": "Sparse result",
                    "url": "not a url"
                }
            ]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let mut r = req("ai news");
    r.need_content = true;
    let resp = provider(&server.uri())
        .search(&ollama_key(), &r)
        .await
        .unwrap();
    assert_eq!(resp.results.len(), 2, "empty/missing url results skipped");

    let hit = &resp.results[0];
    assert_eq!(hit.snippet, "Relevant chunk text");
    assert_eq!(hit.summary, "Relevant chunk text");
    assert_eq!(hit.content, "Relevant chunk text");
    assert_eq!(hit.site_name.as_deref(), Some("example.com"));

    let sparse = &resp.results[1];
    assert_eq!(sparse.title, "Sparse result");
    assert!(sparse.snippet.is_empty());
    assert!(sparse.summary.is_empty());
    assert!(sparse.content.is_empty());
    assert!(sparse.site_name.is_none());

    // Verify `max_results` was omitted entirely from the serialized body.
    let received = server.received_requests().await.unwrap();
    assert_eq!(received.len(), 1);
    let body: Value = serde_json::from_slice(&received[0].body).unwrap();
    assert_eq!(body, json!({"query": "ai news"}));
    assert!(body.get("max_results").is_none());

    server.verify().await;
}

#[tokio::test]
async fn missing_results_defaults_to_empty() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(&server)
        .await;

    let resp = provider(&server.uri())
        .search(&ollama_key(), &req("q"))
        .await
        .unwrap();
    assert!(resp.results.is_empty());
    server.verify().await;
}

#[tokio::test]
async fn local_validation_rejects_before_any_http_call() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&server)
        .await;

    let p = provider(&server.uri());
    let bad_requests = vec![
        req(""),
        req("   "),
        req(&"x".repeat(10_001)),
        SearchRequest {
            count: Some(0),
            ..req("ok")
        },
        SearchRequest {
            count: Some(11), // Ollama max_results max is 10
            ..req("ok")
        },
    ];
    for case in bad_requests {
        let err = p.search(&ollama_key(), &case).await.unwrap_err();
        assert!(
            matches!(err, Error::InvalidParam(_)),
            "expected InvalidParam, got {err:?}"
        );
    }

    // All invalid cases were rejected before any HTTP call.
    server.verify().await;

    // Valid boundary values must pass local validation.
    let mut ok = req("q");
    ok.count = Some(10);
    assert!(validate_request(&ok).is_ok());
    assert!(req("q").count.is_none());
    assert!(validate_request(&req(&"测".repeat(10_000))).is_ok());
}

#[tokio::test]
async fn rate_limited_429_retries_and_honors_retry_after() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH_PATH))
        .respond_with(
            ResponseTemplate::new(429)
                .insert_header("retry-after", "1")
                .set_body_json(json!({"error": "rate limit exceeded"})),
        )
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(SEARCH_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_ollama_response()))
        .expect(1)
        .mount(&server)
        .await;

    let start = Instant::now();
    let resp = provider(&server.uri())
        .search(&ollama_key(), &req("rust async"))
        .await
        .unwrap();
    assert_eq!(resp.results.len(), 1);
    assert!(
        start.elapsed() >= Duration::from_secs(1),
        "must honor Retry-After seconds"
    );
}

#[tokio::test]
async fn server_error_500_is_retried() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH_PATH))
        .respond_with(ResponseTemplate::new(500).set_body_json(json!({"error": "internal error"})))
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(SEARCH_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_ollama_response()))
        .expect(1)
        .mount(&server)
        .await;

    let resp = provider(&server.uri())
        .search(&ollama_key(), &req("rust async"))
        .await
        .unwrap();
    assert_eq!(resp.results.len(), 1);
}

#[tokio::test]
async fn bad_key_401_not_retried_and_error_is_clean() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH_PATH))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({
            "error": "invalid API key"
        })))
        .expect(1) // MUST NOT retry
        .mount(&server)
        .await;

    let err = provider(&server.uri())
        .search(&ollama_key(), &req("q"))
        .await
        .unwrap_err();
    let rendered = err.to_string();
    match err {
        Error::Upstream {
            status,
            code,
            message,
            retryable,
            ..
        } => {
            assert_eq!(status, 401);
            assert_eq!(code, None);
            assert_eq!(message, "invalid API key");
            assert_eq!(retryable, None);
        }
        other => panic!("unexpected: {other:?}"),
    }
    assert!(rendered.contains("invalid API key"), "{rendered}");
    assert!(
        !rendered.contains("ollama-test-key"),
        "error must never leak the API key: {rendered}"
    );
}

#[tokio::test]
async fn quota_402_not_retried_and_appends_hint() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH_PATH))
        .respond_with(ResponseTemplate::new(402).set_body_json(json!({
            "error": "quota exceeded"
        })))
        .expect(1) // MUST NOT retry
        .mount(&server)
        .await;

    let err = provider(&server.uri())
        .search(&ollama_key(), &req("q"))
        .await
        .unwrap_err();
    assert!(!err.is_retryable());
    match &err {
        Error::Upstream {
            status,
            message,
            retryable,
            ..
        } => {
            assert_eq!(*status, 402);
            assert_eq!(*retryable, Some(false));
            assert!(message.starts_with("quota exceeded"), "{message}");
            assert!(
                message.contains("Ollama web search quota/credits exhausted"),
                "{message}"
            );
        }
        other => panic!("unexpected: {other:?}"),
    }
    let rendered = err.to_string();
    assert!(rendered.contains("402"), "{rendered}");
    assert!(
        !rendered.contains("ollama-test-key"),
        "error must never leak the API key: {rendered}"
    );
    server.verify().await;
}
