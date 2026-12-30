use leptos::prelude::*;
use leptos_router::components::A;

use crate::api::{InstanceInfo, current_origin, fetch_instance_info};
use crate::components::CodeBlock;
use crate::icons::Icon;

struct Feature {
    icon: &'static str,
    title: &'static str,
    desc: &'static str,
}

const FEATURES: &[Feature] = &[
    Feature {
        icon: "layers",
        title: "多租户路径分流",
        desc: "/deepseek 与 /brave 各自独立端点，一个进程同时承载多个团队与用户，无需为每个 Key 单独部署实例。",
    },
    Feature {
        icon: "shield",
        title: "密钥零落盘",
        desc: "Bearer Key 每次请求自带，仅以 SHA-256 指纹参与限流与缓存；内存用完 zeroize 清零，绝不落盘或写入日志。",
    },
    Feature {
        icon: "lock",
        title: "纯 Rust TLS",
        desc: "rustls + ferritls 搭配内嵌 CA 根证书，彻底剔除 OpenSSL、ring 与 aws-lc；musl 全静态单文件拷走即跑。",
    },
    Feature {
        icon: "bolt",
        title: "性能与韧性",
        desc: "HTTP/2 连接池、gzip/brotli 纯 Rust 解压、可重试错误的指数退避重试、按 Key QPS 令牌桶限流；moka 缓存默认关闭。",
    },
    Feature {
        icon: "search",
        title: "丰富搜索形态",
        desc: "DeepSeek 网页搜索、文生图、以图搜图与网页抓取，再补上 Brave 网页搜索，用一套 MCP 协议接入全部能力。",
    },
    Feature {
        icon: "cloud",
        title: "随处部署",
        desc: "Linux .deb / .rpm / .tar.xz、musl 静态与 AVX2 / AVX-512 优化版、Windows 压缩包与多架构 Docker 镜像一应俱全。",
    },
];

