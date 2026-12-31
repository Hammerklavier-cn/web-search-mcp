//! Online MCP playground: connect to any compiled `/<provider>` via Streamable HTTP,
//! inspect tools, fill arguments via a form or raw JSON, and browse results.

use leptos::prelude::*;
use serde_json::{Map, Value, json};

use crate::api::{
    FreeFilter, InstanceInfo, ProviderMeta, access_tooltip, current_origin, default_tools_for_id,
    endpoint_path_for, fetch_instance_info, has_free_or_keyless, key_optional, matches_free_filter,
    provider_path,
};
use crate::components::{
    CopyButton, FreeFilterBar, ProviderAccessBadges, ProviderAccessNotes, ProviderChipTags,
};
use crate::icons::Icon;
use crate::mcp::{FieldMap, McpSession, ToolCallOutcome, ToolInfo, fallback_tools};

// ---------------------------------------------------------------------------
// Form schema helpers
// ---------------------------------------------------------------------------

#[derive(Clone)]
enum FieldKind {
    Text,
    Textarea,
    Number,
    Select(Vec<(String, String)>),
    BoolSelect,
}

#[derive(Clone)]
struct FieldSpec {
    key: String,
    label: String,
    kind: FieldKind,
    required: bool,
    placeholder: String,
    hint: String,
}

fn spec(
    key: &str,
    label: &str,
    kind: FieldKind,
    required: bool,
    placeholder: &str,
    hint: &str,
) -> FieldSpec {
    FieldSpec {
        key: key.to_string(),
        label: label.to_string(),
        kind,
        required,
        placeholder: placeholder.to_string(),
        hint: hint.to_string(),
    }
}

fn options(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter()
        .map(|(v, l)| ((*v).to_string(), (*l).to_string()))
        .collect()
}

fn use_cache_spec() -> FieldSpec {
    spec(
        "use_cache",
        "use_cache（服务端缓存）",
        FieldKind::BoolSelect,
        false,
        "",
        "不传则由服务端配置决定。",
    )
}

fn fields_for(provider: &str, tool: &str, tools: &[ToolInfo]) -> Vec<FieldSpec> {
    match (provider, tool) {
        ("deepseek", "web_search") => vec![
            spec(
                "query",
                "query（搜索关键词）",
                FieldKind::Text,
                true,
                "例如：Rust MCP 最新进展",
                "1–10000 字符，支持 site:example.com、\"精确短语\"、lang:zh,en、after:YYYY-MM-DD 等操作符。",
            ),
            spec(
                "count",
                "count（结果数量）",
                FieldKind::Number,
                false,
                "默认 10",
                "范围 1–50，留空使用上游默认。",
            ),
            spec(
                "ori_question",
                "ori_question（原始问题）",
                FieldKind::Text,
                false,
                "触发搜索的原始用户问题",
                "帮助搜索引擎理解意图，可选。",
            ),
            spec(
                "localization",
                "localization（IP 定位）",
                FieldKind::Text,
                false,
                "例如：114.114.114.114",
                "用于优先返回本地化结果的 IP 地址，可选。",
            ),
            spec(
                "need_content",
                "need_content（抓取全文）",
                FieldKind::BoolSelect,
                false,
                "",
                "为 true 时每条结果附带网页正文 content（响应较大）。",
            ),
            use_cache_spec(),
        ],
        ("brave", "web_search") => vec![
            spec(
                "query",
                "query（搜索关键词）",
                FieldKind::Text,
                true,
                "例如：Rust MCP SDK",
                "1–600 字符且最多 75 个单词，支持 site:、filetype:pdf 等。",
            ),
            spec(
                "count",
                "count（结果数量）",
                FieldKind::Number,
                false,
                "默认 20",
                "Brave 范围 1–20（注意最大不超过 20）。",
            ),
            spec(
                "country",
                "country（国家/地区）",
                FieldKind::Select(options(&[
                    ("", "默认（US）"),
                    ("US", "US（美国）"),
                    ("CN", "CN（中国）"),
                    ("GB", "GB（英国）"),
                    ("JP", "JP（日本）"),
                    ("KR", "KR（韩国）"),
                    ("SG", "SG（新加坡）"),
                    ("FR", "FR（法国）"),
                    ("DE", "DE（德国）"),
                    ("ALL", "ALL（不限国家）"),
                ])),
                false,
                "",
                "Brave 默认 US。",
            ),
            spec(
                "search_lang",
                "search_lang（搜索语言）",
                FieldKind::Select(options(&[
                    ("", "默认（en）"),
                    ("en", "en（英语）"),
                    ("zh-hans", "zh-hans（简体中文）"),
                    ("zh-hant", "zh-hant（繁体中文）"),
                    ("ja", "ja（日语）"),
                    ("ko", "ko（韩语）"),
                    ("fr", "fr（法语）"),
                    ("de", "de（德语）"),
                    ("es", "es（西班牙语）"),
                ])),
                false,
                "",
                "Brave 默认 en。",
            ),
            spec(
                "freshness",
                "freshness（时间范围）",
                FieldKind::Select(options(&[
                    ("", "不限时间"),
                    ("pd", "pd（过去 24 小时）"),
                    ("pw", "pw（过去一周）"),
                    ("pm", "pm（过去一月）"),
                    ("py", "py（过去一年）"),
                ])),
                false,
                "",
                "自定义日期区间 YYYY-MM-DDtoYYYY-MM-DD 请用 JSON 模式。",
            ),
            spec(
                "safesearch",
                "safesearch（安全搜索）",
                FieldKind::Select(options(&[
                    ("", "默认（moderate）"),
                    ("off", "off（关闭过滤）"),
                    ("moderate", "moderate（适度）"),
                    ("strict", "strict（严格）"),
                ])),
                false,
                "",
                "Brave 默认 moderate。",
            ),
            spec(
                "offset",
                "offset（分页偏移）",
                FieldKind::Number,
                false,
                "默认 0",
                "从 0 开始的页码，范围 0–9。",
            ),
            use_cache_spec(),
        ],
        ("deepseek", "image_search") => vec![
            spec(
                "mode",
                "mode（搜索模式）",
                FieldKind::Select(options(&[
                    ("text_to_image", "text_to_image（文搜图）"),
                    ("image_to_image", "image_to_image（以图搜图）"),
                ])),
                true,
                "",
                "文搜图需填写 query；以图搜图需填写 image_url 或 image_base64。",
            ),
            spec(
                "query",
                "query（图像描述 / 辅助文本）",
                FieldKind::Text,
                false,
                "例如：雪山日出 风光摄影",
                "text_to_image 模式下必填；image_to_image 模式下为可选辅助描述。",
            ),
            spec(
                "image_url",
                "image_url（以图搜图 URL）",
                FieldKind::Text,
                false,
                "https://example.com/query-image.png",
                "仅 image_to_image 使用，与 image_base64 二选一。",
            ),
            spec(
                "image_base64",
                "image_base64（图片 base64）",
                FieldKind::Textarea,
                false,
                "纯 base64 字符串（粘贴带 data:image/...;base64, 前缀的内容会自动剥离前缀）",
                "仅 image_to_image 使用；解码后不超过 32 MiB，与 image_url 二选一。",
            ),
            spec(
                "count",
                "count（结果数量）",
                FieldKind::Number,
                false,
                "默认 10",
                "范围 1–50。",
            ),
            spec(
                "ori_question",
                "ori_question（原始问题）",
                FieldKind::Text,
                false,
                "可选原始用户问题",
                "",
            ),
            spec(
                "localization",
                "localization（IP 定位）",
                FieldKind::Text,
                false,
                "可选 IP 地址",
                "",
            ),
            spec(
                "need_content",
                "need_content（附带图文内容）",
                FieldKind::BoolSelect,
                false,
                "",
                "为 true 时返回交错的文本/图像 content 块（较大）。",
            ),
            use_cache_spec(),
        ],
        ("deepseek", "web_fetch") => vec![
            spec(
                "url",
                "url（网页地址）",
                FieldKind::Text,
                true,
                "https://example.com/article",
                "HTTP/HTTPS 链接（不能包含用户名密码），最长 8192 字符。",
            ),
            use_cache_spec(),
        ],
        _ => dynamic_fields_from_schema(tool, tools),
    }
}

fn schema_type_name(v: &Value) -> &str {
    match v {
        Value::String(s) => s.as_str(),
        Value::Array(arr) => arr
            .iter()
            .find_map(Value::as_str)
            .filter(|s| *s != "null")
            .unwrap_or("string"),
        _ => "string",
    }
}

