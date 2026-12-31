use leptos::prelude::*;
use leptos_router::components::A;
use wasm_bindgen::JsCast;

use crate::api::{
    FreeFilter, ProviderMeta, builtin_provider_fallback, current_origin, default_tools_for_id,
    env_prefix, fetch_instance_info, has_free_or_keyless, key_optional, keyless_info,
    matches_free_filter, provider_path,
};
use crate::components::{
    CopyButton, FreeFilterBar, ProviderAccessBadges, ProviderAccessNotes, ProviderChipTags,
    copy_to_clipboard, gloo_free_timeout_reset,
};
use crate::icons::Icon;

/// Full MCP Streamable HTTP endpoint URL for a provider on the current origin.
fn provider_mcp_url(meta: &ProviderMeta) -> String {
    format!(
        "{}{}",
        current_origin().trim_end_matches('/'),
        provider_path(meta)
    )
}

fn do_copy_endpoint(url: &str, copied: RwSignal<bool>) {
    let text = url.to_string();
    leptos::task::spawn_local(async move {
        if copy_to_clipboard(&text).await.is_ok() {
            copied.set(true);
            gloo_free_timeout_reset(copied);
        }
    });
}

/// Returns true when keyboard events should be left alone (typing in form fields / rich text).
fn is_editable_target(target: Option<web_sys::EventTarget>) -> bool {
    target
        .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
        .map(|el| {
            matches!(el.tag_name().as_str(), "INPUT" | "TEXTAREA" | "SELECT")
                || el.has_attribute("contenteditable")
        })
        .unwrap_or(false)
}

/// Shows the selected provider's full MCP URL with one-click copy and the `C` keyboard shortcut.
#[component]
fn SelectedEndpointCard(url: String) -> impl IntoView {
    let copied = RwSignal::new(false);

    let url_for_click = url.clone();
    let on_click = move |_| do_copy_endpoint(&url_for_click, copied);

    let url_for_key = url.clone();
    let handle = window_event_listener(leptos::ev::keydown, move |ev| {
        if ev.key().eq_ignore_ascii_case("c")
            && !ev.ctrl_key()
            && !ev.meta_key()
            && !ev.alt_key()
            && !ev.repeat()
            && !is_editable_target(ev.target())
        {
            ev.prevent_default();
            do_copy_endpoint(&url_for_key, copied);
        }
    });
    on_cleanup(move || handle.remove());

    let url_title = url.clone();
    view! {
        <div class="docs-endpoint-card" data-testid="docs-endpoint-card">
            <div class="docs-endpoint-main">
                <div class="docs-endpoint-label-row">
                    <strong>"MCP 接入地址"</strong>
                    <span class="md-badge md-badge-info">"Streamable HTTP"</span>
                    <span class="md-hint">"客户端 MCP Server URL 直接填入此地址（POST）"</span>
                </div>
                <code class="docs-endpoint-url" title=url_title>{url}</code>
            </div>
            <button
                type="button"
                class="md-btn md-btn-tonal docs-endpoint-copy-btn"
                title="复制 MCP 接入地址（未在输入框内时按 C 键快捷复制）"
                on:click=on_click
            >
                {move || if copied.get() {
                    view! { <Icon name="check" /> <span>"已复制"</span> }.into_any()
                } else {
                    view! { <Icon name="content_copy" /> <span>"复制地址"</span> <kbd class="docs-kbd">"C"</kbd> }.into_any()
                }}
            </button>
        </div>
    }
}

/// Expandable table of every provider's synthesized MCP URL for quick lookup and copy.
#[component]
fn AllEndpointsTable(details: RwSignal<Vec<ProviderMeta>>) -> impl IntoView {
    view! {
        <details class="md-card-outlined docs-all-endpoints">
            <summary>"查看全部供应商的 MCP 接入地址速查表"</summary>
            <div class="md-table-wrap docs-all-endpoints-table">
                <table class="md-table">
                    <thead>
                        <tr><th>"供应商"</th><th>"MCP 接入地址"</th><th>"操作"</th></tr>
                    </thead>
                    <tbody>
                        {move || details.get().into_iter().map(|m| {
                            let name = if m.display_name.is_empty() { m.id.clone() } else { m.display_name.clone() };
                            let url = provider_mcp_url(&m);
                            view! {
                                <tr>
                                    <td>{name}</td>
                                    <td><code class="docs-endpoint-table-code">{url.clone()}</code></td>
                                    <td><CopyButton text=url label="复制" /></td>
                                </tr>
                            }
                        }).collect_view()}
                    </tbody>
                </table>
            </div>
        </details>
    }
}

struct StaticParamRow {
    name: &'static str,
    ty: &'static str,
    default: &'static str,
    desc: &'static str,
}

struct StaticToolDoc {
    id: &'static str,
    summary: &'static str,
    upstream: &'static str,
    params: &'static [StaticParamRow],
}

#[derive(Clone, PartialEq)]
struct ParamRow {
    name: String,
    ty: String,
    default: String,
    desc: String,
}

#[derive(Clone, PartialEq)]
struct ToolDoc {
    id: String,
    summary: String,
    upstream: String,
    params: Vec<ParamRow>,
}

impl StaticToolDoc {
    fn to_owned_doc(&self) -> ToolDoc {
        ToolDoc {
            id: self.id.to_string(),
            summary: self.summary.to_string(),
            upstream: self.upstream.to_string(),
            params: self
                .params
                .iter()
                .map(|p| ParamRow {
                    name: p.name.to_string(),
                    ty: p.ty.to_string(),
                    default: p.default.to_string(),
                    desc: p.desc.to_string(),
                })
                .collect(),
        }
    }
}

fn param(name: &str, ty: &str, default: &str, desc: &str) -> ParamRow {
    ParamRow {
        name: name.to_string(),
        ty: ty.to_string(),
        default: default.to_string(),
        desc: desc.to_string(),
    }
}