#[component]
pub fn Home() -> impl IntoView {
    let instance = RwSignal::new(None::<Result<InstanceInfo, String>>);
    leptos::task::spawn_local(async move {
        let res = fetch_instance_info().await;
        instance.set(Some(res));
    });

    view! {
        <div class="home-page">
            // ---------------- Hero ----------------
            <section class="home-hero">
                <div class="home-hero-glow" aria-hidden="true"></div>
                <div class="home-hero-inner">
                    <span class="md-eyebrow home-eyebrow">
                        <Icon name="bolt" />
                        "纯 Rust · 单文件二进制内嵌 Web UI"
                    </span>
                    <h1 class="home-title">
                        "网页搜索与抓取，"
                        <br class="home-title-br" />
                        <span class="home-title-accent">"一个二进制即可交付"</span>
                    </h1>
                    <p class="home-sub">
                        "web-search-mcp 是支持 DeepSeek 与 Brave 的高性能 MCP 服务器："
                        "HTTP 多租户路径分流 + stdio 本地双模式，把搜索、图像与网页抓取干净地接入你的 Agent。"
                    </p>
                    <div class="md-hero-actions home-actions">
                        <A href="/playground" attr:class="md-btn md-btn-primary home-btn-lg">
                            <Icon name="play_arrow" />
                            "在线调试"
                        </A>
                        <A href="/download" attr:class="md-btn md-btn-tonal home-btn-lg">
                            <Icon name="download" />
                            "下载二进制"
                        </A>
                        <A href="/docs" attr:class="md-btn md-btn-text home-btn-lg">
                            "阅读文档"
                            <Icon name="arrow_forward" />
                        </A>
                    </div>

                    // ---------------- Live instance status bar ----------------
                    <div class="home-status" role="status">
                        {move || match instance.get() {
                            None => view! {
                                <div class="home-status-row home-status-pending">
                                    <span class="home-dot home-dot-idle"></span>
                                    <span class="md-muted">"正在读取当前实例信息…"</span>
                                </div>
                            }.into_any(),
                            Some(Ok(info)) => {
                                let providers = info.providers.clone();
                                let version = info.version.clone();
                                let cache_label = if info.cache_enabled { "缓存已开启" } else { "缓存默认关闭" };
                                view! {
                                    <div class="home-status-row">
                                        <span class="md-badge md-badge-success home-status-badge">
                                            <span class="home-dot home-dot-live"></span>
                                            "运行中"
                                        </span>
                                        <span class="home-status-ver">{format!("v{version}")}</span>
                                        <span class="home-status-sep" aria-hidden="true"></span>
                                        <span class="md-muted home-status-label">"Providers"</span>
                                        {providers.iter().map(|p| {
                                            let label = if p == "deepseek" { "DeepSeek" } else if p == "brave" { "Brave" } else { "其他" };
                                            view! {
                                                <span class="md-badge md-badge-info home-provider-badge">
                                                    <span class="home-dot home-dot-live"></span>
                                                    {label}
                                                </span>
                                            }
                                        }).collect_view()}
                                        <span class="md-badge home-cache-badge">{cache_label}</span>
                                        <span class="md-spacer"></span>
                                        <A href="/status" attr:class="home-status-link">"实例状态 →"</A>
                                    </div>
                                }.into_any()
                            },
                            Some(Err(_)) => view! {
                                <div class="home-status-row home-status-pending">
                                    <Icon name="info" />
                                    <span class="md-muted">"实例信息暂不可用（不影响页面浏览与配置生成）"</span>
                                    <span class="md-spacer"></span>
                                    <A href="/status" attr:class="home-status-link">"实例状态 →"</A>
                                </div>
                            }.into_any(),
                        }}
                    </div>
                </div>
            </section>

            // ---------------- Features ----------------
            <section class="md-section">
                <div class="md-section-head">
                    <h2>"为生产环境而生的搜索底座"</h2>
                    <p>"不依赖 C 运行库，不保存你的 API Key，也不强迫你信任第三方中转。"</p>
                </div>
                <div class="md-grid-3 home-feature-grid">
                    {FEATURES.iter().map(|f| {
                        view! {
                            <article class="md-card-outlined home-feature-card">
                                <div class="md-card-icon"><Icon name=f.icon /></div>
                                <h3>{f.title}</h3>
                                <p class="home-feature-desc">{f.desc}</p>
                            </article>
                        }
                    }).collect_view()}
                </div>
            </section>

            // ---------------- Architecture diagram ----------------
            <section class="md-section">
                <div class="md-section-head">
                    <h2>"密钥只在请求里流动"</h2>
                    <p>"服务端只负责协议转换、限流与转发。看看一次请求如何穿过 web-search-mcp。"</p>
                </div>
                <div class="md-card-outlined home-arch-card">
                    <div class="home-arch-scroll">
                        <svg
                            viewBox="0 0 980 380"
                            class="home-arch-svg"
                            role="img"
                            aria-label="数据流架构图：客户端携带 Bearer Key 请求 /deepseek 或 /brave，服务端转换请求头并转发到上游"
                        >
                            <defs>
                                <marker id="home-arrow" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto">
                                    <path d="M 0 0 L 10 5 L 0 10 z" fill="var(--md-primary)"></path>
                                </marker>
                            </defs>

                            // Client box
                            <rect x="20" y="112" width="178" height="140" rx="20" fill="var(--md-surface-container-low)" stroke="var(--md-outline-variant)"></rect>
                            <text x="109" y="160" text-anchor="middle" font-size="16" font-weight="600" fill="var(--md-on-surface)" font-family="var(--md-font-sans)">"MCP Client"</text>
                            <text x="109" y="186" text-anchor="middle" font-size="13" fill="var(--md-on-surface-variant)" font-family="var(--md-font-sans)">"浏览器 / IDE / Agent"</text>
                            <text x="109" y="222" text-anchor="middle" font-size="11" fill="var(--md-on-surface-variant)" font-family="var(--md-font-mono)">"Streamable HTTP"</text>

                            // Client footnote
                            <text x="20" y="300" font-size="11.5" fill="var(--md-on-surface-variant)" font-family="var(--md-font-sans)">"每次请求自带"</text>
                            <text x="20" y="321" font-size="11" fill="var(--md-primary)" font-family="var(--md-font-mono)">"Authorization:"</text>
                            <text x="20" y="338" font-size="11" fill="var(--md-primary)" font-family="var(--md-font-mono)">"Bearer &lt;key&gt;"</text>

                            // Arrows client -> server
                            <text x="237" y="133" text-anchor="middle" font-size="12" font-weight="600" fill="var(--md-on-surface)" font-family="var(--md-font-mono)">"/deepseek"</text>
                            <line x1="198" y1="150" x2="274" y2="150" stroke="var(--md-primary)" stroke-width="2" marker-end="url(#home-arrow)"></line>
                            <text x="237" y="218" text-anchor="middle" font-size="12" font-weight="600" fill="var(--md-on-surface)" font-family="var(--md-font-mono)">"/brave"</text>
                            <line x1="198" y1="235" x2="274" y2="235" stroke="var(--md-primary)" stroke-width="2" marker-end="url(#home-arrow)"></line>

                            // Server container
                            <rect x="280" y="20" width="380" height="344" rx="24" fill="var(--md-primary-container)"></rect>
                            <text x="470" y="58" text-anchor="middle" font-size="18" font-weight="700" fill="var(--md-on-primary-container)" font-family="var(--md-font-sans)">"web-search-mcp"</text>
                            <text x="470" y="80" text-anchor="middle" font-size="11.5" fill="var(--md-on-primary-container)" font-family="var(--md-font-sans)">"纯 Rust 服务 · 按路径分流 · 密钥不落盘"</text>

                            <rect x="300" y="98" width="340" height="62" rx="14" fill="var(--md-surface)" stroke="var(--md-outline-variant)"></rect>
                            <text x="470" y="121" text-anchor="middle" font-size="12.5" font-weight="600" fill="var(--md-on-surface)" font-family="var(--md-font-sans)">"密钥请求头转换"</text>
                            <text x="470" y="143" text-anchor="middle" font-size="11" fill="var(--md-on-surface-variant)" font-family="var(--md-font-mono)">"DeepSeek: Bearer ｜ Brave: X-Subscription-Token"</text>

                            <rect x="300" y="170" width="340" height="56" rx="14" fill="var(--md-surface)" stroke="var(--md-outline-variant)"></rect>
                            <text x="470" y="193" text-anchor="middle" font-size="12.5" font-weight="600" fill="var(--md-on-surface)" font-family="var(--md-font-sans)">"按 Key 的 QPS 令牌桶限流"</text>
                            <text x="470" y="214" text-anchor="middle" font-size="11" fill="var(--md-on-surface-variant)" font-family="var(--md-font-sans)">"多租户互不影响，超限在本地快速拦截"</text>

                            <rect x="300" y="236" width="340" height="56" rx="14" fill="var(--md-surface)" stroke="var(--md-outline-variant)"></rect>
                            <text x="470" y="259" text-anchor="middle" font-size="12.5" font-weight="600" fill="var(--md-on-surface)" font-family="var(--md-font-sans)">"可选 moka 结果缓存（默认关闭）"</text>
                            <text x="470" y="280" text-anchor="middle" font-size="11" fill="var(--md-on-surface-variant)" font-family="var(--md-font-sans)">"缓存键只含 SHA-256 指纹，不含 Key 原文"</text>

                            <rect x="300" y="302" width="340" height="44" rx="14" fill="var(--md-secondary-container)"></rect>
                            <text x="470" y="329" text-anchor="middle" font-size="12.5" font-weight="600" fill="var(--md-on-secondary-container)" font-family="var(--md-font-sans)">"用完 zeroize 清零内存 · 不写日志"</text>

                            // Arrows server -> upstreams
                            <line x1="660" y1="123" x2="790" y2="123" stroke="var(--md-primary)" stroke-width="2" marker-end="url(#home-arrow)"></line>
                            <text x="725" y="110" text-anchor="middle" font-size="11" fill="var(--md-on-surface-variant)" font-family="var(--md-font-mono)">"Bearer"</text>

                            <line x1="660" y1="279" x2="790" y2="279" stroke="var(--md-primary)" stroke-width="2" marker-end="url(#home-arrow)"></line>
                            <text x="725" y="263" text-anchor="middle" font-size="9.5" fill="var(--md-on-surface-variant)" font-family="var(--md-font-mono)">"X-Subscription-Token"</text>

                            // Upstream boxes
                            <rect x="795" y="68" width="170" height="110" rx="20" fill="var(--md-tertiary-container)"></rect>
                            <text x="880" y="110" text-anchor="middle" font-size="14" font-weight="600" fill="var(--md-on-tertiary-container)" font-family="var(--md-font-sans)">"DeepSeek"</text>
                            <text x="880" y="133" text-anchor="middle" font-size="11.5" fill="var(--md-on-tertiary-container)" font-family="var(--md-font-mono)">"api.deepseek.com"</text>
                            <text x="880" y="156" text-anchor="middle" font-size="11" fill="var(--md-on-tertiary-container)" font-family="var(--md-font-sans)">"搜索 / 图像 / 抓取"</text>

                            <rect x="795" y="224" width="170" height="110" rx="20" fill="var(--md-tertiary-container)"></rect>
                            <text x="880" y="266" text-anchor="middle" font-size="14" font-weight="600" fill="var(--md-on-tertiary-container)" font-family="var(--md-font-sans)">"Brave Search"</text>
                            <text x="880" y="289" text-anchor="middle" font-size="11" fill="var(--md-on-tertiary-container)" font-family="var(--md-font-mono)">"api.search.brave.com"</text>
                            <text x="880" y="312" text-anchor="middle" font-size="11" fill="var(--md-on-tertiary-container)" font-family="var(--md-font-sans)">"网页搜索"</text>
                        </svg>
                    </div>
                    <p class="home-arch-caption md-muted">
                        "出站全程走 rustls 加密连接并校验内嵌 CA 证书；公网入站建议在你的 Nginx / Caddy 反代层终结 HTTPS。"
                    </p>
                </div>
            </section>

            <ConfigGenerator />

            // ---------------- Bottom CTA ----------------
            <section class="home-cta-banner">
                <div class="home-cta-text">
                    <h2>"想立即试一下？"</h2>
                    <p>"打开在线调试台，填自己的 Key 即可直接调用本机服务，密钥只发往你当前访问的实例。"</p>
                </div>
                <A href="/playground" attr:class="md-btn md-btn-primary home-btn-lg">
                    <Icon name="play_arrow" />
                    "打开在线调试台"
                </A>
            </section>
        </div>
    }
}

