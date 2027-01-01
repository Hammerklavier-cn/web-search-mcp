//! Wikipedia e2e over Streamable HTTP: `/wikipedia` exposes only `web_search`,
//! works without an Authorization header (keyless), validates params before any
//! upstream call, and maps upstream failures to tool errors.

#![cfg(all(feature = "http", feature = "wikipedia"))]

use crate::common;

use std::sync::Arc;

use rmcp::model::CallToolRequestParams;
use serde_json::json;
use web_search_mcp::context::AppContext;
use wiremock::matchers::{header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const WIKI_SEARCH_PATH: &str = "/w/rest.php/v1/search/page";
const TEST_UA: &str = "web-search-mcp-test/1.0";

fn call(name: &'static str, args: serde_json::Value) -> CallToolRequestParams {
    CallToolRequestParams::new(name).with_arguments(args.as_object().unwrap().clone())
}

fn sample_wikipedia_response() -> serde_json::Value {
    json!({
        "pages": [
            {
                "id": 29414838,
                "key": "Rust_(programming_language)",
                "title": "Rust (programming language)",
                "excerpt": "<span class=\"searchmatch\">Rust</span> is a general-purpose programming language.",
                "description": "General-purpose programming language",
                "thumbnail": null
            },
            {
                "id": 1,
                "key": "Alternative_Result",
                "title": "Alternative Result",
                "excerpt": "Another <b>entry</b>.",
                "description": null
            }
        ]
    })
}

fn wikipedia_ctx(base_url: &str) -> Arc<AppContext> {
    // Idempotent across tests in the same process; Err on repeat is fine.
    let _ = web_search_mcp::tls::install();
    let mut cfg = common::test_config(base_url);
    cfg.wikipedia_base_url = base_url.to_string();
    cfg.wikipedia_lang = "en".to_string();
    cfg.wikipedia_user_agent = TEST_UA.to_string();
    cfg.wikipedia_search_qps = 10_000;
    // Keep upstream error tests deterministic (single attempt).
    cfg.upstream.max_retries = 0;
    AppContext::new(cfg).expect("build AppContext")
}

#[tokio::test]
async fn wikipedia_endpoint_lists_only_web_search_and_works_without_auth() {
    let upstream = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(WIKI_SEARCH_PATH))
        .and(query_param("q", "rust"))
        .and(query_param("limit", "2"))
        .and(header("user-agent", TEST_UA))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_wikipedia_response()))
        .expect(1)
        .mount(&upstream)
        .await;

    let ctx = wikipedia_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;
    // No Authorization header at all: keyless client.
    let client = common::mcp_client(&format!("http://{addr}/wikipedia"), None).await;

    let tools = client.list_tools(None).await.unwrap();
    let names: Vec<&str> = tools.tools.iter().map(|t| t.name.as_ref()).collect();
    assert_eq!(
        names,
        vec!["web_search"],
        "Wikipedia endpoint exposes only web_search"
    );

    let result = client
        .call_tool(call("web_search", json!({"query": "rust", "count": 2})))
        .await
        .unwrap();
    assert_ne!(result.is_error, Some(true));
    let s = result.structured_content.expect("structured content");
    let results = s["results"].as_array().expect("results array");
    assert_eq!(results.len(), 2);
    assert_eq!(results[0]["title"], "Rust (programming language)");
    assert_eq!(
        results[0]["snippet"],
        "Rust is a general-purpose programming language."
    );
    assert_eq!(
        results[0]["summary"],
        "General-purpose programming language — Rust is a general-purpose programming language."
    );
    assert_eq!(results[0]["site_name"], "Wikipedia");
    assert_eq!(results[0]["content"], "");
    let url = results[0]["url"].as_str().unwrap();
    assert!(url.contains("/wiki/Rust_(programming_language)"), "{url}");
    assert_eq!(results[1]["snippet"], "Another entry.");

    let requests = upstream.received_requests().await.unwrap();
    assert_eq!(requests.len(), 1);
    assert!(
        requests[0].headers.get("authorization").is_none(),
        "keyless Wikipedia request must not send Authorization upstream"
    );

    client.cancel().await.unwrap();
    server.abort();
}

#[tokio::test]
async fn wikipedia_invalid_lang_is_protocol_error_with_zero_upstream_calls() {
    let upstream = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&upstream)
        .await;

    let ctx = wikipedia_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;
    let client = common::mcp_client(&format!("http://{addr}/wikipedia"), None).await;

    for args in [
        json!({"query": "rust", "lang": "../evil"}),
        json!({"query": "rust", "lang": "EN"}),
        json!({"query": "rust", "lang": "en.com"}),
        json!({"query": "rust", "lang": "a"}),
        json!({"query": "rust", "lang": "en_US"}),
        json!({"query": "rust", "offset": 1}),
        json!({"query": "   "}),
        json!({"query": "x".repeat(301)}),
    ] {
        let err = client
            .call_tool(call("web_search", args.clone()))
            .await
            .expect_err(&format!("expected protocol error for {args}"));
        match &err {
            rmcp::ServiceError::McpError(data) => {
                assert_eq!(
                    data.code.0, -32602,
                    "expected -32602 for {args}, got {err:?}"
                );
            }
            other => panic!("expected MCP protocol error for {args}, got {other:?}"),
        }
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
async fn wikipedia_upstream_500_is_tool_error() {
    let upstream = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(WIKI_SEARCH_PATH))
        .respond_with(ResponseTemplate::new(500).set_body_string("upstream boom"))
        .expect(1) // configured with max_retries = 0
        .mount(&upstream)
        .await;

    let ctx = wikipedia_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;
    let client = common::mcp_client(&format!("http://{addr}/wikipedia"), None).await;

    let result = client
        .call_tool(call("web_search", json!({"query": "rust"})))
        .await
        .unwrap();
    assert_eq!(result.is_error, Some(true));
    assert!(
        format!("{:?}", result.content).contains("500"),
        "{:?}",
        result.content
    );

    client.cancel().await.unwrap();
    server.abort();
}
