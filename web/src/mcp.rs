//! Browser-side MCP Streamable HTTP JSON-RPC client.
//!
//! Verified against this repository's `rmcp` 3.17.1 server (stateless mode,
//! `legacy_session_mode = false`, `json_response = true`):
//! - `POST /<provider>` (e.g. `/deepseek`, `/brave`, `/tavily`) with `Accept: application/json, text/event-stream`
//!   returns `Content-Type: application/json` (SSE is still supported here for
//!   servers or proxies that stream responses).
//! - `initialize` negotiates `protocolVersion: "2025-06-18"` and normally emits
//!   NO `mcp-session-id` header in stateless mode; if a header IS returned we
//!   forward it as `Mcp-Session-Id` on subsequent requests.
//! - After `initialize` we send `MCP-Protocol-Version: <negotiated version>` on
//!   non-initialize requests (rmcp validates it against known versions and also
//!   accepts it absent; sending the negotiated value is spec-compliant).
//! - `notifications/initialized` returns HTTP `202` with an empty body.
//! - Tool results carry `structuredContent` + mirrored JSON text in `content`.
//!   Invalid params / missing API key surface as JSON-RPC `error` (-32602), while
//!   upstream/rate-limit failures return HTTP 200 with `result.isError == true`.
//!
//! Security: API keys live ONLY in memory in this struct / Leptos signals. They
//! are never written to storage, never logged, and redacted in `Debug` and error
//! strings.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// MCP protocol revision requested during `initialize`.
pub const PROTOCOL_VERSION: &str = "2025-06-18";

/// Tool metadata from `tools/list` (or the built-in fallback catalogue).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolInfo {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default, rename = "inputSchema")]
    pub input_schema: Value,
}

/// Parsed result of a `tools/call` request.
#[derive(Debug, Clone)]
pub struct ToolCallOutcome {
    /// `result.structuredContent` when present and non-null.
    pub structured: Option<Value>,
    /// `result.content` array items (usually `{ "type": "text", "text": ... }`).
    pub content: Vec<Value>,
    /// Whether the tool itself reported `isError: true`.
    pub is_error: bool,
    /// Pretty-printed full JSON-RPC response body (for inspection / copy).
    pub raw_pretty: String,
    /// Round-trip duration in milliseconds measured in the browser.
    pub duration_ms: f64,
    /// HTTP status code of the response.
    pub http_status: u16,
}

impl ToolCallOutcome {
    /// Concatenated plain-text content blocks (if any).
    pub fn text_content(&self) -> String {
        let mut parts = Vec::new();
        for item in &self.content {
            if item.get("type").and_then(Value::as_str) == Some("text")
                && let Some(t) = item.get("text").and_then(Value::as_str)
            {
                parts.push(t.to_string());
            }
        }
        parts.join("\n\n")
    }

    /// Best structured payload for rendering: `structuredContent` first, then
    /// a JSON document parsed out of the mirrored `content` text.
    pub fn resolved_data(&self) -> Option<Value> {
        if let Some(v) = &self.structured {
            return Some(v.clone());
        }
        let text = self.text_content();
        serde_json::from_str::<Value>(text.trim()).ok()
    }
}

/// Stateful per-endpoint MCP client (handshake + monotonically increasing ids).
#[derive(Clone)]
pub struct McpSession {
    base_url: String,
    provider_path: String,
    api_key: String,
    session_id: Option<String>,
    protocol_version: String,
    send_protocol_header: bool,
    initialized: bool,
    next_id: u64,
}

impl fmt::Debug for McpSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("McpSession")
            .field("base_url", &self.base_url)
            .field("provider_path", &self.provider_path)
            .field(
                "api_key",
                &if self.api_key.is_empty() {
                    ""
                } else {
                    "[REDACTED]"
                },
            )
            .field("session_id", &self.session_id)
            .field("protocol_version", &self.protocol_version)
            .field("initialized", &self.initialized)
            .field("next_id", &self.next_id)
            .finish()
    }
}

impl McpSession {
    /// Create a fresh session targeting `<base_url>/<provider>` (provider may be
    /// any provider id or path such as `"tavily"` or `"/searxng"`).
    pub fn new(base_url: impl Into<String>, provider: &str, api_key: impl Into<String>) -> Self {
        Self {
            base_url: base_url.into(),
            provider_path: provider.trim().trim_matches('/').to_string(),
            api_key: api_key.into(),
            session_id: None,
            protocol_version: PROTOCOL_VERSION.to_string(),
            send_protocol_header: false,
            initialized: false,
            next_id: 1,
        }
    }

