#![cfg(all(feature = "http", feature = "youcom"))]
//! You.com e2e over Streamable HTTP: `/youcom` endpoint exposes only
//! `web_search`, forwards Bearer header -> `X-API-Key` on a GET upstream.

use crate::common;

use std::sync::Arc;

use rmcp::model::CallToolRequestParams;
use serde_json::json;
use web_search_mcp::context::AppContext;
use wiremock::matchers::{header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const YOUCOM_PATH: &str = "/v1/search";

fn call(name: &'static str, args: serde_json::Value) -> CallToolRequestParams {
    CallToolRequestParams::new(name).with_arguments(args.as_object().unwrap().clone())
}

fn youcom_ctx(base_url: &str) -> Arc<AppContext> {
    // Idempotent across tests in the same process; Err on repeat is fine.
    let _ = web_search_mcp::tls::install();
    let mut cfg = common::test_config(base_url);
    cfg.youcom_base_url = base_url.to_string();
    cfg.youcom_search_qps = 10_000;
    AppContext::new(cfg).expect("build AppContext")
}

fn sample_response() -> serde_json::Value {
    json!({
        "results": {
            "web": [{
                "url": "https://rust-lang.github.io/async-book/",
                "title": "Asynchronous programming in Rust",
                "description": "Learn async Rust from the official book.",
                "snippets": ["Futures, tasks, executors and async/await explained."],
                "page_age": "2026-12-26T08:00:00",
                "favicon_url": "https://rust-lang.github.io/favicon.png"
            }]
        },
        "metadata": {"search_uuid": "abc", "query": "rust async", "latency": 0.2}
    })
}

#[tokio::test]
async fn youcom_endpoint_lists_only_web_search_and_passes_key() {
    let upstream = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(YOUCOM_PATH))
        .and(header("x-api-key", "youcom-user-key"))
        .and(query_param("query", "rust async"))
        .and(query_param("count", "5"))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_response()))
        .expect(1)
        .mount(&upstream)
        .await;

    let ctx = youcom_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;
    let client =
        common::mcp_client(&format!("http://{addr}/youcom"), Some("youcom-user-key")).await;

    let tools = client.list_tools(None).await.unwrap();
    let names: Vec<&str> = tools.tools.iter().map(|t| t.name.as_ref()).collect();
    assert_eq!(
        names,
        vec!["web_search"],
        "You.com endpoint exposes only web_search"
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
    assert_eq!(
        s["results"][0]["snippet"],
        "Learn async Rust from the official book."
    );
    assert!(
        s["results"][0]["summary"]
            .as_str()
            .unwrap()
            .contains("Futures, tasks, executors")
    );
    assert_eq!(
        s["results"][0]["site_icon"],
        "https://rust-lang.github.io/favicon.png"
    );

    client.cancel().await.unwrap();
    server.abort();
}

#[tokio::test]
async fn youcom_missing_key_is_protocol_error_and_bad_count_rejected() {
    let upstream = MockServer::start().await;
    let ctx = youcom_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;

    let no_key = common::mcp_client(&format!("http://{addr}/youcom"), None).await;
    assert!(
        no_key
            .call_tool(call("web_search", json!({"query": "x"})))
            .await
            .is_err()
    );
    no_key.cancel().await.unwrap();

    let with_key =
        common::mcp_client(&format!("http://{addr}/youcom"), Some("youcom-user-key")).await;
    assert!(
        with_key
            .call_tool(call("web_search", json!({"query": "x", "count": 101})))
            .await
            .is_err(),
        "count 101 exceeds You.com max (100)"
    );
    with_key.cancel().await.unwrap();
    server.abort();
}

#[tokio::test]
async fn youcom_upstream_error_is_tool_error_without_key_leak() {
    let upstream = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(YOUCOM_PATH))
        .respond_with(ResponseTemplate::new(402).set_body_json(json!({
            "error": "insufficient_credits",
            "message": "Insufficient credits",
            "upgrade_url": "https://you.com/pricing"
        })))
        .expect(1) // never retried
        .mount(&upstream)
        .await;

    let ctx = youcom_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;
    let client =
        common::mcp_client(&format!("http://{addr}/youcom"), Some("youcom-user-key")).await;

    let result = client
        .call_tool(call("web_search", json!({"query": "x"})))
        .await
        .unwrap();
    assert_eq!(result.is_error, Some(true));
    let body = format!("{:?}", result.content);
    assert!(body.contains("402"), "{body}");
    assert!(!body.contains("youcom-user-key"), "{body}");

    client.cancel().await.unwrap();
    server.abort();
}
