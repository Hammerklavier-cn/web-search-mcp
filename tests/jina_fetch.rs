#![cfg(feature = "jina")]
//! Jina Reader fetch adapter (provider-level, wiremock upstream).

mod common;

use serde_json::json;
use web_search_mcp::credentials::ApiKey;
use web_search_mcp::error::Error;
use web_search_mcp::provider::jina::JinaProvider;
use web_search_mcp::provider::{FetchProvider, FetchRequest};
use web_search_mcp::upstream::{UpstreamClient, UpstreamConfig};
use wiremock::matchers::{header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn provider(base_url: &str) -> JinaProvider {
    let _ = web_search_mcp::tls::install();
    JinaProvider::new(
        UpstreamClient::new(&UpstreamConfig::default()).unwrap(),
        base_url,
    )
}

fn req(url: &str) -> FetchRequest {
    FetchRequest {
        url: url.into(),
        use_cache: None,
    }
}

fn jina_key() -> ApiKey {
    ApiKey::new("jina-test-key")
}

#[tokio::test]
async fn get_with_bearer_and_json_envelope_mapping() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/https://example.com/article"))
        .and(header("authorization", "Bearer jina-test-key"))
        .and(header("accept", "application/json"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "code": 200,
            "status": 20000,
            "data": {
                "title": "Example article",
                "description": "",
                "url": "https://example.com/article",
                "content": "# Example article\n\nArticle content.",
                "publishedTime": "Wed, 23 Dec 2026 16:49:07 GMT",
                "metadata": {"lang": "en"}
            },
            "meta": {"usage": {"tokens": 12}}
        })))
        .expect(1)
        .mount(&server)
        .await;

    let resp = provider(&server.uri())
        .fetch(&jina_key(), &req("https://example.com/article"))
        .await
        .unwrap();
    assert_eq!(resp.title, "Example article");
    assert_eq!(resp.content, "# Example article\n\nArticle content.");
}

#[tokio::test]
async fn target_query_string_is_preserved_in_outer_url() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/https://example.com/article"))
        .and(query_param("b", "1"))
        .and(query_param("c", "two"))
        .and(header("authorization", "Bearer jina-test-key"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "code": 200,
            "status": 20000,
            "data": {"title": "Query page", "content": "body"}
        })))
        .expect(1)
        .mount(&server)
        .await;

    let resp = provider(&server.uri())
        .fetch(&jina_key(), &req("https://example.com/article?b=1&c=two"))
        .await
        .unwrap();
    assert_eq!(resp.title, "Query page");
    assert_eq!(resp.content, "body");
}

#[tokio::test]
async fn missing_fields_are_tolerated() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/https://example.com/partial"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "code": 200,
            "data": {"content": "body only"}
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/https://example.com/empty"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"code": 200})))
        .expect(1)
        .mount(&server)
        .await;

    let p = provider(&server.uri());
    let partial = p
        .fetch(&jina_key(), &req("https://example.com/partial"))
        .await
        .unwrap();
    assert_eq!(partial.title, "");
    assert_eq!(partial.content, "body only");

    let empty = p
        .fetch(&jina_key(), &req("https://example.com/empty"))
        .await
        .unwrap();
    assert_eq!(empty.title, "");
    assert_eq!(empty.content, "");
}

#[tokio::test]
async fn http_200_error_envelope_is_surfaced_without_key_leak() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/https://example.com/blocked"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": null,
            "code": 401,
            "name": "AuthenticationRequiredError",
            "status": 40103,
            "message": "Invalid API key"
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = provider(&server.uri())
        .fetch(&jina_key(), &req("https://example.com/blocked"))
        .await
        .unwrap_err();
    match &err {
        Error::Upstream {
            status,
            code,
            message,
            ..
        } => {
            assert_eq!(*status, 401);
            assert_eq!(code.as_deref(), Some("AuthenticationRequiredError"));
            assert_eq!(message, "Invalid API key");
        }
        other => panic!("unexpected: {other:?}"),
    }
    let text = format!("{err:?}");
    assert!(!text.contains("jina-test-key"), "key leaked: {text}");
}

#[tokio::test]
async fn upstream_401_is_error_without_retry_or_key_leak() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/https://example.com/private"))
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

    let err = provider(&server.uri())
        .fetch(&jina_key(), &req("https://example.com/private"))
        .await
        .unwrap_err();
    assert!(
        matches!(err, Error::Upstream { status: 401, .. }),
        "unexpected: {err:?}"
    );
    let text = err.to_string();
    assert!(text.contains("Authentication is required"), "{text}");
    assert!(!text.contains("jina-test-key"), "key leaked: {text}");
}

#[tokio::test]
async fn invalid_url_never_hits_upstream() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&server)
        .await;

    let p = provider(&server.uri());
    let too_long = format!("https://example.com/{}", "a".repeat(8200));
    for url in [
        "ftp://example.com/file",
        "https://user:pw@example.com/",
        "not a url",
        "https://",
        too_long.as_str(),
    ] {
        let err = p.fetch(&jina_key(), &req(url)).await.unwrap_err();
        assert!(
            matches!(err, Error::InvalidParam(_)),
            "url {url:?}: unexpected {err:?}"
        );
    }
    server.verify().await;
}