fn dynamic_fields_from_schema(tool: &str, tools: &[ToolInfo]) -> Vec<FieldSpec> {
    let schema = tools
        .iter()
        .find(|t| t.name == tool)
        .map(|t| &t.input_schema);
    let mut out = Vec::new();
    if let Some(obj) = schema
        .and_then(|s| s.get("properties"))
        .and_then(Value::as_object)
    {
        let required_keys: Vec<&str> = schema
            .and_then(|s| s.get("required"))
            .and_then(Value::as_array)
            .map(|arr| arr.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();

        for (k, prop) in obj {
            let ty = prop.get("type").map(schema_type_name).unwrap_or("string");
            let required = required_keys.contains(&k.as_str());
            let default_val = prop.get("default").filter(|v| !v.is_null());
            let mut desc = prop
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if let Some(d) = default_val {
                let d_str = d
                    .as_str()
                    .map(str::to_string)
                    .unwrap_or_else(|| d.to_string());
                if !desc.is_empty() {
                    desc.push(' ');
                }
                desc.push_str(&format!("默认：{d_str}"));
            }
            let kind = if let Some(enums) = prop.get("enum").and_then(Value::as_array) {
                let opts: Vec<(String, String)> =
                    std::iter::once(("".to_string(), "默认（不传）".to_string()))
                        .chain(enums.iter().map(|v| {
                            let s = v
                                .as_str()
                                .map(str::to_string)
                                .unwrap_or_else(|| v.to_string());
                            (s.clone(), s)
                        }))
                        .collect();
                FieldKind::Select(opts)
            } else {
                match ty {
                    "integer" | "number" => FieldKind::Number,
                    "boolean" => FieldKind::BoolSelect,
                    _ => {
                        let long_text = k.contains("base64")
                            || k.contains("text")
                            || k.contains("content")
                            || prop.get("maxLength").and_then(Value::as_u64).unwrap_or(0) >= 2000;
                        if long_text {
                            FieldKind::Textarea
                        } else {
                            FieldKind::Text
                        }
                    }
                }
            };
            let label = if required {
                format!("{k}（必填）")
            } else {
                format!("{k}（可选）")
            };
            let placeholder = match default_val {
                Some(d) => d
                    .as_str()
                    .map(str::to_string)
                    .unwrap_or_else(|| d.to_string()),
                None => match k.as_str() {
                    "query" => "输入搜索关键词".to_string(),
                    "url" => "https://example.com".to_string(),
                    _ => String::new(),
                },
            };
            out.push(spec_owned(k, &label, kind, required, &placeholder, &desc));
        }
    }
    if out.is_empty() {
        out.push(spec(
            "query",
            "query",
            FieldKind::Text,
            false,
            "输入参数值（也可切换到 JSON 模式）",
            "该工具未返回可识别的 properties，建议使用 JSON 模式自由传参。",
        ));
    }
    out
}

fn spec_owned(
    key: &str,
    label: &str,
    kind: FieldKind,
    required: bool,
    placeholder: &str,
    hint: &str,
) -> FieldSpec {
    FieldSpec {
        key: key.to_string(),
        label: label.to_string(),
        kind,
        required,
        placeholder: placeholder.to_string(),
        hint: hint.to_string(),
    }
}

fn field_is_visible(spec_key: &str, form: &FieldMap) -> bool {
    if (spec_key == "image_url" || spec_key == "image_base64")
        && let Some(mode) = form.get("mode")
    {
        return mode == "image_to_image";
    }
    true
}

fn clean_base64(raw: &str) -> String {
    let mut s = raw.trim();
    if s.starts_with("data:")
        && let Some(idx) = s.find(";base64,")
    {
        s = &s[idx + 8..];
    }
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

/// Collect form values into JSON arguments. Non-required empty fields are omitted.
fn collect_form_arguments(
    specs: &[FieldSpec],
    form: &FieldMap,
    strict: bool,
) -> Result<Map<String, Value>, String> {
    let mut map = Map::new();
    for field in specs {
        let key = field.key.as_str();
        if !field_is_visible(key, form) {
            continue;
        }
        let raw = form.get(key).map(String::as_str).unwrap_or("");
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            if field.required && strict {
                return Err(format!("请填写必填参数 `{key}`"));
            }
            continue;
        }
        let value = match field.kind {
            FieldKind::Number => {
                if let Ok(n) = trimmed.parse::<u64>() {
                    json!(n)
                } else if let Ok(n) = trimmed.parse::<i64>() {
                    json!(n)
                } else if let Ok(n) = trimmed.parse::<f64>() {
                    json!(n)
                } else {
                    if strict {
                        return Err(format!("参数 `{key}` 必须是数字，当前值为 `{trimmed}`"));
                    }
                    continue;
                }
            }
            FieldKind::BoolSelect => match trimmed {
                "true" => Value::Bool(true),
                "false" => Value::Bool(false),
                _ => continue,
            },
            _ if key == "image_base64" => Value::String(clean_base64(raw)),
            _ => Value::String(trimmed.to_string()),
        };
        map.insert(key.to_string(), value);
    }

    if strict {
        for field in specs {
            if !field_is_visible(&field.key, form) {
                continue;
            }
            if field.required
                && !matches!(field.kind, FieldKind::BoolSelect)
                && !map.contains_key(&field.key)
            {
                return Err(format!("请填写必填参数 `{}`", field.key));
            }
        }
        if let Some(mode) = map.get("mode").and_then(Value::as_str)
            && mode == "image_to_image"
        {
            let has_url = map.get("image_url").is_some();
            let has_b64 = map.get("image_base64").is_some();
            if has_url == has_b64 {
                return Err(
                    "image_to_image 模式必须且只能填写 `image_url` 或 `image_base64` 其中一项（请勿同时填写）"
                        .into(),
                );
            }
        }
    }

    Ok(map)
}

fn default_form_for(specs: &[FieldSpec]) -> FieldMap {
    let mut map = FieldMap::new();
    for field in specs {
        if field.key == "mode" {
            let initial = match &field.kind {
                FieldKind::Select(opts) => opts
                    .iter()
                    .map(|(v, _)| v.as_str())
                    .find(|v| !v.is_empty())
                    .unwrap_or("text_to_image")
                    .to_string(),
                _ => "text_to_image".to_string(),
            };
            map.insert("mode".to_string(), initial);
        }
    }
    map
}

fn default_json_for_tool(tool: &str, specs: &[FieldSpec], provider: &str) -> String {
    if provider == "deepseek" || provider == "brave" {
        return default_json_for(tool);
    }
    let mut map = Map::new();
    for field in specs {
        if !field.required {
            continue;
        }
        let val = match field.key.as_str() {
            "query" => Some(Value::String("Rust MCP 最新进展".into())),
            "url" => Some(Value::String("https://example.com".into())),
            _ => match &field.kind {
                FieldKind::Select(opts) => opts
                    .iter()
                    .map(|(v, _)| v.clone())
                    .find(|v| !v.is_empty())
                    .map(Value::String),
                FieldKind::Number => Some(json!(5)),
                _ => None,
            },
        };
        if let Some(v) = val {
            map.insert(field.key.clone(), v);
        }
    }
    serde_json::to_string_pretty(&Value::Object(map)).unwrap_or_else(|_| "{}".into())
}

fn default_json_for(tool: &str) -> String {
    let val = match tool {
        "image_search" => json!({"mode": "text_to_image", "query": "自然风光 摄影"}),
        "web_fetch" => json!({"url": "https://example.com"}),
        _ => json!({"query": ""}),
    };
    serde_json::to_string_pretty(&val).unwrap_or_else(|_| "{}".to_string())
}

fn sync_json_from_form(specs: &[FieldSpec], form: &FieldMap) -> String {
    match collect_form_arguments(specs, form, false) {
        Ok(map) => {
            serde_json::to_string_pretty(&Value::Object(map)).unwrap_or_else(|_| "{}".into())
        }
        Err(_) => "{}".into(),
    }
}

fn apply_example(form_sig: RwSignal<FieldMap>, pairs: &[(&str, &str)]) {
    let mut next = form_sig.get_untracked();
    for (k, v) in pairs {
        next.insert((*k).to_string(), (*v).to_string());
    }
    form_sig.set(next);
}

fn examples_for(
    provider: &str,
    tool: &str,
) -> Vec<(&'static str, Vec<(&'static str, &'static str)>)> {
    match (provider, tool) {
        ("deepseek", "web_search") => vec![
            (
                "科技新闻",
                vec![("query", "人工智能 大模型 最新进展"), ("count", "5")],
            ),
            (
                "站点限定搜索",
                vec![
                    ("query", "site:github.com rust mcp server"),
                    ("count", "10"),
                ],
            ),
            (
                "学术精确短语",
                vec![
                    ("query", "\"mixture of experts\" lang:en"),
                    ("need_content", "true"),
                ],
            ),
        ],
        ("brave", "web_search") => vec![
            (
                "Rust 生态",
                vec![
                    ("query", "rust mcp sdk"),
                    ("country", "US"),
                    ("search_lang", "en"),
                ],
            ),
            (
                "中文搜索",
                vec![
                    ("query", "Rust 异步运行时"),
                    ("country", "CN"),
                    ("search_lang", "zh-hans"),
                    ("count", "10"),
                ],
            ),
            (
                "近一周新闻",
                vec![
                    ("query", "web search protocol"),
                    ("freshness", "pw"),
                    ("safesearch", "moderate"),
                ],
            ),
        ],
        ("deepseek", "image_search") => vec![
            (
                "文搜图·风景",
                vec![
                    ("mode", "text_to_image"),
                    ("query", "雪山 日出 风景摄影"),
                    ("count", "6"),
                ],
            ),
            (
                "文搜图·插画",
                vec![
                    ("mode", "text_to_image"),
                    ("query", "赛博朋克城市 夜景 插画"),
                    ("count", "8"),
                ],
            ),
            (
                "以图搜图模板",
                vec![
                    ("mode", "image_to_image"),
                    ("image_url", "https://example.com/sample.jpg"),
                    ("query", ""),
                ],
            ),
        ],
        ("deepseek", "web_fetch") => vec![
            ("抓取示例页", vec![("url", "https://example.com")]),
            (
                "抓取 Rust 官网",
                vec![("url", "https://www.rust-lang.org/")],
            ),
        ],
        ("staan", "web_search") => vec![
            (
                "英文开源搜索",
                vec![
                    ("query", "open source llms"),
                    ("market", "en-us"),
                    ("count", "5"),
                ],
            ),
            (
                "法语科技新闻",
                vec![("query", "intelligence artificielle"), ("market", "fr-fr")],
            ),
            (
                "德语技术文档",
                vec![("query", "rust programmiersprache"), ("market", "de-de")],
            ),
        ],
        (_, "web_search") => vec![
            (
                "通用搜索示例",
                vec![("query", "web search MCP server"), ("count", "5")],
            ),
            (
                "中文关键词",
                vec![("query", "人工智能 最新进展"), ("count", "10")],
            ),
        ],
        (_, "web_fetch") => vec![
            ("抓取示例页", vec![("url", "https://example.com")]),
            (
                "抓取 Rust 官网",
                vec![("url", "https://www.rust-lang.org/")],
            ),
        ],
        _ => Vec::new(),
    }
}

fn tool_summary_zh(provider: &str, name: &str) -> String {
    match (provider, name) {
        ("deepseek", "web_search") => "DeepSeek 网页搜索".into(),
        ("deepseek", "image_search") => "DeepSeek 图片搜索（文搜图 / 以图搜图）".into(),
        ("deepseek", "web_fetch") => "抓取网页正文（Markdown）".into(),
        ("brave", "web_search") => "Brave 网页搜索（仅支持 web_search）".into(),
        (_, "web_search") => format!("{provider} 网页搜索"),
        (_, "image_search") => format!("{provider} 图片搜索"),
        (_, "web_fetch") => format!("{provider} 网页抓取（Markdown）"),
        _ => format!("{provider} · {name}（MCP 工具）"),
    }
}

fn meta_for(info: &Option<InstanceInfo>, provider_id: &str) -> Option<ProviderMeta> {
    info.as_ref().and_then(|i| i.provider_meta(provider_id))
}

fn tool_names_for(provider_id: &str, info: &Option<InstanceInfo>) -> Vec<String> {
    meta_for(info, provider_id)
        .map(|m| m.tools)
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| default_tools_for_id(provider_id))
}

