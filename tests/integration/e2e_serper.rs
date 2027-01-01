#![cfg(all(feature = "http", feature = "serper"))]
//! Serper e2e over Streamable HTTP: `/serper` exposes `web_search` and
//! `image_search` (not `web_fetch`), converts the client Bearer key to
//! Serper's `X-API-KEY` header upstream, and surfaces errors cleanly.

use crate::common;

use std::sync::Arc;

use rmcp::model::CallToolRequestParams;
use serde_json::{Value, json};
use web_search_mcp::context::AppContext;
use wiremock::matchers::{body_partial_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const SERPER_SEARCH_PATH: &str = "/search";
const SERPER_IMAGES_PATH: &str = "/images";
const USER_KEY: &str = "serper-user-key";

fn call(name: &'static str, args: Value) -> CallToolRequestParams {
    CallToolRequestParams::new(name).with_arguments(args.as_object().unwrap().clone())
}

fn serper_ctx(serper_base_url: &str) -> Arc<AppContext> {
    // Idempotent across tests in the same process; Err on repeat is fine.
    let _ = web_search_mcp::tls::install();
    let mut cfg = common::test_config(serper_base_url);
    cfg.serper_base_url = serper_base_url.to_string();
    cfg.serper_search_qps = 10_000;
    AppContext::new(cfg).expect("build AppContext")
}

fn sample_search_response() -> Value {
    json!({
        "searchParameters": {"q": "rust async", "gl": "us", "hl": "en", "num": 5},
        "organic": [{
            "title": "Asynchronous programming in Rust",
            "link": "https://www.rust-lang.org/async",
            "snippet": "Async Rust lets you write non-blocking code.",
            "date": "2 days ago",
            "position": 1
        }],
        "credits": 1
    })
}

fn sample_images_response() -> Value {
    json!({
        "searchParameters": {"q": "apple inc", "type": "images", "num": 3},
        "images": [{
            "title": "Apple Inc. - Wikipedia",
            "imageUrl": "https://upload.wikimedia.org/wikipedia/commons/f/fa/Apple_logo_black.svg",
            "imageWidth": 814,
            "imageHeight": 1000,
            "thumbnailUrl": "https://encrypted-tbn0.gstatic.com/images?q=tbn:apple",
            "source": "Wikipedia",
            "domain": "en.wikipedia.org",
            "link": "https://en.wikipedia.org/wiki/Apple_Inc.",
            "position": 1
        }],
        "credits": 1
    })
}

#[tokio::test]
async fn serper_endpoint_lists_tools_and_web_search_converts_bearer_to_x_api_key() {
    let upstream = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SERPER_SEARCH_PATH))
        .and(header("x-api-key", USER_KEY))
        .and(body_partial_json(json!({
            "q": "rust async",
            "num": 5,
            "gl": "cn",
            "hl": "zh-cn"
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_search_response()))
        .expect(1)
        .mount(&upstream)
        .await;

    let ctx = serper_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;
    let client = common::mcp_client(&format!("http://{addr}/serper"), Some(USER_KEY)).await;

    let tools = client.list_tools(None).await.unwrap();
    let names: Vec<&str> = tools.tools.iter().map(|t| t.name.as_ref()).collect();
    assert_eq!(
        names.len(),
        2,
        "Serper exposes exactly two tools: {names:?}"
    );
    assert!(names.contains(&"web_search"), "{names:?}");
    assert!(names.contains(&"image_search"), "{names:?}");
    assert!(!names.contains(&"web_fetch"), "{names:?}");

    let result = client
        .call_tool(call(
            "web_search",
            json!({
                "query": "rust async",
                "count": 5,
                "country": "CN",
                "search_lang": "zh-CN",
                "page": 1
            }),
        ))
        .await
        .unwrap();
    assert_ne!(result.is_error, Some(true));
    let s = result.structured_content.expect("structured content");
    assert_eq!(s["results"][0]["title"], "Asynchronous programming in Rust");
    assert_eq!(s["results"][0]["url"], "https://www.rust-lang.org/async");
    assert_eq!(
        s["results"][0]["snippet"],
        "Async Rust lets you write non-blocking code."
    );
    assert_eq!(
        s["results"][0]["summary"],
        "Async Rust lets you write non-blocking code."
    );
    assert_eq!(s["results"][0]["site_name"], "rust-lang.org");
    assert_eq!(s["results"][0]["date"], "2 days ago");
    assert_eq!(s["results"][0]["content"], "");
    assert!(s["results"][0]["site_icon"].is_null());
    assert!(s["results"][0]["rerank_score"].is_null());
    assert!(s["results"][0]["authority"].is_null());

    client.cancel().await.unwrap();
    server.abort();
}

#[tokio::test]
async fn serper_endpoint_image_search_happy_path() {
    let upstream = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SERPER_IMAGES_PATH))
        .and(header("x-api-key", USER_KEY))
        .and(body_partial_json(json!({
            "q": "apple inc",
            "num": 3,
            "gl": "us",
            "hl": "en"
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(sample_images_response()))
        .expect(1)
        .mount(&upstream)
        .await;

    let ctx = serper_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;
    let client = common::mcp_client(&format!("http://{addr}/serper"), Some(USER_KEY)).await;

    let result = client
        .call_tool(call(
            "image_search",
            json!({
                "query": "apple inc",
                "count": 3,
                "country": "US",
                "search_lang": "EN"
            }),
        ))
        .await
        .unwrap();
    assert_ne!(result.is_error, Some(true));
    let s = result.structured_content.expect("structured content");
    let hit = &s["results"][0];
    assert_eq!(
        hit["image"]["originurl"],
        "https://upload.wikimedia.org/wikipedia/commons/f/fa/Apple_logo_black.svg"
    );
    assert_eq!(
        hit["image"]["url"],
        "https://upload.wikimedia.org/wikipedia/commons/f/fa/Apple_logo_black.svg"
    );
    assert_eq!(
        hit["image"]["thumbnail_url"],
        "https://encrypted-tbn0.gstatic.com/images?q=tbn:apple"
    );
    assert_eq!(hit["image"]["image_alt"], "Apple Inc. - Wikipedia");
    assert_eq!(hit["title"], "Apple Inc. - Wikipedia");
    assert_eq!(hit["url"], "https://en.wikipedia.org/wiki/Apple_Inc.");
    assert_eq!(hit["snippet"], "Wikipedia");
    assert_eq!(hit["site_name"], "Wikipedia");
    assert_eq!(hit["content"], json!([]));
    assert!(hit["site_icon"].is_null());
    assert!(hit["date"].is_null());
    assert!(hit["rerank_score"].is_null());
    assert!(hit["authority"].is_null());

    client.cancel().await.unwrap();
    server.abort();
}

#[tokio::test]
async fn serper_missing_key_and_invalid_params_are_protocol_errors() {
    let upstream = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&upstream)
        .await;

    let ctx = serper_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;

    let no_key = common::mcp_client(&format!("http://{addr}/serper"), None).await;
    assert!(
        no_key
            .call_tool(call("web_search", json!({"query": "x"})))
            .await
            .is_err(),
        "missing key must be a protocol error (web_search)"
    );
    assert!(
        no_key
            .call_tool(call("image_search", json!({"query": "x"})))
            .await
            .is_err(),
        "missing key must be a protocol error (image_search)"
    );
    no_key.cancel().await.unwrap();

    let with_key = common::mcp_client(&format!("http://{addr}/serper"), Some(USER_KEY)).await;
    for args in [
        json!({"query": ""}),
        json!({"query": "   "}),
        json!({"query": "x", "count": 51}),
        json!({"query": "x", "count": 0}),
        json!({"query": "x", "page": 0}),
        json!({"query": "x", "page": 11}),
        json!({"query": "x", "country": "USA"}),
        json!({"query": "x", "search_lang": "e"}),
    ] {
        assert!(
            with_key.call_tool(call("web_search", args)).await.is_err(),
            "invalid web_search params must be a protocol error"
        );
    }
    for args in [
        json!({"query": ""}),
        json!({"query": "x", "count": 51}),
        json!({"query": "x", "country": "ALL"}),
        json!({"query": "x", "search_lang": "en_US"}),
    ] {
        assert!(
            with_key
                .call_tool(call("image_search", args))
                .await
                .is_err(),
            "invalid image_search params must be a protocol error"
        );
    }
    with_key.cancel().await.unwrap();

    // No invalid or keyless call reached the upstream.
    upstream.verify().await;
    server.abort();
}

#[tokio::test]
async fn serper_upstream_403_is_tool_error_without_key_leak() {
    let upstream = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(SERPER_SEARCH_PATH))
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({
            "message": "Unauthorized. Sign up for a free account.",
            "statusCode": 403
        })))
        .expect(1) // 403 is never retried
        .mount(&upstream)
        .await;

    let ctx = serper_ctx(&upstream.uri());
    let (addr, server) = common::spawn_http_server(ctx).await;
    let client = common::mcp_client(&format!("http://{addr}/serper"), Some(USER_KEY)).await;

    let result = client
        .call_tool(call("web_search", json!({"query": "x"})))
        .await
        .unwrap();
    assert_eq!(result.is_error, Some(true));
    let content = format!("{:?}", result.content);
    let structured = format!("{:?}", result.structured_content);
    assert!(content.contains("403"), "{content}");
    assert!(content.contains("Unauthorized"), "{content}");
    assert!(
        !content.contains(USER_KEY),
        "key leaked in tool content: {content}"
    );
    assert!(
        !structured.contains(USER_KEY),
        "key leaked in structured content: {structured}"
    );

    client.cancel().await.unwrap();
    server.abort();
}
