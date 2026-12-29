//! Stateless Streamable HTTP transport.
//!
//! Routes (provider selected by PATH, key by `Authorization: Bearer` header):
//! - `POST /deepseek` — DeepSeek MCP endpoint (feature `deepseek`)
//! - `GET /healthz`   — liveness probe
//!
//! Implementation contract (M1 server task):
//! - `StreamableHttpServerConfig::default()`
//!   `.with_legacy_session_mode(false)`  — stateless for ALL protocol versions
//!   `.with_json_response(true)`         — plain JSON replies for simple tools
//!   `.with_max_request_body_bytes(48 * 1024 * 1024)` — image search base64
//!   `.with_allowed_hosts(loopback + cfg.allowed_hosts)` — DNS-rebinding guard
//! - Service factory: `|| Ok(DeepSeekTools::new(ctx.clone(), None))` with the
//!   `Arc<AppContext>` captured (factory runs per request; state lives in ctx).
//! - Session manager: `Arc::new(LocalSessionManager::default())` (unused in
//!   stateless mode but required by the constructor).
//! - Mount with `axum::Router::new().route_service("/deepseek", service)`;
//!   add `/healthz` returning 200 "ok".
//! - Backpressure: `tower::limit::ConcurrencyLimitLayer::new(cfg.max_concurrency)`;
//!   observability: `tower_http::trace::TraceLayer::new_for_http()`.
//! - `serve`: bind `cfg.listen`, `axum::serve(...).with_graceful_shutdown(...)`
//!   on ctrl-c (and SIGTERM on unix).

use std::sync::Arc;

use crate::context::AppContext;

/// Build the axum router. Exposed separately so integration tests can bind an
/// ephemeral port and spawn the server themselves.
pub fn router(ctx: Arc<AppContext>) -> axum::Router {
    let cfg = ctx.cfg.clone();
    let allowed_hosts: Vec<String> = ["localhost", "127.0.0.1", "::1"]
        .into_iter()
        .map(str::to_owned)
        .chain(cfg.allowed_hosts.iter().cloned())
        .collect();

    let mut app = axum::Router::new().route("/healthz", axum::routing::get(|| async { "ok" }));

    // Provider selected by URL path (`/deepseek`, `/brave`). Each route gets its
    // own stateless StreamableHttpService and tool set; all share AppContext.

    #[cfg(feature = "deepseek")]
    {
        use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
        use rmcp::transport::streamable_http_server::{
            StreamableHttpServerConfig, StreamableHttpService,
        };

        let config = StreamableHttpServerConfig::default()
            .with_legacy_session_mode(false)
            .with_json_response(true)
            .with_max_request_body_bytes(48 * 1024 * 1024)
            .with_allowed_hosts(allowed_hosts.clone());
        let tools_ctx = ctx.clone();
        let service = StreamableHttpService::new(
            move || Ok(crate::tools::DeepSeekTools::new(tools_ctx.clone(), None)),
            Arc::new(LocalSessionManager::default()),
            config,
        );
        app = app.route_service("/deepseek", service);
    }

    #[cfg(feature = "brave")]
    {
        use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
        use rmcp::transport::streamable_http_server::{
            StreamableHttpServerConfig, StreamableHttpService,
        };

        let config = StreamableHttpServerConfig::default()
            .with_legacy_session_mode(false)
            .with_json_response(true)
            .with_max_request_body_bytes(2 * 1024 * 1024)
            .with_allowed_hosts(allowed_hosts.clone());
        let tools_ctx = ctx.clone();
        let service = StreamableHttpService::new(
            move || Ok(crate::tools_brave::BraveTools::new(tools_ctx.clone(), None)),
            Arc::new(LocalSessionManager::default()),
            config,
        );
        app = app.route_service("/brave", service);
    }

    #[cfg(not(feature = "deepseek"))]
    let _ = &allowed_hosts;

    app.layer(tower::limit::ConcurrencyLimitLayer::new(
        cfg.max_concurrency,
    ))
    .layer(tower_http::trace::TraceLayer::new_for_http())
}

/// Bind `ctx.cfg.listen` and serve until shutdown.
pub async fn serve(ctx: Arc<AppContext>) -> Result<(), std::io::Error> {
    let listener = tokio::net::TcpListener::bind(ctx.cfg.listen).await?;
    tracing::info!(addr = %listener.local_addr()?, "web-search-mcp HTTP listening");
    let router = router(ctx);
    axum::serve(listener, router)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await
}
