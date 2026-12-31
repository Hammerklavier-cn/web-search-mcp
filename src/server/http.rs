//! Stateless Streamable HTTP transport (+ optional embedded web UI).
//!
//! Routes (provider selected by PATH, key by `Authorization: Bearer` header):
//! - `POST /deepseek` — DeepSeek MCP endpoint (feature `deepseek`)
//! - `POST /brave`    — Brave MCP endpoint (feature `brave`)
//! - `GET /healthz`   — liveness probe
//! - `GET /` + static/SPA routes + `GET /api/info` — embedded web UI
//!   (cargo feature `web` and runtime `--web`/`WSM_WEB_ENABLED`, default on).
//!
//! Implementation contract:
//! - `StreamableHttpServerConfig::default()`
//!   `.with_legacy_session_mode(false)`  — stateless for ALL protocol versions
//!   `.with_json_response(true)`         — plain JSON replies for simple tools
//!   `.with_max_request_body_bytes(48 * 1024 * 1024)` — image search base64
//!   `.with_allowed_hosts(loopback + cfg.allowed_hosts)` — DNS-rebinding guard
//! - `ConcurrencyLimitLayer` applies to MCP routes only, so loading web pages or
//!   static WASM assets never consumes MCP request concurrency permits.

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

    let mut mcp = axum::Router::new();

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
        mcp = mcp.route_service("/deepseek", service);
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
        mcp = mcp.route_service("/brave", service);
    }

    #[cfg(feature = "tavily")]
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
            move || {
                Ok(crate::tools_tavily::TavilyTools::new(
                    tools_ctx.clone(),
                    None,
                ))
            },
            Arc::new(LocalSessionManager::default()),
            config,
        );
        mcp = mcp.route_service("/tavily", service);
    }

    #[cfg(feature = "kagi")]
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
            move || Ok(crate::tools_kagi::KagiTools::new(tools_ctx.clone(), None)),
            Arc::new(LocalSessionManager::default()),
            config,
        );
        mcp = mcp.route_service("/kagi", service);
    }

    #[cfg(feature = "firecrawl")]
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
            move || {
                Ok(crate::tools_firecrawl::FirecrawlTools::new(
                    tools_ctx.clone(),
                    None,
                ))
            },
            Arc::new(LocalSessionManager::default()),
            config,
        );
        mcp = mcp.route_service("/firecrawl", service);
    }

    #[cfg(feature = "exa")]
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
            move || Ok(crate::tools_exa::ExaTools::new(tools_ctx.clone(), None)),
            Arc::new(LocalSessionManager::default()),
            config,
        );
        mcp = mcp.route_service("/exa", service);
    }

    #[cfg(feature = "bocha")]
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
            move || Ok(crate::tools_bocha::BochaTools::new(tools_ctx.clone(), None)),
            Arc::new(LocalSessionManager::default()),
            config,
        );
        mcp = mcp.route_service("/bocha", service);
    }

    #[cfg(feature = "zhipu")]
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
            move || Ok(crate::tools_zhipu::ZhipuTools::new(tools_ctx.clone(), None)),
            Arc::new(LocalSessionManager::default()),
            config,
        );
        mcp = mcp.route_service("/zhipu", service);
    }

    #[cfg(feature = "serper")]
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
            move || {
                Ok(crate::tools_serper::SerperTools::new(
                    tools_ctx.clone(),
                    None,
                ))
            },
            Arc::new(LocalSessionManager::default()),
            config,
        );
        mcp = mcp.route_service("/serper", service);
    }

    #[cfg(feature = "youcom")]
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
            move || {
                Ok(crate::tools_youcom::YoucomTools::new(
                    tools_ctx.clone(),
                    None,
                ))
            },
            Arc::new(LocalSessionManager::default()),
            config,
        );
        mcp = mcp.route_service("/youcom", service);
    }

    #[cfg(feature = "linkup")]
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
            move || {
                Ok(crate::tools_linkup::LinkupTools::new(
                    tools_ctx.clone(),
                    None,
                ))
            },
            Arc::new(LocalSessionManager::default()),
            config,
        );
        mcp = mcp.route_service("/linkup", service);
    }

    #[cfg(feature = "jina")]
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
            move || Ok(crate::tools_jina::JinaTools::new(tools_ctx.clone(), None)),
            Arc::new(LocalSessionManager::default()),
            config,
        );
        mcp = mcp.route_service("/jina", service);
    }

    #[cfg(feature = "searxng")]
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
            move || {
                Ok(crate::tools_searxng::SearxngTools::new(
                    tools_ctx.clone(),
                    None,
                ))
            },
            Arc::new(LocalSessionManager::default()),
            config,
        );
        mcp = mcp.route_service("/searxng", service);
    }

    #[cfg(feature = "staan")]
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
            move || Ok(crate::tools_staan::StaanTools::new(tools_ctx.clone(), None)),
            Arc::new(LocalSessionManager::default()),
            config,
        );
        mcp = mcp.route_service("/staan", service);
    }

    #[cfg(feature = "marginalia")]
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
            move || {
                Ok(crate::tools_marginalia::MarginaliaTools::new(
                    tools_ctx.clone(),
                    None,
                ))
            },
            Arc::new(LocalSessionManager::default()),
            config,
        );
        mcp = mcp.route_service("/marginalia", service);
    }

    #[cfg(feature = "ollama")]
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
            move || {
                Ok(crate::tools_ollama::OllamaTools::new(
                    tools_ctx.clone(),
                    None,
                ))
            },
            Arc::new(LocalSessionManager::default()),
            config,
        );
        mcp = mcp.route_service("/ollama", service);
    }

    #[cfg(feature = "wikipedia")]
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
            move || {
                Ok(crate::tools_wikipedia::WikipediaTools::new(
                    tools_ctx.clone(),
                    None,
                ))
            },
            Arc::new(LocalSessionManager::default()),
            config,
        );
        mcp = mcp.route_service("/wikipedia", service);
    }

    #[cfg(not(any(
        feature = "deepseek",
        feature = "brave",
        feature = "tavily",
        feature = "kagi",
        feature = "firecrawl",
        feature = "exa",
        feature = "bocha",
        feature = "zhipu",
        feature = "serper",
        feature = "youcom",
        feature = "linkup",
        feature = "jina",
        feature = "searxng",
        feature = "staan",
        feature = "marginalia",
        feature = "ollama",
        feature = "wikipedia"
    )))]
    let _ = &allowed_hosts;

    let mcp = mcp.layer(tower::limit::ConcurrencyLimitLayer::new(
        cfg.max_concurrency,
    ));
    let app = axum::Router::new()
        .route("/healthz", axum::routing::get(|| async { "ok" }))
        .merge(mcp);

    #[cfg(feature = "web")]
    let app = if cfg.web_enabled {
        app.merge(crate::web::router(ctx.clone()))
    } else {
        app
    };

    app.layer(tower_http::trace::TraceLayer::new_for_http())
}

