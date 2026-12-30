#![cfg(feature = "tavily")]

//! Tavily Extract adapter (provider-level, wiremock upstream).

mod common;

use std::time::{Duration, Instant};

use serde_json::json;
use web_search_mcp::credentials::ApiKey;
use web_search_mcp::error::Error;
use web_search_mcp::provider::tavily::{KEYLESS_KEY, TavilyProvider};
use web_search_mcp::provider::{FetchProvider, FetchRequest};
use web_search_mcp::upstream::{UpstreamClient, UpstreamConfig};
use wiremock::matchers::{body_partial_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const EXTRACT_PATH: &str = "/extract";

fn provider(base_url: &str) -> TavilyProvider {
    let _ = web_search_mcp::tls::install();
    TavilyProvider::new(
        UpstreamClient::new(&UpstreamConfig::default()).unwrap(),
        base_url,
    )
}

fn fetch_req(url: &str) -> FetchRequest {
    FetchRequest {
        url: url.into(),
        use_cache: None,
    }
}

fn tavily_key() -> ApiKey {
    ApiKey::new("tavily-test-key")
}

#[tokio::test]
async fn post_extract_with_bearer_and_mapping() {
    let server = MockServer::start().await;
    let url = "https://example.com/article";
    Mock::given(method("POST"))
        .and(path(EXTRACT_PATH))
        .and(header("authorization", "Bearer tavily-test-key"))
        .and(header("accept", "application/json"))
        .and(body_partial_json(json!({
            "urls": [url],
            "extract_depth": "basic",
            "format": "markdown"
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "results": [{
                "url": url,
                "title": "Example article",
                "raw_content": "# Example article\n\nArticle content.",
                "images": []
            }],
            "failed_results": [],
            "response_time": 0.2,
            "request_id": "req-extract-1"
        })))
        .expect(1)
        .mount(&server)
        .await;

    let resp = provider(&server.uri())
        .fetch(&tavily_key(), &fetch_req(url))
        .await
        .unwrap();
    assert_eq!(resp.title, "Example article");
    assert_eq!(resp.content, "# Example article\n\nArticle content.");

    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 1);
    assert_eq!(
        requests[0]
            .headers
            .get("authorization")
            .unwrap()
            .to_str()
            .unwrap(),
        "Bearer tavily-test-key"
    );
    assert!(requests[0].headers.get("x-tavily-access-mode").is_none());
    server.verify().await;
}

#[tokio::test]
async fn keyless_extract_sends_access_mode_and_no_authorization() {
    let server = MockServer::start().await;
    let url = "https://example.com/article";
    Mock::given(method("POST"))
        .and(path(EXTRACT_PATH))
        .and(header("x-tavily-access-mode", "keyless"))
        .and(header("accept", "application/json"))
        .and(body_partial_json(json!({
            "urls": [url],
            "extract_depth": "basic",
            "format": "markdown"
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "results": [{
                "url": url,
                "title": "Example article",
                "raw_content": "# Example article\n\nArticle content."
            }],
            "failed_results": []
        })))
        .expect(1)
        .mount(&server)
        .await;

    let resp = provider(&server.uri())
        .fetch(&ApiKey::new(KEYLESS_KEY), &fetch_req(url))
        .await
        .unwrap();
    assert_eq!(resp.title, "Example article");
    assert_eq!(resp.content, "# Example article\n\nArticle content.");

    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 1);
    assert_eq!(
        requests[0]
            .headers
            .get("x-tavily-access-mode")
            .unwrap()
            .to_str()
            .unwrap(),
        "keyless"
    );
    assert!(
        requests[0].headers.get("authorization").is_none(),
        "keyless request must not send Authorization upstream"
    );
    server.verify().await;
}

