//! Instance status dashboard (`/status`): `/healthz` liveness + `/api/info`.

use std::cell::RefCell;

use leptos::prelude::*;
use leptos_router::components::A;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

use crate::api::{
    FreeFilter, InstanceInfo, ProviderMeta, current_origin, fetch_instance_info, free_tier_info,
    key_optional, keyless_info, matches_free_filter, provider_path,
};
use crate::components::{CopyButton, FreeFilterBar, ProviderAccessBadges};
use crate::icons::Icon;

#[derive(Clone)]
struct HealthReport {
    ok: bool,
    status_code: Option<u16>,
    latency_ms: f64,
    detail: String,
}

fn now_locale_time() -> String {
    let date = js_sys::Date::new_0();
    date.to_locale_time_string("zh-CN").into()
}

#[allow(clippy::too_many_arguments)]
fn start_refresh(
    loading: RwSignal<bool>,
    info: RwSignal<Option<InstanceInfo>>,
    info_err: RwSignal<Option<String>>,
    health: RwSignal<Option<HealthReport>>,
    last_updated: RwSignal<Option<String>>,
) {
    if loading.get_untracked() {
        return;
    }
    loading.set(true);

    leptos::task::spawn_local(async move {
        let origin = current_origin();
        let t0 = js_sys::Date::now();
        let report = match reqwest::get(format!("{origin}/healthz")).await {
            Ok(resp) => {
                let code = resp.status().as_u16();
                let ok = resp.status().is_success();
                let body = resp.text().await.unwrap_or_default();
                let ms = (js_sys::Date::now() - t0).max(0.0);
                HealthReport {
                    ok,
                    status_code: Some(code),
                    latency_ms: ms,
                    detail: if ok {
                        format!("服务存活正常（响应内容：{}）", body.trim())
                    } else {
                        format!("健康检查返回非 2xx 状态：{}", body.trim())
                    },
                }
            }
            Err(e) => HealthReport {
                ok: false,
                status_code: None,
                latency_ms: (js_sys::Date::now() - t0).max(0.0),
                detail: format!("无法连接 /healthz：{e}"),
            },
        };
        health.set(Some(report));

        match fetch_instance_info().await {
            Ok(value) => {
                info.set(Some(value));
                info_err.set(None);
            }
            Err(e) => {
                info_err.set(Some(format!(
                    "读取 /api/info 失败：{e}（Web UI 可能被禁用或尚未启动）"
                )));
            }
        }

        last_updated.set(Some(now_locale_time()));
        loading.set(false);
    });
}

#[component]
fn ProviderCard(meta: ProviderMeta, enabled: bool, origin: String) -> impl IntoView {
    let path_label = provider_path(&meta);
    let endpoint = format!("{}{}", origin.trim_end_matches('/'), path_label);
    let display_name = if meta.display_name.is_empty() {
        meta.id.clone()
    } else {
        meta.display_name.clone()
    };
    let tools = if meta.tools.is_empty() {
        vec!["web_search".to_string()]
    } else {
        meta.tools.clone()
    };
    let auth_label = if meta.auth_label.is_empty() {
        "Bearer".to_string()
    } else {
        meta.auth_label.clone()
    };
    let optional_key = key_optional(&meta);
    let key_env = meta.key_env.clone();
    let description = if meta.description.is_empty() {
        format!("{display_name} MCP Streamable HTTP 端点，支持工具见上方标签。")
    } else {
        meta.description.clone()
    };

    view! {
        <article class="status-provider-card" data-provider-id=meta.id.clone()>
            <div class="status-provider-head">
                <div class="status-provider-name">
                    <span class={if enabled { "status-dot status-dot-ok" } else { "status-dot" }}></span>
                    <strong>{display_name}</strong>
                </div>
                {if enabled {
                    view! { <span class="md-badge md-badge-success status-enabled-badge">"已启用"</span> }.into_any()
                } else {
                    view! { <span class="md-badge status-enabled-badge">"未编译启用"</span> }.into_any()
                }}
            </div>
            <div class="status-subline">
                <span class="md-badge">{meta.id.clone()}</span>
                <code class="status-path-code">{path_label.clone()}</code>
                <ProviderAccessBadges meta=meta.clone() />
            </div>
            <p class="status-provider-desc md-muted">{description}</p>
            <div class="status-tool-badges" aria-label="提供工具">
                {tools.into_iter().map(|t| view! {
                    <code class="status-tool-tag">{t}</code>
                }).collect_view()}
            </div>
            <div class="status-meta-list">
                <div class="status-meta-row">
                    <span class="status-meta-label">"上游鉴权"</span>
                    <code>{auth_label}</code>
                </div>
                <div class="status-meta-row">
                    <span class="status-meta-label">"stdio 环境变量"</span>
                    <span class="status-env-val">
                        {if key_env.is_empty() {
                            view! { <span class="md-muted">"—"</span> }.into_any()
                        } else {
                            view! { <code>{key_env}</code> }.into_any()
                        }}
                        {if optional_key {
                            view! { <span class="md-hint">"（可选，无需 Key 也可用）"</span> }.into_any()
                        } else {
                            ().into_any()
                        }}
                    </span>
                </div>
                {if let Some(k) = keyless_info(&meta) {
                    view! {
                        <div class="status-meta-row status-access-row">
                            <span class="status-meta-label">"免 Key 说明"</span>
                            <span class="status-access-note">{k.note}</span>
                        </div>
                    }.into_any()
                } else {
                    ().into_any()
                }}
                {if let Some(f) = free_tier_info(&meta) {
                    view! {
                        <div class="status-meta-row status-access-row">
                            <span class="status-meta-label">"免费额度"</span>
                            <span class="status-access-note">{f.note}</span>
                        </div>
                    }.into_any()
                } else {
                    ().into_any()
                }}
            </div>
            <div class="status-endpoint-row">
                <code title=endpoint.clone()>{endpoint.clone()}</code>
                {if enabled {
                    view! { <CopyButton text=endpoint /> }.into_any()
                } else {
                    ().into_any()
                }}
            </div>
        </article>
    }
}