const DEEPSEEK_TOOLS: &[StaticToolDoc] = &[
    StaticToolDoc {
        id: "web_search",
        summary: "网页搜索，返回摘要、长摘要与可选全文。支持 site:、\"精确短语\"、lang:zh,en、after:YYYY-MM-DD 等搜索操作符。",
        upstream: "POST {deepseek_base}/v1/tools/search",
        params: &[
            StaticParamRow {
                name: "query",
                ty: "string",
                default: "必填",
                desc: "1–10,000 个 Unicode 字符，不能全为空白。搜索操作符原样透传给上游。",
            },
            StaticParamRow {
                name: "count",
                ty: "integer",
                default: "上游默认 10",
                desc: "1–50，期望返回的结果条数。",
            },
            StaticParamRow {
                name: "ori_question",
                ty: "string",
                default: "—",
                desc: "用户原始问题（≤ 10,000 字符），帮助搜索引擎理解意图。",
            },
            StaticParamRow {
                name: "localization",
                ty: "string",
                default: "—",
                desc: "用于优先返回本地化结果的 IP 地址。",
            },
            StaticParamRow {
                name: "need_content",
                ty: "boolean",
                default: "false",
                desc: "为 true 时在每条结果的 content 中附带网页正文（响应体会明显变大）。",
            },
            StaticParamRow {
                name: "use_cache",
                ty: "boolean",
                default: "—",
                desc: "单次请求缓存开关（仅在服务端已开启缓存时生效）。",
            },
        ],
    },
    StaticToolDoc {
        id: "image_search",
        summary: "图片搜索：支持文生图（text_to_image）和以图搜图（image_to_image）两种模式。",
        upstream: "POST {deepseek_base}/v1/tools/search（图片模式）",
        params: &[
            StaticParamRow {
                name: "mode",
                ty: "string",
                default: "必填",
                desc: "只能是 text_to_image 或 image_to_image。",
            },
            StaticParamRow {
                name: "query",
                ty: "string",
                default: "模式相关",
                desc: "text_to_image 必填；image_to_image 可选，用作辅助描述文本。",
            },
            StaticParamRow {
                name: "image_url",
                ty: "string",
                default: "模式相关",
                desc: "查询图片 URL（仅 image_to_image）。与 image_base64 二选一；text_to_image 两者都不能传。",
            },
            StaticParamRow {
                name: "image_base64",
                ty: "string",
                default: "模式相关",
                desc: "纯标准 Base64（不要带 data: 前缀），解码后 ≤ 32 MiB（仅 image_to_image）。",
            },
            StaticParamRow {
                name: "region",
                ty: "object",
                default: "整张图",
                desc: "相对裁剪区域 {x_min?, y_min?, x_max?, y_max?}，取值范围 [0, 1]。",
            },
            StaticParamRow {
                name: "count",
                ty: "integer",
                default: "10",
                desc: "1–50。",
            },
            StaticParamRow {
                name: "ori_question",
                ty: "string",
                default: "—",
                desc: "用户原始问题，辅助理解意图。",
            },
            StaticParamRow {
                name: "localization",
                ty: "string",
                default: "—",
                desc: "本地化优先 IP 地址。",
            },
            StaticParamRow {
                name: "need_content",
                ty: "boolean",
                default: "false",
                desc: "为 true 时返回交错的 text / image content 块（响应较大）。",
            },
            StaticParamRow {
                name: "use_cache",
                ty: "boolean",
                default: "—",
                desc: "单次请求缓存开关。",
            },
        ],
    },
    StaticToolDoc {
        id: "web_fetch",
        summary: "抓取网页正文并转换为 Markdown。只有声明提供抓取能力的供应商才暴露该工具（未声明的端点不会注册此工具）。",
        upstream: "POST {deepseek_base}/v1/tools/fetch",
        params: &[
            StaticParamRow {
                name: "url",
                ty: "string",
                default: "必填",
                desc: "带 host 的 HTTP/HTTPS URL，不允许包含 userinfo 账号密码，≤ 8,192 字符。",
            },
            StaticParamRow {
                name: "use_cache",
                ty: "boolean",
                default: "—",
                desc: "单次请求缓存开关。",
            },
        ],
    },
];

const BRAVE_TOOLS: &[StaticToolDoc] = &[StaticToolDoc {
    id: "web_search",
    summary: "Brave 网页搜索。服务端把客户端的 Bearer Key 转成 Brave 要求的 X-Subscription-Token 头发送。",
    upstream: "GET {brave_base}/res/v1/web/search",
    params: &[
        StaticParamRow {
            name: "query",
            ty: "string",
            default: "必填",
            desc: "1–600 个 Unicode 字符，且最多 75 个词（按空白切分）。支持 site:、\"精确短语\"、-word、filetype:pdf。",
        },
        StaticParamRow {
            name: "count",
            ty: "integer",
            default: "上游默认 20",
            desc: "1–20，实际返回条数可能少于请求值。",
        },
        StaticParamRow {
            name: "country",
            ty: "string",
            default: "US",
            desc: "两位国家码（本地大小写不敏感，发送给上游时自动转大写）或 ALL。",
        },
        StaticParamRow {
            name: "search_lang",
            ty: "string",
            default: "en",
            desc: "2–8 字符，如 en、en-gb、zh-hans、zh-hant、ja（jp 为旧别名）、fr、de 等。",
        },
        StaticParamRow {
            name: "freshness",
            ty: "string",
            default: "—",
            desc: "pd（24 小时）/ pw（周）/ pm（月）/ py（年），或 YYYY-MM-DDtoYYYY-MM-DD 区间。",
        },
        StaticParamRow {
            name: "safesearch",
            ty: "string",
            default: "moderate",
            desc: "off、moderate 或 strict。",
        },
        StaticParamRow {
            name: "offset",
            ty: "integer",
            default: "0",
            desc: "从 0 开始的页码（0–9），配合 count 翻页。",
        },
        StaticParamRow {
            name: "use_cache",
            ty: "boolean",
            default: "—",
            desc: "单次请求缓存开关。",
        },
    ],
}];

