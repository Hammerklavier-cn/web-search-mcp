//! CLI + environment configuration.
//!
//! HTTP mode (default): multi-tenant; API keys arrive per request in
//! `Authorization: Bearer <key>` and are forwarded to the provider selected by
//! the URL path (`/deepseek`, later `/brave`). No key is configured server-side.
//!
//! stdio mode: single provider selected by `--provider`, key from env
//! (`DEEPSEEK_API_KEY`), for local MCP clients.

use std::net::SocketAddr;
use std::time::Duration;

use clap::{Parser, ValueEnum};

use crate::cache::CacheConfig;
use crate::upstream::UpstreamConfig;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Transport {
    Http,
    Stdio,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ProviderKind {
    Deepseek,
    Brave,
}

#[derive(Debug, Clone, Parser)]
#[command(
    name = "web-search-mcp",
    version,
    about = "MCP server for web search & fetch providers"
)]
pub struct Cli {
    /// Transport to serve.
    #[arg(long, env = "WSM_TRANSPORT", value_enum, default_value = "http")]
    pub transport: Transport,

    /// Listen address (HTTP mode).
    #[arg(long, env = "WSM_LISTEN", default_value = "127.0.0.1:8080")]
    pub listen: SocketAddr,

    /// Provider to serve (stdio mode only; HTTP routes by path).
    #[arg(long, env = "WSM_PROVIDER", value_enum, default_value = "deepseek")]
    pub provider: ProviderKind,

    /// DeepSeek API key (stdio mode only; HTTP mode takes keys per request).
    #[arg(long, env = "DEEPSEEK_API_KEY", hide_env_values = true)]
    pub deepseek_api_key: Option<String>,

    /// DeepSeek API base URL (override for tests/proxies).
    #[arg(
        long,
        env = "DEEPSEEK_BASE_URL",
        default_value = "https://api.deepseek.com"
    )]
    pub deepseek_base_url: String,

    /// Brave Search API key (stdio mode only; HTTP mode takes keys per request).
    #[arg(long, env = "BRAVE_API_KEY", hide_env_values = true)]
    pub brave_api_key: Option<String>,

    /// Brave Search API base URL (override for tests/proxies).
    #[arg(
        long,
        env = "BRAVE_BASE_URL",
        default_value = "https://api.search.brave.com"
    )]
    pub brave_base_url: String,

    /// Enable the result cache (default off).
    #[arg(long, env = "WSM_CACHE_ENABLED", default_value_t = false)]
    pub cache_enabled: bool,

    /// Cache entry TTL in seconds.
    #[arg(long, env = "WSM_CACHE_TTL_SECS", default_value_t = 300)]
    pub cache_ttl_secs: u64,

    /// Maximum cached entries.
    #[arg(long, env = "WSM_CACHE_MAX_ENTRIES", default_value_t = 10_000)]
    pub cache_max_entries: u64,

    /// Per-attempt upstream timeout in seconds.
    #[arg(long, env = "WSM_REQUEST_TIMEOUT_SECS", default_value_t = 60)]
    pub request_timeout_secs: u64,

    /// Upstream retries after the first attempt (retryable errors only).
    #[arg(long, env = "WSM_MAX_RETRIES", default_value_t = 2)]
    pub max_retries: u32,

    /// Local per-key search QPS guard (DeepSeek account limit: 100).
    #[arg(long, env = "WSM_SEARCH_QPS", default_value_t = 100)]
    pub search_qps: u32,

    /// Local per-key fetch QPS guard (DeepSeek account limit: 25).
    #[arg(long, env = "WSM_FETCH_QPS", default_value_t = 25)]
    pub fetch_qps: u32,

    /// Local per-key Brave search QPS guard. Official "Search" plan capacity is
    /// 50 requests/sec (prepaid credits; `X-RateLimit-Limit` header reports your
    /// plan's actual limit). Default 20 is conservative.
    #[arg(long, env = "WSM_BRAVE_SEARCH_QPS", default_value_t = 20)]
    pub brave_search_qps: u32,

    /// Maximum concurrent in-flight MCP requests (HTTP mode backpressure).
    #[arg(long, env = "WSM_MAX_CONCURRENCY", default_value_t = 512)]
    pub max_concurrency: usize,

    /// Additional allowed Host header values for the HTTP endpoint (DNS
    /// rebinding protection). Loopback is always allowed. Comma-separated.
    /// Set this to your public hostname when deploying behind a proxy.
    #[arg(
        long = "allowed-host",
        env = "WSM_ALLOWED_HOSTS",
        value_delimiter = ','
    )]
    pub allowed_hosts: Vec<String>,

    /// Serve the embedded web UI alongside the HTTP API (compiled in with feature `web`).
    #[cfg(feature = "web")]
    #[arg(
        long = "web",
        env = "WSM_WEB_ENABLED",
        default_value_t = true,
        num_args = 0..=1,
        default_missing_value = "true",
        value_name = "BOOL"
    )]
    pub web: bool,

    /// Serve the embedded web UI when built with `--features web`.
    #[cfg(not(feature = "web"))]
    #[arg(
        long = "web",
        env = "WSM_WEB_ENABLED",
        default_value_t = false,
        hide = true
    )]
    pub web: bool,

    /// Disable serving the embedded web UI (overrides --web and WSM_WEB_ENABLED).
    #[arg(long = "no-web", action = clap::ArgAction::SetTrue)]
    pub no_web: bool,
}

/// Resolved, shareable application configuration.
#[derive(Debug, Clone)]
pub struct AppConfig {
    pub listen: SocketAddr,
    pub deepseek_base_url: String,
    pub brave_base_url: String,
    pub upstream: UpstreamConfig,
    pub cache: CacheConfig,
    pub search_qps: u32,
    pub fetch_qps: u32,
    pub brave_search_qps: u32,
    pub max_concurrency: usize,
    /// Extra allowed Host values (loopback is always allowed by the server).
    pub allowed_hosts: Vec<String>,
    /// Serve the embedded web UI when running in HTTP mode (requires cargo feature `web`).
    pub web_enabled: bool,
}

impl AppConfig {
    pub fn from_cli(cli: &Cli) -> Self {
        Self {
            listen: cli.listen,
            deepseek_base_url: cli.deepseek_base_url.trim_end_matches('/').to_string(),
            brave_base_url: cli.brave_base_url.trim_end_matches('/').to_string(),
            upstream: UpstreamConfig {
                request_timeout: Duration::from_secs(cli.request_timeout_secs),
                max_retries: cli.max_retries,
                ..UpstreamConfig::default()
            },
            cache: CacheConfig {
                enabled: cli.cache_enabled,
                ttl: Duration::from_secs(cli.cache_ttl_secs),
                max_entries: cli.cache_max_entries,
            },
            search_qps: cli.search_qps,
            fetch_qps: cli.fetch_qps,
            brave_search_qps: cli.brave_search_qps,
            max_concurrency: cli.max_concurrency,
            allowed_hosts: cli.allowed_hosts.clone(),
            web_enabled: cli.web && !cli.no_web,
        }
    }
}
