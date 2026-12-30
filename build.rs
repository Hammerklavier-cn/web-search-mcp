//! Build script: guarantees `web/dist/` exists so `rust-embed` always compiles.
//!
//! Real web assets are produced by `scripts/build-web.sh` (Trunk release build)
//! before packaging/release builds. Plain `cargo check`/`cargo test` or minimal
//! cross-compiles that have not built the frontend embed a small placeholder page.

use std::path::Path;

const FALLBACK_HTML: &str = r#"<!doctype html>
<html lang="en">
<head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>web-search-mcp</title></head>
<body style="font-family:system-ui,sans-serif;max-width:40rem;margin:4rem auto;padding:0 1rem">
<h1>web-search-mcp is running</h1>
<p>The embedded web UI assets were not built into this binary. Run <code>scripts/build-web.sh</code> and rebuild to enable them.</p>
<p>MCP endpoints <code>/deepseek</code> and <code>/brave</code> and <code>/healthz</code> are available.</p>
</body>
</html>
"#;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=web/dist");

    let dist = Path::new("web/dist");
    let index = dist.join("index.html");
    if !index.exists() {
        if let Err(e) = std::fs::create_dir_all(dist) {
            println!("cargo:warning=failed to create web/dist: {e}");
            return;
        }
        if let Err(e) = std::fs::write(&index, FALLBACK_HTML) {
            println!("cargo:warning=failed to write fallback index.html: {e}");
        }
    }
}
