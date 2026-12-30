//! Shared client-side types and helpers for the instance's own HTTP API.

use serde::{Deserialize, Serialize};

/// Must match the JSON produced by `src/web.rs` (`GET /api/info`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstanceInfo {
    pub name: String,
    pub version: String,
    pub providers: Vec<String>,
    pub cache_enabled: bool,
    pub max_concurrency: usize,
    pub web_enabled: bool,
    pub repo_url: String,
}

/// Base origin of the current page (used for same-origin API/MCP requests).
pub fn current_origin() -> String {
    web_sys::window()
        .and_then(|w| w.location().origin().ok())
        .unwrap_or_else(|| "http://127.0.0.1:8080".to_string())
}

/// Fetch `/api/info` from the current origin.
pub async fn fetch_instance_info() -> Result<InstanceInfo, String> {
    let url = format!("{}/api/info", current_origin());
    let resp = reqwest::get(url).await.map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status()));
    }
    resp.json::<InstanceInfo>().await.map_err(|e| e.to_string())
}
