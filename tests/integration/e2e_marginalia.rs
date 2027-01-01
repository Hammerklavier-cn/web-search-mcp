//! Marginalia e2e over Streamable HTTP: `/marginalia` exposes only `web_search`,
//! works WITHOUT an Authorization header (`API-Key: public` upstream), forwards
//! an optional Bearer token as `API-Key` upstream, and validates params before
//! any upstream call.

#![cfg(all(feature = "http", feature = "marginalia"))]

use crate::common;

use std::sync::Arc;

use rmcp::model::CallToolRequestParams;
use serde_json::json;
use web_search_mcp::context::AppContext;
use wiremock::matchers::{header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const MARGINALIA_SEARCH_PATH: &str = "/search";

fn call(name: &'static str, args: serde_json::Value) -> CallToolRequestParams {
    CallToolRequestParams::new(name).with_arguments(args.as_object().unwrap().clone())
}

fn sample_marginalia_response() -> serde_json::Value {
    json!({
        "query": "rust async",
        "license": "CC-BY-NC-SA 4.0",
        "results": [
            {
                "url": "https://rust-lang.github.io/async-book/",
                "title": "Asynchronous Programming in Rust",
                "description": "Learn async Rust from the official book."
            },
            {
                "url": "https://tokio.rs/",
                "title": "Tokio",
                "description": "An asynchronous runtime for Rust."
            }
        ]
    })
}

fn marginalia_ctx(marginalia_base_url: &str) -> Arc<AppContext> {
    // Idempotent across tests in the same process; Err on repeat is fine.
    let _ = web_search_mcp::tls::install();
    let mut cfg = common::test_config(marginalia_base_url);
    cfg.marginalia_base_url = marginalia_base_url.to_string();
    cfg.marginalia_search_qps = 10_000;
    AppContext::new(cfg).expect("build AppContext")
}

#[tokio::test]
async fn marginalia_endpoint_lists_only_web_search_and_works_without_auth() {
    let upstream = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(MARGINALIA_SEARCH_PATH))
        .and(header("api-key", "public"))
        .and(query_param("query", "rust async"))
        .and(query_param("count", "1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_marginalia_response()))
        .expect(1)
        .mount(&upstream)
        .await;

    let ctx = marginalia_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;
    // No Authorization header at all: keyless client.
    let client = common::mcp_client(&format!("http://{addr}/marginalia"), None).await;

    let tools = client.list_tools(None).await.unwrap();
    let names: Vec<&str> = tools.tools.iter().map(|t| t.name.as_ref()).collect();
    assert_eq!(
        names,
        vec!["web_search"],
        "Marginalia endpoint exposes only web_search"
    );

    let result = client
        .call_tool(call(
            "web_search",
            json!({"query": "rust async", "count": 1}),
        ))
        .await
        .unwrap();
    assert_ne!(result.is_error, Some(true));
    let s = result.structured_content.expect("structured content");
    let results = s["results"].as_array().expect("results array");
    assert_eq!(results.len(), 2);
    assert_eq!(results[0]["title"], "Asynchronous Programming in Rust");
    assert_eq!(results[0]["site_name"], "rust-lang.github.io");
    assert_eq!(results[0]["content"], "");

    let requests = upstream.received_requests().await.unwrap();
    assert_eq!(requests.len(), 1);
    let headers = &requests[0].headers;
    assert_eq!(headers.get("api-key").unwrap().to_str().unwrap(), "public");
    assert!(
        headers.get("authorization").is_none(),
        "keyless request must not send Authorization upstream"
    );
    assert!(
        !requests[0].url.to_string().contains("marginalia-anonymous"),
        "local sentinel must not be sent upstream"
    );

    client.cancel().await.unwrap();
    server.abort();
}

#[tokio::test]
async fn marginalia_personal_bearer_is_forwarded_as_api_key_header() {
    let upstream = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(MARGINALIA_SEARCH_PATH))
        .and(header("api-key", "my-personal-key"))
        .and(query_param("query", "rust async"))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_marginalia_response()))
        .expect(1)
        .mount(&upstream)
        .await;

    let ctx = marginalia_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;
    let client = common::mcp_client(
        &format!("http://{addr}/marginalia"),
        Some("my-personal-key"),
    )
    .await;

    let result = client
        .call_tool(call("web_search", json!({"query": "rust async"})))
        .await
        .unwrap();
    assert_ne!(result.is_error, Some(true));
    let s = result.structured_content.expect("structured content");
    assert_eq!(s["results"].as_array().unwrap().len(), 2);

    let requests = upstream.received_requests().await.unwrap();
    assert_eq!(requests.len(), 1);
    let headers = &requests[0].headers;
    assert_eq!(
        headers.get("api-key").unwrap().to_str().unwrap(),
        "my-personal-key"
    );
    assert!(
        headers.get("authorization").is_none(),
        "Bearer token is converted to API-Key upstream"
    );

    client.cancel().await.unwrap();
    server.abort();
}

#[tokio::test]
async fn marginalia_invalid_params_are_protocol_errors_with_zero_upstream_calls() {
    let upstream = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&upstream)
        .await;

    let ctx = marginalia_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;
    let client = common::mcp_client(&format!("http://{addr}/marginalia"), None).await;

    let too_long = "x".repeat(1001);
    for args in [
        json!({"query": "x", "count": 51}),
        json!({"query": "x", "count": 0}),
        json!({"query": ""}),
        json!({"query": "   "}),
        json!({"query": too_long}),
        json!({"query": "x", "offset": 100}),
        json!({"query": "x", "safesearch": "bogus"}),
        json!({"query": "x", "max_per_domain": 0}),
        json!({"query": "x", "max_per_domain": 101}),
    ] {
        assert!(
            client
                .call_tool(call("web_search", args.clone()))
                .await
                .is_err(),
            "expected protocol error for {args}"
        );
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
async fn marginalia_upstream_error_is_tool_error() {
    let upstream = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(MARGINALIA_SEARCH_PATH))
        .respond_with(ResponseTemplate::new(400).set_body_string("Bad Request"))
        .expect(1) // 400 never retried
        .mount(&upstream)
        .await;

    let ctx = marginalia_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;
    let client = common::mcp_client(&format!("http://{addr}/marginalia"), None).await;

    let result = client
        .call_tool(call("web_search", json!({"query": "x"})))
        .await
        .unwrap();
    assert_eq!(result.is_error, Some(true));
    assert!(
        format!("{:?}", result.content).contains("400"),
        "{:?}",
        result.content
    );

    client.cancel().await.unwrap();
    server.abort();
}
