#![cfg(feature = "firecrawl")]

//! Firecrawl Scrape (web_fetch) adapter (provider-level, wiremock upstream).

mod common;

use web_search_mcp::credentials::ApiKey;
use web_search_mcp::error::Error;
use web_search_mcp::provider::firecrawl::FirecrawlProvider;
use web_search_mcp::provider::{FetchProvider, FetchRequest};
use web_search_mcp::upstream::{UpstreamClient, UpstreamConfig};
use wiremock::matchers::{body_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const SCRAPE_PATH: &str = "/v2/scrape";

fn provider(base_url: &str) -> FirecrawlProvider {
    let _ = web_search_mcp::tls::install();
    FirecrawlProvider::new(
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

fn firecrawl_key() -> ApiKey {
    ApiKey::new("fc-fetch-key")
}

#[tokio::test]
async fn posts_url_and_markdown_format_and_maps_response() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SCRAPE_PATH))
        .and(header("authorization", "Bearer fc-fetch-key"))
        .and(header("accept", "application/json"))
        .and(body_json(serde_json::json!({
            "url": "https://example.com/page",
            "formats": ["markdown"]
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "success": true,
            "data": {
                "markdown": "# Page Title\n\nBody content.",
                "metadata": {
                    "title": "Page Title",
                    "sourceURL": "https://example.com/page"
                }
            }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let resp = provider(&server.uri())
        .fetch(&firecrawl_key(), &req("https://example.com/page"))
        .await
        .unwrap();
    assert_eq!(resp.title, "Page Title");
    assert_eq!(resp.content, "# Page Title\n\nBody content.");
}

#[tokio::test]
async fn array_title_and_missing_or_empty_data_are_tolerated() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SCRAPE_PATH))
        .and(body_json(serde_json::json!({
            "url": "https://example.com/array",
            "formats": ["markdown"]
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "success": true,
            "data": {
                "markdown": "Body",
                "metadata": {"title": ["First", "Second"]}
            }
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(SCRAPE_PATH))
        .and(body_json(serde_json::json!({
            "url": "https://example.com/empty",
            "formats": ["markdown"]
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "success": true
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(SCRAPE_PATH))
        .and(body_json(serde_json::json!({
            "url": "https://example.com/blank",
            "formats": ["markdown"]
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "success": true,
            "data": {"markdown": null, "metadata": {"title": null}}
        })))
        .expect(1)
        .mount(&server)
        .await;

    let p = provider(&server.uri());

    let array_title = p
        .fetch(&firecrawl_key(), &req("https://example.com/array"))
        .await
        .unwrap();
    assert_eq!(array_title.title, "First, Second");
    assert_eq!(array_title.content, "Body");

    let empty = p
        .fetch(&firecrawl_key(), &req("https://example.com/empty"))
        .await
        .unwrap();
    assert!(empty.title.is_empty());
    assert!(empty.content.is_empty());

    let blank = p
        .fetch(&firecrawl_key(), &req("https://example.com/blank"))
        .await
        .unwrap();
    assert!(blank.title.is_empty());
    assert!(blank.content.is_empty());
}

#[tokio::test]
async fn success_false_on_200_is_upstream_error_without_key_leak() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SCRAPE_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "success": false,
            "error": "Blocked by robots.txt",
            "code": "BLOCKED"
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = provider(&server.uri())
        .fetch(&firecrawl_key(), &req("https://example.com/page"))
        .await
        .unwrap_err();
    match &err {
        Error::Upstream {
            status,
            code,
            message,
            ..
        } => {
            assert_eq!(*status, 200);
            assert_eq!(code.as_deref(), Some("BLOCKED"));
            assert!(message.contains("Blocked by robots.txt"), "{message}");
        }
        other => panic!("unexpected: {other:?}"),
    }
    assert!(!err.to_string().contains("fc-fetch-key"));
}

#[tokio::test]
async fn non_2xx_maps_to_upstream_error_and_is_not_retried() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SCRAPE_PATH))
        .respond_with(ResponseTemplate::new(401).set_body_json(serde_json::json!({
            "success": false,
            "error": "Invalid API key",
            "code": "UNAUTHORIZED"
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = provider(&server.uri())
        .fetch(&firecrawl_key(), &req("https://example.com/page"))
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
            assert_eq!(code.as_deref(), Some("UNAUTHORIZED"));
            assert!(message.contains("Invalid API key"), "{message}");
        }
        other => panic!("unexpected: {other:?}"),
    }
    assert!(!err.to_string().contains("fc-fetch-key"));
}

#[tokio::test]
async fn local_url_validation_rejects_before_any_http_call() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&server)
        .await;

    let p = provider(&server.uri());
    let bad = [
        "ftp://example.com/file",
        "https://user:pass@example.com/page",
        "https://",
        "not a url",
        "",
    ];
    for url in bad {
        let err = p.fetch(&firecrawl_key(), &req(url)).await.unwrap_err();
        assert!(
            matches!(err, Error::InvalidParam(_)),
            "expected InvalidParam for {url:?}, got {err:?}"
        );
    }

    server.verify().await;
}