#[component]
pub fn Status() -> impl IntoView {
    let info: RwSignal<Option<InstanceInfo>> = RwSignal::new(None);
    let info_err: RwSignal<Option<String>> = RwSignal::new(None);
    let health: RwSignal<Option<HealthReport>> = RwSignal::new(None);
    let loading = RwSignal::new(false);
    let last_updated: RwSignal<Option<String>> = RwSignal::new(None);
    let auto_refresh = RwSignal::new(false);
    let provider_filter = RwSignal::new(FreeFilter::All);

    start_refresh(loading, info, info_err, health, last_updated);

    // Single interval created once for the component lifetime; each tick checks
    // `auto_refresh`. `on_cleanup` removes the timer and drops the closure when
    // navigating away from `/status` (closure itself stays in thread-local
    // storage so `on_cleanup`'s Send+Sync bound is satisfied).
    type IntervalEntries = Vec<(i32, Closure<dyn FnMut()>)>;
    thread_local! {
        static INTERVAL_CLOSURES: RefCell<IntervalEntries> =
            const { RefCell::new(Vec::new()) };
    }

    if let Some(window) = web_sys::window() {
        let cb = Closure::<dyn FnMut()>::new(move || {
            if auto_refresh.get_untracked() {
                start_refresh(loading, info, info_err, health, last_updated);
            }
        });
        match window.set_interval_with_callback_and_timeout_and_arguments_0(
            cb.as_ref().unchecked_ref(),
            10_000,
        ) {
            Ok(handle) => {
                INTERVAL_CLOSURES.with(|list| list.borrow_mut().push((handle, cb)));
                on_cleanup(move || {
                    if let Some(w) = web_sys::window() {
                        w.clear_interval_with_handle(handle);
                    }
                    INTERVAL_CLOSURES.with(|list| {
                        list.borrow_mut().retain(|(h, _)| *h != handle);
                    });
                });
            }
            Err(_) => {
                drop(cb);
            }
        }
    }

    let origin = current_origin();
    let host = web_sys::window()
        .and_then(|w| w.location().host().ok())
        .unwrap_or_default();

    view! {
        <div class="md-page-head status-head">
            <div class="md-between md-row status-head-row">
                <div>
                    <div class="md-row status-eyebrow">
                        <span class="md-badge md-badge-info"><Icon name="cloud" /> "Instance Status"</span>
                    </div>
                    <h1>"实例状态"</h1>
                    <p class="md-muted">"实时查看当前 web-search-mcp 服务的健康探针、已启用 Provider、运行参数与 MCP 接入地址。"</p>
                </div>
                <div class="status-controls">
                    <label class="status-switch">
                        <input
                            type="checkbox"
                            prop:checked=move || auto_refresh.get()
                            on:change=move |ev| auto_refresh.set(event_target_checked(&ev))
                        />
                        <span>"每 10 秒自动刷新"</span>
                    </label>
                    <button
                        type="button"
                        class="md-btn md-btn-tonal"
                        disabled=move || loading.get()
                        on:click=move |_| start_refresh(loading, info, info_err, health, last_updated)
                    >
                        {move || if loading.get() { "刷新中…" } else { "刷新状态" }}
                    </button>
                </div>
            </div>
            {move || last_updated.get().map(|t| view! {
                <div class="md-hint status-updated">"上次更新：" {t}</div>
            })}
        </div>

        {move || info_err.get().map(|err| view! {
            <div class="md-banner md-banner-warn">
                <Icon name="warning" />
                <div>{err}</div>
            </div>
        })}

        <!-- Top row: health + version -->
        <div class="status-grid-2">
            <section class="md-card-outlined status-card">
                <div class="status-card-title">
                    <span class="status-card-icon"><Icon name="shield" /></span>
                    <h2>"服务健康状态"</h2>
                </div>
                {move || match health.get() {
                    Some(h) if h.ok => view! {
                        <div class="status-health-body">
                            <div class="md-row">
                                <span class="md-badge md-badge-success status-badge-lg">
                                    "正常 · /healthz " {h.status_code.unwrap_or(200)} " · " {format!("{:.0}", h.latency_ms)} " ms"
                                </span>
                            </div>
                            <p class="md-muted status-desc">{h.detail}</p>
                        </div>
                    }.into_any(),
                    Some(h) => view! {
                        <div class="status-health-body">
                            <div class="md-row">
                                <span class="md-badge md-badge-error status-badge-lg">
                                    "异常 · " {h.status_code.map(|c| format!("/healthz {c}")).unwrap_or_else(|| "连接失败".into())}
                                </span>
                            </div>
                            <p class="md-muted status-desc">{h.detail}</p>
                        </div>
                    }.into_any(),
                    None => view! {
                        <div class="status-health-body">
                            <span class="md-badge status-badge-lg">"检测中…"</span>
                        </div>
                    }.into_any(),
                }}
            </section>

            <section class="md-card-outlined status-card">
                <div class="status-card-title">
                    <span class="status-card-icon"><Icon name="layers" /></span>
                    <h2>"版本与包信息"</h2>
                </div>
                {move || match info.get() {
                    Some(i) => view! {
                        <div>
                            <div class="md-row status-ver-row">
                                <span class="status-version">{format!("v{}", i.version)}</span>
                                <code>{i.name.clone()}</code>
                            </div>
                            <div class="md-row status-links-row">
                                {if i.repo_url.is_empty() {
                                    ().into_any()
                                } else {
                                    view! {
                                        <a href=i.repo_url.clone() target="_blank" rel="noopener noreferrer" class="md-btn md-btn-outlined">
                                            "GitHub 仓库" <Icon name="open_in_new" />
                                        </a>
                                    }.into_any()
                                }}
                                <A href="/docs" attr:class="md-btn md-btn-tonal">
                                    <Icon name="book" /> "查看文档"
                                </A>
                                <A href="/playground" attr:class="md-btn md-btn-text">
                                    "打开调试台" <Icon name="arrow_forward" />
                                </A>
                            </div>
                        </div>
                    }.into_any(),
                    None => view! {
                        <p class="md-muted">{move || if loading.get() { "正在读取 /api/info…" } else { "暂无实例元数据（可点击右上角刷新重试）" }}</p>
                    }.into_any(),
                }}
            </section>
        </div>

        <!-- Providers -->
        <section class="md-card-outlined status-card status-section">
            <div class="status-card-head-between">
                <div class="status-card-title">
                    <span class="status-card-icon"><Icon name="public" /></span>
                    <h2>"MCP Providers 与接入端点"</h2>
                </div>
                {move || info.get().map(|i| {
                    let total = i.effective_provider_details().len();
                    let shown = i
                        .effective_provider_details()
                        .iter()
                        .filter(|m| matches_free_filter(m, provider_filter.get()))
                        .count();
                    view! {
                        <span class="md-hint">"显示 " {shown} " / " {total} " 个 provider（已编译 " {i.providers.len()} " 个）"</span>
                    }
                })}
            </div>
            <div class="status-provider-filter-row">
                <FreeFilterBar filter=provider_filter compact=true />
            </div>
            <div class="status-provider-grid">
                {move || match info.get() {
                    Some(i) => {
                        let origin = current_origin();
                        let enabled_ids = i.providers.clone();
                        let details: Vec<ProviderMeta> = i
                            .effective_provider_details()
                            .into_iter()
                            .filter(|m| matches_free_filter(m, provider_filter.get()))
                            .collect();
                        if details.is_empty() {
                            return view! {
                                <p class="md-muted">"当前筛选条件下没有匹配的已编译 provider。"</p>
                            }.into_any();
                        }
                        details.into_iter().map(|meta| {
                            let enabled = enabled_ids.is_empty() || enabled_ids.contains(&meta.id);
                            view! {
                                <ProviderCard meta=meta enabled=enabled origin=origin.clone() />
                            }
                        }).collect_view().into_any()
                    }
                    None => {
                        if loading.get() {
                            view! {
                                <div class="status-provider-placeholder md-muted" role="status">
                                    "正在读取 /api/info 并加载已编译 Provider 列表…"
                                </div>
                            }.into_any()
                        } else {
                            view! {
                                <div class="status-provider-placeholder md-muted">
                                    "Provider 列表暂不可用（请查看上方错误提示并点击「刷新状态」重试）。"
                                </div>
                            }.into_any()
                        }
                    }
                }}
            </div>
        </section>

        <!-- Runtime params -->
        <section class="md-card-outlined status-card status-section">
            <div class="status-card-title">
                <span class="status-card-icon"><Icon name="tune" /></span>
                <h2>"运行参数"</h2>
            </div>
            {move || match info.get() {
                Some(i) => view! {
                    <div class="status-stats-grid">
                        <div class="status-stat-tile">
                            <div class="md-label">"结果缓存（moka 内存缓存）"</div>
                            {if i.cache_enabled {
                                view! { <span class="md-badge md-badge-success">"已开启"</span> }.into_any()
                            } else {
                                view! { <span class="md-badge">"已关闭"</span> }.into_any()
                            }}
                            <p class="md-hint">
                                {if i.cache_enabled {
                                    "按 Key SHA-256 指纹与参数指纹隔离缓存条目，仅缓存成功且非空结果。"
                                } else {
                                    "每次搜索请求直接请求上游 API。"
                                }}
                            </p>
                        </div>
                        <div class="status-stat-tile">
                            <div class="md-label">"最大并发数（max_concurrency）"</div>
                            <div class="status-big-number">{i.max_concurrency}</div>
                            <p class="md-hint">"仅作用于 MCP 路由的并发许可上限，不影响网页与静态资源加载。"</p>
                        </div>
                        <div class="status-stat-tile">
                            <div class="md-label">"Web UI 状态（web_enabled）"</div>
                            {if i.web_enabled {
                                view! { <span class="md-badge md-badge-success">"已启用"</span> }.into_any()
                            } else {
                                view! { <span class="md-badge md-badge-warn">"未启用"</span> }.into_any()
                            }}
                            <p class="md-hint">"内嵌 Leptos 单页应用与 /api/info 元数据接口。"</p>
                        </div>
                    </div>
                }.into_any(),
                None => view! {
                    <p class="md-muted">"暂无法读取运行参数（需要 /api/info 可用）。"</p>
                }.into_any(),
            }}
        </section>

        <!-- Access origin & host whitelist info -->
        <section class="md-card-outlined status-card status-section">
            <div class="status-card-title">
                <span class="status-card-icon"><Icon name="lock" /></span>
                <h2>"访问地址与 Host 白名单"</h2>
            </div>
            <div class="status-kv-grid">
                <div class="md-label">"当前页面 Origin"</div>
                <div class="md-row status-origin-row">
                    <code>{origin.clone()}</code>
                    <CopyButton text=origin.clone() />
                </div>
                <div class="md-label">"当前请求 Host"</div>
                <div><code>{host}</code></div>
            </div>
            <div class="md-banner md-banner-warn status-host-banner">
                <Icon name="info" />
                <div>
                    "MCP 路由启用了 DNS-rebinding Host 头防护（默认仅放行 localhost、127.0.0.1、::1 及配置项）。若通过自定义域名或局域网 IP 访问 MCP 接口遇到 HTTP 403，请在服务端配置 "
                    <code>"--allowed-host your.domain.com"</code>
                    " 或环境变量 "
                    <code>"WSM_ALLOWED_HOSTS"</code>
                    "（逗号分隔多个主机名）并重启服务。"
                </div>
            </div>
        </section>
    }
}
