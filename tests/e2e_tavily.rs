#![cfg(all(feature = "http", feature = "tavily"))]

//! Tavily e2e over Streamable HTTP: `/tavily` exposes `web_search` and
//! `web_fetch`, forwards the client's `Authorization: Bearer` header upstream,
//! validates parameters locally, and never leaks the key in error messages.

mod common;

use std::sync::Arc;

use rmcp::model::CallToolRequestParams;
use serde_json::{Value, json};
use web_search_mcp::context::AppContext;
use wiremock::matchers::{body_partial_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const SEARCH_PATH: &str = "/search";
const EXTRACT_PATH: &str = "/extract";

fn call(name: &'static str, args: serde_json::Value) -> CallToolRequestParams {
    CallToolRequestParams::new(name).with_arguments(args.as_object().unwrap().clone())
}

fn tavily_ctx(tavily_base_url: &str) -> Arc<AppContext> {
    // Idempotent across tests in the same process; Err on repeat is fine.
    let _ = web_search_mcp::tls::install();
    let mut cfg = common::test_config(tavily_base_url);
    cfg.tavily_base_url = tavily_base_url.to_string();
    cfg.tavily_search_qps = 10_000;
    cfg.tavily_fetch_qps = 10_000;
    AppContext::new(cfg).expect("build AppContext")
}

fn sample_search_response() -> Value {
    json!({
        "query": "rust async",
        "results": [{
            "title": "Asynchronous programming in Rust",
            "url": "https://rust-lang.github.io/async-book/",
            "content": "Learn async Rust from the official book.",
            "score": 0.91,
            "favicon": "https://rust-lang.github.io/favicon.png"
        }],
        "response_time": 0.3
    })
}

#[tokio::test]
async fn tavily_endpoint_lists_tools_and_calls_search_and_fetch() {
    let upstream = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH_PATH))
        .and(header("authorization", "Bearer tavily-user-key"))
        .and(body_partial_json(json!({
            "query": "rust async",
            "max_results": 5
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_search_response()))
        .expect(1)
        .mount(&upstream)
        .await;
    Mock::given(method("POST"))
        .and(path(EXTRACT_PATH))
        .and(header("authorization", "Bearer tavily-user-key"))
        .and(body_partial_json(json!({
            "urls": ["https://example.com/article"],
            "extract_depth": "basic",
            "format": "markdown"
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "results": [{
                "url": "https://example.com/article",
                "title": "Example article",
                "raw_content": "# Example article\n\nArticle content."
            }],
            "failed_results": []
        })))
        .expect(1)
        .mount(&upstream)
        .await;

    let ctx = tavily_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;
    let client =
        common::mcp_client(&format!("http://{addr}/tavily"), Some("tavily-user-key")).await;

    let tools = client.list_tools(None).await.unwrap();
    let names: Vec<&str> = tools.tools.iter().map(|t| t.name.as_ref()).collect();
    assert_eq!(
        names.len(),
        2,
        "Tavily endpoint exposes two tools: {names:?}"
    );
    assert!(names.contains(&"web_search"), "{names:?}");
    assert!(names.contains(&"web_fetch"), "{names:?}");
    assert!(!names.contains(&"image_search"), "{names:?}");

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
    assert_eq!(s["results"][0]["site_name"], "rust-lang.github.io");
    assert_eq!(
        s["results"][0]["site_icon"],
        "https://rust-lang.github.io/favicon.png"
    );
    assert!(s["results"][0]["rerank_score"].is_null());

    let fetched = client
        .call_tool(call(
            "web_fetch",
            json!({"url": "https://example.com/article"}),
        ))
        .await
        .unwrap();
    assert_ne!(fetched.is_error, Some(true));
    let f = fetched
        .structured_content
        .expect("structured fetch content");
    assert_eq!(f["title"], "Example article");
    assert_eq!(f["content"], "# Example article\n\nArticle content.");

    upstream.verify().await;
    client.cancel().await.unwrap();
    server.abort();
}

#[tokio::test]
async fn tavily_missing_key_and_bad_params_are_protocol_errors() {
    let upstream = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&upstream)
        .await;

    let ctx = tavily_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;

    let no_key = common::mcp_client(&format!("http://{addr}/tavily"), None).await;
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

    let with_key =
        common::mcp_client(&format!("http://{addr}/tavily"), Some("tavily-user-key")).await;
    for (name, args) in [
        ("web_search", json!({"query": "x", "count": 21})),
        ("web_search", json!({"query": "x", "count": 0})),
        ("web_search", json!({"query": "   "})),
        ("web_search", json!({"query": "x", "search_depth": "deep"})),
        ("web_search", json!({"query": "x", "topic": "sports"})),
        ("web_search", json!({"query": "x", "time_range": "decade"})),
        ("web_fetch", json!({"url": "not a url"})),
    ] {
        assert!(
            with_key.call_tool(call(name, args)).await.is_err(),
            "{name} invalid params must be a protocol error"
        );
    }
    with_key.cancel().await.unwrap();

    upstream.verify().await;
    server.abort();
}

#[tokio::test]
async fn tavily_upstream_401_is_tool_error_without_key_leak() {
    let upstream = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH_PATH))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({
            "detail": {"error": "Unauthorized: missing or invalid API key."}
        })))
        .expect(1) // never retried
        .mount(&upstream)
        .await;

    let ctx = tavily_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;
    let client = common::mcp_client(
        &format!("http://{addr}/tavily"),
        Some("super-secret-tavily-key"),
    )
    .await;

    let result = client
        .call_tool(call("web_search", json!({"query": "x"})))
        .await
        .unwrap();
    assert_eq!(result.is_error, Some(true));
    let rendered = format!("{:?}", result.content);
    assert!(rendered.contains("401"), "{rendered}");
    assert!(rendered.contains("Unauthorized"), "{rendered}");
    assert!(
        !rendered.contains("super-secret-tavily-key"),
        "error must never leak the API key: {rendered}"
    );

    upstream.verify().await;
    client.cancel().await.unwrap();
    server.abort();
}

#[tokio::test]
async fn tavily_failed_extract_is_tool_error() {
    let upstream = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(EXTRACT_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "results": [],
            "failed_results": [{
                "url": "https://example.com/missing",
                "error": "Failed to retrieve content"
            }]
        })))
        .expect(1)
        .mount(&upstream)
        .await;

    let ctx = tavily_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;
    let client =
        common::mcp_client(&format!("http://{addr}/tavily"), Some("tavily-user-key")).await;

    let result = client
        .call_tool(call(
            "web_fetch",
            json!({"url": "https://example.com/missing"}),
        ))
        .await
        .unwrap();
    assert_eq!(result.is_error, Some(true));
    let rendered = format!("{:?}", result.content);
    assert!(
        rendered.contains("Failed to retrieve content"),
        "{rendered}"
    );

    upstream.verify().await;
    client.cancel().await.unwrap();
    server.abort();
}
