//! Bocha e2e over Streamable HTTP: `/bocha` exposes only `web_search`,
//! forwards the client Bearer key upstream, validates locally, and maps errors.

#![cfg(all(feature = "http", feature = "bocha"))]

use crate::common;

use std::sync::Arc;

use rmcp::model::CallToolRequestParams;
use serde_json::json;
use web_search_mcp::context::AppContext;
use wiremock::matchers::{body_partial_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const BOCHA_SEARCH_PATH: &str = "/v1/web-search";

fn call(name: &'static str, args: serde_json::Value) -> CallToolRequestParams {
    CallToolRequestParams::new(name).with_arguments(args.as_object().unwrap().clone())
}

fn bocha_ctx(bocha_base_url: &str) -> Arc<AppContext> {
    // Idempotent across tests in the same process; Err on repeat is fine.
    let _ = web_search_mcp::tls::install();
    let mut cfg = common::test_config(bocha_base_url);
    cfg.bocha_base_url = bocha_base_url.to_string();
    cfg.bocha_search_qps = 10_000;
    AppContext::new(cfg).expect("build AppContext")
}

fn sample_bocha_response() -> serde_json::Value {
    json!({
        "code": 200,
        "log_id": "d71841ad20095f61",
        "msg": null,
        "data": {
            "_type": "SearchResponse",
            "queryContext": {"originalQuery": "rust async"},
            "webPages": {
                "webSearchUrl": "https://bochaai.com/search?q=rust",
                "totalEstimatedMatches": 1,
                "someResultsRemoved": false,
                "value": [{
                    "id": null,
                    "name": "Asynchronous programming in Rust",
                    "url": "https://rust-lang.github.io/async-book/",
                    "displayUrl": "https://rust-lang.github.io/async-book/",
                    "snippet": "Learn async Rust from the official book.",
                    "summary": "Futures, tasks and executors explained in depth.",
                    "siteName": "Rust Async Book",
                    "siteIcon": "https://rust-lang.github.io/favicon.png",
                    "datePublished": "2026-12-26T08:00:00+08:00"
                }]
            }
        }
    })
}

#[tokio::test]
async fn bocha_endpoint_lists_only_web_search_and_passes_key() {
    let upstream = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(BOCHA_SEARCH_PATH))
        .and(header("authorization", "Bearer bocha-user-key"))
        .and(body_partial_json(json!({
            "query": "rust async",
            "count": 5,
            "summary": true
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_bocha_response()))
        .expect(1)
        .mount(&upstream)
        .await;

    let ctx = bocha_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;
    let client = common::mcp_client(&format!("http://{addr}/bocha"), Some("bocha-user-key")).await;

    let tools = client.list_tools(None).await.unwrap();
    let names: Vec<&str> = tools.tools.iter().map(|t| t.name.as_ref()).collect();
    assert_eq!(
        names,
        vec!["web_search"],
        "Bocha endpoint exposes only web_search"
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
    assert_eq!(
        s["results"][0]["summary"],
        "Futures, tasks and executors explained in depth."
    );
    assert_eq!(s["results"][0]["site_name"], "Rust Async Book");
    assert_eq!(s["results"][0]["content"], "");

    client.cancel().await.unwrap();
    server.abort();
}

#[tokio::test]
async fn bocha_missing_key_is_protocol_error_and_bad_count_rejected() {
    let upstream = MockServer::start().await;
    let ctx = bocha_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;

    let no_key = common::mcp_client(&format!("http://{addr}/bocha"), None).await;
    assert!(
        no_key
            .call_tool(call("web_search", json!({"query": "x"})))
            .await
            .is_err()
    );
    no_key.cancel().await.unwrap();

    let with_key =
        common::mcp_client(&format!("http://{addr}/bocha"), Some("bocha-user-key")).await;
    assert!(
        with_key
            .call_tool(call("web_search", json!({"query": "x", "count": 51})))
            .await
            .is_err(),
        "count 51 exceeds Bocha max (50)"
    );
    assert!(
        with_key
            .call_tool(call("web_search", json!({"query": "x", "freshness": "pd"})))
            .await
            .is_err(),
        "freshness pd is not a Bocha value"
    );
    with_key.cancel().await.unwrap();
    server.abort();
}

#[tokio::test]
async fn bocha_upstream_error_is_tool_error() {
    let upstream = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(BOCHA_SEARCH_PATH))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({
            "code": "401",
            "message": "Invalid API KEY",
            "log_id": "c66aac17eab1bb7e"
        })))
        .expect(1) // never retried
        .mount(&upstream)
        .await;

    let ctx = bocha_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;
    let client = common::mcp_client(&format!("http://{addr}/bocha"), Some("bocha-user-key")).await;

    let result = client
        .call_tool(call("web_search", json!({"query": "x"})))
        .await
        .unwrap();
    assert_eq!(result.is_error, Some(true));
    let rendered = format!("{:?}", result.content);
    assert!(rendered.contains("401"), "{rendered}");
    assert!(!rendered.contains("bocha-user-key"), "{rendered}");

    client.cancel().await.unwrap();
    server.abort();
}
