//! DeepSeek text search adapter (M1 provider task).
//! Remove the `#[ignore]` attributes when the adapter is implemented.

mod common;

use web_search_mcp::error::Error;
use web_search_mcp::provider::deepseek::DeepSeekProvider;
use web_search_mcp::provider::{SearchProvider, SearchRequest};
use web_search_mcp::upstream::{UpstreamClient, UpstreamConfig};
use wiremock::matchers::{body_partial_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn provider(base_url: &str) -> DeepSeekProvider {
    let _ = web_search_mcp::tls::install();
    DeepSeekProvider::new(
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
    }
}

#[tokio::test]
#[ignore = "M1 provider task: DeepSeek text search"]
async fn roundtrip_maps_request_and_response() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(common::SEARCH_PATH))
        .and(header("authorization", "Bearer sk-test"))
        .and(body_partial_json(serde_json::json!({
            "query": "DeepSeek V4 模型 发布", "count": 5, "need_content": true
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(common::sample_search_response()))
        .expect(1)
        .mount(&server)
        .await;

    let mut r = req("DeepSeek V4 模型 发布");
    r.count = Some(5);
    r.need_content = true;
    let resp = provider(&server.uri())
        .search(&common::test_key(), &r)
        .await
        .unwrap();

    assert_eq!(resp.results.len(), 1);
    let hit = &resp.results[0];
    assert_eq!(hit.title, "DeepSeek V4 模型发布");
    assert_eq!(hit.url, "https://example.com/deepseek-v4");
    assert_eq!(hit.rerank_score, Some(2.4));
    assert_eq!(hit.authority, Some(3));
    assert_eq!(hit.site_name.as_deref(), Some("Example News"));
    assert!(hit.content.contains("DeepSeek V4"));
}

#[tokio::test]
#[ignore = "M1 provider task: DeepSeek text search"]
async fn empty_results_are_ok() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(common::SEARCH_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "type": "text", "results": []
        })))
        .expect(1)
        .mount(&server)
        .await;

    let resp = provider(&server.uri())
        .search(&common::test_key(), &req("nothing"))
        .await
        .unwrap();
    assert!(resp.results.is_empty());
}

#[tokio::test]
#[ignore = "M1 provider task: DeepSeek text search"]
async fn invalid_query_never_hits_upstream() {
    let server = MockServer::start().await; // no mocks: any request would 404
    let err = provider(&server.uri())
        .search(&common::test_key(), &req("   "))
        .await
        .unwrap_err();
    assert!(matches!(err, Error::InvalidParam(_)), "unexpected: {err:?}");
}

#[tokio::test]
#[ignore = "M1 provider task: DeepSeek text search"]
async fn upstream_400_maps_to_error_without_retry() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(common::SEARCH_PATH))
        .respond_with(ResponseTemplate::new(400).set_body_json(serde_json::json!({
            "error": {"message": "'count' must be between 1 and 50", "type": "invalid_request_error", "param": null, "code": "invalid_request_error"}
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = provider(&server.uri())
        .search(&common::test_key(), &req("x"))
        .await
        .unwrap_err();
    match err {
        Error::Upstream { status, code, .. } => {
            assert_eq!(status, 400);
            assert_eq!(code.as_deref(), Some("invalid_request_error"));
        }
        other => panic!("unexpected: {other:?}"),
    }
}

#[tokio::test]
#[ignore = "M1 provider task: DeepSeek text search"]
async fn optional_fields_forwarded() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(common::SEARCH_PATH))
        .and(body_partial_json(serde_json::json!({
            "ori_question": "原始问题", "localization": "1.2.3.4"
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"results": []})))
        .expect(1)
        .mount(&server)
        .await;

    let mut r = req("query");
    r.ori_question = Some("原始问题".into());
    r.localization = Some("1.2.3.4".into());
    provider(&server.uri())
        .search(&common::test_key(), &r)
        .await
        .unwrap();
}
