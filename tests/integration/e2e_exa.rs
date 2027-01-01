#![cfg(all(feature = "http", feature = "exa"))]

//! Exa e2e over Streamable HTTP: `/exa` exposes `web_search` + `web_fetch`,
//! converts the client `Authorization: Bearer` key to upstream `x-api-key`,
//! validates params locally and surfaces upstream errors as tool errors.

use crate::common;

use std::sync::Arc;

use rmcp::model::CallToolRequestParams;
use serde_json::json;
use web_search_mcp::context::AppContext;
use wiremock::matchers::{body_partial_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn call(name: &'static str, args: serde_json::Value) -> CallToolRequestParams {
    CallToolRequestParams::new(name).with_arguments(args.as_object().unwrap().clone())
}

fn exa_ctx(exa_base_url: &str) -> Arc<AppContext> {
    // Idempotent across tests in the same process; Err on repeat is fine.
    let _ = web_search_mcp::tls::install();
    let mut cfg = common::test_config(exa_base_url);
    cfg.exa_base_url = exa_base_url.to_string();
    cfg.exa_search_qps = 10_000;
    cfg.exa_fetch_qps = 10_000;
    AppContext::new(cfg).expect("build AppContext")
}

#[tokio::test]
async fn exa_endpoint_lists_tools_converts_bearer_and_maps_results() {
    let upstream = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/search"))
        .and(header("x-api-key", "exa-user-key"))
        .and(body_partial_json(json!({
            "query": "rust async",
            "numResults": 5,
            "contents": {"highlights": true}
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "requestId": "req-1",
            "results": [{
                "title": "Asynchronous programming in Rust",
                "url": "https://rust-lang.github.io/async-book/",
                "publishedDate": "2026-12-26T00:00:00.000Z",
                "author": "Rust Async Book",
                "favicon": "https://rust-lang.github.io/favicon.png",
                "highlights": ["Highlight one", "Highlight two"],
                "summary": "Summary text",
                "text": "Full text"
            }]
        })))
        .expect(1)
        .mount(&upstream)
        .await;
    Mock::given(method("POST"))
        .and(path("/contents"))
        .and(header("x-api-key", "exa-user-key"))
        .and(body_partial_json(json!({
            "urls": ["https://example.com/a"],
            "text": {"maxCharacters": 100_000}
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "requestId": "req-2",
            "results": [{
                "title": "Example page",
                "url": "https://example.com/a",
                "text": "# Example\n\nPage body"
            }]
        })))
        .expect(1)
        .mount(&upstream)
        .await;

    let ctx = exa_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;
    let client = common::mcp_client(&format!("http://{addr}/exa"), Some("exa-user-key")).await;

    let tools = client.list_tools(None).await.unwrap();
    let mut names: Vec<&str> = tools.tools.iter().map(|t| t.name.as_ref()).collect();
    names.sort_unstable();
    assert_eq!(
        names,
        vec!["web_fetch", "web_search"],
        "Exa endpoint exposes web_search and web_fetch only"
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
    assert_eq!(s["results"][0]["snippet"], "Highlight one\nHighlight two");
    assert_eq!(s["results"][0]["summary"], "Summary text");
    assert_eq!(s["results"][0]["content"], "");
    assert_eq!(s["results"][0]["site_name"], "Rust Async Book");
    assert_eq!(
        s["results"][0]["site_icon"],
        "https://rust-lang.github.io/favicon.png"
    );
    assert_eq!(s["results"][0]["date"], "2026-12-26T00:00:00.000Z");
    assert!(s["results"][0]["rerank_score"].is_null());

    let fetched = client
        .call_tool(call("web_fetch", json!({"url": "https://example.com/a"})))
        .await
        .unwrap();
    assert_ne!(fetched.is_error, Some(true));
    let f = fetched.structured_content.expect("structured content");
    assert_eq!(f["title"], "Example page");
    assert_eq!(f["content"], "# Example\n\nPage body");

    // Client Bearer was converted to x-api-key; no Authorization header upstream.
    let requests = upstream.received_requests().await.unwrap();
    assert_eq!(requests.len(), 2);
    for request in &requests {
        assert_eq!(
            request
                .headers
                .get("x-api-key")
                .and_then(|v| v.to_str().ok()),
            Some("exa-user-key")
        );
        assert!(request.headers.get("authorization").is_none());
    }

    client.cancel().await.unwrap();
    server.abort();
}

#[tokio::test]
async fn exa_missing_key_and_invalid_params_are_protocol_errors() {
    let upstream = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&upstream)
        .await;
    let ctx = exa_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;

    let no_key = common::mcp_client(&format!("http://{addr}/exa"), None).await;
    assert!(
        no_key
            .call_tool(call("web_search", json!({"query": "x"})))
            .await
            .is_err(),
        "missing Bearer key must be a protocol error"
    );
    assert!(
        no_key
            .call_tool(call("web_fetch", json!({"url": "https://example.com/"})))
            .await
            .is_err(),
        "missing Bearer key must be a protocol error"
    );
    no_key.cancel().await.unwrap();

    let with_key = common::mcp_client(&format!("http://{addr}/exa"), Some("exa-user-key")).await;
    assert!(
        with_key
            .call_tool(call("web_search", json!({"query": "x", "count": 101})))
            .await
            .is_err(),
        "count 101 exceeds Exa max (100)"
    );
    assert!(
        with_key
            .call_tool(call(
                "web_search",
                json!({"query": "x", "search_type": "bogus"})
            ))
            .await
            .is_err(),
        "unknown search_type must be rejected locally"
    );
    assert!(
        with_key
            .call_tool(call("web_fetch", json!({"url": "ftp://example.com/"})))
            .await
            .is_err(),
        "non-http URL must be a protocol error"
    );
    with_key.cancel().await.unwrap();
    server.abort();
    upstream.verify().await;
}

#[tokio::test]
async fn exa_upstream_error_is_tool_error_without_key_leak() {
    let upstream = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/search"))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({
            "requestId": "req-401",
            "error": "Invalid API key",
            "tag": "INVALID_API_KEY"
        })))
        .expect(1) // never retried
        .mount(&upstream)
        .await;

    let ctx = exa_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;
    let client = common::mcp_client(&format!("http://{addr}/exa"), Some("exa-user-key")).await;

    let result = client
        .call_tool(call("web_search", json!({"query": "x"})))
        .await
        .unwrap();
    assert_eq!(result.is_error, Some(true));
    let rendered = format!("{:?}", result.content);
    assert!(rendered.contains("401"), "{rendered}");
    assert!(rendered.contains("Invalid API key"), "{rendered}");
    assert!(
        !format!("{result:?}").contains("exa-user-key"),
        "tool result must not contain the API key: {result:?}"
    );

    client.cancel().await.unwrap();
    server.abort();
    upstream.verify().await;
}