// ---------------------------------------------------------------------------
// Page component
// ---------------------------------------------------------------------------

#[component]
pub fn Playground() -> impl IntoView {
    let provider = RwSignal::new(String::from("deepseek"));
    let api_key = RwSignal::new(String::new());
    let show_key = RwSignal::new(false);
    let base_url = RwSignal::new(current_origin());

    let instance_info: RwSignal<Option<InstanceInfo>> = RwSignal::new(None);
    let info_unavailable = RwSignal::new(false);

    let session: RwSignal<Option<McpSession>> = RwSignal::new(None);
    // Cached config tuple (base_url, endpoint_path, api_key) used only in memory to
    // decide whether the open session may be reused for a call.
    let session_cfg: RwSignal<Option<(String, String, String)>> = RwSignal::new(None);

    let tools: RwSignal<Vec<ToolInfo>> = RwSignal::new(fallback_tools("deepseek", &[]));
    let tools_from_server = RwSignal::new(false);
    let connected = RwSignal::new(false);
    let selected_tool = RwSignal::new(String::from("web_search"));
    let connecting = RwSignal::new(false);
    let connect_error: RwSignal<Option<String>> = RwSignal::new(None);
    let sidebar_expanded = RwSignal::new(
        web_sys::window()
            .and_then(|w| w.inner_width().ok())
            .and_then(|v| v.as_f64())
            .map(|w| w > 900.0)
            .unwrap_or(true),
    );

    let json_mode = RwSignal::new(false);
    let form = RwSignal::new(FieldMap::new());
    let json_text = RwSignal::new(default_json_for("web_search"));
    let json_error: RwSignal<Option<String>> = RwSignal::new(None);

    let calling = RwSignal::new(false);
    let call_error: RwSignal<Option<String>> = RwSignal::new(None);
    let result: RwSignal<Option<ToolCallOutcome>> = RwSignal::new(None);
    let last_tool_name = RwSignal::new(String::from("web_search"));

    leptos::task::spawn_local(async move {
        match fetch_instance_info().await {
            Ok(info) => {
                if !connected.get_untracked() && !tools_from_server.get_untracked() {
                    let cur = provider.get_untracked();
                    let names = tool_names_for(&cur, &Some(info.clone()));
                    let fallback = fallback_tools(&cur, &names);
                    let keep_tool = selected_tool.get_untracked();
                    let next_tool = if fallback.iter().any(|t| t.name == keep_tool) {
                        keep_tool
                    } else {
                        let first = fallback
                            .first()
                            .map(|t| t.name.clone())
                            .unwrap_or_else(|| "web_search".into());
                        selected_tool.set(first.clone());
                        first
                    };
                    let specs = fields_for(&cur, &next_tool, &fallback);
                    form.set(default_form_for(&specs));
                    json_text.set(default_json_for_tool(&next_tool, &specs, &cur));
                    tools.set(fallback);
                }
                instance_info.set(Some(info));
            }
            Err(_) => info_unavailable.set(true),
        }
    });

    let provider_available = Memo::new(move |_| match instance_info.get() {
        Some(info) => info.providers.iter().any(|p| *p == provider.get()),
        None => true,
    });

    let current_path = Memo::new(move |_| endpoint_path_for(&provider.get(), &instance_info.get()));

    let current_meta = Memo::new(move |_| meta_for(&instance_info.get(), &provider.get()));

    let current_key_optional = Memo::new(move |_| {
        current_meta
            .get()
            .map(|m| key_optional(&m))
            .unwrap_or(false)
    });

    let prov_filter = RwSignal::new(FreeFilter::All);

    let endpoint_preview =
        Memo::new(move |_| McpSession::new(base_url.get(), &current_path.get(), "").endpoint_url());

    // Manual connect: initialize + notifications/initialized + tools/list.
    let do_connect = move |_| {
        if connecting.get_untracked() || !provider_available.get_untracked() {
            return;
        }
        let base = base_url.get_untracked().trim().to_string();
        if base.is_empty() {
            connect_error.set(Some("服务地址不能为空".into()));
            return;
        }
        let prov = provider.get_untracked();
        let path = endpoint_path_for(&prov, &instance_info.get_untracked());
        let key = api_key.get_untracked();
        connecting.set(true);
        connect_error.set(None);
        leptos::task::spawn_local(async move {
            let mut s = McpSession::new(base.clone(), &path, key.clone());
            match s.initialize().await {
                Ok(init_res) => {
                    session.set(Some(s.clone()));
                    session_cfg.set(Some((base, path.clone(), key)));
                    connected.set(true);
                    let _ = &init_res; // initialize result already validated by McpSession
                    match s.list_tools().await {
                        Ok(list) if !list.is_empty() => {
                            let names: Vec<String> = list.iter().map(|t| t.name.clone()).collect();
                            let cur = selected_tool.get_untracked();
                            let next_tool = if names.contains(&cur) {
                                cur
                            } else {
                                names
                                    .first()
                                    .cloned()
                                    .unwrap_or_else(|| "web_search".into())
                            };
                            // Always rebuild form specs from the real server schemas:
                            // otherwise switching between providers that share a
                            // tool name (e.g. web_search) keeps fallback-only fields.
                            let specs = fields_for(&prov, &next_tool, &list);
                            let mut next_form = default_form_for(&specs);
                            let prev_form = form.get_untracked();
                            for spec in &specs {
                                if let Some(val) =
                                    prev_form.get(&spec.key).filter(|v| !v.is_empty())
                                {
                                    next_form.insert(spec.key.clone(), val.clone());
                                }
                            }
                            json_text.set(default_json_for_tool(&next_tool, &specs, &prov));
                            form.set(next_form);
                            selected_tool.set(next_tool);
                            tools.set(list);
                            tools_from_server.set(true);
                            connect_error.set(None);
                        }
                        Ok(_) => {
                            // Server advertised zero tools (e.g. an early build):
                            // keep the metadata-derived fallback directory visible.
                            tools_from_server.set(false);
                            let fallback_names =
                                tool_names_for(&prov, &instance_info.get_untracked());
                            tools.set(fallback_tools(&prov, &fallback_names));
                            let fb_tools = tools.get_untracked();
                            let cur = selected_tool.get_untracked();
                            if !fb_tools.iter().any(|t| t.name == cur)
                                && let Some(first_name) = fb_tools.first().map(|t| t.name.clone())
                            {
                                select_tool(
                                    first_name,
                                    &prov,
                                    tools,
                                    selected_tool,
                                    form,
                                    json_text,
                                );
                            }
                            connect_error.set(None);
                        }
                        Err(e) => {
                            tools_from_server.set(false);
                            connect_error.set(Some(format!(
                                "握手成功，但 tools/list 加载失败：{e}（已保留元数据工具目录，你仍可尝试调用）"
                            )));
                        }
                    }
                    session.set(Some(s));
                }
                Err(e) => {
                    connected.set(false);
                    session.set(None);
                    session_cfg.set(None);
                    connect_error.set(Some(e));
                }
            }
            connecting.set(false);
        });
    };

    let select_provider = move |p: String| {
        if provider.get_untracked() == p {
            return;
        }
        provider.set(p.clone());
        session.set(None);
        session_cfg.set(None);
        connected.set(false);
        tools_from_server.set(false);
        connect_error.set(None);
        let names = tool_names_for(&p, &instance_info.get_untracked());
        let fallback = fallback_tools(&p, &names);
        let next_tool = fallback
            .iter()
            .find(|t| t.name == "web_search")
            .or_else(|| fallback.first())
            .map(|t| t.name.clone())
            .unwrap_or_else(|| "web_search".to_string());
        let specs = fields_for(&p, &next_tool, &fallback);
        form.set(default_form_for(&specs));
        json_text.set(default_json_for_tool(&next_tool, &specs, &p));
        selected_tool.set(next_tool);
        tools.set(fallback);
        json_error.set(None);
        result.set(None);
        call_error.set(None);
    };

    let switch_input_mode = move |to_json: bool| {
        json_error.set(None);
        if to_json {
            if !json_mode.get_untracked() {
                let prov = provider.get_untracked();
                let tool = selected_tool.get_untracked();
                let specs = fields_for(&prov, &tool, &tools.get_untracked());
                json_text.set(sync_json_from_form(&specs, &form.get_untracked()));
                json_mode.set(true);
            }
        } else if json_mode.get_untracked() {
            let raw = json_text.get_untracked();
            match serde_json::from_str::<Value>(&raw) {
                Ok(Value::Object(map)) => {
                    let prov = provider.get_untracked();
                    let tool = selected_tool.get_untracked();
                    let specs = fields_for(&prov, &tool, &tools.get_untracked());
                    let mut next = default_form_for(&specs);
                    for (k, v) in map {
                        match v {
                            Value::String(s) => {
                                next.insert(k, s);
                            }
                            Value::Number(n) => {
                                next.insert(k, n.to_string());
                            }
                            Value::Bool(b) => {
                                next.insert(k, b.to_string());
                            }
                            Value::Null => {
                                next.insert(k, String::new());
                            }
                            other => {
                                // Non-scalar values stay as compact JSON text for convenience.
                                next.insert(k, other.to_string());
                            }
                        }
                    }
                    form.set(next);
                    json_mode.set(false);
                }
                Ok(_) => {
                    json_error.set(Some(
                        "JSON 根节点不是对象 `{...}`，无法切换到表单模式".into(),
                    ));
                }
                Err(e) => {
                    json_error.set(Some(format!(
                        "当前 JSON 存在语法错误，无法切换到表单模式：{e}"
                    )));
                }
            }
        }
    };

    let execute_call = move |_| {
        if calling.get_untracked() || !provider_available.get_untracked() {
            return;
        }
        let prov = provider.get_untracked();
        let tool = selected_tool.get_untracked();
        let base = base_url.get_untracked().trim().to_string();
        if base.is_empty() {
            call_error.set(Some("服务地址不能为空（在左侧高级设置中检查）".into()));
            return;
        }
        let key = api_key.get_untracked();

        let arguments = if json_mode.get_untracked() {
            match serde_json::from_str::<Value>(&json_text.get_untracked()) {
                Ok(Value::Object(map)) => {
                    json_error.set(None);
                    map
                }
                Ok(_) => {
                    let msg = "arguments JSON 根节点必须是对象（形如 {\"query\": ...}），不能是数组或标量".to_string();
                    json_error.set(Some(msg.clone()));
                    call_error.set(Some(msg));
                    return;
                }
                Err(e) => {
                    let msg = format!("arguments JSON 语法错误：{e}（请检查引号、逗号与括号配对）");
                    json_error.set(Some(msg.clone()));
                    call_error.set(Some(msg));
                    return;
                }
            }
        } else {
            let specs = fields_for(&prov, &tool, &tools.get_untracked());
            match collect_form_arguments(&specs, &form.get_untracked(), true) {
                Ok(map) => {
                    // Keep JSON view in sync for later mode switch or inspection.
                    json_text.set(
                        serde_json::to_string_pretty(&Value::Object(map.clone()))
                            .unwrap_or_else(|_| "{}".into()),
                    );
                    map
                }
                Err(e) => {
                    call_error.set(Some(e));
                    return;
                }
            }
        };

        call_error.set(None);
        calling.set(true);
        last_tool_name.set(tool.clone());
        let path = endpoint_path_for(&prov, &instance_info.get_untracked());
        let cfg_key = (base.clone(), path.clone(), key.clone());

        leptos::task::spawn_local(async move {
            // Reuse initialized session if endpoint/provider/key unchanged; otherwise handshake first.
            let cached = session
                .get_untracked()
                .filter(|_| session_cfg.get_untracked().as_ref() == Some(&cfg_key));
            let mut s = match cached {
                Some(existing) if existing.is_initialized() => existing,
                _ => {
                    let mut fresh = McpSession::new(base.clone(), &path, key.clone());
                    if let Err(e) = fresh.initialize().await {
                        call_error.set(Some(format!("自动握手失败：{e}")));
                        calling.set(false);
                        connected.set(false);
                        session.set(None);
                        session_cfg.set(None);
                        return;
                    }
                    session_cfg.set(Some(cfg_key));
                    // Best-effort tools/list so tool dropdown reflects server truth.
                    if let Ok(list) = fresh.list_tools().await
                        && !list.is_empty()
                    {
                        tools.set(list);
                        tools_from_server.set(true);
                    }
                    fresh
                }
            };
            connected.set(true);
            connect_error.set(None);
            session.set(Some(s.clone()));

            match s.call_tool(&tool, arguments).await {
                Ok(outcome) => {
                    result.set(Some(outcome));
                    call_error.set(None);
                }
                Err(e) => {
                    // A 4xx/session error may leave session state stale; allow clean retry next time.
                    call_error.set(Some(e));
                    result.set(None);
                }
            }
            session.set(Some(s));
            calling.set(false);
        });
    };

    let clear_result = move |_| {
        result.set(None);
        call_error.set(None);
        json_error.set(None);
    };

    view! {
        <div class="md-page-head pg-head">
            <div class="md-row pg-eyebrow-row">
                <span class="md-badge md-badge-info"><Icon name="bolt" /> "Playground"</span>
                <span class="md-muted">"Streamable HTTP · 无状态 MCP 调试"</span>
            </div>
            <h1>"在线调试台"</h1>
            <p>
                "直接在浏览器里连接当前实例任意已编译供应商的 MCP 端点（/deepseek、/brave、/tavily、/serper 等）。工具列表与表单参数优先根据 tools/list 的 inputSchema 动态生成，支持一键自动握手与原始 JSON 模式。"
            </p>
        </div>

        <div class="md-banner pg-security-banner">
            <Icon name="shield" />
            <div>
                <strong>"密钥安全说明："</strong>
                "API Key 仅保存在当前页面内存中，随请求通过 "
                <code>"Authorization: Bearer"</code>
                " 直接发往 MCP 端点，服务端不存储 Key。不会写入 localStorage / Cookie，刷新或关闭页面即清除。"
                {move || if info_unavailable.get() {
                    view! { <div class="pg-muted-sm">"（未能读取 /api/info，Provider 编译状态将以服务端实际响应为准。）"</div> }.into_any()
                } else {
                    ().into_any()
                }}
            </div>
        </div>

        <div class="pg-layout">
            <!-- Left configuration sidebar -->
            <aside class="pg-sidebar">
                <div class=move || if sidebar_expanded.get() { "md-card-outlined pg-card" } else { "md-card-outlined pg-card pg-sidebar-collapsed" }>
                    <div class="pg-card-head pg-sidebar-head">
                        <h2><Icon name="tune" /> "连接与凭证"</h2>
                        <div class="pg-sidebar-head-side">
                            {move || if connected.get() {
                                view! {
                                    <span class="md-badge md-badge-success">
                                        "已连接 · " {move || tools.get().len()} " 个工具"
                                    </span>
                                }.into_any()
                            } else {
                                view! { <span class="md-badge">"未连接（调用时自动握手）"</span> }.into_any()
                            }}
                            <button
                                type="button"
                                class="md-btn md-btn-text pg-sidebar-toggle"
                                aria-expanded=move || sidebar_expanded.get().to_string()
                                aria-controls="pg-sidebar-body"
                                on:click=move |_| sidebar_expanded.update(|v| *v = !*v)
                            >
                                {move || if sidebar_expanded.get() { "收起配置" } else { "展开配置" }}
                            </button>
                        </div>
                    </div>

                    <div class="pg-sidebar-collapsed-summary">
                        <div class="pg-sidebar-summary-row">
                            <strong>{move || {
                                let fallback = provider.get();
                                current_meta.get().map(|m| m.display_name).unwrap_or(fallback)
                            }}</strong>
                            <code>{move || current_path.get()}</code>
                        </div>
                        <span class="md-hint">
                            {move || if api_key.get().trim().is_empty() { "未填写 API Key" } else { "已填写 API Key" }}
                            " · 点「展开配置」切换供应商或修改凭证"
                        </span>
                    </div>

                    <div
                        id="pg-sidebar-body"
                        class=move || if sidebar_expanded.get() { "pg-sidebar-body" } else { "pg-sidebar-body pg-sidebar-body-collapsed" }
                    >
                    <div class="md-field">
                        <span class="md-label">"Provider（MCP 端点路径）"</span>
                        <FreeFilterBar filter=prov_filter compact=true />
                        <div class="pg-prov-grid" role="group" aria-label="Provider 选择">
                            {move || match instance_info.get() {
                                Some(info) => info.effective_provider_details().into_iter()
                                    .filter(|p| matches_free_filter(p, prov_filter.get()))
                                    .map(|p| {
                                        let pid_data = p.id.clone();
                                        let pid_cls = p.id.clone();
                                        let pid_click = p.id.clone();
                                        let label = p.display_name.clone();
                                        let extra = access_tooltip(&p);
                                        let title = if extra.is_empty() {
                                            format!("{}（{}）· 上游鉴权：{}", label, provider_path(&p), p.auth_label)
                                        } else {
                                            format!("{}（{}）· 上游鉴权：{}\n{}", label, provider_path(&p), p.auth_label, extra)
                                        };
                                        let tags_meta = p.clone();
                                        view! {
                                            <button
                                                type="button"
                                                data-provider-id=pid_data
                                                class=move || if provider.get() == pid_cls { "md-chip md-chip-active pg-prov-chip" } else { "md-chip pg-prov-chip" }
                                                title=title
                                                on:click=move |_| select_provider(pid_click.clone())
                                            >
                                                {label}
                                                <ProviderChipTags meta=tags_meta />
                                            </button>
                                        }
                                    }).collect_view().into_any(),
                                None => view! {
                                    <span class="md-hint">"正在读取实例已编译的 Provider 列表…"</span>
                                }.into_any(),
                            }}
                        </div>
                        <div class="pg-endpoint-line">
                            <span class="md-hint">"端点路径："<code data-testid="pg-endpoint-path">{move || current_path.get()}</code></span>
                        </div>
                        {move || current_meta.get().map(|m| {
                            if has_free_or_keyless(&m) {
                                view! {
                                    <div class="pg-access-summary">
                                        <ProviderAccessBadges meta=m.clone() />
                                        <ProviderAccessNotes meta=m />
                                    </div>
                                }.into_any()
                            } else {
                                ().into_any()
                            }
                        })}
                    </div>

                    {move || if !provider_available.get() {
                        view! {
                            <div class="md-banner md-banner-warn pg-inline-banner">
                                <Icon name="warning" />
                                <div>"当前二进制未编译该 provider（Cargo feature 未启用），无法调用。请切换到另一个已启用的 provider，或使用对应 feature 重新编译。"</div>
                            </div>
                        }.into_any()
                    } else {
                        ().into_any()
                    }}

                    <div class="md-field">
                        <label class="md-label" for="pg-api-key">
                            {move || if current_key_optional.get() { "API Key（可选 · 默认无需 Key）" } else { "API Key（Bearer 凭证）" }}
                        </label>
                        <div class="pg-key-wrap">
                            <input
                                id="pg-api-key"
                                class="md-input"
                                type=move || if show_key.get() { "text" } else { "password" }
                                placeholder=move || {
                                    let cur = provider.get();
                                    let meta = current_meta.get();
                                    match cur.as_str() {
                                        "deepseek" => "sk-...".to_string(),
                                        "brave" => "BSA...（Brave Subscription Token）".to_string(),
                                        _ if current_key_optional.get() => "可选：该上游默认无需 API Key，可留空".to_string(),
                                        _ => meta.map(|m| format!("填入 {} 的 API Key（上游鉴权：{}）", m.display_name, m.auth_label)).unwrap_or_else(|| "填入该供应商的 API Key".to_string()),
                                    }
                                }
                                autocomplete="off"
                                spellcheck="false"
                                prop:value=move || api_key.get()
                                on:input=move |ev| api_key.set(event_target_value(&ev))
                            />
                            <button
                                type="button"
                                class="pg-key-eye"
                                title=move || if show_key.get() { "隐藏 Key" } else { "显示 Key" }
                                aria-label="切换 Key 可见性"
                                on:click=move |_| show_key.update(|v| *v = !*v)
                            >
                                {move || if show_key.get() { "隐藏" } else { "显示" }}
                            </button>
                        </div>
                        <div class="pg-between-sm">
                            <span class="md-hint">
                                {move || if api_key.get().trim().is_empty() {
                                    if current_key_optional.get() {
                                        "未填写 Key：将以无凭证请求调用（适用于免 Key 实例）"
                                    } else {
                                        "尚未填写 Key，调用时服务端会返回凭证错误提示"
                                    }
                                } else {
                                    "已填写 Key（仅存内存）"
                                }}
                            </span>
                            <button
                                type="button"
                                class="md-btn md-btn-text pg-btn-sm"
                                on:click=move |_| {
                                    api_key.set(String::new());
                                    show_key.set(false);
                                    session.set(None);
                                    session_cfg.set(None);
                                    connected.set(false);
                                    result.set(None);
                                    call_error.set(None);
                                }
                            >
                                "清空"
                            </button>
                        </div>
                        {move || current_meta.get().map(|m| view! {
                            <span class="md-hint pg-upstream-auth-hint">
                                {format!("上游鉴权方式：{}（MCP 请求统一通过 Authorization: Bearer 头传递凭证）", m.auth_label)}
                            </span>
                        })}
                    </div>

                    <details class="pg-advanced">
                        <summary>"高级设置（服务地址）"</summary>
                        <div class="md-field pg-mt-2">
                            <label class="md-label" for="pg-base-url">"基础服务地址（不含 /<provider> 路径）"</label>
                            <input
                                id="pg-base-url"
                                class="md-input"
                                type="url"
                                placeholder="http://127.0.0.1:8080"
                                spellcheck="false"
                                prop:value=move || base_url.get()
                                on:input=move |ev| base_url.set(event_target_value(&ev))
                            />
                            <span class="md-hint">
                                "完整请求地址："<code>{move || endpoint_preview.get()}</code>
                            </span>
                            <span class="md-hint">
                                "强烈建议保持默认同源地址。内嵌页面的 CSP 为 "<code>"connect-src 'self'"</code>"，跨源调试会被浏览器拦截（CORS 或 CSP）。"
                            </span>
                        </div>
                    </details>

                    <div class="pg-actions-col">
                        <button
                            type="button"
                            class="md-btn md-btn-tonal pg-btn-block"
                            disabled=move || connecting.get() || !provider_available.get()
                            on:click=do_connect
                        >
                            <Icon name="bolt" />
                            {move || if connecting.get() {
                                "连接中…"
                            } else if connected.get() {
                                "重新连接 / 刷新工具列表"
                            } else {
                                "连接并加载工具"
                            }}
                        </button>
                    </div>

                    {move || connect_error.get().map(|err| view! {
                        <div class="md-banner md-banner-error pg-inline-banner pg-mt-3">
                            <Icon name="warning" />
                            <div class="pg-pre-wrap">{err}</div>
                        </div>
                    })}
                    </div>
                </div>
            </aside>

            <!-- Right tools + results -->
            <div class="pg-right">
                <section class="md-card-outlined pg-card">
                    <div class="pg-card-head pg-wrap">
                        <h2><Icon name="code" /> "工具调用"</h2>
                        <span class="pg-muted-sm">
                            {move || {
                                let src = if tools_from_server.get() {
                                    "tools/list 实时返回"
                                } else if connected.get() {
                                    "元数据工具目录（tools/list 未返回非空列表）"
                                } else {
                                    "元数据工具目录（连接后以 tools/list 为准）"
                                };
                                format!("{} · 来源：{src}", tool_summary_zh(&provider.get(), &selected_tool.get()))
                            }}
                        </span>
                    </div>

                    <div class="md-field">
                        <label class="md-label" for="pg-tool-select">"选择工具"</label>
                        <select
                            id="pg-tool-select"
                            class="md-select"
                            prop:value=move || selected_tool.get()
                            on:change=move |ev| {
                                let name = event_target_value(&ev);
                                let prov = provider.get_untracked();
                                select_tool(name, &prov, tools, selected_tool, form, json_text);
                                call_error.set(None);
                            }
                        >
                            {move || {
                                let list = tools.get();
                                list.into_iter().map(|t| {
                                    let name_val = t.name.clone();
                                    let name_sel = t.name.clone();
                                    view! {
                                        <option
                                            value=name_val
                                            prop:selected=move || selected_tool.get() == name_sel
                                        >
                                            {t.name.clone()}
                                        </option>
                                    }
                                }).collect_view()
                            }}
                        </select>
                        {move || {
                            tools
                                .get()
                                .into_iter()
                                .find(|t| t.name == selected_tool.get())
                                .map(|t| {
                                    let desc = t.description.trim().to_string();
                                    if desc.is_empty() {
                                        view! {
                                            <p class="md-hint pg-tool-desc">"暂无工具描述"</p>
                                        }
                                        .into_any()
                                    } else {
                                        view! {
                                            <p class="md-hint pg-tool-desc">{desc}</p>
                                        }
                                        .into_any()
                                    }
                                })
                        }}
                    </div>

                    <!-- Mode tabs -->
                    <div class="md-tabs pg-mode-tabs">
                        <button
                            type="button"
                            class="md-tab"
                            class:md-tab-active=move || !json_mode.get()
                            on:click=move |_| switch_input_mode(false)
                        >
                            "表单模式"
                        </button>
                        <button
                            type="button"
                            class="md-tab"
                            class:md-tab-active=move || json_mode.get()
                            on:click=move |_| switch_input_mode(true)
                        >
                            "JSON 模式"
                        </button>
                    </div>

                    {move || {
                        let prov = provider.get();
                        let tool = selected_tool.get();
                        if json_mode.get() {
                            view! {
                                <div class="md-field">
                                    <div class="md-between md-row">
                                        <label class="md-label" for="pg-json-args">"arguments JSON（工具参数对象）"</label>
                                        <button
                                            type="button"
                                            class="md-btn md-btn-text pg-btn-sm"
                                            on:click=move |_| {
                                                if let Ok(val) = serde_json::from_str::<Value>(&json_text.get_untracked()) {
                                                    if let Ok(pretty) = serde_json::to_string_pretty(&val) {
                                                        json_text.set(pretty);
                                                        json_error.set(None);
                                                    }
                                                } else {
                                                    json_error.set(Some("当前内容不是合法 JSON，无法格式化".into()));
                                                }
                                            }
                                        >
                                            "格式化 JSON"
                                        </button>
                                    </div>
                                    <textarea
                                        id="pg-json-args"
                                        class="md-textarea"
                                        rows="9"
                                        spellcheck="false"
                                        placeholder="{\"query\": \"example\"}"
                                        prop:value=move || json_text.get()
                                        on:input=move |ev| {
                                            json_text.set(event_target_value(&ev));
                                            json_error.set(None);
                                        }
                                    ></textarea>
                                    {move || json_error.get().map(|e| view! {
                                        <div class="pg-error-text">{e}</div>
                                    })}
                                </div>
                            }.into_any()
                        } else {
                            let specs = fields_for(&prov, &tool, &tools.get_untracked());
                            let examples = examples_for(&prov, &tool);
                            let form_view = view! {
                                {if !examples.is_empty() {
                                    view! {
                                        <div class="md-field">
                                            <span class="md-label">"参数示例（点击填入）"</span>
                                            <div class="pg-chips">
                                                {examples.into_iter().map(|(label, pairs)| {
                                                    let owned: Vec<(&'static str, &'static str)> = pairs;
                                                    view! {
                                                        <button
                                                            type="button"
                                                            class="md-chip"
                                                            on:click=move |_| apply_example(form, &owned)
                                                        >
                                                            {label}
                                                        </button>
                                                    }
                                                }).collect_view()}
                                            </div>
                                        </div>
                                    }.into_any()
                                } else {
                                    ().into_any()
                                }}

                                <div class="pg-form-grid">
                                    {specs.into_iter().map(|field| render_field(field, form)).collect_view()}
                                </div>
                            };
                            form_view.into_any()
                        }
                    }}

                    {move || call_error.get().map(|err| view! {
                        <div class="md-banner md-banner-error pg-inline-banner pg-mt-3">
                            <Icon name="warning" />
                            <div class="pg-pre-wrap">{err}</div>
                        </div>
                    })}

                    <div class="pg-btn-row">
                        <button
                            type="button"
                            class="md-btn md-btn-primary"
                            disabled=move || calling.get() || !provider_available.get()
                            on:click=execute_call
                        >
                            <Icon name="play_arrow" />
                            {move || if calling.get() { "请求中…" } else { "执行调用" }}
                        </button>
                        <button
                            type="button"
                            class="md-btn md-btn-outlined"
                            on:click=clear_result
                            disabled=move || calling.get()
                        >
                            "清空结果"
                        </button>
                        <span class="md-spacer"></span>
                        {move || if calling.get() {
                            view! { <span class="md-badge md-badge-info">"正在发送 JSON-RPC tools/call…"</span> }.into_any()
                        } else if !json_mode.get() {
                            view! { <span class="md-hint">"提示：留空的非必填参数不会放进 arguments JSON"</span> }.into_any()
                        } else {
                            ().into_any()
                        }}
                    </div>
                </section>

                <!-- Result section -->
                <section class="pg-result-section">
                    {move || {
                        if calling.get() && result.get().is_none() {
                            view! {
                                <div class="md-card-outlined pg-card pg-empty-state">
                                    <Icon name="search" />
                                    <p>"正在请求 MCP 工具，请稍候…"</p>
                                </div>
                            }.into_any()
                        } else if let Some(outcome) = result.get() {
                            view! {
                                <ResultPanel outcome=outcome tool_name=last_tool_name.get() />
                            }.into_any()
                        } else {
                            view! {
                                <div class="md-card-outlined pg-card pg-empty-state">
                                    <div class="md-card-icon"><Icon name="layers" /></div>
                                    <h3>"结果将在这里展示"</h3>
                                    <p class="md-muted">
                                        "填写左侧 Key 与工具参数后点击「执行调用」。未连接时会自动完成 initialize → notifications/initialized → tools/call。"
                                    </p>
                                    <div class="pg-hint-grid">
                                        <div><strong>"网页搜索"</strong><span>"标题 / 链接 / 摘要 / 权威度"</span></div>
                                        <div><strong>"图片搜索"</strong><span>"缩略图网格 + 原图来源"</span></div>
                                        <div><strong>"网页抓取"</strong><span>"标题 + Markdown 全文"</span></div>
                                    </div>
                                </div>
                            }.into_any()
                        }
                    }}
                </section>
            </div>
        </div>
    }
}