fn generic_tool_doc(meta: &ProviderMeta, tool_id: &str) -> ToolDoc {
    let prefix = env_prefix(meta);
    let base_env = format!("{prefix}_BASE_URL");
    let auth = if meta.auth_label.is_empty() {
        "Bearer"
    } else {
        meta.auth_label.as_str()
    };
    match tool_id {
        "web_search" => ToolDoc {
            id: "web_search".into(),
            summary: format!(
                "{} 网页搜索，返回统一的 SearchResult 列表（title / url / snippet / summary 等）。上游鉴权为 {}；具体长度限制、语言/地区/时间过滤等可选参数以连接后 tools/list 返回的 inputSchema 为准。",
                meta.display_name, auth
            ),
            upstream: format!("上游 Search API · 由 {base_env} 配置 · 鉴权 {auth}"),
            params: vec![
                param(
                    "query",
                    "string",
                    "必填",
                    "搜索关键词；是否支持 site:、引号等高级操作符取决于上游供应商。",
                ),
                param(
                    "count",
                    "integer",
                    "上游默认",
                    "期望返回的结果条数；取值范围与默认值因供应商而异。",
                ),
                param(
                    "use_cache",
                    "boolean",
                    "服务端配置",
                    "单次请求缓存开关（仅在服务端开启缓存时生效）。",
                ),
            ],
        },
        "image_search" => {
            let extra = if meta.id == "serper" {
                "当前 Serper 适配器仅支持文生图（按关键词搜索图片）。"
            } else {
                "请以连接后 tools/list 返回的 inputSchema 确认是否支持 mode、image_url 等以图搜图参数。"
            };
            ToolDoc {
                id: "image_search".into(),
                summary: format!(
                    "{} 图片搜索。图片能力取决于各供应商：例如 Serper 仅支持文生图（text-to-image，按关键词搜图），DeepSeek 支持文生图与以图搜图。{extra}",
                    meta.display_name
                ),
                upstream: format!("上游图片搜索 API · 由 {base_env} 配置 · 鉴权 {auth}"),
                params: vec![
                    param(
                        "query",
                        "string",
                        "文生图必填",
                        "图像描述关键词；图片搜索的核心入参。",
                    ),
                    param(
                        "count",
                        "integer",
                        "上游默认",
                        "期望返回的图片条数（可选，范围因供应商而异）。",
                    ),
                    param(
                        "use_cache",
                        "boolean",
                        "服务端配置",
                        "单次请求缓存开关（可选）。",
                    ),
                ],
            }
        }
        "web_fetch" => ToolDoc {
            id: "web_fetch".into(),
            summary: format!(
                "抓取网页正文并转换为 Markdown，返回 title 与 content 字段。由 {} 上游提取服务提供（上游鉴权：{auth}）。",
                meta.display_name
            ),
            upstream: format!("上游抓取 / 正文提取 API · 由 {base_env} 配置"),
            params: vec![
                param(
                    "url",
                    "string",
                    "必填",
                    "要抓取的 HTTP/HTTPS 网页地址（不能包含用户名密码）。",
                ),
                param(
                    "use_cache",
                    "boolean",
                    "服务端配置",
                    "单次请求缓存开关（仅在服务端开启缓存时生效）。",
                ),
            ],
        },
        other => ToolDoc {
            id: other.to_string(),
            summary: format!(
                "{} 提供的 MCP 工具。详细参数请在「在线调试」连接 {} 端点后通过 tools/list 查看。",
                meta.display_name,
                provider_path(meta)
            ),
            upstream: format!("上游接口 · 由 {base_env} 配置 · 鉴权 {auth}"),
            params: Vec::new(),
        },
    }
}

fn tool_docs_for(meta: &ProviderMeta) -> Vec<ToolDoc> {
    match meta.id.as_str() {
        "deepseek" => DEEPSEEK_TOOLS
            .iter()
            .map(StaticToolDoc::to_owned_doc)
            .collect(),
        "brave" => BRAVE_TOOLS
            .iter()
            .map(StaticToolDoc::to_owned_doc)
            .collect(),
        "linkup" => vec![
            generic_tool_doc(meta, "web_search"),
            ToolDoc {
                id: "web_fetch".into(),
                summary: "抓取网页并返回清洗后的 Markdown 正文（写入 content 字段）。Linkup 上游不返回页面标题，因此 title 恒为空字符串。".into(),
                upstream: "POST {linkup_base}/v1/fetch · 由 LINKUP_BASE_URL 配置 · 鉴权 Bearer".into(),
                params: vec![
                    param(
                        "url",
                        "string",
                        "必填",
                        "要抓取的 HTTP/HTTPS 网页 URL，≤ 8,192 字符，不含用户名密码。",
                    ),
                    param(
                        "render_js",
                        "boolean",
                        "false",
                        "是否先用 JavaScript 渲染页面再抽取 Markdown。",
                    ),
                    param(
                        "mode",
                        "string",
                        "standard",
                        "standard（默认）或 pro（难抓页面成功率更高）。",
                    ),
                    param(
                        "use_cache",
                        "boolean",
                        "服务端配置",
                        "单次请求缓存开关（仅在服务端开启缓存时生效）。",
                    ),
                ],
            },
        ],
        _ => {
            let ids: Vec<String> = if meta.tools.is_empty() {
                default_tools_for_id(&meta.id)
            } else {
                meta.tools.clone()
            };
            ids.iter().map(|t| generic_tool_doc(meta, t)).collect()
        }
    }
}

fn provider_auth_note(meta: &ProviderMeta) -> String {
    let auth = if meta.auth_label.is_empty() {
        "Bearer"
    } else {
        meta.auth_label.as_str()
    };
    if meta.key_env.is_empty() {
        return format!(
            "上游鉴权：无需 Key。HTTP 模式直接请求 {} 端点即可，stdio 模式也不需要配置任何 API Key 环境变量。",
            provider_path(meta)
        );
    }
    let key_env = &meta.key_env;
    if key_optional(meta) {
        format!(
            "上游鉴权：{auth}。{} 默认无需 API Key：HTTP 模式可直接请求 {} 端点（也可按需带 Bearer 头），stdio 模式环境变量 {key_env} 可选。",
            meta.display_name,
            provider_path(meta)
        )
    } else if auth.eq_ignore_ascii_case("bearer") {
        format!(
            "上游鉴权：Bearer（透传）。HTTP 模式下客户端通过 Authorization: Bearer <你的 Key> 携带凭证并转发给上游；stdio 模式使用环境变量 {key_env}。"
        )
    } else {
        format!(
            "上游鉴权：{auth}。HTTP 模式下客户端仍在 Authorization: Bearer <你的 Key> 头中提供 Key，服务端自动转换为上游要求的 {auth} 请求头；stdio 模式使用环境变量 {key_env}。"
        )
    }
}

struct StaticCfgRow {
    category: &'static str,
    flag: &'static str,
    env: &'static str,
    default: &'static str,
    scope: &'static str,
    desc: &'static str,
}

#[derive(Clone, PartialEq)]
struct CfgRow {
    category: String,
    flag: String,
    env: String,
    default: String,
    scope: String,
    desc: String,
}

impl StaticCfgRow {
    fn to_owned_row(&self) -> CfgRow {
        CfgRow {
            category: self.category.to_string(),
            flag: self.flag.to_string(),
            env: self.env.to_string(),
            default: self.default.to_string(),
            scope: self.scope.to_string(),
            desc: self.desc.to_string(),
        }
    }
}

