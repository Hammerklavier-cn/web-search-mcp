#![cfg(all(feature = "http", feature = "staan"))]

//! Staan e2e over Streamable HTTP: `/staan` exposes only `web_search`,
//! forwards the client's `Authorization: Bearer` header upstream, validates
//! parameters locally (protocol error `-32602` with zero upstream calls), and
//! surfaces upstream failures as tool errors.

use crate::common;

use std::sync::Arc;

use rmcp::model::CallToolRequestParams;
use serde_json::json;
use web_search_mcp::context::AppContext;
use wiremock::matchers::{body_partial_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const SEARCH_PATH: &str = "/v2/search/web";

fn call(name: &'static str, args: serde_json::Value) -> CallToolRequestParams {
    CallToolRequestParams::new(name).with_arguments(args.as_object().unwrap().clone())
}

fn staan_ctx(staan_base_url: &str) -> Arc<AppContext> {
    // Idempotent across tests in the same process; Err on repeat is fine.
    let _ = web_search_mcp::tls::install();
    let mut cfg = common::test_config(staan_base_url);
    cfg.staan_base_url = staan_base_url.to_string();
    cfg.staan_search_qps = 10_000;
    AppContext::new(cfg).expect("build AppContext")
}

fn sample_staan_response() -> serde_json::Value {
    json!({
        "search_id": "search-1",
        "query": {"q": "rust async"},
        "web": {
            "results": [
                {
                    "title": "Asynchronous Programming in Rust",
                    "url": "https://rust-lang.github.io/async-book/",
                    "snippet": "Learn async Rust from the official book.",
                    "hostname": "rust-lang.github.io",
                    "favicon_url": "https://rust-lang.github.io/favicon.png"
                },
                {
                    "title": "Tokio",
                    "url": "https://tokio.rs/",
                    "snippet": "An asynchronous runtime for Rust.",
                    "hostname": "",
                    "favicon_url": ""
                }
            ]
        }
    })
}

fn assert_invalid_params(err: rmcp::service::ServiceError) {
    match err {
        rmcp::service::ServiceError::McpError(e) => {
            assert_eq!(e.code, rmcp::model::ErrorCode::INVALID_PARAMS, "{e:?}");
            assert_eq!(e.code.0, -32602);
        }
        other => panic!("expected MCP protocol error -32602, got {other:?}"),
    }
}

#[tokio::test]
async fn staan_endpoint_lists_only_web_search_and_maps_results() {
    let upstream = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH_PATH))
        .and(header("authorization", "Bearer staan-user-key"))
        .and(body_partial_json(json!({
            "q": "rust async",
            "market": "en-us"
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_staan_response()))
        .expect(1)
        .mount(&upstream)
        .await;

    let ctx = staan_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;
    let client = common::mcp_client(&format!("http://{addr}/staan"), Some("staan-user-key")).await;

    let tools = client.list_tools(None).await.unwrap();
    let names: Vec<&str> = tools.tools.iter().map(|t| t.name.as_ref()).collect();
    assert_eq!(
        names,
        vec!["web_search"],
        "Staan endpoint exposes only web_search"
    );

    let result = client
        .call_tool(call("web_search", json!({"query": "rust async"})))
        .await
        .unwrap();
    assert_ne!(result.is_error, Some(true));
    let s = result.structured_content.expect("structured content");
    let results = s["results"].as_array().expect("results array");
    assert_eq!(results.len(), 2);
    assert_eq!(results[0]["title"], "Asynchronous Programming in Rust");
    assert_eq!(results[0]["url"], "https://rust-lang.github.io/async-book/");
    assert_eq!(
        results[0]["snippet"],
        "Learn async Rust from the official book."
    );
    assert_eq!(
        results[0]["summary"],
        "Learn async Rust from the official book."
    );
    assert_eq!(results[0]["content"], "");
    assert_eq!(results[0]["site_name"], "rust-lang.github.io");
    assert_eq!(
        results[0]["site_icon"],
        "https://rust-lang.github.io/favicon.png"
    );
    assert!(results[0]["date"].is_null());
    assert!(results[0]["rerank_score"].is_null());
    assert!(results[0]["authority"].is_null());
    // Empty hostname falls back to the URL host; empty favicon becomes null.
    assert_eq!(results[1]["site_name"], "tokio.rs");
    assert!(results[1]["site_icon"].is_null());

    upstream.verify().await;
    client.cancel().await.unwrap();
    server.abort();
}

#[tokio::test]
async fn staan_missing_bearer_auth_is_protocol_error_with_zero_upstream_calls() {
    let upstream = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&upstream)
        .await;

    let ctx = staan_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;
    let client = common::mcp_client(&format!("http://{addr}/staan"), None).await;

    let err = client
        .call_tool(call("web_search", json!({"query": "x"})))
        .await
        .expect_err("missing key must be a protocol error");
    assert_invalid_params(err);

    let requests = upstream.received_requests().await.unwrap_or_default();
    assert!(
        requests.is_empty(),
        "missing key must fail before any upstream call"
    );

    client.cancel().await.unwrap();
    server.abort();
}

