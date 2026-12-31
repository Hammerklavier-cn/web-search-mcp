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
    view! {
        <Router>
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