const STATIC_CFG_ROWS: &[StaticCfgRow] = &[
    StaticCfgRow {
        category: "网络与传输",
        flag: "--transport <http|stdio>",
        env: "WSM_TRANSPORT",
        default: "http",
        scope: "both",
        desc: "服务传输方式。HTTP 为无状态 Streamable HTTP，stdio 供本地客户端拉起。",
    },
    StaticCfgRow {
        category: "网络与传输",
        flag: "--listen <addr>",
        env: "WSM_LISTEN",
        default: "127.0.0.1:8080,[::1]:8080",
        scope: "HTTP",
        desc: "HTTP 监听地址，可用逗号分隔或重复指定多个地址，默认同时监听 IPv4 与 IPv6 回环。Docker 镜像内默认覆盖为 0.0.0.0:8080。",
    },
    StaticCfgRow {
        category: "网络与传输",
        flag: "--max-concurrency <n>",
        env: "WSM_MAX_CONCURRENCY",
        default: "512",
        scope: "HTTP",
        desc: "最大并发 MCP 请求数（ConcurrencyLimitLayer 只作用于 MCP 路由，不影响网页静态资源）。",
    },
    StaticCfgRow {
        category: "网络与传输",
        flag: "--allowed-host <h1,h2>",
        env: "WSM_ALLOWED_HOSTS",
        default: "空",
        scope: "HTTP",
        desc: "MCP 路由额外允许的 Host 头（防 DNS rebinding）。通过域名访问时必填。",
    },
    StaticCfgRow {
        category: "网络与传输",
        flag: "--request-timeout-secs <s>",
        env: "WSM_REQUEST_TIMEOUT_SECS",
        default: "60",
        scope: "both",
        desc: "单次上游 HTTP 请求超时时间（秒）。",
    },
    StaticCfgRow {
        category: "密钥与上游",
        flag: "--deepseek-api-key <key>",
        env: "DEEPSEEK_API_KEY",
        default: "未设置",
        scope: "stdio",
        desc: "DeepSeek 静态 Key（仅 stdio 模式；HTTP 模式忽略此配置，使用每请求的 Bearer Key）。",
    },
    StaticCfgRow {
        category: "密钥与上游",
        flag: "--deepseek-base-url <url>",
        env: "DEEPSEEK_BASE_URL",
        default: "https://api.deepseek.com",
        scope: "both",
        desc: "DeepSeek 上游 Base URL（自动去掉末尾 /）。",
    },
    StaticCfgRow {
        category: "密钥与上游",
        flag: "--provider <kind>",
        env: "WSM_PROVIDER",
        default: "deepseek",
        scope: "stdio",
        desc: "stdio 模式下服务的 provider（可选已编译的 provider id；HTTP 模式下按 URL 路径 /<provider> 选择）。",
    },
    StaticCfgRow {
        category: "密钥与上游",
        flag: "--brave-api-key <key>",
        env: "BRAVE_API_KEY",
        default: "未设置",
        scope: "stdio",
        desc: "Brave 静态 Key（仅 stdio 模式）。",
    },
    StaticCfgRow {
        category: "密钥与上游",
        flag: "--brave-base-url <url>",
        env: "BRAVE_BASE_URL",
        default: "https://api.search.brave.com",
        scope: "both",
        desc: "Brave 上游 Base URL。",
    },
    StaticCfgRow {
        category: "缓存",
        flag: "--cache-enabled",
        env: "WSM_CACHE_ENABLED",
        default: "false",
        scope: "both",
        desc: "开启内存结果缓存。CLI 上是布尔开关直接写 --cache-enabled；环境变量写 WSM_CACHE_ENABLED=true。",
    },
    StaticCfgRow {
        category: "缓存",
        flag: "--cache-ttl-secs <s>",
        env: "WSM_CACHE_TTL_SECS",
        default: "300",
        scope: "both",
        desc: "缓存条目存活时间（秒）。",
    },
    StaticCfgRow {
        category: "缓存",
        flag: "--cache-max-entries <n>",
        env: "WSM_CACHE_MAX_ENTRIES",
        default: "10000",
        scope: "both",
        desc: "moka 缓存最大条目容量上限。",
    },
    StaticCfgRow {
        category: "限流与重试",
        flag: "--max-retries <n>",
        env: "WSM_MAX_RETRIES",
        default: "2",
        scope: "both",
        desc: "首次失败后的最大重试次数（仅对可重试错误；0 表示不重试）。",
    },
    StaticCfgRow {
        category: "限流与重试",
        flag: "--search-qps <qps>",
        env: "WSM_SEARCH_QPS",
        default: "100",
        scope: "both",
        desc: "DeepSeek 文搜与图搜共享的按 Key QPS 令牌桶上限。",
    },
    StaticCfgRow {
        category: "限流与重试",
        flag: "--fetch-qps <qps>",
        env: "WSM_FETCH_QPS",
        default: "25",
        scope: "both",
        desc: "DeepSeek web_fetch 的按 Key QPS 上限。",
    },
    StaticCfgRow {
        category: "限流与重试",
        flag: "--brave-search-qps <qps>",
        env: "WSM_BRAVE_SEARCH_QPS",
        default: "20",
        scope: "both",
        desc: "Brave web_search 的本地按 Key QPS 上限（保守默认 20，低于官方 Search 套餐 50/s）。",
    },
    StaticCfgRow {
        category: "网页 UI",
        flag: "--web[=<bool>]",
        env: "WSM_WEB_ENABLED",
        default: "true",
        scope: "HTTP",
        desc: "提供内嵌网页（需编译开启默认的 web feature）。支持 --web=false 或 --web false。",
    },
    StaticCfgRow {
        category: "网页 UI",
        flag: "--no-web",
        env: "—",
        default: "false",
        scope: "HTTP",
        desc: "关闭内嵌网页（优先于 --web 和 WSM_WEB_ENABLED），MCP 端点与 /healthz 不受影响。",
    },
];

fn default_base_url(id: &str) -> Option<&'static str> {
    match id {
        "deepseek" => Some("https://api.deepseek.com"),
        "brave" => Some("https://api.search.brave.com"),
        "tavily" => Some("https://api.tavily.com"),
        "kagi" => Some("https://kagi.com"),
        "firecrawl" => Some("https://api.firecrawl.dev"),
        "exa" => Some("https://api.exa.ai"),
        "bocha" => Some("https://api.bochaai.com"),
        "zhipu" => Some("https://open.bigmodel.cn"),
        "serper" => Some("https://google.serper.dev"),
        "youcom" => Some("https://ydc-index.io"),
        "linkup" => Some("https://api.linkup.so"),
        "jina" => Some("https://r.jina.ai"),
        "searxng" => Some("http://127.0.0.1:8888"),
        "staan" => Some("https://api.staan.ai"),
        "marginalia" => Some("https://api2.marginalia-search.com"),
        "wikipedia" => Some("https://{lang}.wikipedia.org"),
        "ollama" => Some("https://ollama.com"),
        _ => None,
    }
}