    /// Whether `initialize` has completed for this session.
    pub fn is_initialized(&self) -> bool {
        self.initialized
    }

    /// Full MCP endpoint URL (avoids duplicating `/<provider>` if the user
    /// pasted the complete endpoint URL as base URL).
    pub fn endpoint_url(&self) -> String {
        let base = self.base_url.trim().trim_end_matches('/');
        let suffix = self.provider_path.as_str();
        if base.ends_with(&format!("/{suffix}")) {
            base.to_string()
        } else {
            format!("{base}/{suffix}")
        }
    }

    fn next_request_id(&mut self) -> u64 {
        let id = self.next_id.max(1);
        self.next_id = id.saturating_add(1);
        id
    }

    fn scrub_key(&self, msg: &str) -> String {
        let key = self.api_key.trim();
        if key.len() >= 4 {
            msg.replace(key, "[REDACTED]")
        } else {
            msg.to_string()
        }
    }

    fn common_builder(&self, payload: &Value) -> reqwest::RequestBuilder {
        let mut builder = reqwest::Client::new()
            .post(self.endpoint_url())
            .header("Content-Type", "application/json")
            .header("Accept", "application/json, text/event-stream")
            .body(payload.to_string());
        let key = self.api_key.trim();
        if !key.is_empty() {
            builder = builder.header("Authorization", format!("Bearer {key}"));
        }
        if let Some(sid) = &self.session_id
            && !sid.is_empty()
        {
            builder = builder.header("Mcp-Session-Id", sid.as_str());
        }
        if self.send_protocol_header && !self.protocol_version.is_empty() {
            builder = builder.header("MCP-Protocol-Version", self.protocol_version.as_str());
        }
        builder
    }

    /// Execute one POST request and return `(http_status, Option<parsed JSON-RPC message>)`.
    /// Handles JSON and `text/event-stream` replies, `202` empty bodies, HTTP
    /// errors, and JSON-RPC `error` objects. Redacts API key from error output.
    async fn post_message(
        &mut self,
        payload: Value,
        expected_id: Option<u64>,
        is_initialize: bool,
    ) -> Result<(u16, Option<Value>), String> {
        let url = self.endpoint_url();
        let resp = self
            .common_builder(&payload)
            .send()
            .await
            .map_err(|e| self.network_error(&e, &url))?;

        let status = resp.status().as_u16();
        let headers = resp.headers().clone();
        let content_type = headers
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();
        if let Some(sid) = headers
            .get("mcp-session-id")
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            self.session_id = Some(sid.to_string());
        }

        let body = resp
            .text()
            .await
            .map_err(|e| self.scrub_key(&format!("读取响应内容失败 (HTTP {status})：{e}")))?;

        if !(200..300).contains(&status) {
            return Err(self.scrub_key(&http_error_message(status, &body)));
        }

        if body.trim().is_empty() {
            // Notifications (`202 Accepted`) legitimately have an empty body.
            if expected_id.is_some() {
                return Err(self.scrub_key(&format!(
                    "服务端返回 HTTP {status}，但响应体为空，未收到 JSON-RPC 响应"
                )));
            }
            return Ok((status, None));
        }

        let msg = parse_response_body(&body, &content_type, expected_id);
        let Some(value) = msg else {
            return Err(self.scrub_key(&format!(
                "无法解析服务端响应为 JSON-RPC（HTTP {status}）：{}",
                truncate_chars(body.trim(), 300)
            )));
        };

        if expected_id.is_some()
            && let Some(err) = value.get("error").filter(|e| !e.is_null())
        {
            let code = err
                .get("code")
                .and_then(Value::as_i64)
                .map(|c| c.to_string())
                .unwrap_or_else(|| "?".to_string());
            let message = err
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("未知协议错误");
            let data_hint = err
                .get("data")
                .filter(|d| !d.is_null())
                .map(|d| match d.as_str() {
                    Some(s) => format!("（{s}）"),
                    None => format!("（{}）", truncate_chars(&d.to_string(), 200)),
                })
                .unwrap_or_default();
            return Err(self.scrub_key(&format!(
                "MCP 协议错误（code {code}）：{message}{data_hint}"
            )));
        }

