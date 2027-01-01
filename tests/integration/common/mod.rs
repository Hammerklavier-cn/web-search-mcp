//! Shared helpers for integration tests.
//!
//! NOTE: helpers that build an `AppContext`/`UpstreamClient` panic until the
//! M1 foundation task implements `UpstreamClient::new`. Tests using them are
//! `#[ignore]`d until the corresponding task lands.

#![allow(dead_code)]

use std::sync::Arc;

use clap::Parser;
use serde_json::{Value, json};
use web_search_mcp::config::{AppConfig, Cli};
use web_search_mcp::context::AppContext;
use web_search_mcp::credentials::ApiKey;

pub const SEARCH_PATH: &str = "/v1/tools/search";
pub const FETCH_PATH: &str = "/v1/tools/fetch";

pub fn test_key() -> ApiKey {
    ApiKey::new("sk-test")
}

/// Config pointed at a wiremock base URL, with generous local limits.
pub fn test_config(base_url: &str) -> AppConfig {
    let cli = Cli::parse_from([
        "web-search-mcp",
        "--deepseek-base-url",
        base_url,
        "--request-timeout-secs",
        "5",
        "--search-qps",
        "10000",
        "--fetch-qps",
        "10000",
    ]);
    AppConfig::from_cli(&cli)
}

pub fn test_ctx(base_url: &str) -> Arc<AppContext> {
    // Idempotent across tests in the same process; Err on repeat is fine.
    let _ = web_search_mcp::tls::install();
    AppContext::new(test_config(base_url)).expect("build AppContext")
}

/// Sample text-search response (from the official docs).
pub fn sample_search_response() -> Value {
    json!({
        "type": "text",
        "results": [{
            "rerank_score": 2.4,
            "title": "DeepSeek V4 模型发布",
            "url": "https://example.com/deepseek-v4",
            "snippet": "DeepSeek V4 已上线，支持工具调用与长上下文。",
            "summary": "DeepSeek 发布了 V4 模型。此次发布改进了工具调用与长上下文能力，适合 Agent 工作流。",
            "content": "DeepSeek V4 现已正式上线……",
            "site_name": "Example News",
            "site_icon": "https://example.com/favicon.ico",
            "date": "2026-06-01T08:00:00+08:00",
            "authority": 3
        }]
    })
}

/// Sample image-search response (from the official docs).
pub fn sample_image_response() -> Value {
    json!({
        "type": "text_to_image",
        "results": [{
            "image": {
                "originurl": "https://img.example.com/deepseek-v4-poster.png",
                "image_alt": "DeepSeek V4 发布海报",
                "url": "https://example.com/image/token",
                "thumbnail_url": "https://example.com/image/thumb-token"
            },
            "rerank_score": 2.1,
            "title": "DeepSeek V4 发布海报",
            "url": "https://example.com/posters/deepseek-v4",
            "snippet": "DeepSeek V4 发布海报，带有模型名称与版本。",
            "summary": "DeepSeek V4 发布相关的海报，带有模型名称与版本。",
            "content": [
                {"type": "text", "text": "DeepSeek V4 现已正式上线。"},
                {"type": "image", "img_url": "https://img.example.com/deepseek-v4-poster.png", "img_alt": "DeepSeek V4 发布海报"},
                {"type": "text", "text": "详情见官方公告。"}
            ],
            "site_name": "Example News",
            "site_icon": "https://example.com/favicon.ico",
            "date": "2026-06-01T08:00:00+08:00",
            "authority": 2
        }]
    })
}

pub const BRAVE_SEARCH_PATH: &str = "/res/v1/web/search";

/// Sample Brave Web Search response (fields per Brave OpenAPI docs).
pub fn sample_brave_response() -> Value {
    json!({
        "type": "search",
        "query": {"original": "rust async", "more_results_available": true},
        "web": {
            "type": "search",
            "results": [{
                "title": "Asynchronous programming in Rust",
                "url": "https://rust-lang.github.io/async-book/",
                "description": "Learn <strong>async</strong> Rust from the official book.",
                "age": "3 days ago",
                "page_age": "2026-12-26",
                "language": "en",
                "profile": {
                    "name": "Rust Async Book",
                    "long_name": "The Asynchronous Rust Book",
                    "url": "https://rust-lang.github.io",
                    "img": "https://rust-lang.github.io/favicon.png"
                },
                "extra_snippets": ["Futures, tasks, executors and async/await explained."]
            }]
        }
    })
}

pub fn sample_fetch_response() -> Value {
    json!({
        "title": "Example article",
        "content": "# Example article\n\nArticle content."
    })
}

/// Spawn the HTTP server on an ephemeral loopback port for e2e tests.
#[cfg(feature = "http")]
pub async fn spawn_http_server(
    ctx: Arc<AppContext>,
) -> (std::net::SocketAddr, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let router = web_search_mcp::server::http::router(ctx);
    let handle = tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    (addr, handle)
}

/// Connect an rmcp client to `uri`, optionally with a Bearer key.
#[cfg(feature = "http")]
pub async fn mcp_client(
    uri: &str,
    key: Option<&str>,
) -> rmcp::service::RunningService<rmcp::RoleClient, ()> {
    use rmcp::ServiceExt;
    use rmcp::transport::StreamableHttpClientTransport;
    use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;

    let _ = web_search_mcp::tls::install();
    let mut config = StreamableHttpClientTransportConfig::with_uri(uri);
    if let Some(k) = key {
        config = config.auth_header(k);
    }
    ().serve(StreamableHttpClientTransport::from_config(config))
        .await
        .expect("MCP client handshake")
}
