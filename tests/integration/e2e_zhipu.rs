#![cfg(all(feature = "http", feature = "zhipu"))]

use crate::common;

use std::sync::Arc;

use rmcp::model::CallToolRequestParams;
use serde_json::json;
use web_search_mcp::context::AppContext;
use wiremock::matchers::{body_partial_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const ZHIPU_SEARCH_PATH: &str = "/api/paas/v4/web_search";

fn call(name: &'static str, args: serde_json::Value) -> CallToolRequestParams {
    CallToolRequestParams::new(name).with_arguments(args.as_object().unwrap().clone())
}

fn zhipu_ctx(upstream: &MockServer) -> Arc<AppContext> {
    // Idempotent across tests in the same process; Err on repeat is fine.
    let _ = web_search_mcp::tls::install();
    let mut cfg = common::test_config(&upstream.uri());
    cfg.zhipu_base_url = upstream.uri().clone();
    cfg.zhipu_search_qps = 10_000;
    AppContext::new(cfg).expect("build AppContext")
}

fn sample_zhipu_response() -> serde_json::Value {
    json!({
        "id": "task-1",
        "created": 1748261757,
        "request_id": "req-1",
        "search_intent": [{
            "intent": "SEARCH_ALL",
            "keywords": "rust async",
            "query": "rust async"
        }],
        "search_result": [{
            "title": "Asynchronous programming in Rust",
            "content": "Learn async Rust from the official book.",
            "link": "https://rust-lang.github.io/async-book/",
            "media": "Rust Async Book",
            "icon": "https://rust-lang.github.io/favicon.png",
            "refer": "ref_1",
            "publish_date": "2026-12-26"
        }]
    })
}

#[tokio::test]
async fn zhipu_endpoint_lists_only_web_search_and_passes_key() {
    let upstream = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(ZHIPU_SEARCH_PATH))
        .and(header("authorization", "Bearer zhipu-user-key"))
        .and(body_partial_json(json!({
            "search_query": "rust async",
            "search_engine": "search_pro",
            "search_intent": false,
            "count": 5
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_zhipu_response()))
        .expect(1)
        .mount(&upstream)
        .await;

    let ctx = zhipu_ctx(&upstream);
    let (addr, server) = common::spawn_http_server(ctx).await;
    let client = common::mcp_client(&format!("http://{addr}/zhipu"), Some("zhipu-user-key")).await;

    let tools = client.list_tools(None).await.unwrap();
    let names: Vec<&str> = tools.tools.iter().map(|t| t.name.as_ref()).collect();
    assert_eq!(
        names,
        vec!["web_search"],
        "Zhipu endpoint exposes only web_search"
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
        s["results"][0]["url"],
        "https://rust-lang.github.io/async-book/"
    );
    assert_eq!(s["results"][0]["site_name"], "Rust Async Book");
    assert_eq!(s["results"][0]["date"], "2026-12-26");
    assert_eq!(s["results"][0]["content"], "");

    client.cancel().await.unwrap();
    server.abort();
}

#[tokio::test]
async fn zhipu_missing_key_is_protocol_error_and_bad_params_rejected() {
    let upstream = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&upstream)
        .await;

    let ctx = zhipu_ctx(&upstream);
    let (addr, server) = common::spawn_http_server(ctx).await;

    let no_key = common::mcp_client(&format!("http://{addr}/zhipu"), None).await;
    assert!(
        no_key
            .call_tool(call("web_search", json!({"query": "x"})))
            .await
            .is_err()
    );
    no_key.cancel().await.unwrap();

    let with_key =
        common::mcp_client(&format!("http://{addr}/zhipu"), Some("zhipu-user-key")).await;
    assert!(
        with_key
            .call_tool(call("web_search", json!({"query": "x", "count": 51})))
            .await
            .is_err(),
        "count 51 exceeds Zhipu max (50)"
    );
    assert!(
        with_key
            .call_tool(call(
                "web_search",
                json!({"query": "x", "search_engine": "search_bogus"})
            ))
            .await
            .is_err(),
        "invalid search_engine must be a protocol error"
    );
    assert!(
        with_key
            .call_tool(call(
                "web_search",
                json!({"query": "x", "search_recency_filter": "oneDecade"})
            ))
            .await
            .is_err(),
        "invalid search_recency_filter must be a protocol error"
    );
    with_key.cancel().await.unwrap();
    server.abort();
    upstream.verify().await;
}

#[tokio::test]
async fn zhipu_upstream_error_is_tool_error() {
    let upstream = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(ZHIPU_SEARCH_PATH))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({
            "error": {"code": "1001", "message": "Header 中未收到 Authentication 参数，无法进行身份验证"}
        })))
        .expect(1) // never retried
        .mount(&upstream)
        .await;

    let ctx = zhipu_ctx(&upstream);
    let (addr, server) = common::spawn_http_server(ctx).await;
    let client = common::mcp_client(&format!("http://{addr}/zhipu"), Some("zhipu-user-key")).await;

    let result = client
        .call_tool(call("web_search", json!({"query": "x"})))
        .await
        .unwrap();
    assert_eq!(result.is_error, Some(true));
    assert!(
        format!("{:?}", result.content).contains("401"),
        "{:?}",
        result.content
    );

    client.cancel().await.unwrap();
    server.abort();
    upstream.verify().await;
}