        if expected_id.is_some() && value.get("result").is_none() && is_initialize {
            return Err(self.scrub_key(&format!(
                "initialize 响应缺少 result 字段：{}",
                truncate_chars(&value.to_string(), 300)
            )));
        }

        Ok((status, Some(value)))
    }

    fn network_error(&self, err: &reqwest::Error, url: &str) -> String {
        self.scrub_key(&format!(
            "网络请求失败，无法连接 {url}：{err}。请检查：1) 服务是否正在运行且地址正确；\
             2) 若服务地址与当前网页跨源，浏览器 CORS 或页面 CSP `connect-src` 可能拦截了请求\
             （建议保持默认同源地址）；3) 请求头内容是否包含非法字符。"
        ))
    }

    /// Perform `initialize` followed by `notifications/initialized`.
    pub async fn initialize(&mut self) -> Result<Value, String> {
        let id = self.next_request_id();
        let payload = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "initialize",
            "params": {
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": {},
                "clientInfo": {
                    "name": "web-search-mcp-playground",
                    "version": env!("CARGO_PKG_VERSION"),
                }
            }
        });
        let (_, value) = self.post_message(payload, Some(id), true).await?;
        let result = value
            .as_ref()
            .and_then(|v| v.get("result"))
            .cloned()
            .unwrap_or(Value::Null);

        if let Some(pv) = result
            .get("protocolVersion")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            self.protocol_version = pv.to_string();
        }
        self.send_protocol_header = true;

        // Initialized notification: no `id`, HTTP 202 empty body is expected.
        let notif = json!({
            "jsonrpc": "2.0",
            "method": "notifications/initialized",
            "params": {}
        });
        self.post_message(notif, None, false).await?;
        self.initialized = true;
        Ok(result)
    }

    /// Ensure handshake has happened (no-op when already initialized).
    pub async fn ensure_initialized(&mut self) -> Result<(), String> {
        if !self.initialized {
            self.initialize().await?;
        }
        Ok(())
    }

    /// Fetch `tools/list` (`result.tools`). Requires an initialized session.
    pub async fn list_tools(&mut self) -> Result<Vec<ToolInfo>, String> {
        self.ensure_initialized().await?;
        let id = self.next_request_id();
        let payload = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "tools/list",
            "params": {}
        });
        let (_, value) = self.post_message(payload, Some(id), false).await?;
        let tools_val = value
            .as_ref()
            .and_then(|v| v.get("result"))
            .and_then(|r| r.get("tools"))
            .and_then(Value::as_array)
            .ok_or_else(|| "tools/list 响应中缺少 result.tools 数组".to_string())?;

        let mut out = Vec::new();
        for item in tools_val {
            let Some(name) = item.get("name").and_then(Value::as_str) else {
                continue;
            };
            let description = item
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let input_schema = item
                .get("inputSchema")
                .cloned()
                .unwrap_or_else(|| json!({"type": "object"}));
            out.push(ToolInfo {
                name: name.to_string(),
                description,
                input_schema,
            });
        }
        Ok(out)
    }

    /// Call a tool by name with JSON object `arguments`. Automatically performs
    /// `initialize` + `notifications/initialized` first if needed.
    pub async fn call_tool(
        &mut self,
        name: &str,
        arguments: Map<String, Value>,
    ) -> Result<ToolCallOutcome, String> {
        self.ensure_initialized().await?;
        let id = self.next_request_id();
        let payload = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "tools/call",
            "params": {
                "name": name,
                "arguments": Value::Object(arguments),
            }
        });
        let start = js_sys::Date::now();
        let (http_status, value) = self.post_message(payload, Some(id), false).await?;
        let duration_ms = (js_sys::Date::now() - start).max(0.0);

        let response = value.unwrap_or(Value::Null);
        let result = response.get("result").cloned().ok_or_else(|| {
            self.scrub_key(&format!(
                "tools/call 响应缺少 result 字段：{}",
                truncate_chars(&response.to_string(), 300)
            ))
        })?;

        let structured = result
            .get("structuredContent")
            .filter(|v| !v.is_null())
            .cloned();
        let content = result
            .get("content")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let is_error = result
            .get("isError")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let raw_pretty =
            serde_json::to_string_pretty(&response).unwrap_or_else(|_| response.to_string());

        Ok(ToolCallOutcome {
            structured,
            content,
            is_error,
            raw_pretty,
            duration_ms,
            http_status,
        })
    }
}

