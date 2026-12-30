use leptos::prelude::*;
use wasm_bindgen::JsCast;

use crate::api::fetch_instance_info;
use crate::components::CodeBlock;
use crate::icons::Icon;

const REPO_RELEASES: &str = "https://github.com/Hammerklavier-cn/web-search-mcp/releases";
const IMAGE_REPO: &str = "ghcr.io/hammerklavier-cn/web-search-mcp";

fn input_value(ev: &leptos::ev::Event) -> String {
    ev.target()
        .and_then(|t| t.dyn_into::<web_sys::HtmlInputElement>().ok())
        .map(|i| i.value())
        .unwrap_or_default()
}

fn select_value(ev: &leptos::ev::Event) -> String {
    ev.target()
        .and_then(|t| t.dyn_into::<web_sys::HtmlSelectElement>().ok())
        .map(|s| s.value())
        .unwrap_or_default()
}

/// Strip whitespace and an optional leading `v` so users can paste `v0.1.0` too.
fn clean_version(raw: &str) -> String {
    let t = raw.trim();
    t.strip_prefix('v').unwrap_or(t).trim().to_string()
}

struct Artifact {
    filename: String,
    top_dir: String,
    url: String,
    sums_url: String,
    tag: String,
}

/// Reproduce the exact asset names produced by CI release jobs + packaging scripts.
fn build_artifact(
    kind: &str,
    fmt: &str,
    arch: &str,
    libc: &str,
    cpu: &str,
    version: &str,
) -> Option<Artifact> {
    if kind == "docker" || version.is_empty() {
        return None;
    }
    let tag = format!("v{version}");
    let base = format!("{REPO_RELEASES}/download/{tag}");
    let cpu = if arch == "arm64" { "baseline" } else { cpu };

    let (filename, top_dir) = if kind == "windows" {
        let suffix = match cpu {
            "x86-64-v3" => "-x86-64-v3",
            "x86-64-v4" => "-x86-64-v4",
            _ => "",
        };
        let top = format!("web-search-mcp-{version}-windows-amd64{suffix}");
        (format!("{top}.tar.xz"), top)
    } else {
        // CI matrix pkg_rel: gnu / gnu.v3 / gnu.v4 / musl / musl.v3 / musl.v4
        let cpu_short = match cpu {
            "x86-64-v3" => Some("v3"),
            "x86-64-v4" => Some("v4"),
            _ => None,
        };
        let pkg_rel = match &cpu_short {
            Some(v) => format!("{libc}.{v}"),
            None => libc.to_string(),
        };
        match fmt {
            "deb" => {
                // build-deb.sh: normalize_upstream_version replaces '-' with '~'
                let deb_ver = version.replace('-', "~");
                let deb_arch = if arch == "arm64" { "arm64" } else { "amd64" };
                (
                    format!("web-search-mcp_{deb_ver}-1+{pkg_rel}_{deb_arch}.deb"),
                    String::new(),
                )
            }
            "rpm" => {
                // build-rpm.sh: Version cannot contain '-', replaced with '_'
                let rpm_ver = version.replace('-', "_");
                let rpm_arch = if arch == "arm64" { "aarch64" } else { "x86_64" };
                (
                    format!("web-search-mcp-{rpm_ver}-1.{pkg_rel}.{rpm_arch}.rpm"),
                    String::new(),
                )
            }
            _ => {
                // CI always passes --variant (gnu, musl, gnu-x86-64-v3, ...)
                let variant = match &cpu_short {
                    Some(v) => format!("{libc}-x86-64-{v}"),
                    None => libc.to_string(),
                };
                let tar_arch = if arch == "arm64" { "aarch64" } else { "x86_64" };
                let top = format!("web-search-mcp-{version}-linux-{tar_arch}-{variant}");
                (format!("{top}.tar.xz"), top)
            }
        }
    };

    Some(Artifact {
        url: format!("{base}/{filename}"),
        sums_url: format!("{base}/SHA256SUMS"),
        filename,
        top_dir,
        tag,
    })
}

