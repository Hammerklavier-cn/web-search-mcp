//! Upstream client retry/timeout policy (M1 foundation task).
//! Remove the `#[ignore]` attributes when `UpstreamClient` is implemented.

use crate::common;

use std::time::{Duration, Instant};

use serde_json::{Value, json};
use web_search_mcp::credentials::ApiKey;
use web_search_mcp::error::Error;
use web_search_mcp::upstream::{UpstreamClient, UpstreamConfig};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn client(cfg: UpstreamConfig) -> UpstreamClient {
    let _ = web_search_mcp::tls::install();
    UpstreamClient::new(&cfg).unwrap()
}

async fn post(client: &UpstreamClient, url: &str) -> Result<Value, Error> {
    client
        .post_json(url, &ApiKey::new("sk-test"), &json!({"query": "x"}))
        .await
}

#[tokio::test]
async fn retries_429_then_succeeds() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(common::SEARCH_PATH))
        .respond_with(ResponseTemplate::new(429))
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(common::SEARCH_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"ok": true})))
        .expect(1)
        .mount(&server)
        .await;

    let resp = post(
        &client(UpstreamConfig::default()),
        &format!("{}{}", server.uri(), common::SEARCH_PATH),
    )
    .await
    .unwrap();
    assert_eq!(resp["ok"], true);
}

#[tokio::test]
async fn does_not_retry_400() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(common::SEARCH_PATH))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "error": {"message": "bad request", "type": "invalid_request_error", "param": null, "code": "invalid_request_error"}
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = post(
        &client(UpstreamConfig::default()),
        &format!("{}{}", server.uri(), common::SEARCH_PATH),
    )
    .await
    .unwrap_err();
    match err {
        Error::Upstream { status, .. } => assert_eq!(status, 400),
        other => panic!("unexpected: {other:?}"),
    }
}

#[tokio::test]
async fn exhausts_retries_on_500() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(common::SEARCH_PATH))
        .respond_with(ResponseTemplate::new(500))
        .expect(3) // 1 attempt + 2 retries (default)
        .mount(&server)
        .await;

    let err = post(
        &client(UpstreamConfig::default()),
        &format!("{}{}", server.uri(), common::SEARCH_PATH),
    )
    .await
    .unwrap_err();
    assert!(matches!(err, Error::Upstream { status: 500, .. }));
}

#[tokio::test]
async fn honors_retry_after_header() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(common::SEARCH_PATH))
        .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "1"))
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(common::SEARCH_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(&server)
        .await;

    let start = Instant::now();
    post(
        &client(UpstreamConfig::default()),
        &format!("{}{}", server.uri(), common::SEARCH_PATH),
    )
    .await
    .unwrap();
    assert!(
        start.elapsed() >= Duration::from_secs(1),
        "Retry-After must be honored"
    );
}

#[tokio::test]
async fn timeout_maps_to_timeout_error() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(common::SEARCH_PATH))
        .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(5)))
        .expect(2) // 1 attempt + 1 retry
        .mount(&server)
        .await;

    let cfg = UpstreamConfig {
        request_timeout: Duration::from_millis(300),
        max_retries: 1,
        ..UpstreamConfig::default()
    };
    let err = post(
        &client(cfg),
        &format!("{}{}", server.uri(), common::SEARCH_PATH),
    )
    .await
    .unwrap_err();
    assert!(matches!(err, Error::Timeout), "unexpected: {err:?}");
}

#[tokio::test]
async fn policy_disables_429_and_quota_503_retries_only() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/rate429"))
        .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "60"))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/quota503"))
        .respond_with(ResponseTemplate::new(503).set_body_string("QPM Limit Exceeded"))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/err500"))
        .respond_with(ResponseTemplate::new(500))
        .expect(3)
        .mount(&server)
        .await;

    let c = client(UpstreamConfig::default());
    let start = Instant::now();
    let err429 = c
        .post_json_headers_policy::<_, Value>(
            &format!("{}/rate429", server.uri()),
            &[],
            &json!({"q": "x"}),
            false,
        )
        .await
        .unwrap_err();
    assert!(!err429.is_retryable());
    assert!(
        start.elapsed() < Duration::from_secs(5),
        "Retry-After must not be slept on non-retried 429"
    );

    let err503 = c
        .post_json_headers_policy::<_, Value>(
            &format!("{}/quota503", server.uri()),
            &[],
            &json!({}),
            false,
        )
        .await
        .unwrap_err();
    assert!(!err503.is_retryable());

    let err500 = c
        .post_json_headers_policy::<_, Value>(
            &format!("{}/err500", server.uri()),
            &[],
            &json!({}),
            false,
        )
        .await
        .unwrap_err();
    assert!(
        err500.is_retryable(),
        "non-quota 500 still retryable by policy"
    );
}
