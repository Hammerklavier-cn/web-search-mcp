//! Cross-provider consistency: every provider route exposes its declared tools,
//! `/api/info` metadata matches live `tools/list`, and providers are isolated by path.

#![cfg(feature = "http")]

use crate::common;

use std::sync::Arc;

use web_search_mcp::context::AppContext;

const EXPECTED: &[(&str, &[&str])] = &[
    #[cfg(feature = "deepseek")]
    ("deepseek", &["web_search", "image_search", "web_fetch"]),
    #[cfg(feature = "brave")]
    ("brave", &["web_search"]),
    #[cfg(feature = "tavily")]
    ("tavily", &["web_search", "web_fetch"]),
    #[cfg(feature = "kagi")]
    ("kagi", &["web_search", "web_fetch"]),
    #[cfg(feature = "firecrawl")]
    ("firecrawl", &["web_search", "web_fetch"]),
    #[cfg(feature = "exa")]
    ("exa", &["web_search", "web_fetch"]),
    #[cfg(feature = "bocha")]
    ("bocha", &["web_search"]),
    #[cfg(feature = "zhipu")]
    ("zhipu", &["web_search"]),
    #[cfg(feature = "serper")]
    ("serper", &["web_search", "image_search"]),
    #[cfg(feature = "youcom")]
    ("youcom", &["web_search"]),
    #[cfg(feature = "linkup")]
    ("linkup", &["web_search", "web_fetch"]),
    #[cfg(feature = "jina")]
    ("jina", &["web_search", "web_fetch"]),
    #[cfg(feature = "searxng")]
    ("searxng", &["web_search"]),
    #[cfg(feature = "staan")]
    ("staan", &["web_search"]),
    #[cfg(feature = "marginalia")]
    ("marginalia", &["web_search"]),
    #[cfg(feature = "wikipedia")]
    ("wikipedia", &["web_search"]),
    #[cfg(feature = "ollama")]
    ("ollama", &["web_search", "web_fetch"]),
];

fn build_ctx() -> Arc<AppContext> {
    let _ = web_search_mcp::tls::install();
    let cfg = common::test_config("http://127.0.0.1:1");
    AppContext::new(cfg).expect("build AppContext")
}

#[tokio::test]
async fn all_routes_match_expected_tools_and_info_metadata() {
    let ctx = build_ctx();
    let (addr, server) = common::spawn_http_server(ctx).await;

    for &(id, expected_tools) in EXPECTED {
        let client =
            common::mcp_client(&format!("http://{addr}/{id}"), Some("test-bearer-key")).await;
        let tools = client
            .list_tools(None)
            .await
            .unwrap_or_else(|e| panic!("tools/list failed on /{id}: {e:?}"));
        let mut names: Vec<String> = tools.tools.iter().map(|t| t.name.to_string()).collect();
        names.sort();
        let mut expected_sorted: Vec<String> =
            expected_tools.iter().map(|s| s.to_string()).collect();
        expected_sorted.sort();
        assert_eq!(names, expected_sorted, "tool surface mismatch on /{id}");
        client.cancel().await.unwrap();
    }

    // Keyless HTTP access to key-optional providers must work when compiled in.
    let keyless_ids: Vec<&str> = [
        ("searxng", cfg!(feature = "searxng")),
        ("tavily", cfg!(feature = "tavily")),
        ("firecrawl", cfg!(feature = "firecrawl")),
        ("marginalia", cfg!(feature = "marginalia")),
        ("wikipedia", cfg!(feature = "wikipedia")),
    ]
    .into_iter()
    .filter(|(_, enabled)| *enabled)
    .map(|(id, _)| id)
    .collect();
    for id in keyless_ids {
        let keyless = common::mcp_client(&format!("http://{addr}/{id}"), None).await;
        let tools = keyless
            .list_tools(None)
            .await
            .unwrap_or_else(|e| panic!("keyless {id} tools/list failed: {e:?}"));
        assert!(!tools.tools.is_empty(), "keyless {id} returned no tools");
        keyless.cancel().await.unwrap();
    }

    #[cfg(feature = "web")]
    {
        let resp = reqwest::get(format!("http://{addr}/api/info"))
            .await
            .expect("GET /api/info");
        assert_eq!(resp.status(), 200);
        let info: serde_json::Value = resp.json().await.expect("json");

        assert_eq!(info["providers"].as_array().unwrap().len(), EXPECTED.len());

        let details = info["provider_details"]
            .as_array()
            .expect("provider_details array");
        assert_eq!(details.len(), EXPECTED.len());
        for item in details {
            let id = item["id"].as_str().unwrap();
            let mut meta_tools: Vec<String> = item["tools"]
                .as_array()
                .unwrap()
                .iter()
                .map(|t| t.as_str().unwrap().to_string())
                .collect();
            meta_tools.sort();
            let mut live: Vec<String> = EXPECTED
                .iter()
                .find(|(eid, _)| *eid == id)
                .map(|(_, t)| t.iter().map(|s| s.to_string()).collect())
                .unwrap_or_default();
            live.sort();
            assert_eq!(meta_tools, live, "metadata tools drifted for {id}");
            assert_eq!(item["path"], format!("/{id}"));
        }
    }

    server.abort();
}
