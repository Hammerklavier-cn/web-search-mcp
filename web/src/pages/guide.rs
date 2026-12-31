use leptos::prelude::*;
use leptos_router::components::A;

use crate::api::{InstanceInfo, fetch_instance_info, provider_path};
use crate::components::CodeBlock;
use crate::icons::Icon;

const IMAGE: &str = "ghcr.io/hammerklavier-cn/web-search-mcp:latest";

#[component]
pub fn Guide() -> impl IntoView {
    let info = RwSignal::new(None::<InstanceInfo>);
    leptos::task::spawn_local(async move {
        if let Ok(value) = fetch_instance_info().await {
            info.set(Some(value));
        }
    });

    view! {
        <div class="guide-page">
            <div class="md-page-head">
                <span class="md-eyebrow guide-eyebrow">"部署与接入指南"</span>
                <h1>"快速上手"</h1>
                <p>"从零启动 web-search-mcp，到通过公网域名安全提供 MCP 服务，再按业务规模调优缓存、限流与网页开关。"</p>
            </div>

            <div class="guide-layout">
                <aside class="guide-toc" aria-label="本页目录">
                    <div class="guide-toc-title">"本页导航"</div>
                    <nav class="guide-toc-nav">
                        <a href="#quickstart" class="guide-toc-link">"3 分钟跑起来"</a>
                        <a href="#deploy" class="guide-toc-link">"部署方式"</a>
                        <a href="#proxy" class="guide-toc-link">"反向代理与域名"</a>
                        <a href="#tuning" class="guide-toc-link">"性能与安全调优"</a>
                        <a href="#web-toggle" class="guide-toc-link">"网页开关与精简编译"</a>
                    </nav>
                    <div class="guide-toc-footer">
                        <A href="/download" attr:class="md-btn md-btn-tonal guide-toc-cta">
                            <Icon name="download" />
                            "先去下载"
                        </A>
                    </div>
                </aside>

                <div class="guide-content">
                    // ---------------- 1. Quickstart ----------------
                    <section id="quickstart" class="guide-section">
                        <h2>"3 分钟跑起来"</h2>
                        <p class="md-muted">"任选一种方式启动，HTTP 模式默认同时监听 127.0.0.1:8080 与 [::1]:8080（Docker 镜像内默认 0.0.0.0:8080）。"</p>

                        <div class="md-card-outlined guide-block-card">
                            <div class="guide-subhead">
                                <h3>"方式 A：Docker 一键运行"</h3>
                                <span class="md-badge md-badge-info">"最省事"</span>
                            </div>
                            <CodeBlock
                                title="终端"
                                code=format!(
                                    "docker pull {IMAGE}\ndocker run --rm -p 8080:8080 {IMAGE}"
                                )
                            />
                        </div>

                        <div class="guide-grid-2">
                            <div class="md-card-outlined guide-block-card">
                                <div class="guide-subhead">
                                    <h3>"方式 B：预编译包"</h3>
                                    <A href="/download" attr:class="guide-inline-link">"下载 →"</A>
                                </div>
                                <p class="guide-body-text">
                                    "下载对应平台的压缩包或系统包。解压后可直接运行二进制（无需 API Key 启动参数）："
                                </p>
                                <CodeBlock title="直接运行解压出的二进制" code="./bin/web-search-mcp".to_string() />
                            </div>

                            <div class="md-card-outlined guide-block-card">
                                <div class="guide-subhead">
                                    <h3>"方式 C：从源码构建"</h3>
                                    <span class="md-badge">"Rust ≥ 1.88"</span>
                                </div>
                                <CodeBlock
                                    title="先构建内嵌网页，再编译 Rust"
                                    code="# 需要 trunk 与 wasm32-unknown-unknown target\n# 可先用 cargo binstall -y trunk 安装 trunk\nscripts/build-web.sh\ncargo build --release --locked\n./target/release/web-search-mcp".to_string()
                                />
                            </div>
                        </div>

                        <div class="md-banner guide-info-banner">
                            <Icon name="info" />
                            <div>
                                "Cargo feature web 默认开启。如果跳过 "
                                <code>"scripts/build-web.sh"</code>
                                " 直接编译 Rust，构建脚本只会内嵌一张占位提示页；想获得完整网页 UI 请务必先跑前端构建脚本。"
                            </div>
                        </div>

                        <div class="md-card-outlined guide-block-card">
                            <h3>"自检：确认服务活着"</h3>
                            <CodeBlock
                                title="健康检查（输出 ok 即正常）"
                                code="curl http://127.0.0.1:8080/healthz".to_string()
                            />
                            <div class="guide-endpoint-row md-muted">
                                <span>"网页入口："</span>
                                <code>"http://127.0.0.1:8080/"</code>
                                <span class="guide-sep">"·"</span>
                                <span>"MCP 端点："</span>
                                {move || match info.get() {
                                    Some(i) => {
                                        let list = i.effective_provider_details();
                                        let total = list.len();
                                        view! {
                                            {list.into_iter().take(4).map(|p| {
                                                let pth = provider_path(&p);
                                                view! { <code>{format!("POST {pth}")}</code> }
                                            }).collect_view()}
                                            {(total > 4).then(|| view! {
                                                <span class="guide-more-providers">{format!("… 等 {total} 家已编译供应商")}</span>
                                            })}
                                        }
                                    }
                                    .into_any(),
                                    None => view! {
                                        <span>
                                            <code>"POST /<provider>"</code>
                                            "（如 /deepseek、/brave、/tavily）"
                                        </span>
                                    }.into_any()
                                }}
                            </div>
                            <p class="md-hint guide-endpoint-hint">
                                "每个已编译供应商都有独立的 /<provider> 端点路径（可在「实例状态」页查看全部端点与工具清单）。"
                            </p>
                        </div>
                    </section>

                    // ---------------- 2. Deployment tabs ----------------
                    <DeploySection />

                    // ---------------- 3. Reverse proxy ----------------
                    <ProxySection />

                    // ---------------- 4. Tuning ----------------
                    <section id="tuning" class="guide-section">
                        <h2>"性能与安全调优"</h2>
                        <p class="md-muted">"所有参数均可通过环境变量或同名 CLI 参数调整（CLI 优先级更高），默认配置已足够稳健。"</p>

                        <div class="md-grid-3 guide-tune-grid">
                            <article class="md-card-outlined guide-tune-card">
                                <div class="guide-tune-head">
                                    <span class="md-card-icon guide-small-icon"><Icon name="layers" /></span>
                                    <span class="md-badge">"默认关闭"</span>
                                </div>
                                <h3>"结果缓存"</h3>
                                <ul class="guide-list">
                                    <li><code>"WSM_CACHE_ENABLED"</code>"：默认 "<code>"false"</code>"（CLI 传 "<code>"--cache-enabled"</code>" 开关，不带值）"</li>
                                    <li><code>"WSM_CACHE_TTL_SECS"</code>"：TTL 默认 "<code>"300"</code>" 秒"</li>
                                    <li><code>"WSM_CACHE_MAX_ENTRIES"</code>"：最大条目默认 "<code>"10000"</code></li>
                                    <li>"缓存 key 由 provider、Key 的 SHA-256 指纹与请求参数的 SHA-256 指纹拼成，不含 Key 原文；不同 Key 绝不共享缓存。"</li>
                                    <li>"只有成功且非空的结果入库；客户端可传 "<code>"use_cache: false"</code>" 跳过缓存。"</li>
                                </ul>
                            </article>

                            <article class="md-card-outlined guide-tune-card">
                                <div class="guide-tune-head">
                                    <span class="md-card-icon guide-small-icon"><Icon name="bolt" /></span>
                                    <span class="md-badge md-badge-info">"令牌桶限流"</span>
                                </div>
                                <h3>"限流、超时与重试"</h3>
                                <ul class="guide-list">
                                    <li>"QPS 令牌桶按 Key 指纹隔离：DeepSeek 搜索 "<code>"WSM_SEARCH_QPS"</code>"（100）/ 抓取 "<code>"WSM_FETCH_QPS"</code>"（25）、Brave "<code>"WSM_BRAVE_SEARCH_QPS"</code>"（20）；多数供应商 "<code>"WSM_<NAME>_SEARCH_QPS"</code>"（20）与 "<code>"WSM_<NAME>_FETCH_QPS"</code>"（25），例外：Staan（20，无 fetch）、Marginalia（1，无 fetch）、Wikipedia（2，无 fetch）、Ollama（2 / 5），而 Bocha、智谱、Serper、You.com、SearXNG 的预留 fetch 桶无工具触发。"</li>
                                    <li>"本地限流先于缓存执行，命中缓存也消耗令牌；超限时直接返回本地限流错误，不打上游。"</li>
                                    <li><code>"WSM_MAX_RETRIES"</code>"：默认 "<code>"2"</code>"（首次失败后的额外重试次数，传 0 关闭）。只对可重试错误做指数退避（如 408 / 429 限流 / 5xx 与网络、超时错误；Brave 每秒限流按 X-RateLimit-Reset 退避）。"</li>
                                    <li>"月度配额耗尽（如 Brave 429 QUOTA_LIMITED）与普通业务 4xx 错误不重试，避免白白放大上游压力。"</li>
                                </ul>
                            </article>

                            <article class="md-card-outlined guide-tune-card">
                                <div class="guide-tune-head">
                                    <span class="md-card-icon guide-small-icon"><Icon name="shield" /></span>
                                    <span class="md-badge md-badge-success">"零落盘"</span>
                                </div>
                                <h3>"安全模型"</h3>
                                <ul class="guide-list">
                                    <li>"API Key 只存在内存中，用完由 zeroize 清零；不持久化、不进环境配置文件、不写日志。"</li>
                                    <li><code>"ApiKey"</code>" 的 Debug / Display 均为脱敏输出，缓存与限流桶也只拿 SHA-256 指纹。"</li>
                                    <li>"所有 tracing 日志写到 stderr（由 "<code>"RUST_LOG"</code>" 控制，默认 "<code>"info"</code>"），stdout 留给 stdio 的 JSON-RPC 帧。"</li>
                                    <li>"出站支持系统代理（system-proxy）：优先读 "<code>"HTTP_PROXY"</code>" / "<code>"HTTPS_PROXY"</code>" / "<code>"NO_PROXY"</code>"，未设置时用操作系统代理。"</li>
                                </ul>
                            </article>
                        </div>
                        <p class="md-hint guide-qps-hint">
                            "提示：各供应商上游配额不同（例如 Brave 订阅计划通常为 50 req/s，以响应头 X-RateLimit-Limit 为准），本地默认 20 是保守值，可用 WSM_<NAME>_SEARCH_QPS 等按套餐上调。单次上游请求超时由 WSM_REQUEST_TIMEOUT_SECS 控制（默认 60 秒），HTTP 最大并发在途请求由 WSM_MAX_CONCURRENCY 控制（默认 512）。"
                        </p>
                    </section>

                    // ---------------- 5. Web UI toggle ----------------
                    <section id="web-toggle" class="guide-section">
                        <h2>"网页开关与精简编译"</h2>
                        <div class="md-card-outlined guide-block-card">
                            <p class="guide-body-text">
                                "内嵌网页由 Cargo feature "<code>"web"</code>"（默认开启）编译进二进制。运行时即使保留网页，也只会暴露只读的静态资源与 "
                                <code>"GET /api/info"</code>"，不会影响 MCP 接口。"
                            </p>
                            <div class="guide-toggle-grid">
                                <div>
                                    <h3>"只关网页，保留 MCP 与 /healthz"</h3>
                                    <p class="guide-body-text">
                                        "以下三种写法任选其一（"<code>"--no-web"</code>" 优先级最高，会覆盖其他开关）："
                                    </p>
                                    <CodeBlock
                                        title="运行时关闭内嵌 Web UI"
                                        code="# 方式 1：CLI 专用开关\nweb-search-mcp --no-web\n\n# 方式 2：环境变量\nWSM_WEB_ENABLED=false web-search-mcp\n\n# 方式 3：显式布尔参数\nweb-search-mcp --web=false".to_string()
                                    />
                                </div>
                                <div>
                                    <h3>"最精简的纯 CLI 编译"</h3>
                                    <p class="guide-body-text">
                                        "完全不编入网页资源与 rust-embed，适合纯 API / stdio 部署场景："
                                    </p>
                                    <CodeBlock
                                        title="不带默认 features 编译（provider 可按需挑选）"
                                        code="# 从 17 个内置 provider feature 中按需组合（deepseek / brave / tavily / kagi /\n# firecrawl / exa / bocha / zhipu / serper / youcom / linkup / jina / searxng /\n# staan / marginalia / wikipedia / ollama）\ncargo build --release --locked \\\n  --no-default-features \\\n  --features deepseek,brave,tavily,serper,http,stdio".to_string()
                                    />
                                    <p class="md-hint">
                                        "缺少 web feature 时二进制不内嵌网页，但已编译的各 /<provider> MCP 端点与 /healthz 照常可用。"
                                    </p>
                                </div>
                            </div>
                        </div>
                    </section>
                </div>
            </div>
        </div>
    }
}

