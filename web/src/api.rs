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

/// Badge + tooltip metadata for providers callable without a personal API key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeylessInfo {
    /// Full badge label for detail views (e.g. "支持 Keyless").
    pub label: &'static str,
    /// Compact tag inside provider chips (e.g. "免 Key").
    pub short_label: &'static str,
    /// One-line policy note (quota sharing, non-commercial terms, etc.).
    pub note: &'static str,
}

/// Badge + tooltip metadata for free allowances that require signing up for a
/// free API key. Kept strictly separate from `KeylessInfo` so "free tier" never
/// implies "no token required".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FreeTierInfo {
    pub label: &'static str,
    pub short_label: &'static str,
    pub note: &'static str,
}

/// Filter used by provider chip groups and grids to highlight free options.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FreeFilter {
    All,
    Keyless,
    FreeAllowance,
}

impl FreeFilter {
    pub fn label(self) -> &'static str {
        match self {
            Self::All => "全部",
            Self::Keyless => "免 Key 可用",
            Self::FreeAllowance => "有免费额度",
        }
    }
}

/// Filter chips shared by Home, Status, and Playground provider selectors.
pub const FREE_FILTERS: &[FreeFilter] = &[
    FreeFilter::All,
    FreeFilter::Keyless,
    FreeFilter::FreeAllowance,
];

pub fn matches_free_filter(meta: &ProviderMeta, filter: FreeFilter) -> bool {
    match filter {
        FreeFilter::All => true,
        FreeFilter::Keyless => keyless_info(meta).is_some(),
        FreeFilter::FreeAllowance => free_tier_info(meta).is_some(),
    }
}

/// Free/keyless badge metadata when the provider works without an API key.
pub fn keyless_info(meta: &ProviderMeta) -> Option<KeylessInfo> {
    let info = match meta.id.as_str() {
        "wikipedia" => KeylessInfo {
            label: "完全免 Key",
            short_label: "免 Key",
            note: "官方 MediaWiki 公开 API，无需注册、无需任何令牌（lang 可切换语言）。",
        },
        "tavily" => KeylessInfo {
            label: "支持 Keyless",
            short_label: "免 Key",
            note: "官方 Keyless 模式无需 API Key（按出口 IP 共享限流，Keyless 遇 429 不空等重试）；传个人 Key 可获独立额度。",
        },
        "firecrawl" => KeylessInfo {
            label: "支持 Keyless",
            short_label: "免 Key",
            note: "官方 v2 Keyless 无需 API Key（按出口 IP 每日限制请求数与 credits，Keyless 遇 429 不空等重试）；传个人 Key 额度更高。",
        },
        "marginalia" => KeylessInfo {
            label: "免 Key（共享 public Key）",
            short_label: "免 Key",
            note: "不填 Key 时自动使用上游共享 public Key；匿名与免费结果适用 CC-BY-NC-SA 4.0 非商用许可，商用需购买商业 Key。",
        },
        "searxng" => KeylessInfo {
            label: "自托管免 Key",
            short_label: "免 Key",
            note: "指向你自己的 SearXNG 实例（需开启 JSON format）即可免 Key；若实例开启访问保护，也可选填 Bearer Key。",
        },
        _ if meta.key_env.trim().is_empty() => KeylessInfo {
            label: "无需 Key",
            short_label: "免 Key",
            note: "该供应商无需 API Key 即可直接调用。",
        },
        _ => return None,
    };
    Some(info)
}

