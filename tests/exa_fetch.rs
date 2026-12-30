#![cfg(feature = "exa")]

//! Exa Contents/fetch adapter tests (provider-level, wiremock upstream).

mod common;

use serde_json::json;
use web_search_mcp::credentials::ApiKey;
use web_search_mcp::error::Error;
use web_search_mcp::provider::exa::{ExaProvider, validate_fetch_request};
use web_search_mcp::provider::{FetchProvider, FetchRequest};
use web_search_mcp::upstream::{UpstreamClient, UpstreamConfig};
use wiremock::matchers::{body_partial_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn provider(base_url: &str) -> ExaProvider {
    let _ = web_search_mcp::tls::install();
    ExaProvider::new(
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

fn exa_key() -> ApiKey {
    ApiKey::new("exa-test-key")
}

#[tokio::test]
async fn post_contents_with_x_api_key_and_mapping() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/contents"))
        .and(header("x-api-key", "exa-test-key"))
        .and(body_partial_json(json!({
            "urls": ["https://example.com/article"],
            "text": {"maxCharacters": 100_000}
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "requestId": "req-1",
            "results": [{
                "title": "Example article",
                "url": "https://example.com/article",
                "text": "# Example article\n\nArticle content."
            }],
            "statuses": [{
                "id": "https://example.com/article",
                "status": "success",
                "source": "cached"
            }]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let resp = provider(&server.uri())
        .fetch(&exa_key(), &req("https://example.com/article"))
        .await
        .unwrap();
    assert_eq!(resp.title, "Example article");
    assert_eq!(resp.content, "# Example article\n\nArticle content.");

    // Upstream saw x-api-key only — no Authorization/Bearer header.
    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 1);
    assert!(requests[0].headers.get("authorization").is_none());
}

#[tokio::test]
async fn empty_results_or_missing_text_return_empty_response() {
    let empty = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/contents"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "requestId": "req-empty",
            "results": [],
            "statuses": [{
                "id": "https://gone.example/",
                "status": "error",
                "error": {"tag": "CRAWL_FAILED", "httpStatusCode": 404}
            }]
        })))
        .expect(1)
        .mount(&empty)
        .await;
    let resp = provider(&empty.uri())
        .fetch(&exa_key(), &req("https://gone.example/"))
        .await
        .unwrap();
    assert_eq!(resp.title, "");
    assert_eq!(resp.content, "");

    let no_text = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/contents"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "results": [{"title": "No text", "url": "https://example.com/"}]
        })))
        .expect(1)
        .mount(&no_text)
        .await;
    let resp = provider(&no_text.uri())
        .fetch(&exa_key(), &req("https://example.com/"))
        .await
        .unwrap();
    assert_eq!(resp.title, "No text");
    assert_eq!(resp.content, "");
}

#[tokio::test]
async fn invalid_urls_never_hit_upstream() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&server)
        .await;
    let p = provider(&server.uri());

    let too_long = format!("https://example.com/{}", "a".repeat(2040));
    let bad = vec![
        "not a url".to_string(),
        "ftp://example.com/x".to_string(),
        "https://user:pw@example.com".to_string(),
        too_long,
    ];
    for url in bad {
        let err = p.fetch(&exa_key(), &req(&url)).await.unwrap_err();
        assert!(
            matches!(err, Error::InvalidParam(_)),
            "expected InvalidParam for {url}, got {err:?}"
        );
    }
    server.verify().await;

    // 2048-char boundary is accepted locally (Exa urls[] item maxLength).
    let boundary = format!("https://example.com/{}", "a".repeat(2048 - 20));
    assert_eq!(boundary.len(), 2048);
    assert!(validate_fetch_request(&req(&boundary)).is_ok());
}

#[tokio::test]
async fn upstream_402_is_not_retried_and_maps_message() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/contents"))
        .respond_with(ResponseTemplate::new(402).set_body_json(json!({
            "requestId": "req-402",
            "error": "No more credits",
            "tag": "NO_MORE_CREDITS"
        })))
        .expect(1) // never retried
        .mount(&server)
        .await;

    let err = provider(&server.uri())
        .fetch(&exa_key(), &req("https://example.com/"))
        .await
        .unwrap_err();
    match &err {
        Error::Upstream {
            status, message, ..
        } => {
            assert_eq!(*status, 402);
            assert_eq!(message, "No more credits");
        }
        other => panic!("unexpected: {other:?}"),
    }
    assert!(!err.is_retryable());
    assert!(!err.to_string().contains("exa-test-key"));
    server.verify().await;
}
