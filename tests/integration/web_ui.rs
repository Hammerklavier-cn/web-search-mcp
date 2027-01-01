//! Integration tests for the embedded web UI (`feature = "web"`).
//!
//! Must pass both against a real Trunk build in `web/dist` and against the
//! placeholder `index.html` written by `build.rs` when the frontend was not built.

#![cfg(all(feature = "http", feature = "web"))]

use crate::common;

use std::collections::BTreeSet;
use std::sync::Arc;

use clap::Parser;
use web_search_mcp::config::{AppConfig, Cli};
use web_search_mcp::context::AppContext;

const SPA_ROUTES: [&str; 6] = [
    "/",
    "/guide",
    "/download",
    "/playground",
    "/docs",
    "/status",
];

async fn get_text(url: &str) -> (reqwest::StatusCode, reqwest::header::HeaderMap, String) {
    let resp = reqwest::get(url)
        .await
        .unwrap_or_else(|e| panic!("GET {url} failed: {e}"));
    let status = resp.status();
    let headers = resp.headers().clone();
    let body = resp
        .text()
        .await
        .unwrap_or_else(|e| panic!("read body of {url} failed: {e}"));
    (status, headers, body)
}

/// Extract root-relative `.js` and `.wasm` asset paths referenced in HTML or JS.
fn extract_asset_paths(text: &str) -> BTreeSet<String> {
    text.split(|c: char| {
        c.is_whitespace()
            || matches!(
                c,
                '"' | '\'' | '<' | '>' | '=' | '(' | ')' | ';' | ',' | '`'
            )
    })
    .filter(|tok| tok.starts_with('/') && !tok.starts_with("//"))
    .filter(|tok| tok.ends_with(".js") || tok.ends_with(".wasm"))
    .map(str::to_string)
    .collect()
}

#[tokio::test]
async fn web_root_and_spa_routes_serve_html() {
    let ctx = common::test_ctx("http://127.0.0.1:1");
    let (addr, server) = common::spawn_http_server(ctx).await;

    for route in SPA_ROUTES {
        let url = format!("http://{addr}{route}");
        let (status, headers, html) = get_text(&url).await;
        assert_eq!(status, 200, "GET {route} status: {status}");

        let ct = headers
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert!(
            ct.starts_with("text/html"),
            "GET {route} content-type: {ct:?}"
        );

        let cc = headers
            .get("cache-control")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert_eq!(cc, "no-cache", "GET {route} cache-control");

        let csp = headers
            .get("content-security-policy")
            .and_then(|v| v.to_str().ok())
            .unwrap_or_else(|| panic!("GET {route} missing content-security-policy"));
        assert!(
            csp.contains("script-src 'self' 'wasm-unsafe-eval'"),
            "GET {route} unexpected CSP: {csp}"
        );
        let script_src = csp
            .split(';')
            .map(str::trim)
            .find(|directive| directive.starts_with("script-src"))
            .unwrap_or_else(|| panic!("GET {route} CSP has no script-src directive: {csp}"));
        assert!(
            !script_src.contains("'unsafe-inline'"),
            "GET {route} script-src must not allow unsafe-inline: {script_src}"
        );

        let nosniff = headers
            .get("x-content-type-options")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert_eq!(nosniff, "nosniff", "GET {route} x-content-type-options");

        if html.contains("<script") {
            assert!(
                !html.contains("<script type=\"module\">"),
                "GET {route} must not contain an inline module script (breaks CSP)"
            );
            assert!(
                html.contains("src=\"/__loader.js\""),
                "GET {route} expected external loader script reference: {html}"
            );
        }
    }

    server.abort();
}