fn parse_response_body(body: &str, content_type: &str, expected_id: Option<u64>) -> Option<Value> {
    let trimmed = body.trim();
    let looks_sse = content_type.contains("text/event-stream")
        || trimmed.starts_with("event:")
        || trimmed.starts_with("data:");

    // Fall through in case a proxy labelled JSON as SSE.
    if looks_sse && let Some(found) = parse_sse_message(trimmed, expected_id) {
        return Some(found);
    }

    if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
        return Some(v);
    }

    // Last-resort: response might still be SSE with unusual casing/spacing.
    parse_sse_message(trimmed, expected_id)
}

fn parse_sse_message(text: &str, expected_id: Option<u64>) -> Option<Value> {
    let mut messages = Vec::new();
    let mut data_lines: Vec<&str> = Vec::new();
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        if line.is_empty() {
            if !data_lines.is_empty() {
                let joined = data_lines.join("\n");
                if let Ok(v) = serde_json::from_str::<Value>(&joined) {
                    messages.push(v);
                }
                data_lines.clear();
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("data:") {
            data_lines.push(rest.trim_start());
        }
    }
    if !data_lines.is_empty() {
        let joined = data_lines.join("\n");
        if let Ok(v) = serde_json::from_str::<Value>(&joined) {
            messages.push(v);
        }
    }

    if let Some(id) = expected_id {
        for m in &messages {
            if m.get("id").and_then(Value::as_u64) == Some(id)
                && (m.get("result").is_some() || m.get("error").is_some())
            {
                return Some(m.clone());
            }
        }
    }
    messages
        .iter()
        .rev()
        .find(|m| m.get("result").is_some() || m.get("error").is_some())
        .cloned()
}

fn http_error_message(status: u16, body: &str) -> String {
    let reason = match status {
        400 => "请求格式不被接受（如 MCP-Protocol-Version 头或 JSON-RPC 消息非法）",
        401 => "API Key 缺失或无效，请检查 Authorization Bearer Key",
        403 => {
            "请求被拒绝：可能是当前 Host 头不在服务端 WSM_ALLOWED_HOSTS 白名单（DNS-rebinding 防护）"
        }
        404 => "MCP 端点不存在：该 provider 可能未编译启用，或基础地址路径不正确",
        405 => "请求方法不被允许（MCP 端点要求 POST）",
        406 => "Accept 头协商失败（需包含 application/json 或 text/event-stream）",
        413 => "请求体过大（图片 base64 超出服务端大小限制）",
        429 => "触发限流（本地速率限制或上游限流），请稍后重试",
        500..=599 => "服务端或上游服务内部错误",
        _ => "HTTP 请求失败",
    };
    let snippet = body.trim();
    if snippet.is_empty() {
        format!("HTTP {status}：{reason}")
    } else {
        format!(
            "HTTP {status}：{reason}\n服务端响应：{}",
            truncate_chars(snippet, 500)
        )
    }
}

fn truncate_chars(s: &str, max: usize) -> String {
    let count = s.chars().count();
    if count <= max {
        s.to_string()
    } else {
        let prefix: String = s.chars().take(max).collect();
        format!("{prefix}…（共 {count} 字符，已截断）")
    }
}

/// Metadata-aware fallback tool catalogue used before `tools/list` completes,
/// or when `tools/list` fails / returns an empty list. Tool names come from
/// `ProviderMeta.tools` (`tool_names`); descriptions and input schemas for
/// non-deepseek/brave providers are deliberately generic so a Tavily or Serper
/// endpoint never displays DeepSeek-only parameter docs.
pub fn fallback_tools(provider: &str, tool_names: &[String]) -> Vec<ToolInfo> {
    let names: Vec<String> = if tool_names.is_empty() {
        match provider {
            "deepseek" => ["web_search", "image_search", "web_fetch"]
                .into_iter()
                .map(str::to_string)
                .collect(),
            _ => vec!["web_search".to_string()],
        }
    } else {
        tool_names.to_vec()
    };
    names
        .into_iter()
        .map(|name| fallback_tool(provider, &name))
        .collect()
}

fn fallback_tool(provider: &str, name: &str) -> ToolInfo {
    let opt_str = || json!({"type": ["string", "null"]});
    match (provider, name) {
        ("brave", "web_search") => ToolInfo {
            name: "web_search".into(),
            description: "Search the web with Brave Search. Returns title, url, snippet, summary, site_name, site_icon and date. Brave has no public web-fetch endpoint.".into(),
            input_schema: json!({
                "type": "object",
                "required": ["query"],
                "properties": {
                    "query": {"type": "string", "description": "Search query, 1-600 chars, at most 75 words."},
                    "count": {"type": ["integer", "null"], "description": "Number of results, 1-20 (default 20)."},
                    "country": {"type": ["string", "null"], "description": "2-letter country code (US, CN, GB) or ALL."},
                    "search_lang": {"type": ["string", "null"], "description": "Language code, e.g. en, zh-hans, zh-hant."},
                    "freshness": {"type": ["string", "null"], "description": "pd | pw | pm | py or YYYY-MM-DDtoYYYY-MM-DD."},
                    "safesearch": {"type": ["string", "null"], "description": "off | moderate | strict."},
                    "offset": {"type": ["integer", "null"], "description": "Zero-based page index 0-9."},
                    "use_cache": {"type": ["boolean", "null"], "description": "Use server-side result cache."},
                }
            }),
        },
        ("deepseek", "web_search") => ToolInfo {
            name: "web_search".into(),
            description: "Search the web with DeepSeek. Returns structured results with title, url, snippet, summary, rerank_score and authority.".into(),
            input_schema: json!({
                "type": "object",
                "required": ["query"],
                "properties": {
                    "query": {"type": "string"},
                    "count": {"type": ["integer", "null"]},
                    "ori_question": opt_str(),
                    "localization": opt_str(),
                    "need_content": {"type": "boolean", "default": false},
                    "use_cache": {"type": ["boolean", "null"]},
                }
            }),
        },
        ("deepseek", "image_search") => ToolInfo {
            name: "image_search".into(),
            description: "Search images with DeepSeek: text_to_image (by query) or image_to_image (by image_url or image_base64).".into(),
            input_schema: json!({
                "type": "object",
                "required": ["mode"],
                "properties": {
                    "mode": {"type": "string", "enum": ["text_to_image", "image_to_image"]},
                    "query": opt_str(),
                    "image_url": opt_str(),
                    "image_base64": opt_str(),
                    "count": {"type": ["integer", "null"]},
                    "ori_question": opt_str(),
                    "localization": opt_str(),
                    "need_content": {"type": "boolean", "default": false},
                    "use_cache": {"type": ["boolean", "null"]},
                }
            }),
        },
        (_, "web_search") => ToolInfo {
            name: "web_search".into(),
            description: "网页搜索工具（返回统一 SearchResult 列表；具体参数与可选过滤项以连接后 tools/list 的 inputSchema 为准）。".into(),
            input_schema: json!({
                "type": "object",
                "required": ["query"],
                "properties": {
                    "query": {"type": "string", "description": "搜索关键词"},
                    "count": {"type": ["integer", "null"], "description": "期望返回的结果条数（可选，上限因供应商而异）"},
                    "use_cache": {"type": ["boolean", "null"], "description": "单次请求缓存开关"},
                }
            }),
        },
        (_, "image_search") => ToolInfo {
            name: "image_search".into(),
            description: "图片搜索工具（图片能力因供应商而异，例如 Serper 仅支持文生图；连接后请以 tools/list 的 inputSchema 为准）。".into(),
            input_schema: json!({
                "type": "object",
                "required": ["query"],
                "properties": {
                    "query": {"type": "string", "description": "图像描述关键词"},
                    "count": {"type": ["integer", "null"], "description": "期望返回的图片条数"},
                    "use_cache": {"type": ["boolean", "null"], "description": "单次请求缓存开关"},
                }
            }),
        },
        (_, "web_fetch") => ToolInfo {
            name: "web_fetch".into(),
            description: "抓取网页正文并返回标题与 Markdown 内容（具体参数以连接后 tools/list 的 inputSchema 为准）。".into(),
            input_schema: json!({
                "type": "object",
                "required": ["url"],
                "properties": {
                    "url": {"type": "string", "description": "HTTP/HTTPS 网页地址"},
                    "use_cache": {"type": ["boolean", "null"], "description": "单次请求缓存开关"},
                }
            }),
        },
        _ => ToolInfo {
            name: name.to_string(),
            description: "MCP 工具（参数结构请在连接后通过 tools/list 获取）。".into(),
            input_schema: json!({"type": "object", "properties": {}}),
        },
    }
}

/// Helper type alias used by UI callers when passing string maps around.
pub type FieldMap = BTreeMap<String, String>;
