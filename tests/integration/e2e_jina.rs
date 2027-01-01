#![cfg(all(feature = "http", feature = "jina"))]
//! Jina e2e over Streamable HTTP: `/jina` exposes `web_search` + `web_fetch`,
//! forwards the Bearer key to both Jina Search and Jina Reader.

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

fn jina_ctx(base_url: &str) -> Arc<AppContext> {
    // Idempotent across tests in the same process; Err on repeat is fine.
    let _ = web_search_mcp::tls::install();
    let mut cfg = common::test_config(base_url);
    cfg.jina_base_url = base_url.to_string();
    cfg.jina_search_base_url = base_url.to_string();
    cfg.jina_search_qps = 10_000;
    cfg.jina_fetch_qps = 10_000;
    AppContext::new(cfg).expect("build AppContext")
}

#[tokio::test]
async fn jina_endpoint_lists_both_tools_and_runs_both() {
    let upstream = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/rust%20async"))
        .and(query_param("num", "5"))
        .and(header("authorization", "Bearer jina-user-key"))
        .and(header("x-respond-with", "no-content"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "code": 200,
            "status": 20000,
            "data": [{
                "title": "Asynchronous programming in Rust",
                "description": "Learn async Rust.",
                "url": "https://rust-lang.github.io/async-book/",
                "content": ""
            }]
        })))
        .expect(1)
        .mount(&upstream)
        .await;
    Mock::given(method("GET"))
        .and(path("/https://example.com/page"))
        .and(header("authorization", "Bearer jina-user-key"))
        .and(header("accept", "application/json"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "code": 200,
            "status": 20000,
            "data": {
                "title": "Example page",
                "content": "# Example\n\nBody."
            }
        })))
        .expect(1)
        .mount(&upstream)
        .await;

    let ctx = jina_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;
    let client = common::mcp_client(&format!("http://{addr}/jina"), Some("jina-user-key")).await;

    let tools = client.list_tools(None).await.unwrap();
    let mut names: Vec<&str> = tools.tools.iter().map(|t| t.name.as_ref()).collect();
    names.sort_unstable();
    assert_eq!(names, vec!["web_fetch", "web_search"]);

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
    assert_eq!(
        s["results"][0]["url"],
        "https://rust-lang.github.io/async-book/"
    );
    assert_eq!(s["results"][0]["content"], "");

    let result = client
        .call_tool(call(
            "web_fetch",
            json!({"url": "https://example.com/page"}),
        ))
        .await
        .unwrap();
    assert_ne!(result.is_error, Some(true));
    let s = result.structured_content.expect("structured content");
    assert_eq!(s["title"], "Example page");
    assert_eq!(s["content"], "# Example\n\nBody.");

    client.cancel().await.unwrap();
    server.abort();
}

#[tokio::test]
async fn jina_missing_key_is_protocol_error() {
    let upstream = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&upstream)
        .await;

    let ctx = jina_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;
    let server_handle = server;
    let client = common::mcp_client(&format!("http://{addr}/jina"), None).await;

    assert!(
        client
            .call_tool(call("web_search", json!({"query": "x"})))
            .await
            .is_err(),
        "missing key must be a protocol error"
    );
    assert!(
        client
            .call_tool(call("web_fetch", json!({"url": "https://example.com/"})))
            .await
            .is_err(),
        "missing key must be a protocol error"
    );

    client.cancel().await.unwrap();
    server_handle.abort();
    upstream.verify().await;
}

#[tokio::test]
async fn jina_invalid_params_are_protocol_errors_with_zero_http() {
    let upstream = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&upstream)
        .await;

    let ctx = jina_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;
    let client = common::mcp_client(&format!("http://{addr}/jina"), Some("jina-user-key")).await;

    for url in ["ftp://example.com/file", "https://user:pw@example.com/"] {
        let result = client
            .call_tool(call("web_fetch", json!({"url": url})))
            .await;
        assert!(
            result.is_err(),
            "invalid URL {url} must be a protocol error"
        );
    }
    assert!(
        client
            .call_tool(call("web_search", json!({"query": "x", "count": 21})))
            .await
            .is_err(),
        "count 21 exceeds Jina max (20)"
    );
    assert!(
        client
            .call_tool(call("web_search", json!({"query": "   "})))
            .await
            .is_err(),
        "blank query must be a protocol error"
    );

    client.cancel().await.unwrap();
    server.abort();
    upstream.verify().await;
}

#[tokio::test]
async fn jina_upstream_error_is_tool_error() {
    let upstream = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/https://example.com/gone"))
        .respond_with(ResponseTemplate::new(402).set_body_json(json!({
            "data": null,
            "code": 402,
            "name": "InsufficientCreditsError",
            "status": 40201,
            "message": "Insufficient credits"
        })))
        .expect(1) // 402 is not retried
        .mount(&upstream)
        .await;

    let ctx = jina_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;
    let client = common::mcp_client(&format!("http://{addr}/jina"), Some("jina-user-key")).await;

    let result = client
        .call_tool(call(
            "web_fetch",
            json!({"url": "https://example.com/gone"}),
        ))
        .await
        .unwrap();
    assert_eq!(result.is_error, Some(true));
    let text = format!("{:?}", result.content);
    assert!(text.contains("402"), "{text}");
    assert!(text.contains("Insufficient credits"), "{text}");

    client.cancel().await.unwrap();
    server.abort();
}
