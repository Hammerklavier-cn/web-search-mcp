#![cfg(feature = "kagi")]

mod common;

use serde_json::json;
use web_search_mcp::credentials::ApiKey;
use web_search_mcp::error::Error;
use web_search_mcp::provider::kagi::KagiProvider;
use web_search_mcp::provider::{FetchProvider, FetchRequest};
use web_search_mcp::upstream::{UpstreamClient, UpstreamConfig};
use wiremock::matchers::{body_partial_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const EXTRACT_PATH: &str = "/api/v1/extract";

fn provider(base_url: &str) -> KagiProvider {
    let _ = web_search_mcp::tls::install();
    KagiProvider::new(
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

fn kagi_key() -> ApiKey {
    ApiKey::new("kagi-test-key")
}

#[tokio::test]
async fn post_extract_body_and_markdown_mapping() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(EXTRACT_PATH))
        .and(header("authorization", "Bearer kagi-test-key"))
        .and(body_partial_json(json!({
            "pages": [{"url": "https://example.com/article"}],
            "format": "json"
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "meta": {"trace": "abc", "ms": 1250},
            "data": [{
                "url": "https://example.com/article",
                "markdown": "# Example Article\n\nArticle content."
            }]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let resp = provider(&server.uri())
        .fetch(&kagi_key(), &fetch_req("https://example.com/article"))
        .await
        .unwrap();
    assert_eq!(resp.title, "Example Article");
    assert_eq!(resp.content, "# Example Article\n\nArticle content.");
}

#[tokio::test]
async fn missing_h1_yields_empty_title_and_empty_data_is_clean() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(EXTRACT_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "meta": {},
            "data": [{"url": "https://example.com/plain", "markdown": "Plain text body"}]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let resp = provider(&server.uri())
        .fetch(&kagi_key(), &fetch_req("https://example.com/plain"))
        .await
        .unwrap();
    assert_eq!(resp.title, "");
    assert_eq!(resp.content, "Plain text body");

    server.reset().await;
    Mock::given(method("POST"))
        .and(path(EXTRACT_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "meta": {},
            "data": []
        })))
        .expect(1)
        .mount(&server)
        .await;

    let resp = provider(&server.uri())
        .fetch(&kagi_key(), &fetch_req("https://example.com/missing"))
        .await
        .unwrap();
    assert_eq!(resp.title, "");
    assert_eq!(resp.content, "");
}

#[tokio::test]
async fn per_page_error_without_markdown_is_error() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(EXTRACT_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "meta": {},
            "data": [{
                "url": "https://example.com/paywalled",
                "markdown": null,
                "error": "paywall"
            }]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = provider(&server.uri())
        .fetch(&kagi_key(), &fetch_req("https://example.com/paywalled"))
        .await
        .unwrap_err();
    assert!(err.to_string().contains("paywall"), "{err}");
}

#[tokio::test]
async fn invalid_url_rejected_before_any_http_call() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&server)
        .await;

    for bad in [
        "ftp://example.com",
        "not a url",
        "https://user:pw@example.com",
    ] {
        let err = provider(&server.uri())
            .fetch(&kagi_key(), &fetch_req(bad))
            .await
            .unwrap_err();
        assert!(matches!(err, Error::InvalidParam(_)), "{err:?}");
    }
    server.verify().await;
}

#[tokio::test]
async fn unauthorized_401_is_not_retried_and_does_not_leak_key() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(EXTRACT_PATH))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({
            "meta": {},
            "data": null,
            "error": [{"code": "2", "message": "Unauthorized"}]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let key = ApiKey::new("super-secret-kagi-key");
    let err = provider(&server.uri())
        .fetch(&key, &fetch_req("https://example.com/article"))
        .await
        .unwrap_err();
    assert!(
        matches!(err, Error::Upstream { status: 401, .. }),
        "{err:?}"
    );
    assert!(!err.to_string().contains("super-secret-kagi-key"));
}
