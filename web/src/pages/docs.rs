use leptos::prelude::*;
use leptos_router::components::A;

use crate::icons::Icon;

struct ParamRow {
    name: &'static str,
    ty: &'static str,
    default: &'static str,
    desc: &'static str,
}

struct ToolDoc {
    id: &'static str,
    summary: &'static str,
    upstream: &'static str,
    params: &'static [ParamRow],
}

const DEEPSEEK_TOOLS: &[ToolDoc] = &[
    ToolDoc {
        id: "web_search",
        summary: "网页搜索，返回摘要、长摘要与可选全文。支持 site:、\"精确短语\"、lang:zh,en、after:YYYY-MM-DD 等搜索操作符。",
        upstream: "POST {deepseek_base}/v1/tools/search",
        params: &[
            ParamRow {
                name: "query",
                ty: "string",
                default: "必填",
                desc: "1–10,000 个 Unicode 字符，不能全为空白。搜索操作符原样透传给上游。",
            },
            ParamRow {
                name: "count",
                ty: "integer",
                default: "上游默认 10",
                desc: "1–50，期望返回的结果条数。",
            },
            ParamRow {
                name: "ori_question",
                ty: "string",
                default: "—",
                desc: "用户原始问题（≤ 10,000 字符），帮助搜索引擎理解意图。",
            },
            ParamRow {
                name: "localization",
                ty: "string",
                default: "—",
                desc: "用于优先返回本地化结果的 IP 地址。",
            },
            ParamRow {
                name: "need_content",
                ty: "boolean",
                default: "false",
                desc: "为 true 时在每条结果的 content 中附带网页正文（响应体会明显变大）。",
            },
            ParamRow {
                name: "use_cache",
                ty: "boolean",
                default: "—",
                desc: "单次请求缓存开关（仅在服务端已开启缓存时生效）。",
            },
        ],
    },
    ToolDoc {
        id: "image_search",
        summary: "图片搜索：支持文生图（text_to_image）和以图搜图（image_to_image）两种模式。",
        upstream: "POST {deepseek_base}/v1/tools/search（图片模式）",
        params: &[
            ParamRow {
                name: "mode",
                ty: "string",
                default: "必填",
                desc: "只能是 text_to_image 或 image_to_image。",
            },
            ParamRow {
                name: "query",
                ty: "string",
                default: "模式相关",
                desc: "text_to_image 必填；image_to_image 可选，用作辅助描述文本。",
            },
            ParamRow {
                name: "image_url",
                ty: "string",
                default: "模式相关",
                desc: "查询图片 URL（仅 image_to_image）。与 image_base64 二选一；text_to_image 两者都不能传。",
            },
            ParamRow {
                name: "image_base64",
                ty: "string",
                default: "模式相关",
                desc: "纯标准 Base64（不要带 data: 前缀），解码后 ≤ 32 MiB（仅 image_to_image）。",
            },
            ParamRow {
                name: "region",
                ty: "object",
                default: "整张图",
                desc: "相对裁剪区域 {x_min?, y_min?, x_max?, y_max?}，取值范围 [0, 1]。",
            },
            ParamRow {
                name: "count",
                ty: "integer",
                default: "10",
                desc: "1–50。",
            },
            ParamRow {
                name: "ori_question",
                ty: "string",
                default: "—",
                desc: "用户原始问题，辅助理解意图。",
            },
            ParamRow {
                name: "localization",
                ty: "string",
                default: "—",
                desc: "本地化优先 IP 地址。",
            },
            ParamRow {
                name: "need_content",
                ty: "boolean",
                default: "false",
                desc: "为 true 时返回交错的 text / image content 块（响应较大）。",
            },
            ParamRow {
                name: "use_cache",
                ty: "boolean",
                default: "—",
                desc: "单次请求缓存开关。",
            },
        ],
    },
    ToolDoc {
        id: "web_fetch",
        summary: "抓取网页正文并转换为 Markdown。Brave 没有公开抓取端点，因此只有 DeepSeek 提供该工具。",
        upstream: "POST {deepseek_base}/v1/tools/fetch",
        params: &[
            ParamRow {
                name: "url",
                ty: "string",
                default: "必填",
                desc: "带 host 的 HTTP/HTTPS URL，不允许包含 userinfo 账号密码，≤ 8,192 字符。",
            },
            ParamRow {
                name: "use_cache",
                ty: "boolean",
                default: "—",
                desc: "单次请求缓存开关。",
            },
        ],
    },
];

