//! SearXNG e2e over Streamable HTTP: `/searxng` exposes only `web_search`,
//! works WITHOUT an Authorization header (keyless), forwards an optional
//! Bearer token upstream when supplied, and validates params before any
//! upstream call.

#![cfg(all(feature = "http", feature = "searxng"))]

use crate::common;

use std::sync::Arc;

use rmcp::model::CallToolRequestParams;
use serde_json::json;
use web_search_mcp::context::AppContext;
use wiremock::matchers::{header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const SEARXNG_SEARCH_PATH: &str = "/search";

fn call(name: &'static str, args: serde_json::Value) -> CallToolRequestParams {
    CallToolRequestParams::new(name).with_arguments(args.as_object().unwrap().clone())
}

fn sample_searxng_response() -> serde_json::Value {
    json!({
        "query": "rust async",
        "results": [
            {
                "title": "Asynchronous Programming in Rust",
                "url": "https://rust-lang.github.io/async-book/",
                "content": "Learn async Rust from the official book.",
                "engine": "google",
                "publishedDate": "2026-01-01T00:00:00"
            },
            {
                "title": "Tokio",
                "url": "https://tokio.rs/",
                "content": "An asynchronous runtime for Rust.",
                "engine": "bing"
            }
        ]
    })
}

fn searxng_ctx(searxng_base_url: &str) -> Arc<AppContext> {
    // Idempotent across tests in the same process; Err on repeat is fine.
    let _ = web_search_mcp::tls::install();
    let mut cfg = common::test_config(searxng_base_url);
    cfg.searxng_base_url = searxng_base_url.to_string();
    cfg.searxng_search_qps = 10_000;
    AppContext::new(cfg).expect("build AppContext")
}

#[tokio::test]
async fn searxng_endpoint_lists_only_web_search_and_works_without_auth() {
    let upstream = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(SEARXNG_SEARCH_PATH))
        .and(query_param("q", "rust async"))
        .and(query_param("format", "json"))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_searxng_response()))
        .expect(1)
        .mount(&upstream)
        .await;

    let ctx = searxng_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;
    // No Authorization header at all: keyless client.
    let client = common::mcp_client(&format!("http://{addr}/searxng"), None).await;

    let tools = client.list_tools(None).await.unwrap();
    let names: Vec<&str> = tools.tools.iter().map(|t| t.name.as_ref()).collect();
    assert_eq!(
        names,
        vec!["web_search"],
        "SearXNG endpoint exposes only web_search"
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
    assert_eq!(results.len(), 1, "count truncates locally");
    assert_eq!(results[0]["title"], "Asynchronous Programming in Rust");
    assert_eq!(results[0]["site_name"], "google");
    assert_eq!(results[0]["content"], "");

    let requests = upstream.received_requests().await.unwrap();
    assert_eq!(requests.len(), 1);
    assert!(
        requests[0].headers.get("authorization").is_none(),
        "keyless request must not send Authorization upstream"
    );

    client.cancel().await.unwrap();
    server.abort();
}

#[tokio::test]
async fn searxng_invalid_params_are_protocol_errors_with_zero_upstream_calls() {
    let upstream = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&upstream)
        .await;

    let ctx = searxng_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;
    let client = common::mcp_client(&format!("http://{addr}/searxng"), None).await;

    for args in [
        json!({"query": "x", "count": 51}),
        json!({"query": "x", "count": 0}),
        json!({"query": ""}),
        json!({"query": "   "}),
        json!({"query": "x", "offset": 100}),
        json!({"query": "x", "search_lang": "e"}),
        json!({"query": "x", "safesearch": "bogus"}),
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
async fn searxng_optional_bearer_token_is_forwarded_upstream() {
    let upstream = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(SEARXNG_SEARCH_PATH))
        .and(header("authorization", "Bearer searxng-proxy-key"))
        .and(query_param("q", "rust async"))
        .and(query_param("format", "json"))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_searxng_response()))
        .expect(1)
        .mount(&upstream)
        .await;

    let ctx = searxng_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;
    let client =
        common::mcp_client(&format!("http://{addr}/searxng"), Some("searxng-proxy-key")).await;

    let result = client
        .call_tool(call("web_search", json!({"query": "rust async"})))
        .await
        .unwrap();
    assert_ne!(result.is_error, Some(true));
    let s = result.structured_content.expect("structured content");
    assert_eq!(s["results"].as_array().unwrap().len(), 2);

    let requests = upstream.received_requests().await.unwrap();
    assert_eq!(
        requests[0]
            .headers
            .get("authorization")
            .unwrap()
            .to_str()
            .unwrap(),
        "Bearer searxng-proxy-key"
    );

    client.cancel().await.unwrap();
    server.abort();
}

#[tokio::test]
async fn searxng_cache_shares_anonymous_bucket() {
    let upstream = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(SEARXNG_SEARCH_PATH))
        .and(query_param("q", "rust async"))
        .and(query_param("format", "json"))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_searxng_response()))
        .expect(1) // second identical call served from cache
        .mount(&upstream)
        .await;

    let mut cfg = common::test_config(&upstream.uri());
    cfg.searxng_base_url = upstream.uri();
    cfg.searxng_search_qps = 10_000;
    cfg.cache.enabled = true;
    let _ = web_search_mcp::tls::install();
    let ctx = AppContext::new(cfg).expect("build AppContext");
    let (addr, server) = common::spawn_http_server(ctx).await;
    let client = common::mcp_client(&format!("http://{addr}/searxng"), None).await;

    for _ in 0..2 {
        let result = client
            .call_tool(call(
                "web_search",
                json!({"query": "rust async", "use_cache": true}),
            ))
            .await
            .unwrap();
        assert_ne!(result.is_error, Some(true));
        let s = result.structured_content.expect("structured content");
        assert_eq!(s["results"].as_array().unwrap().len(), 2);
    }

    upstream.verify().await;
    let requests = upstream.received_requests().await.unwrap();
    assert_eq!(requests.len(), 1, "second call must hit the cache");

    client.cancel().await.unwrap();
    server.abort();
}

#[tokio::test]
async fn searxng_upstream_error_is_tool_error() {
    let upstream = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(SEARXNG_SEARCH_PATH))
        .respond_with(
            ResponseTemplate::new(403)
                .set_body_string("<html>403 Forbidden: json format disabled</html>"),
        )
        .expect(1) // 403 never retried
        .mount(&upstream)
        .await;

    let ctx = searxng_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;
    let client = common::mcp_client(&format!("http://{addr}/searxng"), None).await;

    let result = client
        .call_tool(call("web_search", json!({"query": "x"})))
        .await
        .unwrap();
    assert_eq!(result.is_error, Some(true));
    assert!(
        format!("{:?}", result.content).contains("403"),
        "{:?}",
        result.content
    );

    client.cancel().await.unwrap();
    server.abort();
}