#[tokio::test]
async fn loader_and_static_assets_served() {
    let ctx = common::test_ctx("http://127.0.0.1:1");
    let (addr, server) = common::spawn_http_server(ctx).await;
    let base = format!("http://{addr}");

    let (status, _, html) = get_text(&format!("{base}/")).await;
    assert_eq!(status, 200, "GET / status: {status}");

    let (loader_status, loader_headers, loader_js) = get_text(&format!("{base}/__loader.js")).await;
    assert_eq!(
        loader_status, 200,
        "GET /__loader.js status: {loader_status}"
    );
    let loader_ct = loader_headers
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    assert!(
        loader_ct.starts_with("application/javascript"),
        "loader content-type: {loader_ct:?}"
    );

    // Assets can appear in index.html (modulepreload/preload links) or in the
    // extracted external loader script (import + wasm init paths).
    let mut assets = extract_asset_paths(&html);
    assets.extend(extract_asset_paths(&loader_js));
    assets.remove("/__loader.js");

    for asset in assets {
        let (asset_status, asset_headers, _) = get_text(&format!("{base}{asset}")).await;
        assert_eq!(asset_status, 200, "GET {asset} status: {asset_status}");
        let ct = asset_headers
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        if asset.ends_with(".wasm") {
            assert_eq!(ct, "application/wasm", "MIME for {asset}");
        } else {
            assert!(
                ct.starts_with("application/javascript"),
                "MIME for {asset}: {ct:?}"
            );
        }
        let cc = asset_headers
            .get("cache-control")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert!(
            cc.contains("immutable"),
            "cache-control for {asset}: {cc:?}"
        );
    }

    if html.contains("/styles/main.css") {
        let (css_status, css_headers, _) = get_text(&format!("{base}/styles/main.css")).await;
        assert_eq!(css_status, 200, "GET /styles/main.css status: {css_status}");
        let ct = css_headers
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert!(ct.starts_with("text/css"), "CSS content-type: {ct:?}");
    }

    let (lock_status, _, _) = get_text(&format!("{base}/.trunk-lock")).await;
    assert_eq!(lock_status, 404, "/.trunk-lock must not be served");

    server.abort();
}

#[tokio::test]
async fn unknown_paths_return_404_not_spa_html() {
    let ctx = common::test_ctx("http://127.0.0.1:1");
    let (addr, server) = common::spawn_http_server(ctx).await;

    for path in ["/definitely-not-a-route", "/deepsekk", "/api/unknown"] {
        let url = format!("http://{addr}{path}");
        let resp = reqwest::get(&url).await.expect("GET unknown path");
        assert_eq!(
            resp.status(),
            404,
            "GET {path} must return 404, not SPA HTML (MCP typo safety)"
        );
    }

    server.abort();
}