#[component]
fn ConfigGenerator() -> impl IntoView {
    let origin = current_origin();
    let tab = RwSignal::new("claude");
    let provider = RwSignal::new("deepseek");

    view! {
        <section class="md-section" id="connect">
            <div class="md-card-outlined home-config-card">
                <div class="home-config-head">
                    <div>
                        <div class="md-row home-config-title-row">
                            <span class="md-card-icon home-config-icon"><Icon name="tune" /></span>
                            <h2 class="home-config-title">"接入配置生成器"</h2>
                        </div>
                        <p class="md-muted home-config-sub">"选择你的客户端与服务商，复制即用。占位符处替换成你自己的 API Key 即可。"</p>
                    </div>
                    <div class="home-origin-pill" title="自动读取当前浏览器 origin">
                        <span class="home-dot home-dot-live"></span>
                        <span>"服务地址已自动填入："</span>
                        <code>{origin.clone()}</code>
                    </div>
                </div>

                <div class="md-tabs" role="tablist" aria-label="客户端类型">
                    {[
                        ("claude", "Claude Code"),
                        ("json", "Cursor / VS Code (JSON)"),
                        ("url", "URL 直连说明"),
                        ("stdio", "stdio 本地模式"),
                    ].into_iter().map(|(key, label)| {
                        view! {
                            <button
                                type="button"
                                role="tab"
                                class=move || if tab.get() == key { "md-tab md-tab-active" } else { "md-tab" }
                                aria-selected=move || if tab.get() == key { "true" } else { "false" }
                                on:click=move |_| tab.set(key)
                            >
                                {label}
                            </button>
                        }
                    }).collect_view()}
                </div>

                <div class="home-provider-row">
                    <span class="md-label">"上游服务商"</span>
                    <div class="md-row home-chip-group">
                        <button
                            type="button"
                            class=move || if provider.get() == "deepseek" { "md-chip md-chip-active" } else { "md-chip" }
                            on:click=move |_| provider.set("deepseek")
                        >
                            <Icon name="search" />
                            "DeepSeek"
                        </button>
                        <button
                            type="button"
                            class=move || if provider.get() == "brave" { "md-chip md-chip-active" } else { "md-chip" }
                            on:click=move |_| provider.set("brave")
                        >
                            <Icon name="public" />
                            "Brave"
                        </button>
                    </div>
                </div>

                <div class="home-config-body">
                    {move || {
                        let p = provider.get();
                        let path = if p == "brave" { "/brave" } else { "/deepseek" };
                        let url = format!("{}{}", origin, path);
                        let key_env = if p == "brave" { "BRAVE_API_KEY" } else { "DEEPSEEK_API_KEY" };
                        let key_hint = if p == "brave" { "你的 Brave API Key" } else { "你的 DeepSeek API Key" };
                        let server_name = if p == "brave" { "web-search-brave" } else { "web-search-deepseek" };

                        match tab.get() {
                            "claude" => {
                                let cmd = format!(
                                    "claude mcp add --transport http {server_name} \\\n  \"{url}\" \\\n  --header \"Authorization: Bearer <{key_hint}>\""
                                );
                                view! {
                                    <div>
                                        <CodeBlock title="在终端执行（Claude Code CLI）" code=cmd />
                                        <p class="md-hint home-config-note">
                                            {format!("这条命令会把 {path} 端点注册进 Claude Code。每次 MCP 请求都会通过 --header 带上你的 Bearer Key，服务端不保存它。")}
                                        </p>
                                    </div>
                                }.into_any()
                            },
                            "json" => {
                                let value = serde_json::json!({
                                    "mcpServers": {
                                        server_name: {
                                            "url": url,
                                            "headers": {
                                                "Authorization": format!("Bearer ${{{key_env}}}")
                                            }
                                        }
                                    }
                                });
                                let code = serde_json::to_string_pretty(&value).unwrap_or_default();
                                view! {
                                    <div>
                                        <CodeBlock title="mcp.json（Cursor / VS Code）" code=code />
                                        <p class="md-hint home-config-note">
                                            {format!("请先在系统环境变量中设置 {key_env} 为真实 Key；若你的客户端不做环境变量展开，也可直接把 ${{...}} 替换为实际 Key（注意别提交到公开仓库）。")}
                                        </p>
                                    </div>
                                }.into_any()
                            },
                            "stdio" => {
                                let shell = format!(
                                    "# 本地 stdio 模式无需启动网页服务，由客户端拉起子进程\nexport {key_env}=\"<{key_hint}>\"\nweb-search-mcp --transport stdio --provider {p}"
                                );
                                let value = serde_json::json!({
                                    "mcpServers": {
                                        server_name: {
                                            "command": "web-search-mcp",
                                            "args": ["--transport", "stdio", "--provider", p],
                                            "env": {
                                                key_env: format!("<{key_hint}>")
                                            }
                                        }
                                    }
                                });
                                let json_code = serde_json::to_string_pretty(&value).unwrap_or_default();
                                view! {
                                    <div>
                                        <CodeBlock title="本地直接运行" code=shell />
                                        <CodeBlock title="或写入客户端 mcp.json 的 stdio 配置" code=json_code />
                                        <p class="md-hint home-config-note">
                                            "stdio 模式只读取启动时的环境变量作为固定 Key（DEEPSEEK_API_KEY 或 BRAVE_API_KEY）；所有日志都走 stderr，不会污染 stdout 的 MCP 通信。"
                                        </p>
                                    </div>
                                }.into_any()
                            },
                            _ => {
                                let curl = format!(
                                    "export {key_env}=\"<{key_hint}>\"\n\ncurl -s -X POST {url} \\\n  -H \"Authorization: Bearer ${key_env}\" \\\n  -H \"Content-Type: application/json\" \\\n  -H \"Accept: application/json, text/event-stream\" \\\n  -d '{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/list\",\"params\":{{}}}}'"
                                );
                                view! {
                                    <div>
                                        <div class="md-banner home-url-banner">
                                            <Icon name="info" />
                                            <div>
                                                <strong>"端点地址："</strong>
                                                <code>{url.clone()}</code>
                                                <div class="home-url-banner-sub">
                                                    "HTTP 模式下，API Key 每次请求由客户端的 Authorization: Bearer 头提供，服务端不保存任何密钥。"
                                                </div>
                                            </div>
                                        </div>
                                        <CodeBlock title="用 curl 直接列出工具（自检连通性）" code=curl />
                                    </div>
                                }.into_any()
                            }
                        }
                    }}
                </div>
            </div>
        </section>
    }
}