fn select_tool(
    name: String,
    provider: &str,
    tools: RwSignal<Vec<ToolInfo>>,
    selected_tool: RwSignal<String>,
    form: RwSignal<FieldMap>,
    json_text: RwSignal<String>,
) {
    if selected_tool.get_untracked() == name {
        return;
    }
    let specs = fields_for(provider, &name, &tools.get_untracked());
    form.set(default_form_for(&specs));
    json_text.set(default_json_for_tool(&name, &specs, provider));
    selected_tool.set(name);
}

fn render_field(field: FieldSpec, form: RwSignal<FieldMap>) -> AnyView {
    let key = field.key.clone();
    let label = if field.required {
        format!("{} *", field.label)
    } else {
        field.label.clone()
    };
    let placeholder = field.placeholder.clone();
    let hint = field.hint.clone();
    let is_textarea = matches!(&field.kind, FieldKind::Textarea);

    let control = match field.kind {
        FieldKind::Text => {
            let k_read = key.clone();
            let k_write = key.clone();
            view! {
                <input
                    type="text"
                    class="md-input"
                    placeholder=placeholder
                    spellcheck="false"
                    prop:value=move || form.get().get(&k_read).cloned().unwrap_or_default()
                    on:input=move |ev| {
                        let val = event_target_value(&ev);
                        form.update(|m| {
                            m.insert(k_write.clone(), val);
                        });
                    }
                />
            }
            .into_any()
        }
        FieldKind::Textarea => {
            let k_read = key.clone();
            let k_write = key.clone();
            view! {
                <textarea
                    class="md-textarea"
                    rows="4"
                    placeholder=placeholder
                    spellcheck="false"
                    prop:value=move || form.get().get(&k_read).cloned().unwrap_or_default()
                    on:input=move |ev| {
                        let val = event_target_value(&ev);
                        form.update(|m| {
                            m.insert(k_write.clone(), val);
                        });
                    }
                ></textarea>
            }
            .into_any()
        }
        FieldKind::Number => {
            let k_read = key.clone();
            let k_write = key.clone();
            view! {
                <input
                    type="number"
                    step="any"
                    class="md-input"
                    placeholder=placeholder
                    prop:value=move || form.get().get(&k_read).cloned().unwrap_or_default()
                    on:input=move |ev| {
                        let val = event_target_value(&ev);
                        form.update(|m| {
                            m.insert(k_write.clone(), val);
                        });
                    }
                />
            }
            .into_any()
        }
        FieldKind::BoolSelect => {
            let k_read = key.clone();
            let k_write = key.clone();
            view! {
                <select
                    class="md-select"
                    prop:value=move || form.get().get(&k_read).cloned().unwrap_or_default()
                    on:change=move |ev| {
                        let val = event_target_value(&ev);
                        form.update(|m| {
                            m.insert(k_write.clone(), val);
                        });
                    }
                >
                    <option value="" selected>"默认（不传）"</option>
                    <option value="true">"true"</option>
                    <option value="false">"false"</option>
                </select>
            }
            .into_any()
        }
        FieldKind::Select(opts) => {
            let k_write = key.clone();
            let k_for_opt = key.clone();
            view! {
                <select
                    class="md-select"
                    prop:value=move || form.get().get(&key).cloned().unwrap_or_default()
                    on:change=move |ev| {
                        let val = event_target_value(&ev);
                        form.update(|m| {
                            m.insert(k_write.clone(), val);
                        });
                    }
                >
                    {opts.into_iter().map(|(val, text)| {
                        let v_sel = val.clone();
                        let k_sel = k_for_opt.clone();
                        view! {
                            <option
                                value=val
                                prop:selected=move || form.get().get(&k_sel).map(String::as_str).unwrap_or("") == v_sel
                            >
                                {text}
                            </option>
                        }
                    }).collect_view()}
                </select>
            }.into_any()
        }
    };

    let key_vis = field.key.clone();
    let is_wide = is_textarea
        || matches!(
            field.key.as_str(),
            "query" | "url" | "image_url" | "image_base64" | "mode"
        );
    view! {
        <div
            class="md-field"
            class:pg-field-wide=is_wide
            class:pg-hidden=move || !field_is_visible(&key_vis, &form.get())
            data-field-key=field.key.clone()
        >
            <label class="md-label">{label}</label>
            {control}
            {if !hint.is_empty() {
                view! { <span class="md-hint">{hint}</span> }.into_any()
            } else {
                ().into_any()
            }}
        </div>
    }
    .into_any()
}