const BRAVE_TOOLS: &[ToolDoc] = &[ToolDoc {
    id: "web_search",
    summary: "Brave 网页搜索。服务端把客户端的 Bearer Key 转成 Brave 要求的 X-Subscription-Token 头发送。",
    upstream: "GET {brave_base}/res/v1/web/search",
    params: &[
        ParamRow {
            name: "query",
            ty: "string",
            default: "必填",
            desc: "1–600 个 Unicode 字符，且最多 75 个词（按空白切分）。支持 site:、\"精确短语\"、-word、filetype:pdf。",
        },
        ParamRow {
            name: "count",
            ty: "integer",
            default: "上游默认 20",
            desc: "1–20，实际返回条数可能少于请求值。",
        },
        ParamRow {
            name: "country",
            ty: "string",
            default: "US",
            desc: "两位国家码（本地大小写不敏感，发送给上游时自动转大写）或 ALL。",
        },
        ParamRow {
            name: "search_lang",
            ty: "string",
            default: "en",
            desc: "2–8 字符，如 en、en-gb、zh-hans、zh-hant、ja（jp 为旧别名）、fr、de 等。",
        },
        ParamRow {
            name: "freshness",
            ty: "string",
            default: "—",
            desc: "pd（24 小时）/ pw（周）/ pm（月）/ py（年），或 YYYY-MM-DDtoYYYY-MM-DD 区间。",
        },
        ParamRow {
            name: "safesearch",
            ty: "string",
            default: "moderate",
            desc: "off、moderate 或 strict。",
        },
        ParamRow {
            name: "offset",
            ty: "integer",
            default: "0",
            desc: "从 0 开始的页码（0–9），配合 count 翻页。",
        },
        ParamRow {
            name: "use_cache",
            ty: "boolean",
            default: "—",
            desc: "单次请求缓存开关。",
        },
    ],
}];

struct CfgRow {
    category: &'static str,
    flag: &'static str,
    env: &'static str,
    default: &'static str,
    scope: &'static str,
    desc: &'static str,
}