#[tokio::test]
async fn api_info_exposes_public_metadata_only() {
    let ctx = common::test_ctx("http://127.0.0.1:1");
    let (addr, server) = common::spawn_http_server(ctx).await;
    let url = format!("http://{addr}/api/info");

    let resp = reqwest::get(&url).await.expect("GET /api/info");
    assert_eq!(resp.status(), 200, "GET /api/info status");
    let ct = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    assert!(ct.starts_with("application/json"), "content-type: {ct}");

    let body = resp.text().await.expect("read /api/info body");
    // Public env-var NAMES (`TAVILY_API_KEY`) and upstream header labels
    // (`X-Subscription-Token`) are intentionally included in `provider_details`;
    // assert that no credential-bearing JSON KEYS exist and no secret values
    // ("secret") appear, rather than blocklisting substring matches in labels.
    let json: serde_json::Value = serde_json::from_str(&body).expect("valid JSON from /api/info");
    fn assert_no_secret_keys(v: &serde_json::Value) {
        match v {
            serde_json::Value::Object(map) => {
                for (k, child) in map {
                    let kl = k.to_lowercase();
                    for forbidden in [
                        "api_key",
                        "apikey",
                        "secret",
                        "token",
                        "password",
                        "authorization",
                    ] {
                        assert!(
                            !kl.contains(forbidden),
                            "sensitive-looking key {k:?} in /api/info: {v}"
                        );
                    }
                    assert_no_secret_keys(child);
                }
            }
            serde_json::Value::Array(arr) => arr.iter().for_each(assert_no_secret_keys),
            _ => {}
        }
    }
    assert_no_secret_keys(&json);
    assert!(
        !body.to_lowercase().contains("secret"),
        "/api/info body must not contain secret material: {body}"
    );

    let top = json.as_object().unwrap();
    for key in top.keys() {
        assert!(
            matches!(
                key.as_str(),
                "name"
                    | "version"
                    | "providers"
                    | "provider_details"
                    | "cache_enabled"
                    | "max_concurrency"
                    | "web_enabled"
                    | "repo_url"
            ),
            "unexpected /api/info field {key:?}"
        );
    }
    assert_eq!(json["name"], "web-search-mcp");
    assert_eq!(json["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(json["web_enabled"], true);

    let providers = json["providers"]
        .as_array()
        .expect("providers must be an array");
    if cfg!(feature = "deepseek") {
        assert!(
            providers.iter().any(|p| p == "deepseek"),
            "providers must include deepseek: {providers:?}"
        );
    }
    if cfg!(feature = "brave") {
        assert!(
            providers.iter().any(|p| p == "brave"),
            "providers must include brave: {providers:?}"
        );
    }

    if let Some(details) = json["provider_details"].as_array() {
        assert_eq!(
            details.len(),
            providers.len(),
            "provider_details must match providers count"
        );
        for item in details {
            for (key, _) in item.as_object().unwrap() {
                assert!(
                    matches!(
                        key.as_str(),
                        "id" | "display_name"
                            | "path"
                            | "tools"
                            | "key_env"
                            | "auth_label"
                            | "description"
                    ),
                    "unexpected provider_details key {key:?}"
                );
            }
        }
    }

    assert!(
        json["max_concurrency"].as_u64().is_some_and(|n| n > 0),
        "max_concurrency must be a positive integer: {json}"
    );

    server.abort();
}

#[tokio::test]
async fn healthz_and_mcp_still_work_with_web_enabled() {
    let ctx = common::test_ctx("http://127.0.0.1:1");
    let (addr, server) = common::spawn_http_server(ctx).await;

    let resp = reqwest::get(format!("http://{addr}/healthz"))
        .await
        .expect("GET /healthz");
    assert_eq!(resp.status(), 200, "/healthz status");
    assert_eq!(resp.text().await.expect("healthz body"), "ok");

    #[cfg(feature = "deepseek")]
    {
        let client = common::mcp_client(&format!("http://{addr}/deepseek"), Some("sk-test")).await;
        let tools = client
            .list_tools(None)
            .await
            .expect("MCP list_tools on /deepseek with web UI enabled");
        let names: Vec<_> = tools.tools.iter().map(|t| t.name.as_ref()).collect();
        assert!(names.contains(&"web_search"), "tools: {names:?}");
        client.cancel().await.unwrap();
    }

    server.abort();
}

#[tokio::test]
async fn web_disabled_hides_ui_but_keeps_mcp_and_healthz() {
    let mut cfg = common::test_config("http://127.0.0.1:1");
    cfg.web_enabled = false;
    let _ = web_search_mcp::tls::install();
    let ctx: Arc<AppContext> = AppContext::new(cfg).expect("build AppContext");
    let (addr, server) = common::spawn_http_server(ctx).await;
    let base = format!("http://{addr}");

    let root = reqwest::get(format!("{base}/")).await.expect("GET /");
    assert_eq!(root.status(), 404, "GET / must be 404 when web UI disabled");

    let info = reqwest::get(format!("{base}/api/info"))
        .await
        .expect("GET /api/info");
    assert_eq!(
        info.status(),
        404,
        "GET /api/info must be 404 when web UI disabled"
    );

    let health = reqwest::get(format!("{base}/healthz"))
        .await
        .expect("GET /healthz");
    assert_eq!(health.status(), 200, "/healthz must stay up");
    assert_eq!(health.text().await.unwrap(), "ok");

    #[cfg(feature = "deepseek")]
    {
        let client = common::mcp_client(&format!("{base}/deepseek"), Some("sk-test")).await;
        let tools = client
            .list_tools(None)
            .await
            .expect("MCP list_tools on /deepseek with web UI disabled");
        assert!(!tools.tools.is_empty(), "MCP tools must still be served");
        client.cancel().await.unwrap();
    }

    server.abort();
}

#[tokio::test]
async fn cli_web_flag_and_env_parsing() {
    let default_cfg = AppConfig::from_cli(&Cli::parse_from(["web-search-mcp"]));
    assert!(default_cfg.web_enabled, "web UI should default to enabled");

    for args in [
        &["web-search-mcp", "--no-web"][..],
        &["web-search-mcp", "--web=false"][..],
        &["web-search-mcp", "--web", "false"][..],
        &["web-search-mcp", "--no-web", "--web"][..],
        &["web-search-mcp", "--web", "--no-web"][..],
    ] {
        let cli = Cli::parse_from(args);
        let cfg = AppConfig::from_cli(&cli);
        assert!(
            !cfg.web_enabled,
            "expected web_enabled=false for args {args:?}"
        );
    }
}