#[tokio::test]
async fn keyless_extract_429_fails_fast_without_retry_and_upgrade_hint() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(EXTRACT_PATH))
        .respond_with(
            ResponseTemplate::new(429)
                .insert_header("retry-after", "60")
                .set_body_json(json!({
                    "detail": {"error": "Rate limit exceeded"}
                })),
        )
        .expect(1)
        .mount(&server)
        .await;

    let start = Instant::now();
    let err = provider(&server.uri())
        .fetch(
            &ApiKey::new(KEYLESS_KEY),
            &fetch_req("https://example.com/article"),
        )
        .await
        .unwrap_err();
    let elapsed = start.elapsed();
    assert!(
        elapsed < Duration::from_secs(5),
        "keyless 429 must fail after one attempt, took {elapsed:?}"
    );
    assert!(!err.is_retryable(), "{err:?}");
    let rendered = err.to_string();
    assert!(rendered.contains("Tavily API key"), "{rendered}");
    assert!(rendered.contains("1,000 credits/month"), "{rendered}");
    match &err {
        Error::Upstream {
            status,
            retry_after,
            retryable,
            ..
        } => {
            assert_eq!(*status, 429);
            assert_eq!(*retry_after, Some(Duration::from_secs(60)));
            assert_eq!(*retryable, Some(false));
        }
        other => panic!("unexpected: {other:?}"),
    }
    server.verify().await;
}

#[tokio::test]
async fn picks_requested_url_and_tolerates_missing_title() {
    let server = MockServer::start().await;
    let wanted = "https://example.com/target";
    Mock::given(method("POST"))
        .and(path(EXTRACT_PATH))
        .and(body_partial_json(json!({"urls": [wanted]})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "results": [
                {"url": "https://example.com/other", "raw_content": "other body"},
                {"url": wanted, "raw_content": "target body"}
            ]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let resp = provider(&server.uri())
        .fetch(&tavily_key(), &fetch_req(wanted))
        .await
        .unwrap();
    assert_eq!(resp.title, "", "missing title defaults to empty string");
    assert_eq!(resp.content, "target body");
    server.verify().await;
}

#[tokio::test]
async fn failed_result_maps_to_clean_non_retryable_error() {
    let server = MockServer::start().await;
    let url = "https://example.com/unavailable";
    Mock::given(method("POST"))
        .and(path(EXTRACT_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "results": [],
            "failed_results": [{
                "url": url,
                "error": "Failed to retrieve content"
            }],
            "response_time": 0.1
        })))
        .expect(1) // a 200 with failed_results must not be retried
        .mount(&server)
        .await;

    let err = provider(&server.uri())
        .fetch(&tavily_key(), &fetch_req(url))
        .await
        .unwrap_err();
    match err {
        Error::Upstream {
            status,
            code,
            message,
            retryable,
            ..
        } => {
            assert_eq!(status, 200);
            assert_eq!(code.as_deref(), Some("EXTRACT_FAILED"));
            assert_eq!(message, "Failed to retrieve content");
            assert_eq!(retryable, Some(false));
        }
        other => panic!("unexpected: {other:?}"),
    }
}

#[tokio::test]
async fn invalid_url_rejected_before_any_http_call() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&server)
        .await;

    let p = provider(&server.uri());
    let bad = vec![
        "not a url".to_string(),
        "ftp://example.com/file".to_string(),
        "https://user:pw@example.com/".to_string(),
        format!("https://example.com/{}", "x".repeat(8200)),
    ];
    for url in bad {
        let err = p.fetch(&tavily_key(), &fetch_req(&url)).await.unwrap_err();
        assert!(
            matches!(err, Error::InvalidParam(_)),
            "expected InvalidParam for {url}, got {err:?}"
        );
    }
    server.verify().await;
}

#[tokio::test]
async fn upstream_401_not_retried_and_hides_key() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(EXTRACT_PATH))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({
            "detail": {"error": "Unauthorized: missing or invalid API key."}
        })))
        .expect(1) // MUST NOT retry
        .mount(&server)
        .await;

    let err = provider(&server.uri())
        .fetch(&tavily_key(), &fetch_req("https://example.com/article"))
        .await
        .unwrap_err();
    assert!(
        matches!(err, Error::Upstream { status: 401, .. }),
        "{err:?}"
    );
    let rendered = err.to_string();
    assert!(rendered.contains("Unauthorized"), "{rendered}");
    assert!(
        !rendered.contains("tavily-test-key"),
        "error must never leak the API key: {rendered}"
    );
}