const CFG_ROWS: &[CfgRow] = &[
    CfgRow {
        category: "网络与传输",
        flag: "--transport <http|stdio>",
        env: "WSM_TRANSPORT",
        default: "http",
        scope: "both",
        desc: "服务传输方式。HTTP 为无状态 Streamable HTTP，stdio 供本地客户端拉起。",
    },
    CfgRow {
        category: "网络与传输",
        flag: "--listen <addr>",
        env: "WSM_LISTEN",
        default: "127.0.0.1:8080",
        scope: "HTTP",
        desc: "HTTP 监听地址。Docker 镜像内默认覆盖为 0.0.0.0:8080。",
    },
    CfgRow {
        category: "网络与传输",
        flag: "--max-concurrency <n>",
        env: "WSM_MAX_CONCURRENCY",
        default: "512",
        scope: "HTTP",
        desc: "最大并发 MCP 请求数（ConcurrencyLimitLayer 只作用于 MCP 路由，不影响网页静态资源）。",
    },
    CfgRow {
        category: "网络与传输",
        flag: "--allowed-host <h1,h2>",
        env: "WSM_ALLOWED_HOSTS",
        default: "空",
        scope: "HTTP",
        desc: "MCP 路由额外允许的 Host 头（防 DNS rebinding）。通过域名访问时必填。",
    },
    CfgRow {
        category: "网络与传输",
        flag: "--request-timeout-secs <s>",
        env: "WSM_REQUEST_TIMEOUT_SECS",
        default: "60",
        scope: "both",
        desc: "单次上游 HTTP 请求超时时间（秒）。",
    },
    CfgRow {
        category: "密钥与上游",
        flag: "--deepseek-api-key <key>",
        env: "DEEPSEEK_API_KEY",
        default: "未设置",
        scope: "stdio",
        desc: "DeepSeek 静态 Key（仅 stdio 模式；HTTP 模式忽略此配置，使用每请求的 Bearer Key）。",
    },
    CfgRow {
        category: "密钥与上游",
        flag: "--deepseek-base-url <url>",
        env: "DEEPSEEK_BASE_URL",
        default: "https://api.deepseek.com",
        scope: "both",
        desc: "DeepSeek 上游 Base URL（自动去掉末尾 /）。",
    },
    CfgRow {
        category: "密钥与上游",
        flag: "--provider <kind>",
        env: "WSM_PROVIDER",
        default: "deepseek",
        scope: "stdio",
        desc: "stdio 模式下服务的 provider（http 模式下按 URL 路径选择）。",
    },
    CfgRow {
        category: "密钥与上游",
        flag: "--brave-api-key <key>",
        env: "BRAVE_API_KEY",
        default: "未设置",
        scope: "stdio",
        desc: "Brave 静态 Key（仅 stdio 模式）。",
    },
    CfgRow {
        category: "密钥与上游",
        flag: "--brave-base-url <url>",
        env: "BRAVE_BASE_URL",
        default: "https://api.search.brave.com",
        scope: "both",
        desc: "Brave 上游 Base URL。",
    },
    CfgRow {
        category: "缓存",
        flag: "--cache-enabled",
        env: "WSM_CACHE_ENABLED",
        default: "false",
        scope: "both",
        desc: "开启内存结果缓存。CLI 上是布尔开关直接写 --cache-enabled；环境变量写 WSM_CACHE_ENABLED=true。",
    },
    CfgRow {
        category: "缓存",
        flag: "--cache-ttl-secs <s>",
        env: "WSM_CACHE_TTL_SECS",
        default: "300",
        scope: "both",
        desc: "缓存条目存活时间（秒）。",
    },
    CfgRow {
        category: "缓存",
        flag: "--cache-max-entries <n>",
        env: "WSM_CACHE_MAX_ENTRIES",
        default: "10000",
        scope: "both",
        desc: "moka 缓存最大条目容量上限。",
    },
    CfgRow {
        category: "限流与重试",
        flag: "--max-retries <n>",
        env: "WSM_MAX_RETRIES",
        default: "2",
        scope: "both",
        desc: "首次失败后的最大重试次数（仅对可重试错误；0 表示不重试）。",
    },
    CfgRow {
        category: "限流与重试",
        flag: "--search-qps <qps>",
        env: "WSM_SEARCH_QPS",
        default: "100",
        scope: "both",
        desc: "DeepSeek 文搜与图搜共享的按 Key QPS 令牌桶上限。",
    },
    CfgRow {
        category: "限流与重试",
        flag: "--fetch-qps <qps>",
        env: "WSM_FETCH_QPS",
        default: "25",
        scope: "both",
        desc: "DeepSeek web_fetch 的按 Key QPS 上限。",
    },
    CfgRow {
        category: "限流与重试",
        flag: "--brave-search-qps <qps>",
        env: "WSM_BRAVE_SEARCH_QPS",
        default: "20",
        scope: "both",
        desc: "Brave web_search 的本地按 Key QPS 上限（保守默认 20，低于官方 Search 套餐 50/s）。",
    },
    CfgRow {
        category: "网页 UI",
        flag: "--web[=<bool>]",
        env: "WSM_WEB_ENABLED",
        default: "true",
        scope: "HTTP",
        desc: "提供内嵌网页（需编译开启默认的 web feature）。支持 --web=false 或 --web false。",
    },
    CfgRow {
        category: "网页 UI",
        flag: "--no-web",
        env: "—",
        default: "false",
        scope: "HTTP",
        desc: "关闭内嵌网页（优先于 --web 和 WSM_WEB_ENABLED），MCP 端点与 /healthz 不受影响。",
    },
];

fn matches_query(haystack: &str, q: &str) -> bool {
    let q = q.trim().to_lowercase();
    q.is_empty() || haystack.to_lowercase().contains(&q)
}