fn build_cfg_rows(details: &[ProviderMeta]) -> Vec<CfgRow> {
    let mut rows: Vec<CfgRow> = STATIC_CFG_ROWS
        .iter()
        .map(StaticCfgRow::to_owned_row)
        .collect();
    for meta in details {
        if meta.id == "deepseek" || meta.id == "brave" {
            continue;
        }
        let prefix = env_prefix(meta);
        let optional = key_optional(meta);
        if !meta.key_env.is_empty() {
            let key_env = meta.key_env.clone();
            let key_desc = if optional {
                format!(
                    "{} 静态 Key（仅 stdio 模式，可选：上游鉴权为「{}」，不设置 Key 也可调用）。",
                    meta.display_name, meta.auth_label
                )
            } else {
                format!(
                    "{} 静态 Key（仅 stdio 模式；HTTP 模式忽略此配置，使用每请求的 Bearer Key）。",
                    meta.display_name
                )
            };
            rows.push(CfgRow {
                category: "密钥与上游".into(),
                flag: format!("--{}-api-key <key>", meta.id),
                env: key_env,
                default: if optional {
                    "未设置（可选）".into()
                } else {
                    "未设置".into()
                },
                scope: "stdio".into(),
                desc: key_desc,
            });
        }

        let base_desc = if meta.id == "jina" {
            "Jina Reader 网页抓取上游 Base URL（r.jina.ai）；搜索接口地址见下方 JINA_SEARCH_BASE_URL。".to_string()
        } else if meta.id == "searxng" {
            "SearXNG 自托管实例地址（请改成你自己的 SearXNG 服务地址）。".to_string()
        } else if meta.id == "wikipedia" {
            "维基百科站点基地址，支持 {lang} 语言占位符（如 https://{lang}.wikipedia.org）；设为固定 URL 时忽略 lang 域名替换。".to_string()
        } else {
            format!("{} 上游 Base URL（自动去掉末尾 /）。", meta.display_name)
        };
        rows.push(CfgRow {
            category: "密钥与上游".into(),
            flag: format!("--{}-base-url <url>", meta.id),
            env: format!("{prefix}_BASE_URL"),
            default: default_base_url(&meta.id)
                .unwrap_or("见上游文档")
                .to_string(),
            scope: "both".into(),
            desc: base_desc,
        });

        if meta.id == "jina" {
            rows.push(CfgRow {
                category: "密钥与上游".into(),
                flag: "--jina-search-base-url <url>".into(),
                env: "JINA_SEARCH_BASE_URL".into(),
                default: "https://s.jina.ai".into(),
                scope: "both".into(),
                desc: "Jina 网页搜索（web_search）上游 Base URL（s.jina.ai），与 JINA_BASE_URL 分开配置。".into(),
            });
        }

        if meta.id == "wikipedia" {
            rows.push(CfgRow {
                category: "密钥与上游".into(),
                flag: "--wikipedia-lang <lang>".into(),
                env: "WIKIPEDIA_LANG".into(),
                default: "en".into(),
                scope: "both".into(),
                desc: "Wikipedia 默认语言代码（2–12 位小写字母/连字符，如 en、zh、simple）；工具入参 lang 可单次覆盖。".into(),
            });
            rows.push(CfgRow {
                category: "密钥与上游".into(),
                flag: "--wikipedia-user-agent <ua>".into(),
                env: "WIKIPEDIA_USER_AGENT".into(),
                default: "web-search-mcp/<version> (…GitHub URL)".into(),
                scope: "both".into(),
                desc: "发送给 MediaWiki REST API 的 User-Agent（遵循 Wikimedia UA 政策，默认含项目仓库链接）。".into(),
            });
        }

        let search_qps_default = match meta.id.as_str() {
            "marginalia" => "1",
            "wikipedia" | "ollama" => "2",
            _ => "20",
        };
        let bucket_hint = if key_optional(meta) {
            "；未带 Key 的匿名请求共享该供应商本地匿名桶".to_string()
        } else {
            "；按 API Key 指纹隔离限流桶".to_string()
        };
        rows.push(CfgRow {
            category: "限流与重试".into(),
            flag: format!("--{}-search-qps <qps>", meta.id),
            env: format!("WSM_{prefix}_SEARCH_QPS"),
            default: search_qps_default.into(),
            scope: "both".into(),
            desc: format!(
                "{} 搜索请求的本地 QPS 令牌桶上限（默认 {search_qps_default}{bucket_hint}，可按上游配额调整）。",
                meta.display_name
            ),
        });
        if !matches!(meta.id.as_str(), "staan" | "marginalia" | "wikipedia") {
            let fetch_qps_default = if meta.id == "ollama" { "5" } else { "25" };
            rows.push(CfgRow {
                category: "限流与重试".into(),
                flag: format!("--{}-fetch-qps <qps>", meta.id),
                env: format!("WSM_{prefix}_FETCH_QPS"),
                default: fetch_qps_default.into(),
                scope: "both".into(),
                desc: format!(
                    "{} 网页抓取（web_fetch）的本地按 Key QPS 上限（默认 {fetch_qps_default}；未提供抓取工具的供应商不会触发）。",
                    meta.display_name
                ),
            });
        }
    }
    rows
}

fn matches_query(haystack: &str, q: &str) -> bool {
    let q = q.trim().to_lowercase();
    q.is_empty() || haystack.to_lowercase().contains(&q)
}

