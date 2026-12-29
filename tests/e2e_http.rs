//! End-to-end over Streamable HTTP: rmcp client → axum/rmcp server → wiremock
//! upstream (M1 server task).
//! Remove the `#[ignore]` attributes when tools + HTTP transport are implemented.

mod common;

use rmcp::model::CallToolRequestParams;
use serde_json::json;
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn call(name: &'static str, args: serde_json::Value) -> CallToolRequestParams {
    CallToolRequestParams::new(name).with_arguments(args.as_object().unwrap().clone())
}

#[tokio::test]
#[ignore = "M1 server task: tools + HTTP transport"]
async fn list_tools_and_web_search() {
    let upstream = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(common::SEARCH_PATH))
        .and(header("authorization", "Bearer sk-test"))
        .respond_with(ResponseTemplate::new(200).set_body_json(common::sample_search_response()))
        .expect(1)
        .mount(&upstream)
        .await;

    let ctx = common::test_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;
    let client = common::mcp_client(&format!("http://{addr}/deepseek"), Some("sk-test")).await;

    let tools = client.list_tools(None).await.unwrap();
    let names: Vec<_> = tools.tools.iter().map(|t| t.name.as_ref()).collect();
    assert!(names.contains(&"web_search"), "{names:?}");
    assert!(names.contains(&"image_search"), "{names:?}");
    assert!(names.contains(&"web_fetch"), "{names:?}");

    let result = client
        .call_tool(call(
            "web_search",
            json!({"query": "DeepSeek V4", "count": 5}),
        ))
        .await
        .unwrap();
    assert_ne!(result.is_error, Some(true));
    let structured = result.structured_content.expect("structured content");
    assert_eq!(structured["results"][0]["title"], "DeepSeek V4 模型发布");

    client.cancel().await.unwrap();
    server.abort();
}

#[tokio::test]
#[ignore = "M1 server task: tools + HTTP transport"]
async fn missing_key_is_rejected() {
    let upstream = MockServer::start().await;
    let ctx = common::test_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;
    let client = common::mcp_client(&format!("http://{addr}/deepseek"), None).await;

    let result = client
        .call_tool(call("web_search", json!({"query": "x"})))
        .await;
    assert!(result.is_err(), "missing key must be a protocol error");

    client.cancel().await.unwrap();
    server.abort();
}

#[tokio::test]
#[ignore = "M1 server task: tools + HTTP transport"]
async fn web_fetch_roundtrip() {
    let upstream = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(common::FETCH_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(common::sample_fetch_response()))
        .expect(1)
        .mount(&upstream)
        .await;

    let ctx = common::test_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;
    let client = common::mcp_client(&format!("http://{addr}/deepseek"), Some("sk-test")).await;

    let result = client
        .call_tool(call("web_fetch", json!({"url": "https://example.com/"})))
        .await
        .unwrap();
    let structured = result.structured_content.expect("structured content");
    assert_eq!(structured["title"], "Example article");

    client.cancel().await.unwrap();
    server.abort();
}

#[tokio::test]
#[ignore = "M1 server task: tools + HTTP transport"]
async fn image_search_roundtrip() {
    let upstream = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(common::SEARCH_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(common::sample_image_response()))
        .expect(1)
        .mount(&upstream)
        .await;

    let ctx = common::test_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;
    let client = common::mcp_client(&format!("http://{addr}/deepseek"), Some("sk-test")).await;

    let result = client
        .call_tool(call(
            "image_search",
            json!({"mode": "text_to_image", "query": "poster"}),
        ))
        .await
        .unwrap();
    let structured = result.structured_content.expect("structured content");
    assert_eq!(
        structured["results"][0]["image"]["image_alt"],
        "DeepSeek V4 发布海报"
    );

    client.cancel().await.unwrap();
    server.abort();
}

#[tokio::test]
#[ignore = "M1 server task: tools + HTTP transport"]
async fn upstream_failure_is_tool_error() {
    let upstream = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(common::SEARCH_PATH))
        .respond_with(ResponseTemplate::new(402).set_body_json(json!({
            "error": {"message": "Insufficient Balance", "type": "unknown_error", "param": null, "code": "invalid_request_error"}
        })))
        .expect(1) // 402 is NOT retryable
        .mount(&upstream)
        .await;

    let ctx = common::test_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;
    let client = common::mcp_client(&format!("http://{addr}/deepseek"), Some("sk-test")).await;

    let result = client
        .call_tool(call("web_search", json!({"query": "x"})))
        .await
        .unwrap();
    assert_eq!(result.is_error, Some(true));
    let text = format!("{:?}", result.content);
    assert!(text.contains("402"), "{text}");

    client.cancel().await.unwrap();
    server.abort();
}