#[component]
pub fn Docs() -> impl IntoView {
    let tab = RwSignal::new("tools");
    let provider = RwSignal::new("deepseek");
    let tool_idx = RwSignal::new(0usize);
    let cfg_cat = RwSignal::new("全部");
    let query = RwSignal::new(String::new());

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
                            <div class="docs-chip-group">
                                <button type="button" class=move || if provider.get() == "deepseek" { "md-chip md-chip-active" } else { "md-chip" } on:click=move |_| { provider.set("deepseek"); tool_idx.set(0); }>"DeepSeek（/deepseek）"</button>
                                <button type="button" class=move || if provider.get() == "brave" { "md-chip md-chip-active" } else { "md-chip" } on:click=move |_| { provider.set("brave"); tool_idx.set(0); }>"Brave（/brave）"</button>
                            </div>
                        </div>
                        {move || {
                            let tools = if provider.get() == "deepseek" { DEEPSEEK_TOOLS } else { BRAVE_TOOLS };
                            let idx = tool_idx.get().min(tools.len() - 1);
                            let t = &tools[idx];
                            let q = query.get();
                            let rows: Vec<&ParamRow> = t.params.iter().filter(|p| matches_query(&format!("{} {} {}", p.name, p.ty, p.desc), &q)).collect();
                            view! {
                                <div class="docs-tool-picker">
                                    {tools.iter().enumerate().map(|(i, item)| view! {
                                        <button
                                            type="button"
                                            class=move || if tool_idx.get() == i { "md-btn md-btn-tonal" } else { "md-btn md-btn-outlined" }
                                            on:click=move |_| tool_idx.set(i)
                                        >
                                            <Icon name="code" /> <span>{item.id}</span>
                                        </button>
                                    }).collect_view()}
                                </div>
                                <div class="md-card-outlined docs-tool-card">
                                    <div class="md-between md-row docs-tool-title-row">
                                        <h2><code>{t.id}</code></h2>
                                        <span class="md-badge md-badge-info">{t.upstream}</span>
                                    </div>
                                    <p class="md-muted">{t.summary}</p>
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
                            }
                        }}
                    </div>
                }.into_any(),
                "result" => {
                    let q = query.get();
                    let fields = [
                        ("title", "string", "页面标题"),
                        ("url", "string", "来源网页链接（图片搜索时为图片所在来源页）"),
                        ("snippet", "string", "短摘要（约 100–200 字符），适合展示；Brave 映射自 description"),
                        ("summary", "string", "长摘要（约 600–800 字符），更适合模型阅读；Brave 为 description + extra_snippets 拼接"),
                        ("content", "string | array", "正文内容。DeepSeek web_search 仅 need_content=true 时非空；Brave 恒为空字符串（请改用抓取工具）"),
                        ("site_name / site_icon", "string | null", "站点名称与图标（Brave 取 profile.name / profile.img）"),
                        ("date", "string | null", "发布时间（DeepSeek 为 +08:00 的 RFC 3339 时间；Brave 取 page_age）"),
                        ("rerank_score", "float | null", "相关性质量分 0–3（≥ 1.5 为较好匹配；Brave 为 null）"),
                        ("authority", "int | null", "域名权威度 0–4（≥ 3 高度权威；-1/null 表示未知；Brave 为 null）"),
                    ];
                    let filtered: Vec<_> = fields.into_iter().filter(|(n, _, d)| matches_query(&format!("{n} {d}"), &q)).collect();
                    view! {
                        <div class="docs-stack">
                            <div class="md-card-outlined">
                                <h2>"SearchResult 字段"</h2>
                                <p class="md-muted">"web_search 返回形如 "<code>"{\"results\": [SearchResult, ...]}"</code>" 的对象。"</p>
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
                                        <li><code>originurl</code> "：原站图片 URL（可能缺失）。"</li>
                                        <li><code>url</code> " / "<code>thumbnail_url</code>"：DeepSeek 托管的临时链接（约 7 天有效，访问时无需 Key），长期引用请下载或改用 originurl。"</li>
                                        <li><code>image_alt</code>"：图片替代文本。"</li>
                                    </ul>
                                </div>
                                <div class="md-card-outlined">
                                    <h3>"web_fetch 与 Brave 适配细节"</h3>
                                    <ul class="docs-list">
                                        <li><code>web_fetch</code>" 返回 "<code>"{\"title\": \"...\", \"content\": \"<Markdown>\"}"</code>"。"</li>
                                        <li>Brave 请求固定带 <code>text_decorations=false</code>"，上游直接去掉摘要里的 "<code>&lt;strong&gt;</code>" 高亮标签。"</li>
                                        <li>"Brave 固定开启 "<code>result_filter=web</code>" 与 "<code>extra_snippets=true</code>"（最多额外 5 条摘要片段并入 summary）。"</li>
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
                                        <li><code>Error::MissingCredentials</code>"：未携带有效 Bearer API Key。"</li>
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
                    let rows: Vec<&CfgRow> = CFG_ROWS.iter().filter(|r| {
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
                            <p class="md-hint docs-count-hint">{format!("共 {} 项配置（CLI 参数优先级高于环境变量，环境变量高于默认值）", rows.len())}</p>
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