#[component]
fn DeploySection() -> impl IntoView {
    let tab = RwSignal::new("docker");

    view! {
        <section id="deploy" class="guide-section">
            <h2>"部署方式"</h2>
            <p class="md-muted">"根据团队运维习惯选择容器或 systemd 托管。生产环境建议配合进程守护与反向代理。"</p>
            <div class="md-card-outlined guide-block-card guide-tabs-card">
                <div class="md-tabs" role="tablist" aria-label="部署方式">
                    {[
                        ("docker", "Docker 容器"),
                        ("systemd", "systemd（deb / rpm）"),
                        ("tarxz", "tar.xz 手动安装"),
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

                {move || match tab.get() {
                    "docker" => view! {
                        <div>
                            <p class="guide-body-text">
                                "镜像基于 Debian slim，二进制内嵌静态 musl 构建，默认以非 root 用户（UID/GID 10001）运行，并自带 "
                                <code>"GET /healthz"</code>" 健康检查。"
                            </p>
                            <div class="md-banner guide-info-banner">
                                <Icon name="info" />
                                <div>
                                    "容器内默认环境变量是 "<code>"WSM_LISTEN=0.0.0.0:8080"</code>"（方便宿主机通过 -p 映射端口访问），与裸机默认的 127.0.0.1 不同。"
                                </div>
                            </div>
                            <CodeBlock
                                title="后台运行（按域名对外提供服务时去掉注释）"
                                code=format!(
                                    "docker run -d --name web-search-mcp \\\n  --restart unless-stopped \\\n  -p 8080:8080 \\\n  -e WSM_ALLOWED_HOSTS=search.example.com \\\n  {IMAGE}"
                                )
                            />
                        </div>
                    }.into_any(),
                    "systemd" => view! {
                        <div>
                            <p class="guide-body-text">
                                "用 "<code>".deb"</code>" 或 "<code>".rpm"</code>" 安装后，二进制位于 "<code>"/usr/bin/web-search-mcp"</code>"，systemd unit 名为 "
                                <code>"web-search-mcp.service"</code>"，默认只监听回环地址 "<code>"127.0.0.1:8080"</code>" 与 "<code>"[::1]:8080"</code>"。"
                            </p>
                            <ul class="guide-list guide-plain-list">
                                <li>"环境配置文件：Debian / Ubuntu 为 "<code>"/etc/default/web-search-mcp"</code>"；Fedora / RHEL 为 "<code>"/etc/sysconfig/web-search-mcp"</code>"。格式为 KEY=value，无需 export。修改后在升级或重装时均会保留（RPM 新版默认值另存为 .rpmnew）。"</li>
                                <li>"自定义 unit 参数（如额外环境变量或资源限制）请用 "<code>"sudo systemctl edit web-search-mcp"</code>" 添加 drop-in，不要直接改 "<code>"/lib/systemd/system/"</code>" 下的包内 unit，以免升级时被替换。"</li>
                                <li>"服务托管：.deb 安装后自动拉起服务；.rpm 遵循 RHEL/Fedora 惯例只注册 unit，需手动 enable 启动。"</li>
                                <li>"安全加固：unit 已启用 DynamicUser、ProtectSystem=strict、空 CapabilityBoundingSet，因此不能直接绑定 1024 以下端口（公网 443 交给 Nginx / Caddy 转发）。"</li>
                            </ul>
                            <CodeBlock
                                title="修改配置并重启"
                                code="# Debian / Ubuntu：sudoedit /etc/default/web-search-mcp\n# Fedora / RHEL：  sudoedit /etc/sysconfig/web-search-mcp\nsudo systemctl enable --now web-search-mcp\nsudo systemctl restart web-search-mcp\nsystemctl status web-search-mcp --no-pager".to_string()
                            />
                        </div>
                    }.into_any(),
                    _ => view! {
                        <div>
                            <p class="guide-body-text">
                                "适合想把服务装进 "<code>"/usr/local"</code>" 或自定义目录的用户。压缩包内自带二进制、systemd unit、环境文件模板与 "
                                <code>"install.sh"</code>"。"
                            </p>
                            <CodeBlock
                                title="解压并用 install.sh 安装"
                                code="tar -xJf web-search-mcp-<版本>-linux-x86_64-musl.tar.xz\ncd web-search-mcp-<版本>-linux-x86_64-musl\n\n# 安装到 /usr/local 并生成 systemd unit\nsudo ./install.sh\n\n# 或只安装二进制和文档、不动 systemd：\n# sudo ./install.sh --no-systemd\n\n# 或者直接原地前台运行，不安装任何文件：\n./bin/web-search-mcp".to_string()
                            />
                            <ul class="guide-list guide-plain-list">
                                <li>"install.sh 只写文件，不会自动启动服务。完成后执行 "<code>"sudo systemctl daemon-reload && sudo systemctl enable --now web-search-mcp"</code>"。"</li>
                                <li>"环境文件写入 "<code>"/etc/web-search-mcp/web-search-mcp.env"</code>"，若已存在则保留原配置不覆盖。unit 若被本地改过也不会直接覆盖，新默认 unit 会另存为 "<code>.new</code>" 供对比合并。"</li>
                                <li>"支持 "<code>"--prefix /opt/wsm"</code>" 自定义安装前缀，unit 中的 ExecStart 路径会自动同步改写。"</li>
                            </ul>
                        </div>
                    }.into_any(),
                }}
            </div>
        </section>
    }
}

#[component]
fn ProxySection() -> impl IntoView {
    let proxy = RwSignal::new("nginx");

    let nginx_conf = String::from(
        "server {\n    listen 443 ssl http2;\n    server_name search.example.com;\n\n    ssl_certificate     /etc/ssl/certs/search.example.com.pem;\n    ssl_certificate_key /etc/ssl/private/search.example.com.key;\n\n    # 以图搜图的 base64 请求体较大，放宽请求体上限\n    client_max_body_size 64m;\n\n    location / {\n        proxy_pass http://127.0.0.1:8080;\n        proxy_http_version 1.1;\n\n        # 透传 Host 与客户端自带的 Bearer Key\n        proxy_set_header Host $host;\n        proxy_set_header Authorization $http_authorization;\n        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;\n        proxy_set_header X-Forwarded-Proto $scheme;\n        proxy_set_header Connection \"\";\n\n        # 兼容 SSE 流式响应、放宽长请求超时\n        proxy_buffering off;\n        proxy_read_timeout 300s;\n        proxy_send_timeout 300s;\n    }\n}",
    );

    let caddy_conf = String::from(
        "search.example.com {\n    # Caddy 自动申请并续期 HTTPS 证书\n    encode gzip\n\n    request_body {\n        max_size 64MiB\n    }\n\n    reverse_proxy 127.0.0.1:8080 {\n        # 透传原始域名与 Bearer Key\n        header_up Host {host}\n        header_up Authorization {>Authorization}\n\n        # 关闭响应缓冲、即时冲刷 SSE，放宽上游读取超时\n        flush_interval -1\n        transport http {\n            read_timeout 300s\n        }\n    }\n}",
    );

    view! {
        <section id="proxy" class="guide-section">
            <h2>"反向代理与公网域名"</h2>
            <p class="md-muted">
                "想把服务挂到 search.example.com 之类的域名下？这一步最容易踩坑的是 Host 头白名单。"
            </p>

            <div class="md-banner md-banner-warn guide-warn-banner">
                <Icon name="warning" />
                <div>
                    <strong>"必须设置 WSM_ALLOWED_HOSTS，否则 MCP 接口会被拒绝！"</strong>
                    <p class="guide-banner-p">
                        "为防止 DNS-rebinding 攻击，所有 /<provider> MCP 端点默认只放行 localhost、127.0.0.1 和 ::1。通过公网域名或内网非回环 IP 访问时，必须把该域名写进 WSM_ALLOWED_HOSTS（多个用英文逗号分隔，例如 WSM_ALLOWED_HOSTS=search.example.com），否则 MCP 请求会返回 Host 校验错误。"
                    </p>
                    <p class="guide-banner-p">
                        "特别注意：网页本身和 /healthz 不经过这道 Host 白名单检查——所以你会看到“网页能正常打开、健康检查也是 ok，唯独 MCP 调用失败”的现象。后端建议继续监听 127.0.0.1:8080，由同机反代转发。"
                    </p>
                </div>
            </div>

            <div class="md-card-outlined guide-block-card guide-tabs-card">
                <div class="md-tabs" role="tablist" aria-label="反向代理软件">
                    <button
                        type="button"
                        role="tab"
                        class=move || if proxy.get() == "nginx" { "md-tab md-tab-active" } else { "md-tab" }
                        on:click=move |_| proxy.set("nginx")
                    >
                        "Nginx"
                    </button>
                    <button
                        type="button"
                        role="tab"
                        class=move || if proxy.get() == "caddy" { "md-tab md-tab-active" } else { "md-tab" }
                        on:click=move |_| proxy.set("caddy")
                    >
                        "Caddy"
                    </button>
                </div>

                {move || if proxy.get() == "nginx" {
                    view! { <CodeBlock title="Nginx 站点配置（443 HTTPS）" code=nginx_conf.clone() /> }.into_any()
                } else {
                    view! { <CodeBlock title="Caddyfile（自动 HTTPS）" code=caddy_conf.clone() /> }.into_any()
                }}

                <ul class="guide-list guide-plain-list">
                    <li>"客户端连接地址填写 "<code>"https://search.example.com/<provider>"</code>"（例如 "<code>"https://search.example.com/tavily"</code>"、 "<code>"https://search.example.com/brave"</code>"，替换成目标供应商 id），每个客户端用自己的 "<code>"Authorization: Bearer"</code>" 头。"</li>
                    <li>"白名单只需写主机名（如 search.example.com，不带 https://），匹配时不区分端口；如果代理层改写了 Host，请确保反代透传的是客户端原始域名。"</li>
                    <li>"公网部署务必全程使用 HTTPS。API Key 放在请求头里，明文 HTTP 一旦经过公网中间链路就等于把 Key 交出去。"</li>
                    <li>"若同时允许内网 IP（例如 192.168.1.20）访问，把它一并加进 "<code>"WSM_ALLOWED_HOSTS=search.example.com,192.168.1.20"</code>"。"</li>
                </ul>
            </div>
        </section>
    }
}