#[component]
pub fn Download() -> impl IntoView {
    let version = RwSignal::new(String::from("0.1.0"));
    let detected_version = RwSignal::new(None::<String>);
    let version_manual = RwSignal::new(false);

    leptos::task::spawn_local(async move {
        if let Ok(info) = fetch_instance_info().await {
            detected_version.set(Some(info.version.clone()));
            if !version_manual.get_untracked() {
                version.set(info.version);
            }
        }
    });

    let kind = RwSignal::new("linux");
    let fmt = RwSignal::new("tar.xz");
    let arch = RwSignal::new("amd64");
    let libc = RwSignal::new("musl");
    let cpu = RwSignal::new("baseline");

    let docker_tag_choice = RwSignal::new("latest");
    let docker_host = RwSignal::new(String::new());
    let docker_env_file = RwSignal::new(String::new());

    view! {
        <div class="dl-page">
            <div class="md-page-head dl-page-head">
                <div>
                    <span class="md-eyebrow dl-eyebrow">"预编译二进制与容器"</span>
                    <h1>"下载选择器"</h1>
                    <p>
                        "选你的平台与发行版，自动拼出与官方发布产物 100% 对应的文件名、下载直链与校验安装命令。"
                    </p>
                </div>
                <a href=REPO_RELEASES target="_blank" rel="noopener" class="md-btn md-btn-outlined dl-releases-top-btn">
                    <Icon name="open_in_new" />
                    "GitHub Releases"
                </a>
            </div>

            // ---------------- Package shape & version ----------------
            <div class="md-card-outlined dl-kind-card-wrap">
                <div class="dl-label-row">
                    <span class="md-label">"1. 选择产物形态"</span>
                </div>
                <div class="dl-kind-grid">
                    {[
                        ("linux", "layers", "Linux 包", ".deb / .rpm / .tar.xz，amd64 与 arm64"),
                        ("windows", "code", "Windows 包", "amd64 .tar.xz，UCRT 构建免 MinGW DLL"),
                        ("docker", "cloud", "Docker 镜像", "GHCR 多架构镜像（linux/amd64 + arm64）"),
                    ].into_iter().map(|(key, icon, title, desc)| {
                        view! {
                            <button
                                type="button"
                                class=move || if kind.get() == key { "dl-kind-card dl-kind-card-active" } else { "dl-kind-card" }
                                on:click=move |_| kind.set(key)
                            >
                                <span class="dl-kind-icon"><Icon name=icon /></span>
                                <span class="dl-kind-title">{title}</span>
                                <span class="dl-kind-desc">{desc}</span>
                            </button>
                        }
                    }).collect_view()}
                </div>

                <div class="dl-version-bar">
                    <div class="dl-version-field">
                        <label class="md-label" for="dl-version-input">"2. 版本号（对应 Release tag 的数字部分）"</label>
                        <div class="dl-version-input-row">
                            <span class="dl-v-prefix">"v"</span>
                            <input
                                id="dl-version-input"
                                class="md-input dl-version-input"
                                type="text"
                                spellcheck="false"
                                prop:value=move || version.get()
                                on:input=move |ev| {
                                    version_manual.set(true);
                                    version.set(input_value(&ev));
                                }
                            />
                            {move || {
                                if version_manual.get() {
                                    let can_restore = detected_version.get().is_some();
                                    view! {
                                        <div class="md-row dl-version-actions">
                                            <span class="md-badge md-badge-info">"手动指定"</span>
                                            {if can_restore {
                                                Some(view! {
                                                    <button
                                                        type="button"
                                                        class="md-btn md-btn-text"
                                                        on:click=move |_| {
                                                            if let Some(v) = detected_version.get() {
                                                                version.set(v);
                                                                version_manual.set(false);
                                                            }
                                                        }
                                                    >
                                                        "恢复实例版本"
                                                    </button>
                                                })
                                            } else { None }}
                                        </div>
                                    }.into_any()
                                } else if detected_version.get().is_some() {
                                    view! {
                                        <span class="md-badge md-badge-success dl-ver-badge">"已匹配当前实例版本"</span>
                                    }.into_any()
                                } else {
                                    view! {
                                        <span class="md-hint dl-ver-badge">"当前实例版本暂未读到，默认填入 0.1.0"</span>
                                    }.into_any()
                                }
                            }}
                        </div>
                    </div>
                    <p class="dl-version-note md-muted">
                        "如果这是预发布版或本地构建，也可前往 "
                        <a href=REPO_RELEASES target="_blank" rel="noopener">"GitHub Releases"</a>
                        " 选择最新正式版。"
                    </p>
                </div>
            </div>

            {move || if kind.get() == "docker" {
                let ver = clean_version(&version.get());
                let is_prerelease = ver.contains('-');
                let base_ver = ver.split('-').next().unwrap_or(&ver);
                let major_minor = match base_ver.rfind('.') {
                    Some(pos) if pos > 0 => base_ver[..pos].to_string(),
                    _ => base_ver.to_string(),
                };

                // Prereleases only publish the exact tag.
                let chosen = docker_tag_choice.get();
                let effective_choice = if is_prerelease && chosen != "exact" { "exact" } else { chosen };
                let tag = match effective_choice {
                    "exact" => ver.clone(),
                    "minor" => major_minor.clone(),
                    _ => "latest".to_string(),
                };
                let image_ref = format!("{IMAGE_REPO}:{tag}");
                let pull_cmd = format!("docker pull {image_ref}");
                let run_cmd = {
                    let mut cmd = String::from("docker run -d --name web-search-mcp \\\n  --restart unless-stopped \\\n  -p 8080:8080");
                    let env_file = docker_env_file.get().trim().to_string();
                    let host = docker_host.get().trim().to_string();
                    if !env_file.is_empty() {
                        cmd.push_str(&format!(" \\\n  --env-file {env_file}"));
                    }
                    if !host.is_empty() {
                        cmd.push_str(&format!(" \\\n  -e WSM_ALLOWED_HOSTS={host}"));
                    }
                    cmd.push_str(&format!(" \\\n  {image_ref}"));
                    cmd
                };
                let tag_exact = format!("精确版本 tag：{}", ver);
                let tag_minor = format!("次版本 tag：{major_minor}");

                view! {
                    <div class="md-card-outlined dl-docker-panel">
                        <div class="dl-panel-head">
                            <h2>"Docker 镜像配置"</h2>
                            <span class="md-badge md-badge-info">"linux/amd64 · linux/arm64 自动按宿主机架构拉取"</span>
                        </div>

                        <div class="dl-docker-tags">
                            {if is_prerelease {
                                view! {
                                    <div class="md-banner md-banner-warn dl-inline-banner">
                                        <Icon name="warning" />
                                        <div>{format!("{ver} 是预发布版（含 -）：CI 只推送精确版本 tag，不会推送 latest 或 major.minor。")}</div>
                                    </div>
                                }.into_any()
                            } else {
                                view! {
                                    <div class="dl-tag-grid">
                                        {[
                                            ("latest", "latest", "最新正式版，适合快速体验"),
                                            ("minor", major_minor.as_str(), "次版本分支最新构建，跟随补丁升级"),
                                            ("exact", ver.as_str(), "锁定精确补丁版本，适合生产部署"),
                                        ].into_iter().map(|(key, val, desc)| {
                                            let val_owned = val.to_string();
                                            let val_for_label = val_owned.clone();
                                            view! {
                                                <button
                                                    type="button"
                                                    class=move || if effective_choice == key { "dl-tag-card dl-tag-card-active" } else { "dl-tag-card" }
                                                    on:click=move |_| docker_tag_choice.set(key)
                                                >
                                                    <code>{val_for_label}</code>
                                                    <span>{desc}</span>
                                                </button>
                                            }
                                        }).collect_view()}
                                    </div>
                                }.into_any()
                            }}
                        </div>
                        {if is_prerelease {
                            view! {
                                <p class="md-hint">{format!("当前使用 tag：{}（正式版才会有 latest 与 major.minor）", tag)}</p>
                            }.into_any()
                        } else {
                            view! { <p class="md-hint">{format!("当前选择：{}；备选标签：{} / {}", tag, tag_minor, tag_exact)}</p> }.into_any()
                        }}

                        <div class="dl-field-grid">
                            <div class="md-field">
                                <label class="md-label" for="dl-docker-host">"WSM_ALLOWED_HOSTS（公网域名访问时必填，可选填）"</label>
                                <input
                                    id="dl-docker-host"
                                    class="md-input"
                                    type="text"
                                    placeholder="例如 search.example.com"
                                    prop:value=move || docker_host.get()
                                    on:input=move |ev| docker_host.set(input_value(&ev))
                                />
                                <span class="md-hint">"Docker 容器默认 WSM_LISTEN=0.0.0.0:8080，用域名反代时必须加白名单。"</span>
                            </div>
                            <div class="md-field">
                                <label class="md-label" for="dl-docker-env">"宿主机 env 配置文件路径（可选，挂载环境配置）"</label>
                                <input
                                    id="dl-docker-env"
                                    class="md-input"
                                    type="text"
                                    placeholder="例如 ./wsm.env（KEY=value 格式）"
                                    prop:value=move || docker_env_file.get()
                                    on:input=move |ev| docker_env_file.set(input_value(&ev))
                                />
                                <span class="md-hint">"通过 --env-file 把宿主机配置注入容器环境；容器本身无需挂载 API Key 文件。"</span>
                            </div>
                        </div>

                        <CodeBlock title="拉取镜像" code=pull_cmd />
                        <CodeBlock title="后台运行（含端口映射与可选配置注入）" code=run_cmd />
                        <p class="md-hint">
                            "镜像内默认非 root 运行（UID 10001）、自带 /healthz 健康检查；镜像内 linux/amd64 固定使用 baseline 指令集二进制以保证兼容。"
                        </p>
                    </div>
                }.into_any()
            } else {
                let ver = clean_version(&version.get());
                let art = build_artifact(kind.get(), fmt.get(), arch.get(), libc.get(), cpu.get(), &ver);
                let is_linux = kind.get() == "linux";
                let effective_cpu = if is_linux && arch.get() == "arm64" { "baseline" } else { cpu.get() };
                let high_cpu = effective_cpu != "baseline";
                let is_windows = kind.get() == "windows";

                view! {
                    <div class="dl-main-grid">
                        // Left: selectors
                        <div class="md-card-outlined dl-options-card">
                            <h2 class="dl-options-title">"构建选项"</h2>

                            {if is_linux {
                                view! {
                                    <div class="dl-opt-group">
                                        <span class="md-label">"包格式"</span>
                                        <div class="dl-chip-wrap">
                                            {[
                                                ("tar.xz", ".tar.xz 通用包"),
                                                ("deb", ".deb (apt)"),
                                                ("rpm", ".rpm (dnf)"),
                                            ].into_iter().map(|(key, label)| {
                                                view! {
                                                    <button
                                                        type="button"
                                                        class=move || if fmt.get() == key { "md-chip md-chip-active" } else { "md-chip" }
                                                        on:click=move |_| fmt.set(key)
                                                    >
                                                        {label}
                                                    </button>
                                                }
                                            }).collect_view()}
                                        </div>
                                    </div>

                                    <div class="dl-opt-group">
                                        <span class="md-label">"CPU 架构"</span>
                                        <div class="dl-chip-wrap">
                                            {[
                                                ("amd64", "amd64 (x86_64)"),
                                                ("arm64", "arm64 (aarch64)"),
                                            ].into_iter().map(|(key, label)| {
                                                view! {
                                                    <button
                                                        type="button"
                                                        class=move || if arch.get() == key { "md-chip md-chip-active" } else { "md-chip" }
                                                        on:click=move |_| {
                                                            arch.set(key);
                                                            if key == "arm64" {
                                                                cpu.set("baseline");
                                                            }
                                                        }
                                                    >
                                                        {label}
                                                    </button>
                                                }
                                            }).collect_view()}
                                        </div>
                                    </div>

                                    <div class="dl-opt-group">
                                        <span class="md-label">"libc / 链接方式"</span>
                                        <div class="dl-chip-wrap">
                                            {[
                                                ("musl", "musl（全静态，推荐）"),
                                                ("gnu", "gnu（glibc ≥ 2.35）"),
                                            ].into_iter().map(|(key, label)| {
                                                view! {
                                                    <button
                                                        type="button"
                                                        class=move || if libc.get() == key { "md-chip md-chip-active" } else { "md-chip" }
                                                        on:click=move |_| libc.set(key)
                                                    >
                                                        {label}
                                                    </button>
                                                }
                                            }).collect_view()}
                                        </div>
                                        <p class="md-hint dl-opt-hint">
                                            {if libc.get() == "musl" {
                                                "musl 版零动态库依赖，在任何发行版（含 Alpine、旧版 glibc 系统）都能直接运行，.deb/.rpm 也不依赖 libc6 版本。"
                                            } else {
                                                "gnu 版动态链接系统 glibc（基于 Ubuntu 22.04 构建），适合 glibc ≥ 2.35 的新版 Debian / Ubuntu / Fedora 系发行版。"
                                            }}
                                        </p>
                                    </div>
                                }.into_any()
                            } else {
                                view! {
                                    <div class="dl-opt-group">
                                        <span class="md-label">"包格式与架构"</span>
                                        <div class="md-row">
                                            <span class="md-badge md-badge-info">".tar.xz 压缩包"</span>
                                            <span class="md-badge">"amd64 (x86_64)"</span>
                                            <span class="md-badge">"Windows 10+"</span>
                                        </div>
                                        <p class="md-hint dl-opt-hint">
                                            "解压后目录内包含 web-search-mcp.exe、README.md 和 LICENSE。使用 MSYS2 UCRT64 工具链链接 UCRT，不需要安装 MinGW 运行库 DLL。"
                                        </p>
                                    </div>
                                }.into_any()
                            }}

                            {if arch.get() == "amd64" || is_windows {
                                view! {
                                    <div class="md-field dl-cpu-field">
                                        <label class="md-label" for="dl-cpu-select">"CPU 指令集优化"</label>
                                        <select
                                            id="dl-cpu-select"
                                            class="md-select"
                                            prop:value=move || cpu.get()
                                            on:change=move |ev| {
                                                let v = select_value(&ev);
                                                cpu.set(match v.as_str() {
                                                    "x86-64-v3" => "x86-64-v3",
                                                    "x86-64-v4" => "x86-64-v4",
                                                    _ => "baseline",
                                                });
                                            }
                                        >
                                            <option value="baseline">"baseline（兼容所有 x86-64）"</option>
                                            <option value="x86-64-v3">"x86-64-v3 (AVX2)"</option>
                                            <option value="x86-64-v4">"x86-64-v4 (AVX-512)"</option>
                                        </select>
                                    </div>
                                }.into_any()
                            } else {
                                view! {
                                    <p class="md-hint dl-opt-hint">"arm64 架构统一按 aarch64 baseline 编译，无 x86 指令集分级选项。"</p>
                                }.into_any()
                            }}

                            {if high_cpu {
                                view! {
                                    <div class="md-banner md-banner-warn dl-avx-banner">
                                        <Icon name="warning" />
                                        <div>
                                            <strong>"确认 CPU 支持再下载！"</strong>
                                            <p>
                                                {if effective_cpu == "x86-64-v3" {
                                                    "该版本开启 AVX2 编译优化，在老旧 CPU 上会立即报 illegal instruction。"
                                                } else {
                                                    "该版本开启 AVX-512 编译优化，仅限支持 AVX512F/BW/DQ/VL 的 CPU，否则立即报 illegal instruction。"
                                                }}
                                            </p>
                                            <code>
                                                {if effective_cpu == "x86-64-v3" {
                                                    "lscpu | grep -w avx2"
                                                } else {
                                                    "lscpu | grep -E 'avx512f|avx512bw|avx512dq|avx512vl'"
                                                }}
                                            </code>
                                        </div>
                                    </div>
                                }.into_any()
                            } else {
                                view! {
                                    <div class="dl-baseline-note">
                                        <Icon name="check" />
                                        <span>"baseline 构建可在任意对应架构的 CPU 上安全运行。"</span>
                                    </div>
                                }.into_any()
                            }}

                            // Package layout summary
                            <div class="dl-summary-box">
                                <span class="dl-summary-title">"包内布局"</span>
                                {if is_windows {
                                    view! {
                                        <p>"<顶层目录>/ 下直接是 web-search-mcp.exe、README.md、LICENSE（不在 bin/ 子目录里）。"</p>
                                    }.into_any()
                                } else if fmt.get() == "tar.xz" {
                                    view! {
                                        <p>"<顶层目录>/ 下含 bin/web-search-mcp、install.sh、systemd/web-search-mcp.service、config/web-search-mcp.env.example。"</p>
                                    }.into_any()
                                } else if fmt.get() == "deb" {
                                    view! {
                                        <p>"二进制装到 /usr/bin/web-search-mcp，环境文件在 /etc/default/web-search-mcp，装完自动启动服务。"</p>
                                    }.into_any()
                                } else {
                                    view! {
                                        <p>"二进制装到 /usr/bin/web-search-mcp，环境文件在 /etc/sysconfig/web-search-mcp（RPM 默认不自动启动服务）。"</p>
                                    }.into_any()
                                }}
                            </div>
                        </div>

                        // Right: outputs
                        <div class="dl-output-col">
                            {match art {
                                None => view! {
                                    <div class="md-card-outlined dl-result-card">
                                        <p class="md-muted">"请先填写有效的版本号。"</p>
                                    </div>
                                }.into_any(),
                                Some(a) => {
                                    let filename = a.filename.clone();
                                    let url = a.url.clone();
                                    let sums_url = a.sums_url.clone();
                                    let tag = a.tag.clone();
                                    let top_dir = a.top_dir.clone();

                                    let release_base = format!("{REPO_RELEASES}/download/{tag}");
                                    let download_cmd = if is_windows {
                                        format!(
                                            "$base = \"{url_base}\"\n$fn = \"{filename}\"\n\nInvoke-WebRequest -Uri \"$base/$fn\" -OutFile $fn\nInvoke-WebRequest -Uri \"$base/SHA256SUMS\" -OutFile \"SHA256SUMS\"\n\n# 对比本地哈希与发布方 SHA256SUMS 记录是否一致\n(Get-FileHash -Algorithm SHA256 \".\\{filename}\").Hash.ToLower()\nSelect-String -SimpleMatch \"{filename}\" \".\\SHA256SUMS\"",
                                            url_base = release_base
                                        )
                                    } else {
                                        format!(
                                            "BASE=\"{base}\"\nFILENAME=\"{filename}\"\n\ncurl -fLO \"$BASE/$FILENAME\"\ncurl -fLO \"$BASE/SHA256SUMS\"\n\n# 只校验当前下载的这个文件（SHA256SUMS 含全部产物）\ngrep -F \"  $FILENAME\" SHA256SUMS | sha256sum -c -",
                                            base = release_base
                                        )
                                    };

                                    let install_cmd = if is_windows {
                                        format!(
                                            "# Windows 10+ 自带 tar.exe；解压到同名目录\ntar -xJf \"{filename}\"\ncd \"{top_dir}\"\n\n# 本地启动 HTTP 服务（浏览器打开 http://127.0.0.1:8080）\n.\\web-search-mcp.exe"
                                        )
                                    } else if fmt.get() == "deb" {
                                        format!(
                                            "sudo apt install ./{filename}\n\n# 查看服务状态（deb 安装后默认已启动）：\nsystemctl status web-search-mcp --no-pager\n\n# 如需改端口或 Host 白名单：\n# sudoedit /etc/default/web-search-mcp && sudo systemctl restart web-search-mcp"
                                        )
                                    } else if fmt.get() == "rpm" {
                                        format!(
                                            "sudo dnf install ./{filename}\n\n# 先按需编辑 /etc/sysconfig/web-search-mcp，再启动服务：\nsudo systemctl enable --now web-search-mcp\ncurl http://127.0.0.1:8080/healthz"
                                        )
                                    } else {
                                        format!(
                                            "tar -xJf \"{filename}\"\ncd \"{top_dir}\"\n\n# 方式一：安装到 /usr/local 并配置 systemd（不装 systemd 加 --no-systemd）\nsudo ./install.sh\n\n# 方式二：不安装，直接用 bin/ 里的二进制前台运行\n# ./bin/web-search-mcp"
                                        )
                                    };

                                    view! {
                                        <div class="md-card-outlined dl-result-card">
                                            <div class="dl-result-head">
                                                <span class="dl-label-row-title">"精确文件名"</span>
                                                <span class="md-badge md-badge-info">{format!("tag {tag}")}</span>
                                            </div>
                                            <div class="dl-filename-box">
                                                <code>{filename.clone()}</code>
                                            </div>
                                            <div class="dl-action-row">
                                                <a href=url.clone() target="_blank" rel="noopener" class="md-btn md-btn-primary">
                                                    <Icon name="download" />
                                                    "直接下载"
                                                </a>
                                                <a href=format!("{REPO_RELEASES}/tag/{tag}") target="_blank" rel="noopener" class="md-btn md-btn-tonal">
                                                    "对应 Release 页"
                                                </a>
                                                <a href=sums_url target="_blank" rel="noopener" class="md-btn md-btn-text">
                                                    "SHA256SUMS"
                                                    <Icon name="open_in_new" />
                                                </a>
                                            </div>
                                            <p class="md-hint dl-fallback-note">
                                                "若直链打不开（例如手动填了不存在的版本号），请前往 "
                                                <a href=REPO_RELEASES target="_blank" rel="noopener">"GitHub Releases 列表"</a>
                                                " 核对正式发布的 tag 与产物。"
                                            </p>
                                        </div>

                                        <div class="md-card-outlined dl-result-card">
                                            <h3 class="dl-cmd-heading">{if is_windows { "下载与校验（PowerShell）" } else { "下载与校验（Linux Shell）" }}</h3>
                                            <CodeBlock
                                                title=if is_windows { "PowerShell" } else { "Bash / Shell" }
                                                code=download_cmd
                                            />
                                            <h3 class="dl-cmd-heading">{if is_windows { "解压与运行" } else { "安装与运行" }}</h3>
                                            <CodeBlock
                                                title=if is_windows { "PowerShell" } else if fmt.get() == "tar.xz" { "Bash / Shell" } else { "安装命令" }
                                                code=install_cmd
                                            />
                                        </div>
                                    }.into_any()
                                }
                            }}
                        </div>
                    </div>
                }.into_any()
            }}

            // ---------------- Decision help ----------------
            <div class="md-card-outlined dl-help-card">
                <div class="dl-help-head">
                    <Icon name="info" />
                    <h2>"我该选哪个？"</h2>
                </div>
                <div class="md-table-wrap">
                    <table class="md-table">
                        <thead>
                            <tr>
                                <th>"你的场景"</th>
                                <th>"推荐选择"</th>
                                <th>"原因"</th>
                            </tr>
                        </thead>
                        <tbody>
                            <tr>
                                <td>"不确定 CPU 型号 / 想省心"</td>
                                <td><code>"musl + baseline"</code>"（或 Docker "<code>":latest"</code>"）"</td>
                                <td>"全静态、无 glibc 版本门槛，baseline 兼容所有 x86-64。"</td>
                            </tr>
                            <tr>
                                <td>"Debian / Ubuntu 想走 apt 统一管理"</td>
                                <td>".deb 包"</td>
                                <td>"自动装 systemd unit 并启动；老旧发行版若提示 libc6 版本不够，换 musl 版 .deb。"</td>
                            </tr>
                            <tr>
                                <td>"Fedora / RHEL / Rocky / Alma"</td>
                                <td>".rpm 包（RHEL 9 优先 musl 版）"</td>
                                <td>"RHEL 9 glibc 为 2.34，不满足 gnu 版 ≥ 2.35 的要求，选静态 musl 版最稳。"</td>
                            </tr>
                            <tr>
                                <td>"追求单核极限且确认支持 AVX2 / AVX-512"</td>
                                <td><code>"x86-64-v3"</code>" / "<code>"x86-64-v4"</code></td>
                                <td>"编译器可调用更宽的向量指令；切勿在未验证的 CPU 上盲选。"</td>
                            </tr>
                            <tr>
                                <td>"树莓派 / ARM 云服务器"</td>
                                <td>"arm64 (aarch64)"</td>
                                <td>"ARM 只有 baseline 构建；Docker 用户直接拉镜像即可自动选到 arm64。"</td>
                            </tr>
                            <tr>
                                <td>"Windows 10 / 11 本机运行"</td>
                                <td>"Windows amd64 .tar.xz"</td>
                                <td>"解压即得 .exe，UCRT 已内置于现代 Windows，不依赖 MinGW DLL。"</td>
                            </tr>
                        </tbody>
                    </table>
                </div>
            </div>
        </div>
    }
}