/// Free allowance metadata (signup required, except where noted in `note`).
pub fn free_tier_info(meta: &ProviderMeta) -> Option<FreeTierInfo> {
    let info = match meta.id.as_str() {
        "tavily" => FreeTierInfo {
            label: "每月免费套餐",
            short_label: "免费套餐",
            note: "免费 Researcher 套餐每月 1,000 credits、免绑信用卡（basic search 1 credit/次）；也可不注册直接用 Keyless。",
        },
        "staan" => FreeTierInfo {
            label: "每月免费额度",
            short_label: "免费额度",
            note: "需注册免费 API Key；官网标价每月 2,000 免费 credits（以控制台实际到账为准），仅支持 fr-fr / en-us / de-de 市场。",
        },
        "exa" => FreeTierInfo {
            label: "免费 Starter 额度",
            short_label: "免费额度",
            note: "免费注册含 Starter 额度（具体数值以 Exa 控制台为准），需 API Key。",
        },
        "firecrawl" => FreeTierInfo {
            label: "免费 Key 赠额",
            short_label: "免费赠额",
            note: "注册免费 API Key 可获 1,000 credits 赠送额度与更高限流；不注册也可直接用 Keyless。",
        },
        "ollama" => FreeTierInfo {
            label: "免费账号额度",
            short_label: "免费额度",
            note: "免费 Ollama 账号即含一定云端搜索/抓取额度（官方未公布具体次数，超额返回 402/429），需在 ollama.com 免费创建 API Key。",
        },
        "serper" => FreeTierInfo {
            label: "一次性注册赠额",
            short_label: "注册赠额",
            note: "注册一次性赠送 2,500 次查询（非每月刷新），需 API Key。",
        },
        // Brave intentionally excluded: since Feb 2026 there is no standalone
        // free plan; plans include $5 monthly credit but require a credit card.
        _ => return None,
    };
    Some(info)
}

pub fn has_free_or_keyless(meta: &ProviderMeta) -> bool {
    keyless_info(meta).is_some() || free_tier_info(meta).is_some()
}

/// Combined free/keyless notes suitable for appending to a chip `title`.
pub fn access_tooltip(meta: &ProviderMeta) -> String {
    let mut parts: Vec<&str> = Vec::new();
    if let Some(k) = keyless_info(meta) {
        parts.push(k.note);
    }
    if let Some(f) = free_tier_info(meta) {
        parts.push(f.note);
    }
    parts.join("\n")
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
        "tavily" | "kagi" | "firecrawl" | "exa" | "linkup" | "jina" | "ollama" => {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_keyless_and_free_sets_are_exact_and_disjoint_from_paid_only() {
        let all = builtin_provider_fallback();
        assert_eq!(all.len(), 17);

        let keyless: Vec<&str> = all
            .iter()
            .filter(|m| keyless_info(m).is_some())
            .map(|m| m.id.as_str())
            .collect();
        assert_eq!(
            keyless,
            vec!["tavily", "firecrawl", "searxng", "marginalia", "wikipedia"]
        );

        let free: Vec<&str> = all
            .iter()
            .filter(|m| free_tier_info(m).is_some())
            .map(|m| m.id.as_str())
            .collect();
        assert_eq!(
            free,
            vec!["tavily", "firecrawl", "exa", "serper", "staan", "ollama"]
        );

        // Brave's $5 monthly credit requires a credit card and is NOT free.
        let brave = all.iter().find(|m| m.id == "brave").unwrap();
        assert!(keyless_info(brave).is_none());
        assert!(free_tier_info(brave).is_none());
        assert!(!has_free_or_keyless(brave));

        // Every keyless entry must also agree with `key_optional`.
        for meta in &all {
            if let Some(k) = keyless_info(meta) {
                assert!(key_optional(meta), "{} missing key_optional", meta.id);
                assert!(matches_free_filter(meta, FreeFilter::Keyless));
                assert!(
                    !matches_free_filter(meta, FreeFilter::FreeAllowance)
                        || free_tier_info(meta).is_some()
                );
                assert!(!k.short_label.is_empty() && !k.note.is_empty());
            }
            if let Some(f) = free_tier_info(meta) {
                assert!(matches_free_filter(meta, FreeFilter::FreeAllowance));
                assert!(!f.short_label.is_empty() && !f.note.is_empty());
            }
            assert!(matches_free_filter(meta, FreeFilter::All));
        }
    }

    #[test]
    fn normalize_preserves_wikipedia_empty_key_env() {
        let info = InstanceInfo {
            name: "web-search-mcp".into(),
            version: "0".into(),
            providers: vec!["wikipedia".into()],
            provider_details: vec![ProviderMeta {
                id: "wikipedia".into(),
                ..ProviderMeta::default()
            }],
            cache_enabled: false,
            max_concurrency: 64,
            web_enabled: true,
            repo_url: String::new(),
        };
        let meta = info.provider_meta("wikipedia").unwrap();
        assert!(meta.key_env.is_empty());
        assert!(keyless_info(&meta).is_some());
    }
}
