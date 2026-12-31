//! Leptos CSR entry point and application shell.

mod api;
mod components;
mod icons;
mod mcp;
mod pages;

use leptos::prelude::*;
use leptos_router::components::{A, Route, Router, Routes};
use leptos_router::path;

use components::ThemeToggle;
use icons::Icon;
use pages::{Docs, Download, Guide, Home, Playground, Status};

fn main() {
    console_error_panic_hook_setup();
    leptos::mount::mount_to_body(|| view! { <App /> });
}

fn console_error_panic_hook_setup() {
    // Avoid pulling console_error_panic_hook dependency; default panic logging is enough.
}

#[component]
fn App() -> impl IntoView {
    // Rendered inside <Router> so `use_location()` can read route changes; keeps the
    // active top-nav link horizontally centered on narrow (scrollable) viewports.
    #[component]
    fn SyncActiveNavScroll() -> impl IntoView {
        fn scroll_active_into_center() {
            use wasm_bindgen::JsCast;

            let Some(document) = web_sys::window().and_then(|w| w.document()) else {
                return;
            };
            let Some(doc) = document.query_selector(".md-nav").ok().flatten() else {
                return;
            };
            let Some(active) = doc
                .query_selector("a.active, a[aria-current='page']")
                .ok()
                .flatten()
            else {
                return;
            };
            let Some(active_html) = active.dyn_ref::<web_sys::HtmlElement>() else {
                return;
            };
            // Compute the link's horizontal offset relative to the scroll container.
            let mut offset_left = 0i32;
            let mut node = active.clone();
            while let Some(html) = node.dyn_ref::<web_sys::HtmlElement>() {
                offset_left += html.offset_left();
                match html.offset_parent() {
                    Some(parent) if parent != doc => {
                        node = parent;
                    }
                    _ => break,
                }
            }
            let item_width = active_html.offset_width();
            let container_width = doc.client_width();
            // Direct assignment clamps to [0, scrollWidth - clientWidth] and never
            // touches window scroll position (unlike scroll_into_view).
            let target = offset_left - (container_width - item_width) / 2;
            doc.set_scroll_left(target);
        }

        let location = leptos_router::hooks::use_location();
        Effect::new(move |_| {
            let _pathname = location.pathname.get();
            // Run on next animation frame so aria-current / active attributes are updated.
            let cb = wasm_bindgen::closure::Closure::once_into_js(move || {
                scroll_active_into_center();
            });
            use wasm_bindgen::JsCast;
            if let (Some(win), Ok(f)) = (web_sys::window(), cb.dyn_into::<js_sys::Function>()) {
                let _ = win.request_animation_frame(&f);
            }
        });
    }

    view! {
        <Router>
            <SyncActiveNavScroll />
            <header class="md-header">
                <div class="md-header-inner">
                    <A href="/" attr:class="md-brand">
                        <span class="md-brand-logo"><Icon name="search" /></span>
                        <span>"web-search-mcp"</span>
                    </A>
                    <nav class="md-nav" aria-label="主导航">
                        <A href="/" exact=true attr:class="md-nav-link">"首页"</A>
                        <A href="/guide" attr:class="md-nav-link">"快速上手"</A>
                        <A href="/download" attr:class="md-nav-link">"下载"</A>
                        <A href="/playground" attr:class="md-nav-link">"在线调试"</A>
                        <A href="/docs" attr:class="md-nav-link">"文档"</A>
                        <A href="/status" attr:class="md-nav-link">"实例状态"</A>
                    </nav>
                    <div class="md-header-actions">
                        <ThemeToggle />
                        <a
                            href="https://github.com/Hammerklavier-cn/web-search-mcp"
                            class="md-btn-icon md-github-link"
                            target="_blank"
                            rel="noopener noreferrer"
                            title="GitHub 仓库"
                            aria-label="在新窗口打开 GitHub 仓库"
                        >
                            <Icon name="github" />
                        </a>
                    </div>
                </div>
            </header>

            <main class="md-main">
                <Routes fallback=|| view! {
                    <div class="md-card-outlined">
                        <h2>"404 — 页面不存在"</h2>
                        <p><A href="/">"返回首页"</A></p>
                    </div>
                }>
                    <Route path=path!("/") view=Home />
                    <Route path=path!("/guide") view=Guide />
                    <Route path=path!("/download") view=Download />
                    <Route path=path!("/playground") view=Playground />
                    <Route path=path!("/docs") view=Docs />
                    <Route path=path!("/status") view=Status />
                </Routes>
            </main>

            <footer class="md-footer">
                <div class="md-footer-inner">
                    <span>"web-search-mcp · 纯 Rust MCP 搜索与抓取服务 · AGPL-3.0-only"</span>
                    <span>
                        <a href="https://github.com/Hammerklavier-cn/web-search-mcp" target="_blank" rel="noopener">
                            "GitHub 仓库 ↗"
                        </a>
                    </span>
                </div>
            </footer>
        </Router>
    }
}