// ---------------------------------------------------------------------------
// Result rendering
// ---------------------------------------------------------------------------

/// Strip HTML tags (such as Brave `<strong>` highlights) and decode basic
/// entities, returning plain text. Never inject raw HTML via inner_html.
fn strip_html_tags(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '<' {
            // Only treat as a tag when it looks like an HTML tag.
            let looks_tag = match chars.peek() {
                Some(&n) => n.is_ascii_alphabetic() || n == '/' || n == '!',
                None => false,
            };
            if looks_tag {
                for next in chars.by_ref() {
                    if next == '>' {
                        break;
                    }
                }
                continue;
            }
        }
        out.push(c);
    }
    out.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&nbsp;", " ")
}

/// Allow only http/https links so untrusted tool output cannot produce `javascript:` URLs.
fn safe_http_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("https://") || lower.starts_with("http://") {
        Some(trimmed.to_string())
    } else {
        None
    }
}

fn display_text(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => strip_html_tags(s),
        Some(Value::Number(n)) => n.to_string(),
        Some(other) => strip_html_tags(&other.to_string()),
        None => String::new(),
    }
}

fn short_url_label(url: &str) -> String {
    if url.chars().count() > 80 {
        format!("{}…", url.chars().take(80).collect::<String>())
    } else {
        url.to_string()
    }
}

