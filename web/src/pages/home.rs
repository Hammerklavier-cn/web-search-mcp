use leptos::prelude::*;
use leptos_router::components::A;

use crate::api::{
    FreeFilter, InstanceInfo, ProviderMeta, access_tooltip, builtin_provider_fallback,
    current_origin, fetch_instance_info, free_tier_info, has_free_or_keyless, key_optional,
    keyless_info, matches_free_filter, provider_path,
};
use crate::components::{
    CodeBlock, CopyButton, FreeFilterBar, ProviderAccessBadges, ProviderAccessNotes,
    ProviderChipTags,
};
use crate::icons::Icon;

struct Feature {
    icon: &'static str,
    title: &'static str,
    desc: &'static str,
}

const FEATURES: &[Feature] = &[
    Feature {
        icon: "layers",
        title: "多供应商路径分流",
        desc: "/<provider> 独立 MCP 端点（如 /deepseek、/brave、/tavily），一个进程同时承载多家供应商与多团队用户，无需为每个 Key 单独部署实例。",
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
        desc: "HTTP/2 连接池、gzip/brotli 纯 Rust 解压、可重试错误的指数退避重试、按供应商与 Key 隔离的 QPS 令牌桶限流；moka 缓存默认关闭。",
    },
    Feature {
        icon: "search",
        title: "丰富搜索形态",
        desc: "网页搜索、文生图、以图搜图与网页正文提取按供应商能力自由组合，统一以 MCP 协议与 SearchResult 结构返回给 Agent。",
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
    let selected_provider = RwSignal::new(String::from("deepseek"));
    let hero_filter = RwSignal::new(FreeFilter::All);

    leptos::task::spawn_local(async move {
        let res = fetch_instance_info().await;
        if let Ok(info) = &res {
            let details = info.effective_provider_details();
            if !details.is_empty()
                && !details
                    .iter()
                    .any(|p| p.id == selected_provider.get_untracked())
            {
                selected_provider.set(details[0].id.clone());
            }
        }
        instance.set(Some(res));
    });

    let details = Memo::new(move |_| match instance.get() {
        Some(Ok(info)) => {
            let d = info.effective_provider_details();
            if d.is_empty() {
                builtin_provider_fallback()
            } else {
                d
            }
        }
        _ => builtin_provider_fallback(),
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
                        {move || match instance.get() {
                            Some(Ok(ref info)) => {
                                let list = info.effective_provider_details();
                                let names: Vec<String> = list.iter().take(6).map(|p| p.display_name.clone()).collect();
                                format!(
                                    "web-search-mcp 是内置 {} 家供应商（{}{}）的高性能 MCP 服务器：HTTP 多路径分流 + stdio 本地模式，把搜索、图像与网页抓取干净地接入你的 Agent。",
                                    list.len(),
                                    names.join("、"),
                                    if list.len() > 6 { " 等" } else { "" }
                                )
                            }
                            _ => "web-search-mcp 是支持 17 家内置搜索与抓取供应商（DeepSeek、Brave、Tavily、Kagi、Exa、SearXNG、Staan、Marginalia、Wikipedia、Ollama 等）的高性能 MCP 服务器：HTTP 多路径分流 + stdio 本地模式，把搜索、图像与网页抓取干净地接入你的 Agent。".to_string(),
                        }}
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
                            Some(Ok(ref info)) => {
                                let list = info.effective_provider_details();
                                let count = list.len();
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
                                        <span class="md-muted home-status-label">{format!("已编译 {count} 家供应商（点击跳转配置）")}</span>
                                        <span class="md-badge home-cache-badge">{cache_label}</span>
                                        <span class="md-spacer"></span>
                                        <A href="/status" attr:class="home-status-link">"实例状态 →"</A>
                                    </div>
                                    <div class="md-row home-status-filter-row" role="group" aria-label="首页供应商免费筛选">
                                        <span class="md-hint">"免费筛选："</span>
                                        <FreeFilterBar filter=hero_filter compact=true />
                                    </div>
                                    <div class="home-status-providers" aria-label="已启用 Providers">
                                        {move || {
                                            let cur_filter = hero_filter.get();
                                            list.iter()
                                                .filter(|p| matches_free_filter(p, cur_filter))
                                                .map(|p| {
                                                    let id = p.id.clone();
                                                    let mut title = if p.description.is_empty() {
                                                        format!("{}（{}）", p.display_name, p.path)
                                                    } else {
                                                        format!("{} · {}（{}）", p.display_name, p.description, p.path)
                                                    };
                                                    let extra = access_tooltip(p);
                                                    if !extra.is_empty() {
                                                        title.push('\n');
                                                        title.push_str(&extra);
                                                    }
                                                    view! {
                                                        <a
                                                            href="#connect"
                                                            class="md-chip home-provider-chip"
                                                            data-provider-id=id.clone()
                                                            title=title
                                                            on:click=move |_| selected_provider.set(id.clone())
                                                        >
                                                            <span class="home-dot home-dot-live"></span>
                                                            {p.id.clone()}
                                                            <ProviderChipTags meta=p.clone() />
                                                        </a>
                                                    }
                                                })
                                                .collect_view()
                                        }}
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
                    <p>"服务端只负责协议转换、限流与转发。看看一次请求如何穿过 web-search-mcp 到达任意上游供应商。"</p>
                </div>
                <HomeArchDiagram details=details />
            </section>

            <FreeProvidersOverview details=details provider=selected_provider />

            <ConfigGenerator details=details provider=selected_provider />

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
fn FreeProvidersOverview(
    details: Memo<Vec<ProviderMeta>>,
    provider: RwSignal<String>,
) -> impl IntoView {
    let keyless_list = Memo::new(move |_| {
        details
            .get()
            .into_iter()
            .filter(|m| keyless_info(m).is_some())
            .collect::<Vec<_>>()
    });
    let free_list = Memo::new(move |_| {
        details
            .get()
            .into_iter()
            .filter(|m| free_tier_info(m).is_some())
            .collect::<Vec<_>>()
    });

    view! {
        <section class="md-section home-free-section" aria-label="免费与免 Key 供应商速览">
            <div class="md-section-head">
                <h2>"免费 / 免 Key 方案速览"</h2>
                <p>"免 Key 代表不用任何令牌即可直接调用；免费额度代表注册免费账号领取额度、仍需 API Key，两者分开标注不混淆。"</p>
            </div>
            <div class="free-overview-grid">
                <article class="md-card-outlined free-overview-card">
                    <h3 class="free-overview-title">
                        <Icon name="lock_open" /> "免 Key 直接可用（无需令牌）"
                    </h3>
                    {move || {
                        let list = keyless_list.get();
                        if list.is_empty() {
                            return view! { <p class="md-muted">"当前实例未编译启用免 Key 供应商。"</p> }.into_any();
                        }
                        view! {
                            <ul class="free-overview-list">
                                {list.into_iter().map(|meta| {
                                    let k = keyless_info(&meta).unwrap();
                                    let id = meta.id.clone();
                                    let name = meta.display_name.clone();
                                    view! {
                                        <li class="free-overview-item">
                                            <div class="free-overview-item-head">
                                                <span class="free-overview-item-name">{name}</span>
                                                <ProviderAccessBadges meta=meta.clone() />
                                            </div>
                                            <p>{k.note}</p>
                                            <div class="md-row free-overview-item-actions">
                                                <a
                                                    href="#connect"
                                                    class="md-btn md-btn-text free-overview-link"
                                                    on:click=move |_| provider.set(id.clone())
                                                >"生成接入配置 →"</a>
                                                <A href="/playground" attr:class="md-btn md-btn-text free-overview-link">"去调试台"</A>
                                            </div>
                                        </li>
                                    }
                                }).collect_view()}
                            </ul>
                        }.into_any()
                    }}
                </article>

                <article class="md-card-outlined free-overview-card">
                    <h3 class="free-overview-title">
                        <Icon name="card_giftcard" /> "免费额度（需免费注册 Key）"
                    </h3>
                    {move || {
                        let list = free_list.get();
                        if list.is_empty() {
                            return view! { <p class="md-muted">"当前实例未编译启用带免费额度的供应商。"</p> }.into_any();
                        }
                        view! {
                            <ul class="free-overview-list">
                                {list.into_iter().map(|meta| {
                                    let f = free_tier_info(&meta).unwrap();
                                    let id = meta.id.clone();
                                    let name = meta.display_name.clone();
                                    let also_keyless = keyless_info(&meta).is_some();
                                    view! {
                                        <li class="free-overview-item">
                                            <div class="free-overview-item-head">
                                                <span class="free-overview-item-name">
                                                    {name}
                                                    {if also_keyless {
                                                        view! { <span class="chip-tag chip-tag-keyless">"也可免 Key"</span> }.into_any()
                                                    } else {
                                                        ().into_any()
                                                    }}
                                                </span>
                                                <span class="md-badge md-badge-free">{f.label}</span>
                                            </div>
                                            <p>{f.note}</p>
                                            <div class="md-row free-overview-item-actions">
                                                <a
                                                    href="#connect"
                                                    class="md-btn md-btn-text free-overview-link"
                                                    on:click=move |_| provider.set(id.clone())
                                                >"生成接入配置 →"</a>
                                            </div>
                                        </li>
                                    }
                                }).collect_view()}
                            </ul>
                        }.into_any()
                    }}
                    <p class="free-overview-footnote">
                        "注：Brave 自 2026 年 2 月起无独立免费套餐，套餐含 $5/月赠额但需绑信用卡，故未标为免费。"
                    </p>
                </article>
            </div>

            <div class="md-card-outlined home-remote-mcp-card">
                <details class="free-remote-mcp">
                    <summary>"上游官方免 Key 远程 MCP（客户端直连，不经本服务中转）"</summary>
                    <p class="md-muted">"以下三家提供官方免 Key 远程 MCP 端点，适合不想自己部署、也没有 Key 的场景，直接在 MCP 客户端里填 URL 即可："</p>
                    <ul>
                        <li>
                            <strong>"Parallel"</strong>"（web_search / web_fetch）："
                            <code>"https://mcp.parallel.ai/mcp"</code>
                            <CopyButton text="https://mcp.parallel.ai/mcp".to_string() label="复制 URL" />
                        </li>
                        <li>
                            <strong>"Exa"</strong>"（免 Key 试用，要求客户端出口支持纯 IPv4 直连）："
                            <code>"https://mcp.exa.ai/mcp"</code>
                            <CopyButton text="https://mcp.exa.ai/mcp".to_string() label="复制 URL" />
                        </li>
                        <li>
                            <strong>"You.com"</strong>"（免费档 100 次查询/天）："
                            <code>"https://api.you.com/mcp/free"</code>
                            <CopyButton text="https://api.you.com/mcp/free".to_string() label="复制 URL" />
                        </li>
                    </ul>
                </details>
            </div>
        </section>
    }
}

#[component]
fn HomeArchDiagram(details: Memo<Vec<ProviderMeta>>) -> impl IntoView {
    let arrow_color = "var(--md-primary)";
    view! {
        <div class="md-card-outlined home-arch-card">
            <div class="home-arch-scroll">
                <svg
                    viewBox="0 0 980 380"
                    class="home-arch-svg"
                    role="img"
                    aria-label="数据流架构图：客户端携带 Bearer Key 请求 /<provider> 路径，服务端动态路由、转换上游鉴权头并转发到对应的搜索与抓取供应商"
                >
                    <defs>
                        <marker id="home-arrow" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto">
                            <path d="M 0 0 L 10 5 L 0 10 z" fill=arrow_color></path>
                        </marker>
                    </defs>

                    // Client box
                    <rect x="16" y="112" width="180" height="140" rx="20" fill="var(--md-surface-container-low)" stroke="var(--md-outline-variant)"></rect>
                    <text x="106" y="156" text-anchor="middle" font-size="16" font-weight="600" fill="var(--md-on-surface)" font-family="var(--md-font-sans)">"MCP Clients"</text>
                    <text x="106" y="183" text-anchor="middle" font-size="12.5" fill="var(--md-on-surface-variant)" font-family="var(--md-font-sans)">"浏览器 / IDE / Agent"</text>
                    <text x="106" y="215" text-anchor="middle" font-size="11" fill="var(--md-on-surface-variant)" font-family="var(--md-font-mono)">"Streamable HTTP"</text>

                    // Client footnote
                    <text x="16" y="286" font-size="11.5" fill="var(--md-on-surface-variant)" font-family="var(--md-font-sans)">"每次请求自带"</text>
                    <text x="16" y="307" font-size="11" fill="var(--md-primary)" font-family="var(--md-font-mono)">"Authorization:"</text>
                    <text x="16" y="324" font-size="11" fill="var(--md-primary)" font-family="var(--md-font-mono)">"Bearer <key>"</text>

                    // Arrow client -> server (single generic route label)
                    <text x="251" y="165" text-anchor="middle" font-size="12" font-weight="600" fill="var(--md-on-surface)" font-family="var(--md-font-mono)">"/<provider>"</text>
                    <line x1="202" y1="184" x2="296" y2="184" stroke=arrow_color stroke-width="2" marker-end="url(#home-arrow)"></line>
                    <text x="251" y="206" text-anchor="middle" font-size="11" fill="var(--md-on-surface-variant)" font-family="var(--md-font-mono)">"POST"</text>

                    // Server container
                    <rect x="306" y="20" width="368" height="344" rx="24" fill="var(--md-primary-container)"></rect>
                    <text x="490" y="56" text-anchor="middle" font-size="18" font-weight="700" fill="var(--md-on-primary-container)" font-family="var(--md-font-sans)">"web-search-mcp"</text>
                    <text x="490" y="79" text-anchor="middle" font-size="11.5" fill="var(--md-on-primary-container)" font-family="var(--md-font-sans)">"按路径 /<provider> 动态分流 · 密钥不落盘"</text>

                    <rect x="324" y="96" width="332" height="60" rx="14" fill="var(--md-surface)" stroke="var(--md-outline-variant)"></rect>
                    <text x="490" y="120" text-anchor="middle" font-size="12.5" font-weight="600" fill="var(--md-on-surface)" font-family="var(--md-font-sans)">"鉴权头转换（MCP Bearer → 上游凭证头）"</text>
                    <text x="490" y="143" text-anchor="middle" font-size="11" fill="var(--md-on-surface-variant)" font-family="var(--md-font-mono)">"Bearer · X-Subscription-Token · x-api-key 等"</text>

                    <rect x="324" y="166" width="332" height="56" rx="14" fill="var(--md-surface)" stroke="var(--md-outline-variant)"></rect>
                    <text x="490" y="189" text-anchor="middle" font-size="12.5" font-weight="600" fill="var(--md-on-surface)" font-family="var(--md-font-sans)">"按 Key 的 QPS 令牌桶限流"</text>
                    <text x="490" y="210" text-anchor="middle" font-size="11" fill="var(--md-on-surface-variant)" font-family="var(--md-font-sans)">"多租户互不影响，超限在本地快速拦截"</text>

                    <rect x="324" y="232" width="332" height="56" rx="14" fill="var(--md-surface)" stroke="var(--md-outline-variant)"></rect>
                    <text x="490" y="255" text-anchor="middle" font-size="12.5" font-weight="600" fill="var(--md-on-surface)" font-family="var(--md-font-sans)">"可选 moka 结果缓存（默认关闭）"</text>
                    <text x="490" y="276" text-anchor="middle" font-size="11" fill="var(--md-on-surface-variant)" font-family="var(--md-font-sans)">"缓存键只含 SHA-256 指纹，不含 Key 原文"</text>

                    <rect x="324" y="298" width="332" height="44" rx="14" fill="var(--md-secondary-container)"></rect>
                    <text x="490" y="325" text-anchor="middle" font-size="12.5" font-weight="600" fill="var(--md-on-secondary-container)" font-family="var(--md-font-sans)">"用完 zeroize 清零内存 · 不写日志"</text>

                    // Arrow server -> upstreams
                    <line x1="680" y1="184" x2="788" y2="184" stroke=arrow_color stroke-width="2" marker-end="url(#home-arrow)"></line>
                    <text x="734" y="165" text-anchor="middle" font-size="11" fill="var(--md-on-surface-variant)" font-family="var(--md-font-sans)">"上游鉴权"</text>
                    <text x="734" y="206" text-anchor="middle" font-size="11" fill="var(--md-on-surface-variant)" font-family="var(--md-font-sans)">"转发"</text>

                    // Dynamic upstream container
                    <rect x="796" y="24" width="168" height="336" rx="20" fill="var(--md-tertiary-container)"></rect>
                    <text x="880" y="54" text-anchor="middle" font-size="14" font-weight="700" fill="var(--md-on-tertiary-container)" font-family="var(--md-font-sans)">"上游供应商"</text>

                    {move || {
                        let list = details.get();
                        let total = list.len();
                        let show = total.min(7);
                        let mut nodes = Vec::new();
                        for (i, meta) in list.into_iter().take(show).enumerate() {
                            let y = (68 + i as i32 * 30).to_string();
                            let ty = (84 + i as i32 * 30).to_string();
                            let mut label = meta.id;
                            if label.chars().count() > 15 {
                                label = format!("{}…", label.chars().take(14).collect::<String>());
                            }
                            nodes.push(view! {
                                <g>
                                    <rect x="810" y=y width="140" height="24" rx="8" fill="var(--md-surface)"></rect>
                                    <text x="880" y=ty text-anchor="middle" font-size="11.5" fill="var(--md-on-surface)" font-family="var(--md-font-mono)">{label}</text>
                                </g>
                            }.into_any());
                        }
                        let summary_y = (68 + show as i32 * 30 + 22).to_string();
                        let summary = if total > show {
                            format!("等 {total} 家已编译供应商")
                        } else {
                            format!("共 {total} 家已编译供应商")
                        };
                        nodes.push(view! {
                            <g>
                                <text x="880" y=summary_y text-anchor="middle" font-size="11" font-weight="600" fill="var(--md-on-tertiary-container)" font-family="var(--md-font-sans)">{summary}</text>
                                <text x="880" y="338" text-anchor="middle" font-size="10.5" fill="var(--md-on-tertiary-container)" font-family="var(--md-font-sans)">"按 Cargo feature 编译启用"</text>
                            </g>
                        }.into_any());
                        nodes
                    }}
                </svg>
            </div>
            <p class="home-arch-caption md-muted">
                "出站全程走 rustls 加密连接并校验内嵌 CA 证书；公网入站建议在你的 Nginx / Caddy 反代层终结 HTTPS。右侧供应商列表与当前实例 /api/info 同步。"
            </p>
        </div>
    }
}

#[component]
fn ConfigGenerator(details: Memo<Vec<ProviderMeta>>, provider: RwSignal<String>) -> impl IntoView {
    let origin = current_origin();
    let tab = RwSignal::new("claude");
    let filter = RwSignal::new(FreeFilter::All);
    let filtered_details = Memo::new(move |_| {
        details
            .get()
            .into_iter()
            .filter(|p| matches_free_filter(p, filter.get()))
            .collect::<Vec<_>>()
    });
    let active_provider = Memo::new(move |_| {
        let list = filtered_details.get();
        let cur = provider.get();
        list.iter()
            .find(|p| p.id == cur)
            .or_else(|| list.first())
            .map(|p| p.id.clone())
            .unwrap_or(cur)
    });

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

                <div class="md-between md-row home-provider-row home-provider-filter-row">
                    <span class="md-label">"上游服务商"</span>
                    <FreeFilterBar filter=filter compact=true />
                </div>
                <div class="md-row home-chip-group home-config-chips" role="group" aria-label="上游服务商选择">
                    {move || {
                        filtered_details
                            .get()
                            .into_iter()
                            .map(|p| {
                                let pid_data = p.id.clone();
                                let pid_cls = p.id.clone();
                                let pid_aria = p.id.clone();
                                let pid_click = p.id.clone();
                                let label = p.display_name.clone();
                                let extra = access_tooltip(&p);
                                let title = if extra.is_empty() {
                                    format!("{}（{}） · {}", p.display_name, provider_path(&p), p.description)
                                } else {
                                    format!("{}（{}） · {}\n{}", p.display_name, provider_path(&p), p.description, extra)
                                };
                                view! {
                                    <button
                                        type="button"
                                        data-provider-id=pid_data
                                        class=move || if active_provider.get() == pid_cls { "md-chip md-chip-active" } else { "md-chip" }
                                        aria-pressed=move || (active_provider.get() == pid_aria).to_string()
                                        title=title
                                        on:click=move |_| provider.set(pid_click.clone())
                                    >
                                        {label}
                                        <ProviderChipTags meta=p.clone() />
                                    </button>
                                }
                            })
                            .collect_view()
                    }}
                </div>

                <div class="home-config-body">
                    {move || {
                        let list = filtered_details.get();
                        let cur = active_provider.get();
                        let meta = list
                            .iter()
                            .find(|p| p.id == cur)
                            .or_else(|| list.first())
                            .cloned()
                            .or_else(|| builtin_provider_fallback().into_iter().next())
                            .unwrap_or_default();
                        let path = provider_path(&meta);
                        let url = format!("{}{}", origin.trim_end_matches('/'), path);
                        let key_env = meta.key_env.clone();
                        let optional = key_optional(&meta);
                        let server_name = format!("web-search-{}", meta.id);
                        let current_tab = tab.get();

                        let tab_view = match current_tab {
                            "claude" => {
                                let cmd = if optional {
                                    format!(
                                        "claude mcp add --transport http {server_name} \\\n  \"{url}\""
                                    )
                                } else {
                                    format!(
                                        "claude mcp add --transport http {server_name} \\\n  \"{url}\" \\\n  --header \"Authorization: Bearer <{key_env}>\""
                                    )
                                };
                                let note = if meta.key_env.is_empty() {
                                    format!("这条命令会把 {path} 端点注册进 Claude Code。{} 无需 API Key，也不读取 Authorization 头。", meta.display_name)
                                } else if optional {
                                    format!("这条命令会把 {path} 端点注册进 Claude Code。{} 默认无需 API Key（上游鉴权：{}）；如需使用个人额度或受保护实例，可自行追加 --header \"Authorization: Bearer <你的 Key>\"。", meta.display_name, meta.auth_label)
                                } else {
                                    format!("这条命令会把 {path} 端点注册进 Claude Code（上游鉴权方式：{}）。每次 MCP 请求都会通过 --header 带上你的 Bearer Key，服务端不保存它。", meta.auth_label)
                                };
                                view! {
                                    <div>
                                        <CodeBlock title="在终端执行（Claude Code CLI）" code=cmd />
                                        <p class="md-hint home-config-note">{note}</p>
                                    </div>
                                }.into_any()
                            },
                            "json" => {
                                let value = if optional {
                                    serde_json::json!({
                                        "mcpServers": {
                                            server_name: { "url": url }
                                        }
                                    })
                                } else {
                                    serde_json::json!({
                                        "mcpServers": {
                                            server_name: {
                                                "url": url,
                                                "headers": {
                                                    "Authorization": format!("Bearer ${{{key_env}}}")
                                                }
                                            }
                                        }
                                    })
                                };
                                let code = serde_json::to_string_pretty(&value).unwrap_or_default();
                                let note = if meta.key_env.is_empty() {
                                    format!("{} 无需 API Key，直接连接 {} 端点即可。", meta.display_name, path)
                                } else if optional {
                                    format!("{} 上游鉴权为「{}」，默认可不配置 Authorization 头；如需个人额度或自定义凭证，可在 headers 中添加 \"Authorization\": \"Bearer ${{...}}\"（环境变量 {key_env} 可选）。", meta.display_name, meta.auth_label)
                                } else {
                                    format!("请先在系统环境变量中设置 {key_env} 为真实 Key；若你的客户端不做环境变量展开，也可直接把 ${{...}} 替换为实际 Key（注意别提交到公开仓库）。服务端会把 Bearer Key 转换为上游所需的 {} 凭证。", meta.auth_label)
                                };
                                view! {
                                    <div>
                                        <CodeBlock title="mcp.json（Cursor / VS Code）" code=code />
                                        <p class="md-hint home-config-note">{note}</p>
                                    </div>
                                }.into_any()
                            },
                            "stdio" => {
                                let (shell, value) = if key_env.is_empty() {
                                    (
                                        format!(
                                            "# 本地 stdio 模式无需启动网页服务，由客户端拉起子进程（{} 无需 API Key）\nweb-search-mcp --transport stdio --provider {}",
                                            meta.display_name, meta.id
                                        ),
                                        serde_json::json!({
                                            "mcpServers": {
                                                server_name: {
                                                    "command": "web-search-mcp",
                                                    "args": ["--transport", "stdio", "--provider", meta.id]
                                                }
                                            }
                                        }),
                                    )
                                } else {
                                    let shell = if optional {
                                        format!(
                                            "# 本地 stdio 模式无需启动网页服务，由客户端拉起子进程\n# {key_env} 可选：不设置时走免 Key 通道\nweb-search-mcp --transport stdio --provider {}",
                                            meta.id
                                        )
                                    } else {
                                        format!(
                                            "# 本地 stdio 模式无需启动网页服务，由客户端拉起子进程\nexport {key_env}=\"<{key_env}>\"\nweb-search-mcp --transport stdio --provider {}",
                                            meta.id
                                        )
                                    };
                                    let mut env_map = serde_json::Map::new();
                                    env_map.insert(
                                        key_env.clone(),
                                        serde_json::Value::String(if optional { "<可选，留空则走 Keyless>".into() } else { format!("<{key_env}>") }),
                                    );
                                    let value = serde_json::json!({
                                        "mcpServers": {
                                            server_name: {
                                                "command": "web-search-mcp",
                                                "args": ["--transport", "stdio", "--provider", meta.id],
                                                "env": serde_json::Value::Object(env_map),
                                            }
                                        }
                                    });
                                    (shell, value)
                                };
                                let json_code = serde_json::to_string_pretty(&value).unwrap_or_default();
                                let note = if key_env.is_empty() {
                                    format!("stdio 模式无需配置 {} 的任何 API Key；所有日志都走 stderr，不会污染 stdout 的 MCP 通信。", meta.display_name)
                                } else if optional {
                                    format!("stdio 模式从启动时的环境变量读取固定 Key：{key_env} 对 {} 是可选的（{}）；所有日志都走 stderr，不会污染 stdout 的 MCP 通信。", meta.display_name, meta.auth_label)
                                } else {
                                    format!("stdio 模式只读取启动时的环境变量 {key_env} 作为固定 Key（上游鉴权：{}）；所有日志都走 stderr，不会污染 stdout 的 MCP 通信。", meta.auth_label)
                                };
                                view! {
                                    <div>
                                        <CodeBlock title="本地直接运行" code=shell />
                                        <CodeBlock title="或写入客户端 mcp.json 的 stdio 配置" code=json_code />
                                        <p class="md-hint home-config-note">{note}</p>
                                    </div>
                                }.into_any()
                            },
                            _ => {
                                let banner_sub = if meta.key_env.is_empty() {
                                    format!("{} 上游鉴权为「{}」，无需 API Key 即可直接调用。", meta.display_name, meta.auth_label)
                                } else if optional {
                                    format!("该供应商上游鉴权为「{}」，无需 API Key 即可调用；若实例额外配置了访问凭证，也可携带 Authorization: Bearer 头。", meta.auth_label)
                                } else {
                                    format!("HTTP 模式下，API Key 每次请求由客户端的 Authorization: Bearer 头提供（上游鉴权：{}），服务端不保存任何密钥。", meta.auth_label)
                                };
                                view! {
                                    <div class="md-banner home-url-banner">
                                        <Icon name="info" />
                                        <div>
                                            <strong>"端点地址："</strong>
                                            <code>{url.clone()}</code>
                                            <div class="home-url-banner-sub">{banner_sub}</div>
                                        </div>
                                    </div>
                                }.into_any()
                            }
                        };

                        let curl = if meta.key_env.is_empty() {
                            format!(
                                "curl -s -X POST {url} \\\n  -H \"Content-Type: application/json\" \\\n  -H \"Accept: application/json, text/event-stream\" \\\n  -d '{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/list\",\"params\":{{}}}}'\n# {} 完全免 Key，无需任何环境变量或 Authorization 头",
                                meta.display_name
                            )
                        } else if optional {
                            format!(
                                "curl -s -X POST {url} \\\n  -H \"Content-Type: application/json\" \\\n  -H \"Accept: application/json, text/event-stream\" \\\n  -d '{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/list\",\"params\":{{}}}}'\n# {} 无需 Key（可选环境变量 {key_env}）；如实例开启鉴权可附加：-H \"Authorization: Bearer ${{key_env}}\"",
                                meta.display_name, key_env = key_env
                            )
                        } else {
                            format!(
                                "export {key_env}=\"<{key_env}>\"\n\ncurl -s -X POST {url} \\\n  -H \"Authorization: Bearer ${key_env}\" \\\n  -H \"Content-Type: application/json\" \\\n  -H \"Accept: application/json, text/event-stream\" \\\n  -d '{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/list\",\"params\":{{}}}}'"
                            )
                        };

                        let show_access = has_free_or_keyless(&meta);
                        view! {
                            <div>
                                {if show_access {
                                    view! {
                                        <div class="provider-access-summary">
                                            <ProviderAccessBadges meta=meta.clone() />
                                            <ProviderAccessNotes meta=meta.clone() />
                                        </div>
                                    }.into_any()
                                } else {
                                    ().into_any()
                                }}
                                {tab_view}
                                <CodeBlock title="curl 直接列出工具（自检当前端点连通性）" code=curl />
                            </div>
                        }.into_any()
                    }}
                </div>
            </div>
        </section>
    }
}
