//! Shared client-side types and helpers for the instance's own HTTP API.

use serde::{Deserialize, Serialize};

/// Non-sensitive provider metadata as returned in `/api/info.provider_details`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ProviderMeta {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub display_name: String,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub tools: Vec<String>,
    #[serde(default)]
    pub key_env: String,
    #[serde(default)]
    pub auth_label: String,
    #[serde(default)]
    pub description: String,
}

/// Must match the JSON produced by `src/web.rs` (`GET /api/info`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstanceInfo {
    pub name: String,
    pub version: String,
    pub providers: Vec<String>,
    #[serde(default)]
    pub provider_details: Vec<ProviderMeta>,
    pub cache_enabled: bool,
    pub max_concurrency: usize,
    pub web_enabled: bool,
    pub repo_url: String,
}

impl InstanceInfo {
    /// Provider metadata for UI rendering. Uses `provider_details` when present,
    /// and synthesizes any missing entries from `providers` so older backends
    /// (or minimal responses) still render every compiled provider.
    pub fn effective_provider_details(&self) -> Vec<ProviderMeta> {
        let mut out: Vec<ProviderMeta> = Vec::new();
        for raw in &self.provider_details {
            if raw.id.trim().is_empty() {
                continue;
            }
            let mut meta = raw.clone();
            normalize_provider_meta(&mut meta);
            if !out.iter().any(|m| m.id == meta.id) {
                out.push(meta);
            }
        }
        for id in &self.providers {
            let id = id.trim();
            if id.is_empty() || out.iter().any(|m| m.id == id) {
                continue;
            }
            out.push(synthesized_provider_meta(id));
        }
        out
    }

    pub fn provider_meta(&self, id: &str) -> Option<ProviderMeta> {
        self.effective_provider_details()
            .into_iter()
            .find(|m| m.id == id)
    }
}

fn normalize_provider_meta(meta: &mut ProviderMeta) {
    if meta.display_name.trim().is_empty() {
        meta.display_name = default_display_name(&meta.id);
    }
    if meta.path.trim().is_empty() {
        meta.path = format!("/{}", meta.id);
    } else if !meta.path.starts_with('/') {
        meta.path = format!("/{}", meta.path.trim_start_matches('/'));
    }
    if meta.tools.is_empty() {
        meta.tools = default_tools_for_id(&meta.id);
    }
    if meta.key_env.trim().is_empty() {
        meta.key_env = default_key_env(&meta.id);
    }
    if meta.auth_label.trim().is_empty() {
        meta.auth_label = default_auth_label(&meta.id);
    }
}

fn synthesized_provider_meta(id: &str) -> ProviderMeta {
    let mut meta = ProviderMeta {
        id: id.to_string(),
        display_name: default_display_name(id),
        path: format!("/{id}"),
        tools: default_tools_for_id(id),
        key_env: default_key_env(id),
        auth_label: default_auth_label(id),
        description: String::new(),
    };
    normalize_provider_meta(&mut meta);
    meta
}

/// MCP endpoint path for a provider (`/tavily`, etc.), always with a leading `/`.
pub fn provider_path(meta: &ProviderMeta) -> String {
    let path = meta.path.trim();
    if path.is_empty() {
        format!("/{}", meta.id)
    } else if path.starts_with('/') {
        path.to_string()
    } else {
        format!("/{path}")
    }
}

/// True when this provider can be used without an API key (e.g. self-hosted SearXNG).
pub fn key_optional(meta: &ProviderMeta) -> bool {
    meta.id == "searxng" || meta.auth_label.contains("无需") || meta.auth_label.contains("可选")
}

/// Environment variable prefix such as `TAVILY` or `SEARXNG`.
pub fn env_prefix(meta: &ProviderMeta) -> String {
    let env = meta.key_env.trim();
    if let Some(prefix) = env.strip_suffix("_API_KEY")
        && !prefix.is_empty()
    {
        return prefix.to_string();
    }
    meta.id.to_ascii_uppercase()
}

pub fn default_key_env(id: &str) -> String {
    if id == "wikipedia" {
        String::new()
    } else {
        format!("{}_API_KEY", id.to_ascii_uppercase())
    }
}

pub fn default_display_name(id: &str) -> String {
    match id {
        "deepseek" => "DeepSeek".into(),
        "brave" => "Brave Search".into(),
        "tavily" => "Tavily".into(),
        "kagi" => "Kagi".into(),
        "firecrawl" => "Firecrawl".into(),
        "exa" => "Exa".into(),
        "bocha" => "Bocha".into(),
        "zhipu" => "智谱 Web Search".into(),
        "serper" => "Serper (Google)".into(),
        "youcom" => "You.com".into(),
        "linkup" => "Linkup".into(),
        "jina" => "Jina Reader / Search".into(),
        "searxng" => "SearXNG".into(),
        "staan" => "Staan".into(),
        "marginalia" => "Marginalia".into(),
        "wikipedia" => "Wikipedia".into(),
        "ollama" => "Ollama Web Search".into(),
        other => other.to_string(),
    }
}

pub fn default_tools_for_id(id: &str) -> Vec<String> {
    let names: &[&str] = match id {
        "deepseek" => &["web_search", "image_search", "web_fetch"],
        "tavily" | "kagi" | "firecrawl" | "exa" | "jina" | "ollama" => {
            &["web_search", "web_fetch"]
        }
        "serper" => &["web_search", "image_search"],
        _ => &["web_search"],
    };
    names.iter().map(|s| (*s).to_string()).collect()
}

pub fn default_auth_label(id: &str) -> String {
    match id {
        "brave" => "X-Subscription-Token",
        "exa" => "x-api-key",
        "serper" => "X-API-KEY",
        "youcom" => "X-API-Key",
        "searxng" => "可选（无需 Key）",
        "tavily" | "firecrawl" => "可选（Keyless 或 Bearer Key）",
        "marginalia" => "可选（public 共享 Key 或个人 API-Key）",
        "wikipedia" => "无需 Key",
        _ => "Bearer",
    }
    .to_string()
}

/// Standard built-in catalogue used ONLY before `/api/info` responds (or if it
/// is unreachable) on interactive helper widgets. Once `/api/info` succeeds,
/// pages always render the actual compiled subset returned by the instance.
pub fn builtin_provider_fallback() -> Vec<ProviderMeta> {
    [
        "deepseek",
        "brave",
        "tavily",
        "kagi",
        "firecrawl",
        "exa",
        "bocha",
        "zhipu",
        "serper",
        "youcom",
        "linkup",
        "jina",
        "searxng",
        "staan",
        "marginalia",
        "wikipedia",
        "ollama",
    ]
    .into_iter()
    .map(synthesized_provider_meta)
    .collect()
}

/// Resolve the MCP endpoint path for a provider id given optional `/api/info`.
pub fn endpoint_path_for(provider_id: &str, info: &Option<InstanceInfo>) -> String {
    if let Some(info) = info
        && let Some(meta) = info.provider_details.iter().find(|m| m.id == provider_id)
    {
        return provider_path(meta);
    }
    format!("/{}", provider_id.trim_matches('/'))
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