#[component]
pub fn Docs() -> impl IntoView {
    let tab = RwSignal::new("tools");
    let details = RwSignal::new(builtin_provider_fallback());
    let provider = RwSignal::new(String::from("deepseek"));
    let tool_idx = RwSignal::new(0usize);
    let cfg_cat = RwSignal::new("全部");
    let query = RwSignal::new(String::new());
    let prov_filter = RwSignal::new(FreeFilter::All);
    let chips_open = RwSignal::new(
        web_sys::window()
            .and_then(|w| w.inner_width().ok())
            .and_then(|w| w.as_f64())
            .map(|w| w > 640.0)
            .unwrap_or(true),
    );

    leptos::task::spawn_local(async move {
        if let Ok(info) = fetch_instance_info().await {
            let list = info.effective_provider_details();
            if !list.is_empty() {
                if !list.iter().any(|p| p.id == provider.get_untracked())
                    && let Some(first) = list.first()
                {
                    provider.set(first.id.clone());
                    tool_idx.set(0);
                }
                details.set(list);
            }
        }
    });

    let selected_meta = Memo::new(move |_| {
        let list: Vec<ProviderMeta> = details
            .get()
            .into_iter()
            .filter(|p| matches_free_filter(p, prov_filter.get()))
            .collect();
        let cur = provider.get();
        list.iter()
            .find(|p| p.id == cur)
            .or_else(|| list.first())
            .cloned()
            .unwrap_or_else(|| {
                builtin_provider_fallback()
                    .into_iter()
                    .next()
                    .unwrap_or_default()
            })
    });

    let current_tools = Memo::new(move |_| tool_docs_for(&selected_meta.get()));
    let all_cfg_rows = Memo::new(move |_| build_cfg_rows(&details.get()));

    let tabs = [
        ("tools", "工具参数"),
        ("result", "返回结构"),
        ("errors", "错误与重试"),
        ("config", "配置参考"),
    ];

    view! {
        <div class="docs-page">
            <div class="md-page-head docs-head">
                <div>
                    <span class="md-eyebrow">"Reference"</span>
                    <h1>"文档参考"</h1>
                    <p>"按网页阅读重新组织的参数、返回字段与行为速查。所有工具结果均以 MCP structuredContent 返回 JSON，同时镜像在 content 的 JSON 文本中。"</p>
                </div>
                <A href="/playground" attr:class="md-btn md-btn-primary">
                    <Icon name="play_arrow" /> <span>"去调试台实测"</span>
                </A>
            </div>

            <div class="docs-toolbar">
                <div class="docs-search">
                    <span class="docs-search-icon"><Icon name="search" /></span>
                    <input
                        class="md-input docs-search-input"
                        type="search"
                        placeholder="过滤参数名、环境变量或关键字…"
                        prop:value=move || query.get()
                        on:input=move |ev| query.set(event_target_value(&ev))
                    />
                </div>
            </div>

            <div class="md-tabs" role="tablist">
                {tabs.into_iter().map(|(id, label)| view! {
                    <button
                        type="button"
                        role="tab"
                        class=move || if tab.get() == id { "md-tab md-tab-active" } else { "md-tab" }
                        aria-selected=move || (tab.get() == id).to_string()
                        on:click=move |_| tab.set(id)
                    >
                        {label}
                    </button>
                }).collect_view()}
            </div>

            {move || match tab.get() {
                "tools" => view! {
                    <div>
                        <div class="docs-filter-row">
                            <div class="md-row docs-free-filter-row">
                                <span class="md-hint">"免费政策筛选："</span>
                                <FreeFilterBar filter=prov_filter compact=true />
                            </div>
                            <button
                                type="button"
                                class="md-btn md-btn-outlined docs-provider-toggle"
                                aria-expanded=move || chips_open.get().to_string()
                                on:click=move |_| chips_open.update(|open| *open = !*open)
                            >
                                <span class="docs-provider-toggle-label">
                                    {move || {
                                        let meta = selected_meta.get();
                                        format!("供应商：{}（{}）", meta.display_name, provider_path(&meta))
                                    }}
                                </span>
                                <span class="docs-provider-toggle-action">
                                    {move || if chips_open.get() { "收起 ▴" } else { "选择 ▾" }}
                                </span>
                            </button>
                            <div
                                class=move || if chips_open.get() {
                                    "docs-chip-group docs-provider-chips"
                                } else {
                                    "docs-chip-group docs-provider-chips docs-provider-chips-collapsed"
                                }
                                role="group"
                                aria-label="选择供应商文档"
                            >
                                {move || details
                                    .get()
                                    .into_iter()
                                    .filter(|p| matches_free_filter(p, prov_filter.get()))
                                    .map(|p| {
                                        let pid_active = p.id.clone();
                                        let pid_click = p.id.clone();
                                        let label = format!("{}（{}）", p.display_name, provider_path(&p));
                                        view! {
                                            <button
                                                type="button"
                                                data-provider-id=p.id.clone()
                                                class=move || if selected_meta.get().id == pid_active { "md-chip md-chip-active" } else { "md-chip" }
                                                on:click=move |_| {
                                                    provider.set(pid_click.clone());
                                                    tool_idx.set(0);
                                                    chips_open.set(false);
                                                }
                                            >
                                                {label}
                                                <ProviderChipTags meta=p.clone() />
                                            </button>
                                        }
                                    })
                                    .collect_view()}
                            </div>
                        </div>
                        <AllEndpointsTable details=details />
                        {move || {
                            let meta = selected_meta.get();
                            let endpoint_url = provider_mcp_url(&meta);
                            let auth_note = provider_auth_note(&meta);
                            let tools = current_tools.get();
                            let q = query.get();
                            let has_access = has_free_or_keyless(&meta);
                            view! {
                                <SelectedEndpointCard url=endpoint_url />
                                <div class="md-banner docs-auth-banner">
                                    <Icon name=if keyless_info(&meta).is_some() { "lock_open" } else { "lock" } />
                                    <div class="docs-auth-body">
                                        <div class="md-row docs-auth-title-row">
                                            <strong>{format!("{} · 鉴权与凭证", meta.display_name)}</strong>
                                            <ProviderAccessBadges meta=meta.clone() />
                                        </div>
                                        <div class="docs-auth-note">{auth_note}</div>
                                        {if has_access {
                                            view! { <div class="docs-access-notes"><ProviderAccessNotes meta=meta.clone() /></div> }.into_any()
                                        } else {
                                            ().into_any()
                                        }}
                                    </div>
                                </div>
                                {if tools.is_empty() {
                                    view! {
                                        <div class="md-card-outlined">
                                            <p class="md-muted">"该供应商暂未声明静态工具清单；请在「在线调试」连接端点后通过 tools/list 获取实时工具列表。"</p>
                                        </div>
                                    }.into_any()
                                } else {
                                    let idx = tool_idx.get().min(tools.len() - 1);
                                    let t = tools[idx].clone();
                                    let picker_tools = tools.clone();
                                    let rows: Vec<ParamRow> = t.params.iter().filter(|p| matches_query(&format!("{} {} {}", p.name, p.ty, p.desc), &q)).cloned().collect();
                                    let tool_count = tools.len();
                                    view! {
                                        <div class="docs-tool-picker" data-tool-count=tool_count>
                                            {picker_tools.iter().enumerate().map(|(i, item)| {
                                                let tid_attr = item.id.clone();
                                                let tid_label = item.id.clone();
                                                view! {
                                                    <button
                                                        type="button"
                                                        data-tool-id=tid_attr
                                                        class=if idx == i { "md-btn md-btn-primary" } else { "md-btn md-btn-outlined" }
                                                        on:click=move |_| tool_idx.set(i)
                                                    >
                                                        <Icon name="code" /> <span>{tid_label}</span>
                                                    </button>
                                                }
                                            }).collect_view()}
                                        </div>
                                        <div class="md-card-outlined docs-tool-card" data-tool-doc=t.id.clone()>
                                            <div class="md-between md-row docs-tool-title-row">
                                                <h2><code>{t.id.clone()}</code></h2>
                                                <span class="md-badge md-badge-info">{t.upstream.clone()}</span>
                                            </div>
                                            <p class="md-muted">{t.summary.clone()}</p>
                                            <div class="md-table-wrap">
                                                <table class="md-table">
                                                    <thead><tr><th>"参数"</th><th>"类型"</th><th>"默认 / 必填"</th><th>"约束与说明"</th></tr></thead>
                                                    <tbody>
                                                        {if rows.is_empty() {
                                                            view! { <tr><td colspan="4" class="md-muted">"没有匹配的参数。"</td></tr> }.into_any()
                                                        } else {
                                                            rows.into_iter().map(|p| view! {
                                                                <tr>
                                                                    <td><code>{p.name}</code></td>
                                                                    <td><span class="md-badge">{p.ty}</span></td>
                                                                    <td>{p.default}</td>
                                                                    <td>{p.desc}</td>
                                                                </tr>
                                                            }).collect_view().into_any()
                                                        }}
                                                    </tbody>
                                                </table>
                                            </div>
                                        </div>
                                    }.into_any()
                                }}
                            }
                        }}
                    </div>
                }.into_any(),
                "result" => {
                    let q = query.get();
                    let fields = [
                        ("title", "string", "页面标题（图片搜索时为来源页或图片标题）"),
                        ("url", "string", "来源网页链接（图片搜索时为图片所在来源页）"),
                        ("snippet", "string", "短摘要（约 100–200 字符），适合展示；由各上游摘要字段统一映射"),
                        ("summary", "string", "长摘要（约 600–800 字符），更适合模型阅读；由上游摘要或附加片段拼接，长度因供应商而异"),
                        ("content", "string | array", "正文内容。仅支持正文返回的供应商在开启正文选项（如 DeepSeek need_content=true）时非空；多数纯搜索供应商为空字符串，请改用提供抓取工具的端点"),
                        ("site_name / site_icon", "string | null", "站点名称与图标（映射自上游站点资料字段，上游未提供时为 null）"),
                        ("date", "string | null", "发布时间（格式因供应商而异，可能为 RFC 3339 时间或上游原始日期字符串；缺失时为 null）"),
                        ("rerank_score", "float | null", "相关性质量分 0–3（≥ 1.5 为较好匹配）。DeepSeek 特有的质量信号，在大多数其他供应商中为 null"),
                        ("authority", "int | null", "域名权威度 0–4（≥ 3 高度权威；-1/null 表示未知）。DeepSeek 特有的质量信号，在大多数其他供应商中为 null"),
                    ];
                    let filtered: Vec<_> = fields.into_iter().filter(|(n, _, d)| matches_query(&format!("{n} {d}"), &q)).collect();
                    view! {
                        <div class="docs-stack">
                            <div class="md-card-outlined">
                                <h2>"SearchResult 字段（所有供应商统一结构）"</h2>
                                <p class="md-muted">"web_search 返回形如 "<code>"{\"results\": [SearchResult, ...]}"</code>" 的对象。各供应商字段会被映射到同一结构，缺失的可选字段为 null 或空字符串。"</p>
                                <div class="md-table-wrap">
                                    <table class="md-table">
                                        <thead><tr><th>"字段"</th><th>"类型"</th><th>"说明"</th></tr></thead>
                                        <tbody>
                                            {filtered.into_iter().map(|(n, ty, d)| view! {
                                                <tr><td><code>{n}</code></td><td><span class="md-badge">{ty}</span></td><td>{d}</td></tr>
                                            }).collect_view()}
                                        </tbody>
                                    </table>
                                </div>
                            </div>
                            <div class="md-grid-2">
                                <div class="md-card-outlined">
                                    <h3>"image_search 的 image 对象"</h3>
                                    <ul class="docs-list">
                                        <li><code>originurl</code>"：原站图片 URL（多数供应商均可提供，可能缺失）。"</li>
                                        <li><code>url</code>" / "<code>thumbnail_url</code>"：图片链接与缩略图（DeepSeek 返回托管临时链接，约 7 天有效；其他供应商的具体填充情况以实际返回为准）。长期引用请优先保存并自行下载图片。"</li>
                                        <li><code>image_alt</code>"：图片替代文本。仅提供文生图的供应商（如 Serper）不支持以图搜图参数。"</li>
                                    </ul>
                                </div>
                                <div class="md-card-outlined">
                                    <h3>"web_fetch 与多供应商适配细节"</h3>
                                    <ul class="docs-list">
                                        <li><code>web_fetch</code>" 返回 "<code>"{\"title\": \"...\", \"content\": \"<Markdown>\"}"</code>"。"</li>
                                        <li>"是否提供网页抓取由供应商能力决定：提供 "<code>web_fetch</code>" 的供应商为 DeepSeek、Tavily、Kagi、Firecrawl、Exa、Linkup、Jina、Ollama 共 8 家；Brave、Bocha、Zhipu、Serper、You.com、SearXNG、Staan、Marginalia、Wikipedia 不提供网页抓取（Serper 另提供 image_search 文生图）。"</li>
                                        <li>Brave 搜索请求固定带 <code>text_decorations=false</code>" 并开启 "<code>extra_snippets=true</code>"（额外摘要片段并入 summary）。"</li>
                                    </ul>
                                </div>
                            </div>
                        </div>
                    }.into_any()
                }
                "errors" => {
                    let q = query.get();
                    let retry_rows = [
                        ("DeepSeek 408 / 429 / 5xx / 超时", "重试", "带退避重试，尊重 Retry-After 响应头（最多 --max-retries 次）"),
                        ("DeepSeek 其他 4xx（401/402 等）", "不重试", "Key 无效或余额不足，重试无意义"),
                        ("Brave RATE_LIMITED (429)", "重试", "秒级限流，按 X-RateLimit-Reset 第一个值（距现在秒数）等待后重试"),
                        ("Brave QUOTA_LIMITED (429)", "不重试", "月度配额耗尽，重试不会恢复"),
                        ("Brave 402 / 403 / 422 等", "不重试", "402 CREDIT_EXHAUSTED / USAGE_LIMIT_EXCEEDED 额度用尽，403 套餐限制，422 Token 无效或参数错误"),
                        ("Keyless Tavily / Firecrawl、匿名 Marginalia 的 429 或配额类 503", "不重试", "免 Key 共享额度/IP 配额耗尽时单次失败即返回，不空等 Retry-After 重试；错误提示升级个人 API Key"),
                        ("其他供应商（Tavily / Exa / Serper 等）", "按适配器策略", "网络超时、连接错误与上游可重试状态码按 WSM_MAX_RETRIES 退避重试；参数校验失败与鉴权失败直接返回"),
                    ];
                    let filtered: Vec<_> = retry_rows.into_iter().filter(|(a, _, c)| matches_query(&format!("{a} {c}"), &q)).collect();
                    view! {
                        <div class="docs-stack">
                            <div class="md-grid-2">
                                <div class="md-card-outlined">
                                    <h3><span class="md-badge md-badge-error">"协议级错误"</span> " JSON-RPC error"</h3>
                                    <p>"返回标准 JSON-RPC error（通常 code = <code>-32602</code>）而非工具结果。发生在本地参数校验阶段，<strong>早于</strong>限流、缓存和上游调用，因此<strong>不会消耗上游额度</strong>。"</p>
                                    <ul class="docs-list">
                                        <li><code>Error::InvalidParam</code>"：参数格式或范围不合法。"</li>
                                        <li><code>Error::MissingCredentials</code>"：未携带有效 Bearer API Key（上游免 Key 的端点不受此限）。"</li>
                                    </ul>
                                </div>
                                <div class="md-card-outlined">
                                    <h3><span class="md-badge md-badge-warn">"工具级错误"</span> " isError: true"</h3>
                                    <p>"以正常的 "<code>CallToolResult</code>" 返回，"<code>isError</code>" 为 "<code>true</code>"，内容为模型可读的 "<code>"{\"message\": \"...\"}"</code>"（错误信息绝不包含原始 API Key）。"</p>
                                    <ul class="docs-list">
                                        <li>"上游非 2xx 响应："<code>upstream HTTP &lt;status&gt;: &lt;message&gt;</code>"。"</li>
                                        <li>"本地按 Key QPS 限流拒绝（发生在缓存查询之前，缓存命中也消耗 QPS 配额）。"</li>
                                        <li>"上游超时、网络传输或响应解码错误。"</li>
                                    </ul>
                                </div>
                            </div>
                            <div class="md-card-outlined">
                                <h2>"自动重试规则"</h2>
                                <div class="md-table-wrap">
                                    <table class="md-table">
                                        <thead><tr><th>"场景"</th><th>"策略"</th><th>"行为说明"</th></tr></thead>
                                        <tbody>
                                            {filtered.into_iter().map(|(scene, policy, desc)| {
                                                let cls = if policy == "重试" { "md-badge md-badge-success" } else { "md-badge" };
                                                view! { <tr><td>{scene}</td><td><span class=cls>{policy}</span></td><td>{desc}</td></tr> }
                                            }).collect_view()}
                                        </tbody>
                                    </table>
                                </div>
                            </div>
                            <div class="md-banner">
                                <Icon name="info" />
                                <div>
                                    <strong>"缓存与限流顺序"</strong>"：请求先过参数校验 → 按 Key 令牌桶限流 → 缓存查询 → 上游请求。缓存条目只写成功且非空的响应，缓存 key 由 provider + Key 的 SHA-256 指纹 + 规范化参数指纹组成，原始 Key 永不作为缓存键。"
                                </div>
                            </div>
                        </div>
                    }.into_any()
                }
                _ => {
                    let cats = ["全部", "网络与传输", "密钥与上游", "缓存", "限流与重试", "网页 UI"];
                    let q = query.get();
                    let cat = cfg_cat.get();
                    let rows: Vec<CfgRow> = all_cfg_rows.get().into_iter().filter(|r| {
                        (cat == "全部" || r.category == cat)
                            && matches_query(&format!("{} {} {} {}", r.flag, r.env, r.scope, r.desc), &q)
                    }).collect();
                    view! {
                        <div>
                            <div class="docs-chip-group docs-cat-chips">
                                {cats.into_iter().map(|c| view! {
                                    <button type="button" class=move || if cfg_cat.get() == c { "md-chip md-chip-active" } else { "md-chip" } on:click=move |_| cfg_cat.set(c)>{c}</button>
                                }).collect_view()}
                            </div>
                            <p class="md-hint docs-count-hint">{format!("共 {} 项配置（CLI 参数优先级高于环境变量，环境变量高于默认值；下表按当前实例已编译的 provider 动态列出各供应商配置）", rows.len())}</p>
                            <div class="md-table-wrap">
                                <table class="md-table">
                                    <thead><tr><th>"CLI 参数"</th><th>"环境变量"</th><th>"默认值"</th><th>"范围"</th><th>"说明"</th></tr></thead>
                                    <tbody>
                                        {if rows.is_empty() {
                                            view! { <tr><td colspan="5" class="md-muted">"没有匹配的配置项。"</td></tr> }.into_any()
                                        } else {
                                            rows.into_iter().map(|r| view! {
                                                <tr>
                                                    <td><code>{r.flag}</code></td>
                                                    <td><code>{r.env}</code></td>
                                                    <td>{r.default}</td>
                                                    <td><span class="md-badge">{r.scope}</span></td>
                                                    <td>{r.desc}</td>
                                                </tr>
                                            }).collect_view().into_any()
                                        }}
                                    </tbody>
                                </table>
                            </div>
                            <div class="md-banner docs-rlog-banner">
                                <Icon name="terminal" />
                                <div>
                                    <strong>"RUST_LOG"</strong>"：默认 "<code>info</code>"，支持 "<code>EnvFilter</code>" 指令（如 "<code>info</code>"、"<code>web_search_mcp=trace</code>"）。"<br/>"所有日志都写入 stderr，绝不写 stdout，以保证 stdio 模式的 MCP JSON-RPC 通道干净无污染。"
                                </div>
                            </div>
                        </div>
                    }.into_any()
                }
            }}
        </div>
    }
}