#[component]
fn ResultPanel(outcome: ToolCallOutcome, tool_name: String) -> impl IntoView {
    let is_error = outcome.is_error;
    let duration_ms = outcome.duration_ms;
    let http_status = outcome.http_status;
    let raw_pretty = outcome.raw_pretty.clone();
    let data = outcome.resolved_data();
    let text_content = outcome.text_content();
    let tool_name_for_body = tool_name.clone();

    view! {
        <div class="md-card-outlined pg-card">
            <div class="pg-status-bar">
                <div class="md-row">
                    {if is_error {
                        view! { <span class="md-badge md-badge-warn"><Icon name="warning" /> "工具错误（isError: true）"</span> }.into_any()
                    } else {
                        view! { <span class="md-badge md-badge-success"><Icon name="check" /> "调用成功"</span> }.into_any()
                    }}
                    <span class="md-badge md-badge-info">"耗时 " {format!("{duration_ms:.0}")} " ms"</span>
                    <span class="md-badge">"HTTP " {http_status}</span>
                    <span class="md-chip md-chip-active">{tool_name.clone()}</span>
                </div>
                <CopyButton text=raw_pretty.clone() label="复制原始响应" />
            </div>

            <div class="pg-result-body">
                {render_structured_result(&data, &tool_name_for_body, &text_content, is_error)}
            </div>

            <details class="pg-raw-details">
                <summary>"查看原始响应 JSON（完整 JSON-RPC 响应）"</summary>
                <div class="pg-raw-box">
                    <div class="pg-between-sm pg-mb-2">
                        <span class="md-hint">"structuredContent / content 的原始来源"</span>
                        <CopyButton text=outcome.raw_pretty.clone() />
                    </div>
                    <pre class="pg-pre">{outcome.raw_pretty.clone()}</pre>
                </div>
            </details>
        </div>
    }
}

