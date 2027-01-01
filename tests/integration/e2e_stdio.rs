//! End-to-end over stdio: spawn the real binary, key from env (M1 server task).
//! Remove the `#[ignore]` attributes when the stdio transport is implemented.

use crate::common;

use rmcp::ServiceExt;
use rmcp::model::CallToolRequestParams;
use rmcp::transport::TokioChildProcess;
use serde_json::json;
use tokio::process::Command;
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[tokio::test]
async fn stdio_search_with_env_key() {
    let upstream = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(common::SEARCH_PATH))
        .and(header("authorization", "Bearer sk-stdio"))
        .respond_with(ResponseTemplate::new(200).set_body_json(common::sample_search_response()))
        .expect(1)
        .mount(&upstream)
        .await;

    let mut cmd = Command::new(env!("CARGO_BIN_EXE_web-search-mcp"));
    cmd.arg("--transport")
        .arg("stdio")
        .env("DEEPSEEK_API_KEY", "sk-stdio")
        .env("DEEPSEEK_BASE_URL", upstream.uri())
        .env("RUST_LOG", "warn");

    let client = ().serve(TokioChildProcess::new(cmd).unwrap()).await.unwrap();

    let tools = client.list_tools(None).await.unwrap();
    assert!(tools.tools.iter().any(|t| t.name == "web_search"));

    let result = client
        .call_tool(
            CallToolRequestParams::new("web_search")
                .with_arguments(json!({"query": "DeepSeek V4"}).as_object().unwrap().clone()),
        )
        .await
        .unwrap();
    assert_ne!(result.is_error, Some(true));
    let structured = result.structured_content.expect("structured content");
    assert_eq!(structured["results"][0]["title"], "DeepSeek V4 模型发布");

    client.cancel().await.unwrap();
}

#[cfg(feature = "wikipedia")]
#[tokio::test]
async fn stdio_wikipedia_works_without_any_api_key() {
    let upstream = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/w/rest.php/v1/search/page"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "pages": [{
                "id": 1,
                "key": "Rust_(programming_language)",
                "title": "Rust",
                "excerpt": "<span class=\"searchmatch\">Rust</span> language"
            }]
        })))
        .expect(1)
        .mount(&upstream)
        .await;

    let mut cmd = Command::new(env!("CARGO_BIN_EXE_web-search-mcp"));
    cmd.arg("--transport")
        .arg("stdio")
        .arg("--provider")
        .arg("wikipedia")
        .env("WIKIPEDIA_BASE_URL", upstream.uri())
        .env("RUST_LOG", "warn")
        // Clear proxy env for local wiremock determinism.
        .env("NO_PROXY", "127.0.0.1,localhost");

    let client = ().serve(TokioChildProcess::new(cmd).unwrap()).await.unwrap();
    let result = client
        .call_tool(
            CallToolRequestParams::new("web_search")
                .with_arguments(json!({"query": "rust"}).as_object().unwrap().clone()),
        )
        .await
        .unwrap();
    assert_ne!(result.is_error, Some(true));
    let structured = result.structured_content.expect("structured content");
    assert_eq!(structured["results"][0]["title"], "Rust");
    let reqs = upstream.received_requests().await.unwrap();
    assert_eq!(reqs.len(), 1);
    assert!(reqs[0].headers.get("authorization").is_none());

    client.cancel().await.unwrap();
}

#[cfg(feature = "marginalia")]
#[tokio::test]
async fn stdio_marginalia_keyless_uses_public_api_key() {
    let upstream = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/search"))
        .and(header("api-key", "public"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "results": [{"url": "https://example.com", "title": "Example", "description": "Demo"}]
        })))
        .expect(1)
        .mount(&upstream)
        .await;

    let mut cmd = Command::new(env!("CARGO_BIN_EXE_web-search-mcp"));
    cmd.arg("--transport")
        .arg("stdio")
        .arg("--provider")
        .arg("marginalia")
        .env("MARGINALIA_BASE_URL", upstream.uri())
        .env_remove("MARGINALIA_API_KEY")
        .env("RUST_LOG", "warn")
        .env("NO_PROXY", "127.0.0.1,localhost");

    let client = ().serve(TokioChildProcess::new(cmd).unwrap()).await.unwrap();
    let result = client
        .call_tool(
            CallToolRequestParams::new("web_search")
                .with_arguments(json!({"query": "rust"}).as_object().unwrap().clone()),
        )
        .await
        .unwrap();
    assert_ne!(result.is_error, Some(true));
    client.cancel().await.unwrap();
}
