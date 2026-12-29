//! DeepSeek fetch adapter (M1 provider task).
//! Remove the `#[ignore]` attributes when the adapter is implemented.

mod common;

use web_search_mcp::error::Error;
use web_search_mcp::provider::deepseek::DeepSeekProvider;
use web_search_mcp::provider::{FetchProvider, FetchRequest};
use web_search_mcp::upstream::{UpstreamClient, UpstreamConfig};
use wiremock::matchers::{body_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn provider(base_url: &str) -> DeepSeekProvider {
    let _ = web_search_mcp::tls::install();
    DeepSeekProvider::new(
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

#[tokio::test]
#[ignore = "M1 provider task: DeepSeek fetch"]
async fn roundtrip() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(common::FETCH_PATH))
        .and(header("authorization", "Bearer sk-test"))
        .and(body_json(
            serde_json::json!({"url": "https://example.com/"}),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(common::sample_fetch_response()))
        .expect(1)
        .mount(&server)
        .await;

    let resp = provider(&server.uri())
        .fetch(&common::test_key(), &req("https://example.com/"))
        .await
        .unwrap();
    assert_eq!(resp.title, "Example article");
    assert!(resp.content.starts_with("# Example article"));
}

#[tokio::test]
#[ignore = "M1 provider task: DeepSeek fetch"]
async fn invalid_url_never_hits_upstream() {
    let server = MockServer::start().await;
    let err = provider(&server.uri())
        .fetch(&common::test_key(), &req("https://user:pw@example.com"))
        .await
        .unwrap_err();
    assert!(matches!(err, Error::InvalidParam(_)), "unexpected: {err:?}");
}

#[tokio::test]
#[ignore = "M1 provider task: DeepSeek fetch"]
async fn upstream_404_maps_to_error() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(common::FETCH_PATH))
        .respond_with(ResponseTemplate::new(404).set_body_json(serde_json::json!({
            "error": {"message": "failed to fetch URL", "type": "not_found_error", "param": null, "code": "not_found_error"}
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = provider(&server.uri())
        .fetch(&common::test_key(), &req("https://example.com/gone"))
        .await
        .unwrap_err();
    assert!(
        matches!(err, Error::Upstream { status: 404, .. }),
        "unexpected: {err:?}"
    );
}
