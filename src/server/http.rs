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
    // TODO(M1 server task): build per the module contract.
    let _ = ctx;
    todo!("HTTP router")
}

/// Bind `ctx.cfg.listen` and serve until shutdown.
pub async fn serve(ctx: Arc<AppContext>) -> Result<(), std::io::Error> {
    // TODO(M1 server task): bind + axum::serve with graceful shutdown.
    let _ = ctx;
    todo!("HTTP serve")
}
