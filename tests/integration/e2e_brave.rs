//! Brave e2e over Streamable HTTP: `/brave` endpoint exposes only `web_search`,
//! forwards Bearer header -> `X-Subscription-Token` upstream.
//! Implementer removes `#[ignore]` when Brave tools + routes are wired.

use crate::common;

use std::sync::Arc;

use rmcp::model::CallToolRequestParams;
use serde_json::json;
use web_search_mcp::context::AppContext;
use wiremock::matchers::{header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn call(name: &'static str, args: serde_json::Value) -> CallToolRequestParams {
    CallToolRequestParams::new(name).with_arguments(args.as_object().unwrap().clone())
}

fn brave_ctx(brave_base_url: &str) -> Arc<AppContext> {
    // Idempotent across tests in the same process; Err on repeat is fine.
    let _ = web_search_mcp::tls::install();
    let mut cfg = common::test_config(brave_base_url);
    cfg.brave_base_url = brave_base_url.to_string();
    cfg.brave_search_qps = 10_000;
    AppContext::new(cfg).expect("build AppContext")
}

#[tokio::test]
async fn brave_endpoint_lists_only_web_search_and_passes_key() {
    let upstream = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(common::BRAVE_SEARCH_PATH))
        .and(header("x-subscription-token", "brave-user-key"))
        .and(query_param("q", "rust async"))
        .respond_with(ResponseTemplate::new(200).set_body_json(common::sample_brave_response()))
        .expect(1)
        .mount(&upstream)
        .await;

    let ctx = brave_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;
    let client = common::mcp_client(&format!("http://{addr}/brave"), Some("brave-user-key")).await;

    let tools = client.list_tools(None).await.unwrap();
    let names: Vec<&str> = tools.tools.iter().map(|t| t.name.as_ref()).collect();
    assert_eq!(
        names,
        vec!["web_search"],
        "Brave endpoint exposes only web_search"
    );

    let result = client
        .call_tool(call(
            "web_search",
            json!({"query": "rust async", "count": 5}),
        ))
        .await
        .unwrap();
    assert_ne!(result.is_error, Some(true));
    let s = result.structured_content.expect("structured content");
    assert_eq!(s["results"][0]["title"], "Asynchronous programming in Rust");

    client.cancel().await.unwrap();
    server.abort();
}

#[tokio::test]
async fn brave_missing_key_is_protocol_error_and_bad_count_rejected() {
    let upstream = MockServer::start().await;
    let ctx = brave_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;

    let no_key = common::mcp_client(&format!("http://{addr}/brave"), None).await;
    assert!(
        no_key
            .call_tool(call("web_search", json!({"query": "x"})))
            .await
            .is_err()
    );
    no_key.cancel().await.unwrap();

    let with_key =
        common::mcp_client(&format!("http://{addr}/brave"), Some("brave-user-key")).await;
    assert!(
        with_key
            .call_tool(call("web_search", json!({"query": "x", "count": 21})))
            .await
            .is_err(),
        "count 21 exceeds Brave max (20)"
    );
    with_key.cancel().await.unwrap();
    server.abort();
}

#[tokio::test]
async fn brave_upstream_error_is_tool_error() {
    let upstream = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(common::BRAVE_SEARCH_PATH))
        .respond_with(ResponseTemplate::new(402).set_body_json(json!({
            "type": "ErrorResponse",
            "error": {"id": "1", "status": 402, "code": "CREDIT_EXHAUSTED", "detail": "Insufficient credits"}
        })))
        .expect(1) // never retried
        .mount(&upstream)
        .await;

    let ctx = brave_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;
    let client = common::mcp_client(&format!("http://{addr}/brave"), Some("brave-user-key")).await;

    let result = client
        .call_tool(call("web_search", json!({"query": "x"})))
        .await
        .unwrap();
    assert_eq!(result.is_error, Some(true));
    assert!(
        format!("{:?}", result.content).contains("402"),
        "{:?}",
        result.content
    );

    client.cancel().await.unwrap();
    server.abort();
}
