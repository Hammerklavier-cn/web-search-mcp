#![cfg(all(feature = "http", feature = "kagi"))]

use crate::common;

use std::sync::Arc;

use rmcp::model::CallToolRequestParams;
use serde_json::json;
use web_search_mcp::context::AppContext;
use wiremock::matchers::{body_partial_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const SEARCH_PATH: &str = "/api/v1/search";
const EXTRACT_PATH: &str = "/api/v1/extract";

fn call(name: &'static str, args: serde_json::Value) -> CallToolRequestParams {
    CallToolRequestParams::new(name).with_arguments(args.as_object().unwrap().clone())
}

fn kagi_ctx(kagi_base_url: &str) -> Arc<AppContext> {
    // Idempotent across tests in the same process; Err on repeat is fine.
    let _ = web_search_mcp::tls::install();
    let mut cfg = common::test_config(kagi_base_url);
    cfg.kagi_base_url = kagi_base_url.to_string();
    cfg.kagi_search_qps = 10_000;
    cfg.kagi_fetch_qps = 10_000;
    AppContext::new(cfg).expect("build AppContext")
}

fn sample_search_response() -> serde_json::Value {
    json!({
        "meta": {"trace": "abc123", "ms": 314},
        "data": {
            "search": [{
                "url": "https://example.com/article",
                "title": "Example Article",
                "snippet": "Example snippet text",
                "time": "2025-06-01T00:00:00Z",
                "props": {"group_id": "example.com"}
            }]
        }
    })
}

#[tokio::test]
async fn kagi_endpoint_lists_web_search_and_web_fetch_and_passes_key() {
    let upstream = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH_PATH))
        .and(header("authorization", "Bearer kagi-user-key"))
        .and(body_partial_json(
            json!({"query": "rust async", "limit": 5}),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_search_response()))
        .expect(1)
        .mount(&upstream)
        .await;
    Mock::given(method("POST"))
        .and(path(EXTRACT_PATH))
        .and(header("authorization", "Bearer kagi-user-key"))
        .and(body_partial_json(json!({
            "pages": [{"url": "https://example.com/article"}],
            "format": "json"
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "meta": {},
            "data": [{
                "url": "https://example.com/article",
                "markdown": "# Example Article\n\nBody text."
            }]
        })))
        .expect(1)
        .mount(&upstream)
        .await;

    let ctx = kagi_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;
    let client = common::mcp_client(&format!("http://{addr}/kagi"), Some("kagi-user-key")).await;

    let tools = client.list_tools(None).await.unwrap();
    let names: Vec<&str> = tools.tools.iter().map(|t| t.name.as_ref()).collect();
    let mut sorted = names.clone();
    sorted.sort_unstable();
    assert_eq!(
        sorted,
        vec!["web_fetch", "web_search"],
        "Kagi endpoint exposes exactly web_fetch and web_search"
    );
    assert_eq!(names, vec!["web_fetch", "web_search"], "tool router order");
    assert!(!names.contains(&"image_search"));

    let result = client
        .call_tool(call(
            "web_search",
            json!({"query": "rust async", "count": 5}),
        ))
        .await
        .unwrap();
    assert_ne!(result.is_error, Some(true));
    let s = result.structured_content.expect("structured content");
    assert_eq!(s["results"][0]["title"], "Example Article");
    assert_eq!(s["results"][0]["url"], "https://example.com/article");

    let fetched = client
        .call_tool(call(
            "web_fetch",
            json!({"url": "https://example.com/article"}),
        ))
        .await
        .unwrap();
    assert_ne!(fetched.is_error, Some(true));
    let f = fetched.structured_content.expect("structured content");
    assert_eq!(f["title"], "Example Article");
    assert_eq!(f["content"], "# Example Article\n\nBody text.");

    client.cancel().await.unwrap();
    server.abort();
}

#[tokio::test]
async fn kagi_missing_key_is_protocol_error_and_bad_count_rejected() {
    let upstream = MockServer::start().await;
    let ctx = kagi_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;

    let no_key = common::mcp_client(&format!("http://{addr}/kagi"), None).await;
    assert!(
        no_key
            .call_tool(call("web_search", json!({"query": "x"})))
            .await
            .is_err()
    );
    assert!(
        no_key
            .call_tool(call("web_fetch", json!({"url": "https://example.com"})))
            .await
            .is_err()
    );
    no_key.cancel().await.unwrap();

    let with_key = common::mcp_client(&format!("http://{addr}/kagi"), Some("kagi-user-key")).await;
    assert!(
        with_key
            .call_tool(call("web_search", json!({"query": "x", "count": 1025})))
            .await
            .is_err(),
        "count 1025 exceeds Kagi max (1024)"
    );
    assert!(
        with_key
            .call_tool(call("web_fetch", json!({"url": "ftp://example.com"})))
            .await
            .is_err(),
        "non-http URL rejected locally"
    );
    with_key.cancel().await.unwrap();
    server.abort();
}

#[tokio::test]
async fn kagi_upstream_error_is_tool_error() {
    let upstream = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH_PATH))
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({
            "meta": {"trace": "t403"},
            "data": null,
            "error": [{"code": "forbidden", "message": "Forbidden - IP address not authorized"}]
        })))
        .expect(1) // never retried
        .mount(&upstream)
        .await;

    let ctx = kagi_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;
    let client = common::mcp_client(&format!("http://{addr}/kagi"), Some("kagi-user-key")).await;

    let result = client
        .call_tool(call("web_search", json!({"query": "x"})))
        .await
        .unwrap();
    assert_eq!(result.is_error, Some(true));
    let content = format!("{:?}", result.content);
    assert!(content.contains("403"), "{content}");
    assert!(!content.contains("kagi-user-key"), "{content}");

    client.cancel().await.unwrap();
    server.abort();
}
