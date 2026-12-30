//! Embedded web UI (Leptos CSR WASM SPA built by Trunk into `web/dist`).
//!
//! Serves static assets embedded in the binary (no filesystem access at runtime)
//! plus `GET /api/info` for non-sensitive instance metadata.
//!
//! Routing contract (mounted on the HTTP server when `web` feature is enabled and
//! `AppConfig::web_enabled` is true; MCP routes `/deepseek` and `/brave` and
//! `/healthz` are separate and never shadowed):
//! - `GET /` and explicit SPA routes (`/guide`, `/download`, `/playground`,
//!   `/docs`, `/status`) return `index.html` with `Cache-Control: no-cache`.
//! - Each file under `web/dist` gets an explicit `GET /<file>` route with its
//!   MIME type and cache headers (immutable for hashed `.wasm`/`.js`).
//! - Trunk emits an inline `<script type="module">` loader. To keep a strict CSP
//!   without `'unsafe-inline'` for scripts, any inline module scripts are extracted
//!   once into `/__loader.js` and referenced via `<script type="module" src="...">`.
//! - Everything else returns 404 (typos in API paths must not return 200 HTML).

use std::sync::{Arc, OnceLock};

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use rust_embed::RustEmbed;
use tower_http::compression::CompressionLayer;

use crate::context::AppContext;

pub const REPO_URL: &str = "https://github.com/Hammerklavier-cn/web-search-mcp";

/// Client-side routes handled by `leptos_router` that must fall back to `index.html`.
/// Keep in sync with `web/src/main.rs` and SPA_PATHS tests.
pub const SPA_PATHS: &[&str] = &[
    "/",
    "/guide",
    "/download",
    "/playground",
    "/docs",
    "/status",
];

const LOADER_PATH: &str = "/__loader.js";

const HTML_CSP: &str = "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; \
     style-src 'self' 'unsafe-inline'; img-src 'self' data: https:; connect-src 'self'; \
     font-src 'self' data:; object-src 'none'; base-uri 'self'; frame-ancestors 'self'";

#[derive(RustEmbed)]
#[folder = "web/dist/"]
#[exclude = ".*"]
struct Assets;

/// `(processed_index_html, external_loader_js)`
fn processed_index() -> &'static (String, String) {
    static INDEX: OnceLock<(String, String)> = OnceLock::new();
    INDEX.get_or_init(|| {
        let raw = Assets::get("index.html")
            .map(|f| String::from_utf8_lossy(&f.data).into_owned())
            .unwrap_or_else(|| "<h1>web-search-mcp</h1>".to_string());
        extract_inline_module_scripts(&raw)
    })
}

/// Pull inline `<script type="module">...</script>` blocks into an external file
/// body and replace them with a single `<script type="module" src="/__loader.js">`.
fn extract_inline_module_scripts(html: &str) -> (String, String) {
    const OPEN: &str = "<script type=\"module\">";
    const CLOSE: &str = "</script>";

    let mut rest = html;
    let mut out = String::with_capacity(html.len());
    let mut js = String::new();
    let mut found = false;

    while let Some(start) = rest.find(OPEN) {
        let body_start = start + OPEN.len();
        let Some(rel_end) = rest[body_start..].find(CLOSE) else {
            break;
        };
        let end = body_start + rel_end;
        out.push_str(&rest[..start]);
        // Replace in place to preserve script/modulepreload order (script uses top-level await).
        out.push_str("<script type=\"module\" src=\"/__loader.js\"></script>");
        js.push_str(&rest[body_start..end]);
        js.push_str("\n;\n");
        rest = &rest[end + CLOSE.len()..];
        found = true;
    }
    let _ = found;
    out.push_str(rest);
    (out, js)
}

struct FileResponse {
    status: StatusCode,
    content_type: &'static str,
    cache: &'static str,
    csp: bool,
    body: Vec<u8>,
}

impl IntoResponse for FileResponse {
    fn into_response(self) -> Response {
        let mut builder = Response::builder()
            .status(self.status)
            .header(header::CONTENT_TYPE, self.content_type)
            .header(header::CACHE_CONTROL, self.cache)
            .header("x-content-type-options", "nosniff")
            .header("x-frame-options", "SAMEORIGIN")
            .header("referrer-policy", "strict-origin-when-cross-origin");
        if self.csp {
            builder = builder.header(
                header::CONTENT_SECURITY_POLICY,
                HeaderValue::from_static(HTML_CSP),
            );
        }
        builder
            .body(Body::from(self.body))
            .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
    }
}

fn index_response() -> FileResponse {
    FileResponse {
        status: StatusCode::OK,
        content_type: "text/html; charset=utf-8",
        cache: "no-cache",
        csp: true,
        body: processed_index().0.as_bytes().to_vec(),
    }
}

fn asset_response(path: &str) -> FileResponse {
    let Some(file) = Assets::get(path) else {
        return not_found();
    };
    let content_type: &'static str = match path.rsplit('.').next().unwrap_or("") {
        "wasm" => "application/wasm",
        "js" | "mjs" => "application/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "html" => "text/html; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "json" => "application/json; charset=utf-8",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    };

    // Trunk hashes .wasm/.js filenames; other static files (e.g. /styles/*.css from
    // public/) keep stable names and must be revalidated after binary upgrades.
    let cache = if path.ends_with(".wasm") || path.ends_with(".js") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };

    FileResponse {
        status: StatusCode::OK,
        content_type,
        cache,
        csp: false,
        body: file.data.into_owned(),
    }
}

fn not_found() -> FileResponse {
    FileResponse {
        status: StatusCode::NOT_FOUND,
        content_type: "text/plain; charset=utf-8",
        cache: "no-store",
        csp: false,
        body: b"not found".to_vec(),
    }
}

/// Build the web UI + `/api/info` router (without the MCP endpoints).
pub fn router(ctx: Arc<AppContext>) -> Router {
    let cfg = ctx.cfg.clone();
    let provider_details = crate::provider::enabled_providers_meta();
    let providers: Vec<&'static str> = provider_details.iter().map(|m| m.id).collect();

    let mut app = Router::new().route(
        "/api/info",
        get(move || {
            let providers = providers.clone();
            let cache_enabled = cfg.cache.enabled;
            let max_concurrency = cfg.max_concurrency;
            async move {
                axum::Json(serde_json::json!({
                    "name": "web-search-mcp",
                    "version": env!("CARGO_PKG_VERSION"),
                    "providers": providers,
                    "provider_details": provider_details,
                    "cache_enabled": cache_enabled,
                    "max_concurrency": max_concurrency,
                    "web_enabled": true,
                    "repo_url": REPO_URL,
                }))
            }
        }),
    );

    for &spa_path in SPA_PATHS {
        app = app.route(spa_path, get(|| async { index_response() }));
    }

    app = app.route(
        LOADER_PATH,
        get(|| async {
            FileResponse {
                status: StatusCode::OK,
                content_type: "application/javascript; charset=utf-8",
                cache: "no-cache",
                csp: false,
                body: processed_index().1.as_bytes().to_vec(),
            }
        }),
    );

    for file in Assets::iter() {
        let name = file.as_ref();
        if name == "index.html" || name == LOADER_PATH.trim_start_matches('/') {
            continue;
        }
        let route_path = format!("/{name}");
        let asset_name: Arc<str> = Arc::from(name);
        app = app.route(
            &route_path,
            get(move || {
                let asset_name = asset_name.clone();
                async move { asset_response(&asset_name) }
            }),
        );
    }

    app.fallback(|| async { not_found() })
        .layer(CompressionLayer::new())
}
