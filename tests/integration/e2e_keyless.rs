#![cfg(all(feature = "http", feature = "tavily", feature = "firecrawl"))]

//! Keyless e2e over Streamable HTTP: `/tavily` and `/firecrawl` work WITHOUT
//! an Authorization header. Tavily requests send `X-Tavily-Access-Mode:
//! keyless` and omit `Authorization`; Firecrawl requests omit `Authorization`
//! completely.

use crate::common;

use std::sync::Arc;

use rmcp::model::CallToolRequestParams;
use serde_json::{Value, json};
use web_search_mcp::context::AppContext;
use wiremock::matchers::{body_json, body_partial_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const TAVILY_SEARCH_PATH: &str = "/search";
const TAVILY_EXTRACT_PATH: &str = "/extract";
const FIRECRAWL_SEARCH_PATH: &str = "/v2/search";
const FIRECRAWL_SCRAPE_PATH: &str = "/v2/scrape";

fn call(name: &'static str, args: Value) -> CallToolRequestParams {
    CallToolRequestParams::new(name).with_arguments(args.as_object().unwrap().clone())
}

fn keyless_ctx(base_url: &str) -> Arc<AppContext> {
    // Idempotent across tests in the same process; Err on repeat is fine.
    let _ = web_search_mcp::tls::install();
    let mut cfg = common::test_config(base_url);
    cfg.tavily_base_url = base_url.to_string();
    cfg.tavily_search_qps = 10_000;
    cfg.tavily_fetch_qps = 10_000;
    cfg.firecrawl_base_url = base_url.to_string();
    cfg.firecrawl_search_qps = 10_000;
    cfg.firecrawl_fetch_qps = 10_000;
    AppContext::new(cfg).expect("build AppContext")
}

#[tokio::test]
async fn tavily_endpoint_works_keyless_without_authorization() {
    let upstream = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(TAVILY_SEARCH_PATH))
        .and(header("x-tavily-access-mode", "keyless"))
        .and(body_partial_json(json!({
            "query": "rust async",
            "max_results": 5
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "query": "rust async",
            "results": [{
                "title": "Asynchronous programming in Rust",
                "url": "https://rust-lang.github.io/async-book/",
                "content": "Learn async Rust from the official book."
            }]
        })))
        .expect(1)
        .mount(&upstream)
        .await;
    Mock::given(method("POST"))
        .and(path(TAVILY_EXTRACT_PATH))
        .and(header("x-tavily-access-mode", "keyless"))
        .and(body_partial_json(json!({
            "urls": ["https://example.com/article"]
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "results": [{
                "url": "https://example.com/article",
                "title": "Example article",
                "raw_content": "# Example article\n\nArticle content."
            }],
            "failed_results": []
        })))
        .expect(1)
        .mount(&upstream)
        .await;

    let ctx = keyless_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;
    // No Authorization header at all: keyless client.
    let client = common::mcp_client(&format!("http://{addr}/tavily"), None).await;

    let tools = client.list_tools(None).await.unwrap();
    let names: Vec<&str> = tools.tools.iter().map(|t| t.name.as_ref()).collect();
    assert_eq!(names.len(), 2, "{names:?}");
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
    let s = result
        .structured_content
        .expect("structured search content");
    assert_eq!(s["results"][0]["title"], "Asynchronous programming in Rust");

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

    let requests = upstream.received_requests().await.unwrap();
    assert_eq!(requests.len(), 2);
    for req in &requests {
        assert_eq!(
            req.headers
                .get("x-tavily-access-mode")
                .and_then(|v| v.to_str().ok()),
            Some("keyless"),
            "Tavily keyless request must send X-Tavily-Access-Mode"
        );
        assert!(
            req.headers.get("authorization").is_none(),
            "Tavily keyless request must omit Authorization"
        );
    }

    upstream.verify().await;
    client.cancel().await.unwrap();
    server.abort();
}

#[tokio::test]
async fn firecrawl_endpoint_works_keyless_without_authorization() {
    let upstream = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(FIRECRAWL_SEARCH_PATH))
        .and(body_json(json!({"query": "rust async", "limit": 5})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "success": true,
            "data": {
                "web": [{
                    "title": "Async Rust",
                    "url": "https://example.com/async",
                    "description": "Query-relevant highlight."
                }]
            }
        })))
        .expect(1)
        .mount(&upstream)
        .await;
    Mock::given(method("POST"))
        .and(path(FIRECRAWL_SCRAPE_PATH))
        .and(body_json(json!({
            "url": "https://example.com/page",
            "formats": ["markdown"]
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "success": true,
            "data": {
                "markdown": "# Example\n\nScraped body.",
                "metadata": {"title": "Example"}
            }
        })))
        .expect(1)
        .mount(&upstream)
        .await;

    let ctx = keyless_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;
    // No Authorization header at all: keyless client.
    let client = common::mcp_client(&format!("http://{addr}/firecrawl"), None).await;

    let tools = client.list_tools(None).await.unwrap();
    let names: Vec<&str> = tools.tools.iter().map(|t| t.name.as_ref()).collect();
    assert_eq!(names.len(), 2, "{names:?}");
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
    let s = result
        .structured_content
        .expect("structured search content");
    assert_eq!(s["results"][0]["title"], "Async Rust");

    let fetched = client
        .call_tool(call(
            "web_fetch",
            json!({"url": "https://example.com/page"}),
        ))
        .await
        .unwrap();
    assert_ne!(fetched.is_error, Some(true));
    let f = fetched
        .structured_content
        .expect("structured fetch content");
    assert_eq!(f["title"], "Example");
    assert_eq!(f["content"], "# Example\n\nScraped body.");

    let requests = upstream.received_requests().await.unwrap();
    assert_eq!(requests.len(), 2);
    for req in &requests {
        assert!(
            req.headers.get("authorization").is_none(),
            "Firecrawl keyless request must omit Authorization completely"
        );
    }

    upstream.verify().await;
    client.cancel().await.unwrap();
    server.abort();
}
