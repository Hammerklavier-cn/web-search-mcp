//! End-to-end over stdio: spawn the real binary, key from env (M1 server task).
//! Remove the `#[ignore]` attributes when the stdio transport is implemented.

mod common;

use rmcp::model::CallToolRequestParams;
use rmcp::transport::TokioChildProcess;
use rmcp::ServiceExt;
use serde_json::json;
use tokio::process::Command;
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[tokio::test]
#[ignore = "M1 server task: stdio transport"]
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
