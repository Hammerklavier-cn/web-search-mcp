#![cfg(all(feature = "http", feature = "firecrawl"))]

//! Firecrawl e2e over Streamable HTTP: `/firecrawl` exposes `web_search` and
//! `web_fetch`, forwards the Bearer header upstream, and maps Firecrawl v2
//! Search/Scrape responses.

use crate::common;

use std::sync::Arc;

use rmcp::model::CallToolRequestParams;
use serde_json::{Value, json};
use web_search_mcp::context::AppContext;
use wiremock::matchers::{body_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const SEARCH_PATH: &str = "/v2/search";
const SCRAPE_PATH: &str = "/v2/scrape";

fn call(name: &'static str, args: Value) -> CallToolRequestParams {
    CallToolRequestParams::new(name).with_arguments(args.as_object().unwrap().clone())
}

fn firecrawl_ctx(base_url: &str) -> Arc<AppContext> {
    // Idempotent across tests in the same process; Err on repeat is fine.
    let _ = web_search_mcp::tls::install();
    let mut cfg = common::test_config(base_url);
    cfg.firecrawl_base_url = base_url.to_string();
    cfg.firecrawl_search_qps = 10_000;
    cfg.firecrawl_fetch_qps = 10_000;
    AppContext::new(cfg).expect("build AppContext")
}

fn sample_search_response() -> Value {
    json!({
        "success": true,
        "data": {
            "web": [{
                "title": "Async Rust",
                "url": "https://example.com/async",
                "description": "Query-relevant highlight.",
                "metadata": {
                    "title": "Async Rust",
                    "siteName": "Example Site"
                }
            }]
        }
    })
}

fn sample_scrape_response() -> Value {
    json!({
        "success": true,
        "data": {
            "markdown": "# Example\n\nScraped body.",
            "metadata": {"title": "Example"}
        }
    })
}

#[tokio::test]
async fn firecrawl_endpoint_lists_tools_and_happy_path_works() {
    let upstream = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH_PATH))
        .and(header("authorization", "Bearer firecrawl-user-key"))
        .and(body_json(json!({"query": "rust async", "limit": 5})))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_search_response()))
        .expect(1)
        .mount(&upstream)
        .await;
    Mock::given(method("POST"))
        .and(path(SCRAPE_PATH))
        .and(header("authorization", "Bearer firecrawl-user-key"))
        .and(body_json(json!({
            "url": "https://example.com/page",
            "formats": ["markdown"]
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_scrape_response()))
        .expect(1)
        .mount(&upstream)
        .await;

    let ctx = firecrawl_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;
    let client = common::mcp_client(
        &format!("http://{addr}/firecrawl"),
        Some("firecrawl-user-key"),
    )
    .await;

    let tools = client.list_tools(None).await.unwrap();
    let names: Vec<&str> = tools.tools.iter().map(|t| t.name.as_ref()).collect();
    assert!(names.contains(&"web_search"), "{names:?}");
    assert!(names.contains(&"web_fetch"), "{names:?}");
    assert!(!names.contains(&"image_search"), "{names:?}");
    assert_eq!(names.len(), 2, "{names:?}");

    let result = client
        .call_tool(call(
            "web_search",
            json!({"query": "rust async", "count": 5}),
        ))
        .await
        .unwrap();
    assert_ne!(result.is_error, Some(true));
    let s = result.structured_content.expect("structured content");
    assert_eq!(s["results"][0]["title"], "Async Rust");
    assert_eq!(s["results"][0]["url"], "https://example.com/async");
    assert_eq!(s["results"][0]["snippet"], "Query-relevant highlight.");
    assert_eq!(s["results"][0]["content"], "");

    let fetched = client
        .call_tool(call(
            "web_fetch",
            json!({"url": "https://example.com/page"}),
        ))
        .await
        .unwrap();
    assert_ne!(fetched.is_error, Some(true));
    let f = fetched.structured_content.expect("structured content");
    assert_eq!(f["title"], "Example");
    assert_eq!(f["content"], "# Example\n\nScraped body.");

    client.cancel().await.unwrap();
    server.abort();
}

#[tokio::test]
async fn firecrawl_invalid_params_are_protocol_errors_with_zero_upstream_calls() {
    let upstream = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SEARCH_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_search_response()))
        .expect(0)
        .mount(&upstream)
        .await;
    Mock::given(method("POST"))
        .and(path(SCRAPE_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_scrape_response()))
        .expect(0)
        .mount(&upstream)
        .await;

    let ctx = firecrawl_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;

    // Invalid params are rejected locally for both keyless and keyed clients.
    for (client, label) in [
        (
            common::mcp_client(&format!("http://{addr}/firecrawl"), None).await,
            "keyless",
        ),
        (
            common::mcp_client(
                &format!("http://{addr}/firecrawl"),
                Some("firecrawl-user-key"),
            )
            .await,
            "keyed",
        ),
    ] {
        // count 51 exceeds the local Firecrawl cap (50).
        assert!(
            client
                .call_tool(call("web_search", json!({"query": "x", "count": 51})))
                .await
                .is_err(),
            "{label} count bound must be a protocol error"
        );
        assert!(
            client
                .call_tool(call(
                    "web_search",
                    json!({"query": "x", "freshness": "sometime"}),
                ))
                .await
                .is_err(),
            "{label} freshness must be a protocol error"
        );
        assert!(
            client
                .call_tool(call("web_fetch", json!({"url": "ftp://example.com/x"})))
                .await
                .is_err(),
            "{label} url must be a protocol error"
        );
        client.cancel().await.unwrap();
    }

    upstream.verify().await;
    server.abort();
}

#[tokio::test]
async fn firecrawl_upstream_errors_are_tool_errors_without_key_leak() {
    let secret = "fc-super-secret-key";
    // 402 is not retried; 429 and 500 are retried twice by UpstreamClient.
    for (status, attempts) in [(402u16, 1u64), (429, 3), (500, 3)] {
        let upstream = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path(SEARCH_PATH))
            .respond_with(
                ResponseTemplate::new(status)
                    .insert_header("retry-after", "0")
                    .set_body_json(json!({
                        "success": false,
                        "error": format!("upstream failure {status}"),
                        "code": "TEST_ERROR"
                    })),
            )
            .expect(attempts)
            .mount(&upstream)
            .await;

        let ctx = firecrawl_ctx(&upstream.uri());
        let (addr, server) = common::spawn_http_server(ctx).await;
        let client = common::mcp_client(&format!("http://{addr}/firecrawl"), Some(secret)).await;

        let result = client
            .call_tool(call("web_search", json!({"query": "x"})))
            .await
            .unwrap();
        assert_eq!(result.is_error, Some(true), "status {status}");
        let rendered = format!("{:?}", result.content);
        assert!(rendered.contains(&status.to_string()), "{rendered}");
        assert!(!rendered.contains(secret), "key leaked: {rendered}");

        client.cancel().await.unwrap();
        server.abort();
        upstream.verify().await;
    }
}