/// Bind every address in `ctx.cfg.listen` and serve until shutdown.
pub async fn serve(ctx: Arc<AppContext>) -> Result<(), std::io::Error> {
    let mut listeners = Vec::with_capacity(ctx.cfg.listen.len());
    let mut ipv6_loopback_err = None;
    for addr in &ctx.cfg.listen {
        match tokio::net::TcpListener::bind(addr).await {
            Ok(listener) => {
                tracing::info!(addr = %listener.local_addr()?, "web-search-mcp HTTP listening");
                listeners.push(listener);
            }
            Err(err) if addr.is_ipv6() && addr.ip().is_loopback() => {
                // Keep IPv4 working on hosts/containers where IPv6 is disabled.
                if listeners.is_empty() {
                    ipv6_loopback_err = Some(err);
                } else {
                    tracing::warn!(%addr, %err, "skipping unavailable IPv6 loopback address");
                }
            }
            Err(err) => return Err(err),
        }
    }
    if listeners.is_empty() {
        return Err(ipv6_loopback_err.unwrap_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::AddrNotAvailable,
                "no listen addresses configured",
            )
        }));
    }

    let router = router(ctx);
    let (shutdown_tx, _) = tokio::sync::watch::channel(false);
    let mut tasks = tokio::task::JoinSet::new();
    for listener in listeners {
        let router = router.clone();
        let mut shutdown_rx = shutdown_tx.subscribe();
        tasks.spawn(async move {
            axum::serve(listener, router)
                .with_graceful_shutdown(async move {
                    let _ = shutdown_rx.changed().await;
                })
                .await
        });
    }

    let result = tokio::select! {
        signal = tokio::signal::ctrl_c() => {
            signal.map_err(|err| std::io::Error::other(format!("ctrl_c handler failed: {err}")))
        }
        Some(joined) = tasks.join_next() => match joined {
            Ok(Ok(())) => Ok(()),
            Ok(Err(err)) => Err(err),
            Err(err) => Err(std::io::Error::other(err)),
        },
    };
    let _ = shutdown_tx.send(true);
    while let Some(joined) = tasks.join_next().await {
        let task_result = match joined {
            Ok(res) => res,
            Err(err) => Err(std::io::Error::other(err)),
        };
        if result.is_ok() {
            if let Err(err) = task_result {
                return Err(err);
            }
        }
    }
    result
}