#[tokio::test]
async fn staan_invalid_params_are_protocol_errors_with_zero_upstream_calls() {
    let upstream = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&upstream)
        .await;

    let ctx = staan_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;
    let client = common::mcp_client(&format!("http://{addr}/staan"), Some("staan-user-key")).await;

    for args in [
        json!({"query": ""}),
        json!({"query": "   "}),
        json!({"query": "x".repeat(401)}),
        json!({"query": "x", "count": 0}),
        json!({"query": "x", "count": 11}),
        json!({"query": "x", "offset": 4}),
        json!({"query": "x", "market": "zh-cn"}),
        json!({"query": "x", "safesearch": "bogus"}),
        json!({"query": "x", "include_domains": ["a.com"], "exclude_domains": ["b.com"]}),
        json!({"query": "x", "include_domains": ["Example.com"]}),
        json!({"query": "x", "include_domains": ["https://example.com"]}),
        json!({"query": "x", "include_domains": ["www.example.com"]}),
        json!({"query": "x", "include_domains": vec!["a.com"; 21]}),
    ] {
        let err = client
            .call_tool(call("web_search", args.clone()))
            .await
            .expect_err("invalid params must be a protocol error");
        assert_invalid_params(err);
    }

    let requests = upstream.received_requests().await.unwrap_or_default();
    assert!(
        requests.is_empty(),
        "invalid params must fail before any upstream call"
    );

    client.cancel().await.unwrap();
    server.abort();
}

#[tokio::test]
async fn staan_upstream_500_is_tool_error() {
    let upstream = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH_PATH))
        .respond_with(ResponseTemplate::new(500).set_body_json(json!({
            "error": {"message": "Internal Server Error"}
        })))
        .expect(1)
        .mount(&upstream)
        .await;

    let _ = web_search_mcp::tls::install();
    let mut cfg = common::test_config(&upstream.uri());
    cfg.staan_base_url = upstream.uri();
    cfg.staan_search_qps = 10_000;
    cfg.upstream.max_retries = 0; // no retries: one 500 response is enough
    let ctx = AppContext::new(cfg).expect("build AppContext");

    let (addr, server) = common::spawn_http_server(ctx).await;
    let client = common::mcp_client(&format!("http://{addr}/staan"), Some("staan-user-key")).await;

    let result = client
        .call_tool(call("web_search", json!({"query": "x"})))
        .await
        .unwrap();
    assert_eq!(result.is_error, Some(true));
    let rendered = format!("{:?}", result.content);
    assert!(rendered.contains("500"), "{rendered}");
    assert!(rendered.contains("Internal Server Error"), "{rendered}");

    upstream.verify().await;
    client.cancel().await.unwrap();
    server.abort();
}
