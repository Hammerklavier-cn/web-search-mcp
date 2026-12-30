#![cfg(feature = "ollama")]

//! Ollama Web Fetch adapter (provider-level, wiremock upstream).

mod common;

use serde_json::{Value, json};
use web_search_mcp::credentials::ApiKey;
use web_search_mcp::error::Error;
use web_search_mcp::provider::ollama::OllamaProvider;
use web_search_mcp::provider::{FetchProvider, FetchRequest};
use web_search_mcp::upstream::{UpstreamClient, UpstreamConfig};
use wiremock::matchers::{body_partial_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const FETCH_PATH: &str = "/api/web_fetch";

fn provider(base_url: &str) -> OllamaProvider {
    let _ = web_search_mcp::tls::install();
    OllamaProvider::new(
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

fn ollama_key() -> ApiKey {
    ApiKey::new("ollama-test-key")
}

#[tokio::test]
async fn post_fetch_with_bearer_and_mapping_ignores_links() {
    let server = MockServer::start().await;
    let url = "https://example.com/article";
    Mock::given(method("POST"))
        .and(path(FETCH_PATH))
        .and(header("authorization", "Bearer ollama-test-key"))
        .and(header("accept", "application/json"))
        .and(body_partial_json(json!({"url": url})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "title": "Example article",
            "content": "# Example article\n\nArticle content.",
            "links": ["https://example.com/other", "https://example.com/more"]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let resp = provider(&server.uri())
        .fetch(&ollama_key(), &fetch_req(url))
        .await
        .unwrap();
    assert_eq!(resp.title, "Example article");
    assert_eq!(resp.content, "# Example article\n\nArticle content.");

    let received = server.received_requests().await.unwrap();
    assert_eq!(received.len(), 1);
    let body: Value = serde_json::from_slice(&received[0].body).unwrap();
    assert_eq!(body, json!({"url": url}));

    server.verify().await;
}

#[tokio::test]
async fn tolerates_missing_title_and_content() {
    let server = MockServer::start().await;
    let url = "https://example.com/sparse";
    Mock::given(method("POST"))
        .and(path(FETCH_PATH))
        .and(body_partial_json(json!({"url": url})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(&server)
        .await;

    let resp = provider(&server.uri())
        .fetch(&ollama_key(), &fetch_req(url))
        .await
        .unwrap();
    assert_eq!(resp.title, "");
    assert_eq!(resp.content, "");
    server.verify().await;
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
        let err = p.fetch(&ollama_key(), &fetch_req(&url)).await.unwrap_err();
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
        .and(path(FETCH_PATH))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({
            "error": "invalid API key"
        })))
        .expect(1) // MUST NOT retry
        .mount(&server)
        .await;

    let err = provider(&server.uri())
        .fetch(&ollama_key(), &fetch_req("https://example.com/article"))
        .await
        .unwrap_err();
    assert!(
        matches!(err, Error::Upstream { status: 401, .. }),
        "{err:?}"
    );
    let rendered = err.to_string();
    assert!(rendered.contains("invalid API key"), "{rendered}");
    assert!(
        !rendered.contains("ollama-test-key"),
        "error must never leak the API key: {rendered}"
    );
}

#[tokio::test]
async fn quota_402_not_retried() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(FETCH_PATH))
        .respond_with(ResponseTemplate::new(402).set_body_json(json!({
            "error": "quota exceeded"
        })))
        .expect(1) // MUST NOT retry
        .mount(&server)
        .await;

    let err = provider(&server.uri())
        .fetch(&ollama_key(), &fetch_req("https://example.com/article"))
        .await
        .unwrap_err();
    assert!(
        matches!(err, Error::Upstream { status: 402, .. }),
        "{err:?}"
    );
    assert!(!err.is_retryable());
    server.verify().await;
}

#[tokio::test]
async fn rate_limited_429_retries_then_succeeds() {
    let server = MockServer::start().await;
    let url = "https://example.com/article";
    Mock::given(method("POST"))
        .and(path(FETCH_PATH))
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
        .and(path(FETCH_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "title": "Recovered",
            "content": "body"
        })))
        .expect(1)
        .mount(&server)
        .await;

    let resp = provider(&server.uri())
        .fetch(&ollama_key(), &fetch_req(url))
        .await
        .unwrap();
    assert_eq!(resp.title, "Recovered");
    assert_eq!(resp.content, "body");
    server.verify().await;
}
