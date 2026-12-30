#![cfg(all(feature = "http", feature = "linkup"))]
//! Linkup e2e over Streamable HTTP: `/linkup` endpoint exposes only
//! `web_search`, forwards the client's Bearer key to Linkup's Bearer auth,
//! maps results to the unified shape, and reports errors safely.

mod common;

use std::sync::Arc;

use rmcp::model::CallToolRequestParams;
use serde_json::json;
use web_search_mcp::context::AppContext;
use wiremock::matchers::{body_partial_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const LINKUP_SEARCH_PATH: &str = "/v1/search";

fn call(name: &'static str, args: serde_json::Value) -> CallToolRequestParams {
    CallToolRequestParams::new(name).with_arguments(args.as_object().unwrap().clone())
}

fn linkup_ctx(linkup_base_url: &str) -> Arc<AppContext> {
    // Idempotent across tests in the same process; Err on repeat is fine.
    let _ = web_search_mcp::tls::install();
    let mut cfg = common::test_config(linkup_base_url);
    cfg.linkup_base_url = linkup_base_url.to_string();
    cfg.linkup_search_qps = 10_000;
    cfg.linkup_fetch_qps = 10_000;
    AppContext::new(cfg).expect("build AppContext")
}

fn sample_response() -> serde_json::Value {
    json!({
        "results": [
            {
                "type": "text",
                "name": "Asynchronous programming in Rust",
                "url": "https://rust-lang.github.io/async-book/",
                "content": "Learn async Rust from the official book.",
                "favicon": "https://rust-lang.github.io/favicon.png",
                "publishedAt": "2026-12-26"
            },
            {
                "type": "image",
                "name": "Diagram",
                "url": "https://example.com/diagram.png"
            }
        ]
    })
}

#[tokio::test]
async fn linkup_endpoint_lists_only_web_search_and_returns_unified_results() {
    let upstream = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(LINKUP_SEARCH_PATH))
        .and(header("authorization", "Bearer linkup-user-key"))
        .and(body_partial_json(json!({
            "q": "rust async",
            "depth": "standard",
            "outputType": "searchResults",
            "maxResults": 5,
            "includeImages": false
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_response()))
        .expect(1)
        .mount(&upstream)
        .await;

    let ctx = linkup_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;
    let client =
        common::mcp_client(&format!("http://{addr}/linkup"), Some("linkup-user-key")).await;

    let tools = client.list_tools(None).await.unwrap();
    let names: Vec<&str> = tools.tools.iter().map(|t| t.name.as_ref()).collect();
    assert_eq!(
        names,
        vec!["web_search"],
        "Linkup endpoint exposes only web_search"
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
        s["results"][0]["summary"],
        "Learn async Rust from the official book."
    );
    assert_eq!(s["results"][0]["content"], "");
    assert_eq!(s["results"][0]["site_name"], "rust-lang.github.io");
    assert_eq!(
        s["results"][0]["site_icon"],
        "https://rust-lang.github.io/favicon.png"
    );
    assert_eq!(s["results"][0]["date"], "2026-12-26");
    assert_eq!(s["results"].as_array().unwrap().len(), 1);

    client.cancel().await.unwrap();
    server.abort();
}

#[tokio::test]
async fn linkup_missing_key_and_invalid_params_are_protocol_errors() {
    let upstream = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(LINKUP_SEARCH_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_response()))
        .expect(0)
        .mount(&upstream)
        .await;

    let ctx = linkup_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;

    let no_key = common::mcp_client(&format!("http://{addr}/linkup"), None).await;
    assert!(
        no_key
            .call_tool(call("web_search", json!({"query": "x"})))
            .await
            .is_err(),
        "missing key must be a protocol error"
    );
    no_key.cancel().await.unwrap();

    let with_key =
        common::mcp_client(&format!("http://{addr}/linkup"), Some("linkup-user-key")).await;
    for bad_args in [
        json!({"query": "x", "count": 21}),
        json!({"query": "x", "depth": "bogus"}),
        json!({"query": "x", "from_date": "2026/01/01"}),
        json!({"query": "   "}),
        json!({"query": "x", "include_domains": vec!["example.com"; 101]}),
    ] {
        assert!(
            with_key
                .call_tool(call("web_search", bad_args))
                .await
                .is_err(),
            "invalid args must be a protocol error"
        );
    }
    with_key.cancel().await.unwrap();
    server.abort();

    // Local validation and missing credentials must not reach upstream.
    upstream.verify().await;
}

#[tokio::test]
async fn linkup_upstream_401_is_tool_error_without_key_leak() {
    let upstream = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(LINKUP_SEARCH_PATH))
        .and(header("authorization", "Bearer linkup-secret-key"))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({
            "statusCode": 401,
            "error": {
                "code": "UNAUTHORIZED",
                "message": "Invalid API key",
                "details": []
            }
        })))
        .expect(1) // never retried
        .mount(&upstream)
        .await;

    let ctx = linkup_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;
    let client =
        common::mcp_client(&format!("http://{addr}/linkup"), Some("linkup-secret-key")).await;

    let result = client
        .call_tool(call("web_search", json!({"query": "x"})))
        .await
        .unwrap();
    assert_eq!(result.is_error, Some(true));
    let debug = format!("{result:?}");
    assert!(debug.contains("401"), "{debug}");
    assert!(debug.contains("Invalid API key"), "{debug}");
    assert!(
        !debug.contains("linkup-secret-key"),
        "API key must never leak into tool errors: {debug}"
    );

    client.cancel().await.unwrap();
    server.abort();
}
