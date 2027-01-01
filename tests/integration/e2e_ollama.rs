#![cfg(all(feature = "http", feature = "ollama"))]

//! Ollama e2e over Streamable HTTP: `/ollama` exposes `web_search` and
//! `web_fetch`, forwards the client's `Authorization: Bearer` header upstream,
//! validates parameters locally, and maps upstream failures to tool errors.

use crate::common;

use std::sync::Arc;

use rmcp::model::CallToolRequestParams;
use serde_json::{Value, json};
use web_search_mcp::context::AppContext;
use wiremock::matchers::{body_partial_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const SEARCH_PATH: &str = "/api/web_search";
const FETCH_PATH: &str = "/api/web_fetch";

fn call(name: &'static str, args: serde_json::Value) -> CallToolRequestParams {
    CallToolRequestParams::new(name).with_arguments(args.as_object().unwrap().clone())
}

fn ollama_ctx(ollama_base_url: &str) -> Arc<AppContext> {
    // Idempotent across tests in the same process; Err on repeat is fine.
    let _ = web_search_mcp::tls::install();
    let mut cfg = common::test_config(ollama_base_url);
    cfg.ollama_base_url = ollama_base_url.to_string();
    cfg.ollama_search_qps = 10_000;
    cfg.ollama_fetch_qps = 10_000;
    AppContext::new(cfg).expect("build AppContext")
}

fn sample_search_response() -> Value {
    json!({
        "results": [{
            "title": "Asynchronous programming in Rust",
            "url": "https://www.rust-lang.github.io/async-book/",
            "content": "Learn async Rust from the official book."
        }]
    })
}

#[tokio::test]
async fn ollama_endpoint_lists_tools_and_calls_search_and_fetch() {
    let upstream = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH_PATH))
        .and(header("authorization", "Bearer ollama-user-key"))
        .and(body_partial_json(json!({
            "query": "rust async",
            "max_results": 5
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_search_response()))
        .expect(1)
        .mount(&upstream)
        .await;
    Mock::given(method("POST"))
        .and(path(FETCH_PATH))
        .and(header("authorization", "Bearer ollama-user-key"))
        .and(body_partial_json(json!({
            "url": "https://example.com/article"
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "title": "Example article",
            "content": "# Example article\n\nArticle content.",
            "links": ["https://example.com/other"]
        })))
        .expect(1)
        .mount(&upstream)
        .await;

    let ctx = ollama_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;
    let client =
        common::mcp_client(&format!("http://{addr}/ollama"), Some("ollama-user-key")).await;

    let tools = client.list_tools(None).await.unwrap();
    let names: Vec<&str> = tools.tools.iter().map(|t| t.name.as_ref()).collect();
    assert_eq!(
        names.len(),
        2,
        "Ollama endpoint exposes two tools: {names:?}"
    );
    assert!(names.contains(&"web_search"), "{names:?}");
    assert!(names.contains(&"web_fetch"), "{names:?}");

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
    assert_eq!(s["results"][0]["content"], "");
    assert!(s["results"][0]["date"].is_null());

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
async fn ollama_missing_key_and_bad_params_are_protocol_errors() {
    let upstream = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&upstream)
        .await;

    let ctx = ollama_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;

    let no_key = common::mcp_client(&format!("http://{addr}/ollama"), None).await;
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
        common::mcp_client(&format!("http://{addr}/ollama"), Some("ollama-user-key")).await;
    for (name, args) in [
        ("web_search", json!({"query": "x", "count": 11})),
        ("web_search", json!({"query": "x", "count": 0})),
        ("web_search", json!({"query": "   "})),
        ("web_fetch", json!({"url": "not a url"})),
        ("web_fetch", json!({"url": "ftp://example.com"})),
    ] {
        let err = with_key
            .call_tool(call(name, args))
            .await
            .expect_err("invalid params must be a protocol error");
        let rendered = format!("{err:?}");
        assert!(
            rendered.contains("-32602") || rendered.to_lowercase().contains("invalid"),
            "{name} expected invalid params error, got {rendered}"
        );
    }
    with_key.cancel().await.unwrap();

    upstream.verify().await;
    server.abort();
}

#[tokio::test]
async fn ollama_upstream_402_is_tool_error() {
    let upstream = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH_PATH))
        .respond_with(ResponseTemplate::new(402).set_body_json(json!({
            "error": "quota exceeded"
        })))
        .expect(1) // never retried
        .mount(&upstream)
        .await;

    let ctx = ollama_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;
    let client = common::mcp_client(
        &format!("http://{addr}/ollama"),
        Some("super-secret-ollama-key"),
    )
    .await;

    let result = client
        .call_tool(call("web_search", json!({"query": "x"})))
        .await
        .unwrap();
    assert_eq!(result.is_error, Some(true));
    let rendered = format!("{:?}", result.content);
    assert!(rendered.contains("402"), "{rendered}");
    assert!(rendered.contains("quota exceeded"), "{rendered}");
    assert!(
        rendered.contains("Ollama web search quota/credits exhausted"),
        "{rendered}"
    );
    assert!(
        !rendered.contains("super-secret-ollama-key"),
        "error must never leak the API key: {rendered}"
    );

    upstream.verify().await;
    client.cancel().await.unwrap();
    server.abort();
}
