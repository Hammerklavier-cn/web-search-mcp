#![cfg(all(feature = "http", feature = "linkup"))]
//! Linkup e2e over Streamable HTTP: `/linkup` endpoint exposes `web_search`
//! and `web_fetch`, forwards the client's Bearer key to Linkup's Bearer auth,
//! maps results to the unified shape, and reports errors safely.

use crate::common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use rmcp::model::CallToolRequestParams;
use serde_json::json;
use web_search_mcp::context::AppContext;
use wiremock::matchers::{body_partial_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const LINKUP_SEARCH_PATH: &str = "/v1/search";
const LINKUP_FETCH_PATH: &str = "/v1/fetch";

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
async fn linkup_endpoint_lists_search_and_fetch_and_returns_unified_results() {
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
    Mock::given(method("POST"))
        .and(path(LINKUP_FETCH_PATH))
        .and(header("authorization", "Bearer linkup-user-key"))
        .and(body_partial_json(json!({
            "url": "https://example.com/article",
            "renderJs": true,
            "mode": "pro"
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "markdown": "# Example article\n\nCleaned body.",
            "favicon": "https://example.com/favicon.ico"
        })))
        .expect(1)
        .mount(&upstream)
        .await;

    let ctx = linkup_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;
    let client =
        common::mcp_client(&format!("http://{addr}/linkup"), Some("linkup-user-key")).await;

    let tools = client.list_tools(None).await.unwrap();
    let mut names: Vec<&str> = tools.tools.iter().map(|t| t.name.as_ref()).collect();
    names.sort();
    assert_eq!(
        names,
        vec!["web_fetch", "web_search"],
        "Linkup endpoint exposes web_search and web_fetch"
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

    let fetched = client
        .call_tool(call(
            "web_fetch",
            json!({
                "url": "https://example.com/article",
                "render_js": true,
                "mode": "pro"
            }),
        ))
        .await
        .unwrap();
    assert_ne!(fetched.is_error, Some(true));
    let f = fetched
        .structured_content
        .expect("structured fetch content");
    assert_eq!(f["title"], "", "upstream does not return a title");
    assert_eq!(f["content"], "# Example article\n\nCleaned body.");

    upstream.verify().await;
    client.cancel().await.unwrap();
    server.abort();
}

#[tokio::test]
async fn linkup_missing_key_and_invalid_params_are_protocol_errors() {
    let upstream = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200))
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
    assert!(
        no_key
            .call_tool(call("web_fetch", json!({"url": "https://example.com"})))
            .await
            .is_err(),
        "missing key must be a protocol error"
    );
    no_key.cancel().await.unwrap();

    let with_key =
        common::mcp_client(&format!("http://{addr}/linkup"), Some("linkup-user-key")).await;
    for (name, bad_args) in [
        ("web_search", json!({"query": "x", "count": 21})),
        ("web_search", json!({"query": "x", "depth": "bogus"})),
        (
            "web_search",
            json!({"query": "x", "from_date": "2026/01/01"}),
        ),
        ("web_search", json!({"query": "   "})),
        (
            "web_search",
            json!({"query": "x", "include_domains": vec!["example.com"; 101]}),
        ),
        ("web_fetch", json!({"url": "not a url"})),
        ("web_fetch", json!({"url": "ftp://example.com/file"})),
        (
            "web_fetch",
            json!({"url": "https://example.com", "mode": "turbo"}),
        ),
    ] {
        let err = with_key
            .call_tool(call(name, bad_args))
            .await
            .expect_err("invalid args must be a protocol error");
        let rendered = format!("{err:?}");
        assert!(
            rendered.contains("-32602") || rendered.to_lowercase().contains("invalid"),
            "{name} expected invalid params error, got {rendered}"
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

#[tokio::test]
async fn linkup_fetch_cache_fingerprint_includes_options() {
    let upstream = MockServer::start().await;
    let url = "https://example.com/article";
    Mock::given(method("POST"))
        .and(path(LINKUP_FETCH_PATH))
        .and(body_partial_json(json!({
            "url": url,
            "renderJs": false,
            "mode": "standard"
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "markdown": "standard markdown",
            "favicon": ""
        })))
        .expect(1)
        .mount(&upstream)
        .await;
    Mock::given(method("POST"))
        .and(path(LINKUP_FETCH_PATH))
        .and(body_partial_json(json!({
            "url": url,
            "renderJs": false,
            "mode": "pro"
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "markdown": "pro markdown",
            "favicon": ""
        })))
        .expect(1)
        .mount(&upstream)
        .await;

    let mut cfg = common::test_config(&upstream.uri());
    cfg.linkup_base_url = upstream.uri();
    cfg.linkup_search_qps = 10_000;
    cfg.linkup_fetch_qps = 10_000;
    cfg.cache.enabled = true;
    let ctx = AppContext::new(cfg).expect("build AppContext");
    let (addr, server) = common::spawn_http_server(ctx).await;
    let client =
        common::mcp_client(&format!("http://{addr}/linkup"), Some("linkup-user-key")).await;

    let first = client
        .call_tool(call("web_fetch", json!({"url": url})))
        .await
        .unwrap();
    assert_eq!(
        first.structured_content.expect("structured")["content"],
        "standard markdown"
    );
    // Same options -> cache hit, upstream not called again.
    let second = client
        .call_tool(call("web_fetch", json!({"url": url})))
        .await
        .unwrap();
    assert_eq!(
        second.structured_content.expect("structured")["content"],
        "standard markdown"
    );
    // Different mode -> distinct cache fingerprint, fresh upstream call.
    let pro = client
        .call_tool(call("web_fetch", json!({"url": url, "mode": "pro"})))
        .await
        .unwrap();
    assert_eq!(
        pro.structured_content.expect("structured")["content"],
        "pro markdown"
    );

    upstream.verify().await;
    client.cancel().await.unwrap();
    server.abort();
}

#[tokio::test]
async fn linkup_fetch_uses_dedicated_fetch_limiter_bucket() {
    let upstream = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(LINKUP_FETCH_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "markdown": "body",
            "favicon": ""
        })))
        .expect(2)
        .mount(&upstream)
        .await;
    Mock::given(method("POST"))
        .and(path(LINKUP_SEARCH_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_response()))
        .expect(1)
        .mount(&upstream)
        .await;

    let mut cfg = common::test_config(&upstream.uri());
    cfg.linkup_base_url = upstream.uri();
    cfg.linkup_search_qps = 10_000;
    cfg.linkup_fetch_qps = 1; // burst = 1: second immediate fetch waits ~1s
    let ctx = AppContext::new(cfg).expect("build AppContext");
    let (addr, server) = common::spawn_http_server(ctx).await;
    let client =
        common::mcp_client(&format!("http://{addr}/linkup"), Some("linkup-user-key")).await;

    // Consume the fetch bucket token.
    let first = client
        .call_tool(call("web_fetch", json!({"url": "https://example.com/a"})))
        .await
        .unwrap();
    assert_ne!(first.is_error, Some(true));

    // Search uses its own bucket, so it must not drain/refill the fetch bucket.
    let search = client
        .call_tool(call("web_search", json!({"query": "x"})))
        .await
        .unwrap();
    assert_ne!(search.is_error, Some(true));

    // The next fetch must wait for the fetch bucket refill.
    let started = Instant::now();
    let second = client
        .call_tool(call("web_fetch", json!({"url": "https://example.com/b"})))
        .await
        .unwrap();
    assert_ne!(second.is_error, Some(true));
    assert!(
        started.elapsed() >= Duration::from_millis(400),
        "fetch limiter did not delay the second fetch: {:?}",
        started.elapsed()
    );

    upstream.verify().await;
    client.cancel().await.unwrap();
    server.abort();
}