fn render_structured_result(
    data: &Option<Value>,
    tool_name: &str,
    text_content: &str,
    is_error: bool,
) -> AnyView {
    // Tool-level error message extraction.
    if is_error {
        let msg = data
            .as_ref()
            .and_then(|d| {
                d.get("message")
                    .or_else(|| d.get("error"))
                    .and_then(Value::as_str)
            })
            .map(str::to_string)
            .unwrap_or_else(|| {
                if text_content.is_empty() {
                    "工具返回 isError=true，详情见下方原始响应。".to_string()
                } else {
                    text_content.to_string()
                }
            });
        return view! {
            <div>
                <div class="md-banner md-banner-warn">
                    <Icon name="warning" />
                    <div>
                        <strong>"工具执行未成功（上游或限流错误）："</strong>
                        <div class="pg-pre-wrap pg-mt-2">{strip_html_tags(&msg)}</div>
                    </div>
                </div>
                {if let Some(d) = data {
                    let pretty = serde_json::to_string_pretty(d).unwrap_or_else(|_| d.to_string());
                    view! {
                        <div class="md-field pg-mt-3">
                            <span class="md-label">"错误详情 structuredContent"</span>
                            <pre class="pg-pre">{pretty}</pre>
                        </div>
                    }.into_any()
                } else {
                    ().into_any()
                }}
            </div>
        }
        .into_any();
    }

    if let Some(d) = data {
        if let Some(results) = d.get("results").and_then(Value::as_array) {
            if results.is_empty() {
                return view! {
                    <div class="pg-empty-inline md-muted">"搜索完成，但没有匹配的结果（results 为空数组）。"</div>
                }.into_any();
            }
            let is_image = tool_name == "image_search"
                || results.first().and_then(|r| r.get("image")).is_some();

            if is_image {
                let cards = results
                    .iter()
                    .cloned()
                    .enumerate()
                    .map(|(i, item)| view! { <ImageResultCard index=i+1 item=item /> }.into_any())
                    .collect_view();
                return view! {
                    <div>
                        <div class="pg-between-sm pg-mb-3">
                            <h3 class="pg-h3">"图片结果"</h3>
                            <span class="md-hint">{results.len()} " 条"</span>
                        </div>
                        <div class="pg-img-grid">{cards}</div>
                    </div>
                }
                .into_any();
            }

            let cards = results
                .iter()
                .cloned()
                .enumerate()
                .map(|(i, item)| view! { <SearchResultCard index=i+1 item=item /> }.into_any())
                .collect_view();
            return view! {
                <div>
                    <div class="pg-between-sm pg-mb-3">
                        <h3 class="pg-h3">"网页搜索结果"</h3>
                        <span class="md-hint">"共 " {results.len()} " 条"</span>
                    </div>
                    <div class="pg-result-list">{cards}</div>
                </div>
            }
            .into_any();
        }

        if tool_name == "web_fetch"
            || (d.get("content").and_then(Value::as_str).is_some()
                && d.get("title").is_some()
                && d.get("results").is_none())
        {
            let title = display_text(d.get("title"));
            let content = d.get("content").and_then(Value::as_str).unwrap_or("");
            let content_owned = content.to_string();
            let pretty_json = serde_json::to_string_pretty(d).unwrap_or_else(|_| d.to_string());
            return view! {
                <div>
                    <div class="pg-fetch-head">
                        <div>
                            <span class="md-label">"网页抓取结果"</span>
                            <h3 class="pg-fetch-title">{if title.is_empty() { "（无标题）".into() } else { title }}</h3>
                        </div>
                        <CopyButton text=content_owned label="复制全文" />
                    </div>
                    <pre class="pg-pre pg-fetch-pre">{content}</pre>
                    <details class="pg-raw-details pg-mt-3">
                        <summary>"查看结构化字段 JSON"</summary>
                        <pre class="pg-pre pg-mt-2">{pretty_json}</pre>
                    </details>
                </div>
            }.into_any();
        }

        // Fallback JSON + any mirrored text
        let pretty = serde_json::to_string_pretty(d).unwrap_or_else(|_| d.to_string());
        let text_part = if !text_content.trim().is_empty() {
            view! {
                <details class="pg-raw-details pg-mt-3">
                    <summary>"查看 content 文本块"</summary>
                    <pre class="pg-pre pg-mt-2">{text_content.to_string()}</pre>
                </details>
            }
            .into_any()
        } else {
            ().into_any()
        };
        return view! {
            <div>
                <div class="pg-between-sm pg-mb-2">
                    <h3 class="pg-h3">"结构化返回（JSON）"</h3>
                    <CopyButton text=pretty.clone() label="复制 JSON" />
                </div>
                <pre class="pg-pre">{pretty}</pre>
                {text_part}
            </div>
        }
        .into_any();
    }

    // No structured data and no JSON text — show plain text blocks.
    if !text_content.trim().is_empty() {
        let owned = text_content.to_string();
        return view! {
            <div>
                <div class="pg-between-sm pg-mb-2">
                    <h3 class="pg-h3">"文本返回内容"</h3>
                    <CopyButton text=owned.clone() />
                </div>
                <pre class="pg-pre">{owned}</pre>
            </div>
        }
        .into_any();
    }

    view! {
        <div class="md-muted">"响应中没有可展示的文本或 structuredContent 内容，请展开下方原始 JSON 查看。"</div>
    }
    .into_any()
}

