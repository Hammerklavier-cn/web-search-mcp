#![cfg(feature = "linkup")]
//! Linkup fetch adapter (provider-level, wiremock upstream).

use serde_json::{Value, json};
use web_search_mcp::credentials::ApiKey;
use web_search_mcp::error::Error;
use web_search_mcp::provider::linkup::{LinkupFetchOptions, LinkupProvider};
use web_search_mcp::provider::{FetchProvider, FetchRequest};
use web_search_mcp::upstream::{UpstreamClient, UpstreamConfig};
use wiremock::matchers::{body_partial_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const LINKUP_FETCH_PATH: &str = "/v1/fetch";

fn provider(base_url: &str) -> LinkupProvider {
    let _ = web_search_mcp::tls::install();
    LinkupProvider::new(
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

fn linkup_key() -> ApiKey {
    ApiKey::new("linkup-test-key")
}

#[tokio::test]
async fn post_fetch_default_options_and_mapping() {
    let server = MockServer::start().await;
    let url = "https://example.com/article";
    Mock::given(method("POST"))
        .and(path(LINKUP_FETCH_PATH))
        .and(header("authorization", "Bearer linkup-test-key"))
        .and(header("accept", "application/json"))
        .and(body_partial_json(json!({
            "url": url,
            "renderJs": false,
            "mode": "standard"
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "markdown": "# Example article\n\nCleaned body.",
            "favicon": "https://example.com/favicon.ico"
        })))
        .expect(1)
        .mount(&server)
        .await;

    let resp = provider(&server.uri())
        .fetch(&linkup_key(), &fetch_req(url))
        .await
        .unwrap();
    assert_eq!(resp.title, "", "upstream has no title field");
    assert_eq!(resp.content, "# Example article\n\nCleaned body.");

    let received = server.received_requests().await.unwrap();
    assert_eq!(received.len(), 1);
    let body: Value = serde_json::from_slice(&received[0].body).unwrap();
    assert_eq!(
        body,
        json!({"url": url, "renderJs": false, "mode": "standard"}),
        "only url/renderJs/mode should be sent"
    );

    server.verify().await;
}

#[tokio::test]
async fn post_fetch_forwards_render_js_and_mode_options() {
    let server = MockServer::start().await;
    let url = "https://example.com/spa";
    Mock::given(method("POST"))
        .and(path(LINKUP_FETCH_PATH))
        .and(header("authorization", "Bearer linkup-test-key"))
        .and(body_partial_json(json!({
            "url": url,
            "renderJs": true,
            "mode": "pro"
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "markdown": "Rendered Markdown",
            "favicon": ""
        })))
        .expect(1)
        .mount(&server)
        .await;

    let opts = LinkupFetchOptions {
        render_js: Some(true),
        mode: Some("pro".into()),
    };
    let resp = provider(&server.uri())
        .fetch_with_options(&linkup_key(), &fetch_req(url), &opts)
        .await
        .unwrap();
    assert_eq!(resp.title, "");
    assert_eq!(resp.content, "Rendered Markdown");
    server.verify().await;
}

#[tokio::test]
async fn tolerates_missing_markdown() {
    let server = MockServer::start().await;
    let url = "https://example.com/sparse";
    Mock::given(method("POST"))
        .and(path(LINKUP_FETCH_PATH))
        .and(body_partial_json(json!({"url": url})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(&server)
        .await;

    let resp = provider(&server.uri())
        .fetch(&linkup_key(), &fetch_req(url))
        .await
        .unwrap();
    assert_eq!(resp.title, "");
    assert_eq!(resp.content, "");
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
    let key = linkup_key();

    let bad_urls = vec![
        "not a url".to_string(),
        "ftp://example.com/file".to_string(),
        "https://user:pw@example.com/".to_string(),
        format!("https://example.com/{}", "x".repeat(8200)),
    ];
    for url in bad_urls {
        let err = p.fetch(&key, &fetch_req(&url)).await.unwrap_err();
        assert!(
            matches!(err, Error::InvalidParam(_)),
            "expected InvalidParam for {url}, got {err:?}"
        );
    }

    let bad_opts = vec![
        LinkupFetchOptions {
            render_js: None,
            mode: Some("turbo".into()),
        },
        LinkupFetchOptions {
            render_js: Some(true),
            mode: Some(String::new()),
        },
    ];
    for opts in bad_opts {
        let err = p
            .fetch_with_options(&key, &fetch_req("https://example.com/article"), &opts)
            .await
            .unwrap_err();
        assert!(
            matches!(err, Error::InvalidParam(ref msg) if msg.contains("standard or pro")),
            "expected InvalidParam, got {err:?}"
        );
    }

    // All invalid cases were rejected before any HTTP call.
    server.verify().await;

    for mode in ["standard", "pro"] {
        LinkupFetchOptions {
            render_js: Some(true),
            mode: Some(mode.into()),
        }
        .validate()
        .unwrap();
    }
    LinkupFetchOptions::default().validate().unwrap();
}

#[tokio::test]
async fn upstream_401_not_retried_and_hides_key() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(LINKUP_FETCH_PATH))
        .and(header("authorization", "Bearer linkup-test-key"))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({
            "statusCode": 401,
            "error": {
                "code": "UNAUTHORIZED",
                "message": "Invalid API key",
                "details": []
            }
        })))
        .expect(1) // MUST NOT retry
        .mount(&server)
        .await;

    let err = provider(&server.uri())
        .fetch(&linkup_key(), &fetch_req("https://example.com/article"))
        .await
        .unwrap_err();
    assert!(!err.is_retryable());
    let rendered = err.to_string();
    assert!(rendered.contains("Invalid API key"), "{rendered}");
    assert!(
        !rendered.contains("linkup-test-key"),
        "error must never leak the API key: {rendered}"
    );
    match err {
        Error::Upstream {
            status,
            code,
            message,
            ..
        } => {
            assert_eq!(status, 401);
            assert_eq!(code.as_deref(), Some("UNAUTHORIZED"));
            assert!(message.contains("Invalid API key"), "{message}");
        }
        other => panic!("unexpected: {other:?}"),
    }
    server.verify().await;
}

#[tokio::test]
async fn upstream_400_not_retried_and_500_retries() {
    let bad_server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(LINKUP_FETCH_PATH))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "statusCode": 400,
            "error": {
                "code": "VALIDATION_ERROR",
                "message": "Invalid URL",
                "details": []
            }
        })))
        .expect(1) // MUST NOT retry
        .mount(&bad_server)
        .await;

    let err = provider(&bad_server.uri())
        .fetch(&linkup_key(), &fetch_req("https://example.com/article"))
        .await
        .unwrap_err();
    assert!(!err.is_retryable());
    assert!(
        matches!(err, Error::Upstream { status: 400, .. }),
        "{err:?}"
    );
    assert!(!err.to_string().contains("linkup-test-key"));
    bad_server.verify().await;

    // 500 is retryable: default policy makes 3 attempts total.
    let flaky_server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(LINKUP_FETCH_PATH))
        .respond_with(ResponseTemplate::new(500).set_body_json(json!({
            "statusCode": 500,
            "error": {
                "code": "INTERNAL_ERROR",
                "message": "Internal server error",
                "details": []
            }
        })))
        .expect(3)
        .mount(&flaky_server)
        .await;

    let err = provider(&flaky_server.uri())
        .fetch(&linkup_key(), &fetch_req("https://example.com/article"))
        .await
        .unwrap_err();
    assert!(err.is_retryable());
    assert!(
        matches!(err, Error::Upstream { status: 500, .. }),
        "{err:?}"
    );
    let rendered = err.to_string();
    assert!(
        !rendered.contains("linkup-test-key"),
        "error must never leak the API key: {rendered}"
    );
    flaky_server.verify().await;
}