#[component]
fn SearchResultCard(index: usize, item: Value) -> impl IntoView {
    let title = display_text(item.get("title"));
    let url_raw = item.get("url").and_then(Value::as_str).unwrap_or("");
    let href = safe_http_url(url_raw);
    let url_label = short_url_label(url_raw);
    let snippet = display_text(item.get("snippet"));
    let summary = display_text(item.get("summary"));
    let content_full = item
        .get("content")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let site_name = item
        .get("site_name")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_default();
    let date = item
        .get("date")
        .and_then(Value::as_str)
        .map(|s| s.chars().take(19).collect::<String>().replace('T', " "))
        .unwrap_or_default();
    let rerank = item.get("rerank_score").and_then(Value::as_f64);
    let authority = item
        .get("authority")
        .and_then(Value::as_i64)
        .filter(|v| *v >= 0);

    view! {
        <article class="pg-result-card">
            <div class="pg-result-top">
                <span class="pg-index">{index}</span>
                <div class="pg-result-headtext">
                    {match &href {
                        Some(h) => view! {
                            <a href=h.clone() target="_blank" rel="noopener noreferrer" class="pg-result-title">
                                {if title.is_empty() { url_label.clone() } else { title.clone() }}
                                <Icon name="open_in_new" />
                            </a>
                        }.into_any(),
                        None => view! {
                            <span class="pg-result-title">{if title.is_empty() { url_label.clone() } else { title.clone() }}</span>
                        }.into_any(),
                    }}
                    {if url_raw.is_empty() {
                        ().into_any()
                    } else {
                        view! {
                            <div class="pg-url" title=url_raw.to_string()>
                                {match &href {
                                    Some(h) => view! {
                                        <a href=h.clone() target="_blank" rel="noopener noreferrer">{url_label.clone()}</a>
                                    }.into_any(),
                                    None => view! { <span>{url_label.clone()}</span> }.into_any(),
                                }}
                            </div>
                        }.into_any()
                    }}
                </div>
            </div>

            {if !snippet.is_empty() {
                view! { <p class="pg-snippet">{snippet.clone()}</p> }.into_any()
            } else {
                ().into_any()
            }}
            {if !summary.is_empty() && summary != snippet {
                view! { <p class="pg-summary">{summary.clone()}</p> }.into_any()
            } else {
                ().into_any()
            }}

            <div class="pg-meta-row">
                {if !site_name.is_empty() {
                    view! { <span class="md-badge">{site_name.clone()}</span> }.into_any()
                } else {
                    ().into_any()
                }}
                {if !date.is_empty() {
                    view! { <span class="md-badge">{date.clone()}</span> }.into_any()
                } else {
                    ().into_any()
                }}
                {if let Some(r) = rerank {
                    let cls = if r >= 1.5 { "md-badge md-badge-success" } else { "md-badge" };
                    view! {
                        <span class=cls>
                            "rerank " {format!("{r:.2}")}
                        </span>
                    }.into_any()
                } else {
                    ().into_any()
                }}
                {if let Some(a) = authority {
                    let cls = if a >= 3 { "md-badge md-badge-info" } else { "md-badge" };
                    view! {
                        <span class=cls>
                            "authority " {a}
                        </span>
                    }.into_any()
                } else {
                    ().into_any()
                }}
            </div>

            {if !content_full.is_empty() {
                view! {
                    <details class="pg-inner-details">
                        <summary>"展开网页全文 content（"{content_full.chars().count()}" 字符）"</summary>
                        <pre class="pg-pre pg-mt-2">{content_full.clone()}</pre>
                    </details>
                }.into_any()
            } else {
                ().into_any()
            }}
        </article>
    }
}

#[component]
fn ImageResultCard(index: usize, item: Value) -> impl IntoView {
    let title = display_text(item.get("title"));
    let page_url = item
        .get("url")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let image = item.get("image");
    let thumb_raw = image
        .and_then(|im| {
            im.get("thumbnail_url")
                .or_else(|| im.get("url"))
                .or_else(|| im.get("originurl"))
        })
        .and_then(Value::as_str)
        .unwrap_or("");
    let full_img_raw = image
        .and_then(|im| {
            im.get("url")
                .or_else(|| im.get("originurl"))
                .or_else(|| im.get("thumbnail_url"))
        })
        .and_then(Value::as_str)
        .unwrap_or("");
    let origin_url = image
        .and_then(|im| im.get("originurl"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let alt = image
        .and_then(|im| im.get("image_alt"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let site_name = item
        .get("site_name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    let thumb_safe = safe_http_url(thumb_raw);
    let full_safe = safe_http_url(full_img_raw).or_else(|| thumb_safe.clone());
    let page_safe = safe_http_url(&page_url);
    let alt_for_img = if alt.is_empty() { title.clone() } else { alt };

    view! {
        <article class="pg-img-card">
            {match thumb_safe {
                Some(src) => {
                    let full_href = full_safe.clone().unwrap_or_else(|| src.clone());
                    view! {
                        <a href=full_href target="_blank" rel="noopener noreferrer" class="pg-img-link">
                            <ImageThumb src=src alt=alt_for_img />
                        </a>
                    }.into_any()
                }
                None => view! {
                    <div class="pg-img-placeholder"><Icon name="image" /><span>"无可用缩略图"</span></div>
                }.into_any(),
            }}
            <div class="pg-img-caption">
                <div class="pg-img-title">
                    {match page_safe {
                        Some(h) => view! {
                            <a href=h target="_blank" rel="noopener noreferrer">{format!("{index}. {title}")}</a>
                        }.into_any(),
                        None => view! { <span>{format!("{index}. {title}")}</span> }.into_any(),
                    }}
                </div>
                <div class="pg-img-meta">
                    {if !site_name.is_empty() {
                        view! { <span class="md-badge">{site_name}</span> }.into_any()
                    } else {
                        ().into_any()
                    }}
                    {if !origin_url.is_empty() {
                        let short_origin = short_url_label(origin_url);
                        view! {
                            {match safe_http_url(origin_url) {
                                Some(h) => view! {
                                    <a href=h target="_blank" rel="noopener noreferrer" class="pg-origin-link" title=origin_url>"原图链接"</a>
                                }.into_any(),
                                None => view! { <span title=origin_url>{short_origin}</span> }.into_any(),
                            }}
                        }.into_any()
                    } else {
                        ().into_any()
                    }}
                </div>
            </div>
        </article>
    }
}

#[component]
fn ImageThumb(src: String, alt: String) -> impl IntoView {
    let failed = RwSignal::new(false);
    view! {
        {move || if failed.get() {
            view! {
                <div class="pg-img-placeholder"><Icon name="image" /><span>"图片加载失败"</span></div>
            }.into_any()
        } else {
            view! {
                <img
                    src=src.clone()
                    alt=alt.clone()
                    loading="lazy"
                    referrerpolicy="no-referrer"
                    class="pg-img"
                    on:error=move |_| failed.set(true)
                />
            }.into_any()
        }}
    }
}
