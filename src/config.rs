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
    Tavily,
    Kagi,
    Firecrawl,
    Exa,
    Bocha,
    Zhipu,
    Serper,
    Youcom,
    Linkup,
    Jina,
    Searxng,
    Staan,
    Marginalia,
    Ollama,
    Wikipedia,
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

    /// Listen address(es) (HTTP mode). Comma-separated or repeatable; defaults
    /// to both IPv4 and IPv6 loopback.
    #[arg(
        long,
        env = "WSM_LISTEN",
        value_delimiter = ',',
        default_value = "127.0.0.1:8080,[::1]:8080"
    )]
    pub listen: Vec<SocketAddr>,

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

    /// Tavily API key (stdio mode only; HTTP mode takes keys per request).
    #[arg(long, env = "TAVILY_API_KEY", hide_env_values = true)]
    pub tavily_api_key: Option<String>,

    /// Tavily API base URL (override for tests/proxies).
    #[arg(
        long,
        env = "TAVILY_BASE_URL",
        default_value = "https://api.tavily.com"
    )]
    pub tavily_base_url: String,

    /// Local per-key Tavily search QPS guard.
    #[arg(long, env = "WSM_TAVILY_SEARCH_QPS", default_value_t = 20)]
    pub tavily_search_qps: u32,

    /// Local per-key Tavily fetch QPS guard.
    #[arg(long, env = "WSM_TAVILY_FETCH_QPS", default_value_t = 25)]
    pub tavily_fetch_qps: u32,

    /// Kagi API key (stdio mode only; HTTP mode takes keys per request).
    #[arg(long, env = "KAGI_API_KEY", hide_env_values = true)]
    pub kagi_api_key: Option<String>,

    /// Kagi API base URL (override for tests/proxies).
    #[arg(long, env = "KAGI_BASE_URL", default_value = "https://kagi.com")]
    pub kagi_base_url: String,

    /// Local per-key Kagi search QPS guard.
    #[arg(long, env = "WSM_KAGI_SEARCH_QPS", default_value_t = 20)]
    pub kagi_search_qps: u32,

    /// Local per-key Kagi fetch QPS guard.
    #[arg(long, env = "WSM_KAGI_FETCH_QPS", default_value_t = 25)]
    pub kagi_fetch_qps: u32,

    /// Firecrawl API key (stdio mode only; HTTP mode takes keys per request).
    #[arg(long, env = "FIRECRAWL_API_KEY", hide_env_values = true)]
    pub firecrawl_api_key: Option<String>,

    /// Firecrawl API base URL (override for tests/proxies).
    #[arg(
        long,
        env = "FIRECRAWL_BASE_URL",
        default_value = "https://api.firecrawl.dev"
    )]
    pub firecrawl_base_url: String,

    /// Local per-key Firecrawl search QPS guard.
    #[arg(long, env = "WSM_FIRECRAWL_SEARCH_QPS", default_value_t = 20)]
    pub firecrawl_search_qps: u32,

    /// Local per-key Firecrawl fetch QPS guard.
    #[arg(long, env = "WSM_FIRECRAWL_FETCH_QPS", default_value_t = 25)]
    pub firecrawl_fetch_qps: u32,

    /// Exa API key (stdio mode only; HTTP mode takes keys per request).
    #[arg(long, env = "EXA_API_KEY", hide_env_values = true)]
    pub exa_api_key: Option<String>,

    /// Exa API base URL (override for tests/proxies).
    #[arg(long, env = "EXA_BASE_URL", default_value = "https://api.exa.ai")]
    pub exa_base_url: String,

    /// Local per-key Exa search QPS guard.
    #[arg(long, env = "WSM_EXA_SEARCH_QPS", default_value_t = 20)]
    pub exa_search_qps: u32,

    /// Local per-key Exa fetch QPS guard.
    #[arg(long, env = "WSM_EXA_FETCH_QPS", default_value_t = 25)]
    pub exa_fetch_qps: u32,

    /// Bocha API key (stdio mode only; HTTP mode takes keys per request).
    #[arg(long, env = "BOCHA_API_KEY", hide_env_values = true)]
    pub bocha_api_key: Option<String>,

    /// Bocha API base URL (override for tests/proxies).
    #[arg(
        long,
        env = "BOCHA_BASE_URL",
        default_value = "https://api.bochaai.com"
    )]
    pub bocha_base_url: String,

    /// Local per-key Bocha search QPS guard.
    #[arg(long, env = "WSM_BOCHA_SEARCH_QPS", default_value_t = 20)]
    pub bocha_search_qps: u32,

    /// Local per-key Bocha fetch QPS guard.
    #[arg(long, env = "WSM_BOCHA_FETCH_QPS", default_value_t = 25)]
    pub bocha_fetch_qps: u32,

    /// 智谱 Web Search API key (stdio mode only; HTTP mode takes keys per request).
    #[arg(long, env = "ZHIPU_API_KEY", hide_env_values = true)]
    pub zhipu_api_key: Option<String>,

    /// 智谱 Web Search API base URL (override for tests/proxies).
    #[arg(
        long,
        env = "ZHIPU_BASE_URL",
        default_value = "https://open.bigmodel.cn"
    )]
    pub zhipu_base_url: String,

    /// Local per-key 智谱 Web Search search QPS guard.
    #[arg(long, env = "WSM_ZHIPU_SEARCH_QPS", default_value_t = 20)]
    pub zhipu_search_qps: u32,

    /// Local per-key 智谱 Web Search fetch QPS guard.
    #[arg(long, env = "WSM_ZHIPU_FETCH_QPS", default_value_t = 25)]
    pub zhipu_fetch_qps: u32,

    /// Serper (Google) API key (stdio mode only; HTTP mode takes keys per request).
    #[arg(long, env = "SERPER_API_KEY", hide_env_values = true)]
    pub serper_api_key: Option<String>,

    /// Serper (Google) API base URL (override for tests/proxies).
    #[arg(
        long,
        env = "SERPER_BASE_URL",
        default_value = "https://google.serper.dev"
    )]
    pub serper_base_url: String,

    /// Local per-key Serper (Google) search QPS guard.
    #[arg(long, env = "WSM_SERPER_SEARCH_QPS", default_value_t = 20)]
    pub serper_search_qps: u32,

    /// Local per-key Serper (Google) fetch QPS guard.
    #[arg(long, env = "WSM_SERPER_FETCH_QPS", default_value_t = 25)]
    pub serper_fetch_qps: u32,

    /// You.com API key (stdio mode only; HTTP mode takes keys per request).
    #[arg(long, env = "YOUCOM_API_KEY", hide_env_values = true)]
    pub youcom_api_key: Option<String>,

    /// You.com API base URL (override for tests/proxies).
    #[arg(long, env = "YOUCOM_BASE_URL", default_value = "https://ydc-index.io")]
    pub youcom_base_url: String,

    /// Local per-key You.com search QPS guard.
    #[arg(long, env = "WSM_YOUCOM_SEARCH_QPS", default_value_t = 20)]
    pub youcom_search_qps: u32,

    /// Local per-key You.com fetch QPS guard.
    #[arg(long, env = "WSM_YOUCOM_FETCH_QPS", default_value_t = 25)]
    pub youcom_fetch_qps: u32,

    /// Linkup API key (stdio mode only; HTTP mode takes keys per request).
    #[arg(long, env = "LINKUP_API_KEY", hide_env_values = true)]
    pub linkup_api_key: Option<String>,

    /// Linkup API base URL (override for tests/proxies).
    #[arg(long, env = "LINKUP_BASE_URL", default_value = "https://api.linkup.so")]
    pub linkup_base_url: String,

    /// Local per-key Linkup search QPS guard.
    #[arg(long, env = "WSM_LINKUP_SEARCH_QPS", default_value_t = 20)]
    pub linkup_search_qps: u32,

    /// Local per-key Linkup fetch QPS guard.
    #[arg(long, env = "WSM_LINKUP_FETCH_QPS", default_value_t = 25)]
    pub linkup_fetch_qps: u32,

    /// Jina Reader / Search API key (stdio mode only; HTTP mode takes keys per request).
    #[arg(long, env = "JINA_API_KEY", hide_env_values = true)]
    pub jina_api_key: Option<String>,

    /// Jina Reader / Search API base URL (override for tests/proxies).
    #[arg(long, env = "JINA_BASE_URL", default_value = "https://r.jina.ai")]
    pub jina_base_url: String,

    /// Local per-key Jina Reader / Search search QPS guard.
    #[arg(long, env = "WSM_JINA_SEARCH_QPS", default_value_t = 20)]
    pub jina_search_qps: u32,

    /// Local per-key Jina Reader / Search fetch QPS guard.
    #[arg(long, env = "WSM_JINA_FETCH_QPS", default_value_t = 25)]
    pub jina_fetch_qps: u32,

    /// SearXNG API key (stdio mode only; HTTP mode takes keys per request).
    #[arg(long, env = "SEARXNG_API_KEY", hide_env_values = true)]
    pub searxng_api_key: Option<String>,

    /// SearXNG API base URL (override for tests/proxies).
    #[arg(
        long,
        env = "SEARXNG_BASE_URL",
        default_value = "http://127.0.0.1:8888"
    )]
    pub searxng_base_url: String,

    /// Local per-key SearXNG search QPS guard.
    #[arg(long, env = "WSM_SEARXNG_SEARCH_QPS", default_value_t = 20)]
    pub searxng_search_qps: u32,

    /// Local per-key SearXNG fetch QPS guard.
    #[arg(long, env = "WSM_SEARXNG_FETCH_QPS", default_value_t = 25)]
    pub searxng_fetch_qps: u32,

    /// Staan API key (stdio mode only; HTTP mode takes keys per request).
    #[arg(long, env = "STAAN_API_KEY", hide_env_values = true)]
    pub staan_api_key: Option<String>,

    /// Staan API base URL (override for tests/proxies).
    #[arg(long, env = "STAAN_BASE_URL", default_value = "https://api.staan.ai")]
    pub staan_base_url: String,

    /// Local per-key Staan search QPS guard.
    #[arg(long, env = "WSM_STAAN_SEARCH_QPS", default_value_t = 20)]
    pub staan_search_qps: u32,

    /// Marginalia API key (stdio mode only; HTTP mode takes keys per request).
    #[arg(long, env = "MARGINALIA_API_KEY", hide_env_values = true)]
    pub marginalia_api_key: Option<String>,

    /// Marginalia API base URL (override for tests/proxies).
    #[arg(
        long,
        env = "MARGINALIA_BASE_URL",
        default_value = "https://api2.marginalia-search.com"
    )]
    pub marginalia_base_url: String,

    /// Local per-key Marginalia search QPS guard (default 1 to protect the
    /// shared public QPM quota).
    #[arg(long, env = "WSM_MARGINALIA_SEARCH_QPS", default_value_t = 1)]
    pub marginalia_search_qps: u32,

    /// Ollama API key (stdio mode only; HTTP mode takes keys per request).
    #[arg(long, env = "OLLAMA_API_KEY", hide_env_values = true)]
    pub ollama_api_key: Option<String>,

    /// Ollama Web Search API base URL (override for tests/proxies).
    #[arg(long, env = "OLLAMA_BASE_URL", default_value = "https://ollama.com")]
    pub ollama_base_url: String,

    /// Local per-key Ollama Web Search search QPS guard.
    #[arg(long, env = "WSM_OLLAMA_SEARCH_QPS", default_value_t = 2)]
    pub ollama_search_qps: u32,

    /// Local per-key Ollama Web Search fetch QPS guard.
    #[arg(long, env = "WSM_OLLAMA_FETCH_QPS", default_value_t = 5)]
    pub ollama_fetch_qps: u32,

    /// Wikipedia API base URL (supports a `{lang}` placeholder).
    #[arg(
        long,
        env = "WIKIPEDIA_BASE_URL",
        default_value = "https://{lang}.wikipedia.org"
    )]
    pub wikipedia_base_url: String,

    /// Default Wikipedia language code (e.g. `en`, `zh`, `simple`).
    #[arg(long, env = "WIKIPEDIA_LANG", default_value = "en")]
    pub wikipedia_lang: String,

    /// User-Agent header sent to the MediaWiki API (Wikimedia requests a
    /// descriptive UA).
    #[arg(
        long,
        env = "WIKIPEDIA_USER_AGENT",
        default_value = concat!(
            "web-search-mcp/",
            env!("CARGO_PKG_VERSION"),
            " (https://github.com/Hammerklavier-cn/web-search-mcp)"
        )
    )]
    pub wikipedia_user_agent: String,

    /// Local per-key Wikipedia search QPS guard (Wikimedia asks clients to be
    /// polite; default 2).
    #[arg(long, env = "WSM_WIKIPEDIA_SEARCH_QPS", default_value_t = 2)]
    pub wikipedia_search_qps: u32,

    /// Jina Search base URL (s.jina.ai); JINA_BASE_URL covers r.jina.ai fetch.
    #[arg(
        long,
        env = "JINA_SEARCH_BASE_URL",
        default_value = "https://s.jina.ai"
    )]
    pub jina_search_base_url: String,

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
    pub listen: Vec<SocketAddr>,
    pub deepseek_base_url: String,
    pub brave_base_url: String,
    pub tavily_base_url: String,
    pub tavily_search_qps: u32,
    pub tavily_fetch_qps: u32,
    pub kagi_base_url: String,
    pub kagi_search_qps: u32,
    pub kagi_fetch_qps: u32,
    pub firecrawl_base_url: String,
    pub firecrawl_search_qps: u32,
    pub firecrawl_fetch_qps: u32,
    pub exa_base_url: String,
    pub exa_search_qps: u32,
    pub exa_fetch_qps: u32,
    pub bocha_base_url: String,
    pub bocha_search_qps: u32,
    pub bocha_fetch_qps: u32,
    pub zhipu_base_url: String,
    pub zhipu_search_qps: u32,
    pub zhipu_fetch_qps: u32,
    pub serper_base_url: String,
    pub serper_search_qps: u32,
    pub serper_fetch_qps: u32,
    pub youcom_base_url: String,
    pub youcom_search_qps: u32,
    pub youcom_fetch_qps: u32,
    pub linkup_base_url: String,
    pub linkup_search_qps: u32,
    pub linkup_fetch_qps: u32,
    pub jina_base_url: String,
    pub jina_search_qps: u32,
    pub jina_fetch_qps: u32,
    pub searxng_base_url: String,
    pub searxng_search_qps: u32,
    pub searxng_fetch_qps: u32,
    pub staan_base_url: String,
    pub staan_search_qps: u32,
    pub marginalia_base_url: String,
    pub marginalia_search_qps: u32,
    pub ollama_base_url: String,
    pub ollama_search_qps: u32,
    pub ollama_fetch_qps: u32,
    pub wikipedia_base_url: String,
    pub wikipedia_lang: String,
    pub wikipedia_user_agent: String,
    pub wikipedia_search_qps: u32,
    pub jina_search_base_url: String,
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
            listen: cli.listen.clone(),
            deepseek_base_url: cli.deepseek_base_url.trim_end_matches('/').to_string(),
            brave_base_url: cli.brave_base_url.trim_end_matches('/').to_string(),
            tavily_base_url: cli.tavily_base_url.trim_end_matches('/').to_string(),
            tavily_search_qps: cli.tavily_search_qps,
            tavily_fetch_qps: cli.tavily_fetch_qps,
            kagi_base_url: cli.kagi_base_url.trim_end_matches('/').to_string(),
            kagi_search_qps: cli.kagi_search_qps,
            kagi_fetch_qps: cli.kagi_fetch_qps,
            firecrawl_base_url: cli.firecrawl_base_url.trim_end_matches('/').to_string(),
            firecrawl_search_qps: cli.firecrawl_search_qps,
            firecrawl_fetch_qps: cli.firecrawl_fetch_qps,
            exa_base_url: cli.exa_base_url.trim_end_matches('/').to_string(),
            exa_search_qps: cli.exa_search_qps,
            exa_fetch_qps: cli.exa_fetch_qps,
            bocha_base_url: cli.bocha_base_url.trim_end_matches('/').to_string(),
            bocha_search_qps: cli.bocha_search_qps,
            bocha_fetch_qps: cli.bocha_fetch_qps,
            zhipu_base_url: cli.zhipu_base_url.trim_end_matches('/').to_string(),
            zhipu_search_qps: cli.zhipu_search_qps,
            zhipu_fetch_qps: cli.zhipu_fetch_qps,
            serper_base_url: cli.serper_base_url.trim_end_matches('/').to_string(),
            serper_search_qps: cli.serper_search_qps,
            serper_fetch_qps: cli.serper_fetch_qps,
            youcom_base_url: cli.youcom_base_url.trim_end_matches('/').to_string(),
            youcom_search_qps: cli.youcom_search_qps,
            youcom_fetch_qps: cli.youcom_fetch_qps,
            linkup_base_url: cli.linkup_base_url.trim_end_matches('/').to_string(),
            linkup_search_qps: cli.linkup_search_qps,
            linkup_fetch_qps: cli.linkup_fetch_qps,
            jina_base_url: cli.jina_base_url.trim_end_matches('/').to_string(),
            jina_search_qps: cli.jina_search_qps,
            jina_fetch_qps: cli.jina_fetch_qps,
            searxng_base_url: cli.searxng_base_url.trim_end_matches('/').to_string(),
            searxng_search_qps: cli.searxng_search_qps,
            searxng_fetch_qps: cli.searxng_fetch_qps,
            staan_base_url: cli.staan_base_url.trim_end_matches('/').to_string(),
            staan_search_qps: cli.staan_search_qps,
            marginalia_base_url: cli.marginalia_base_url.trim_end_matches('/').to_string(),
            marginalia_search_qps: cli.marginalia_search_qps,
            ollama_base_url: cli.ollama_base_url.trim_end_matches('/').to_string(),
            ollama_search_qps: cli.ollama_search_qps,
            ollama_fetch_qps: cli.ollama_fetch_qps,
            wikipedia_base_url: cli.wikipedia_base_url.trim_end_matches('/').to_string(),
            wikipedia_lang: cli.wikipedia_lang.clone(),
            wikipedia_user_agent: cli.wikipedia_user_agent.clone(),
            wikipedia_search_qps: cli.wikipedia_search_qps,
            jina_search_base_url: cli.jina_search_base_url.trim_end_matches('/').to_string(),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_listen_is_dual_stack_loopback() {
        let cli = Cli::parse_from(["web-search-mcp"]);
        let expected: Vec<SocketAddr> = vec![
            "127.0.0.1:8080".parse().unwrap(),
            "[::1]:8080".parse().unwrap(),
        ];
        assert_eq!(cli.listen, expected);
        assert_eq!(AppConfig::from_cli(&cli).listen, expected);
    }

    #[test]
    fn listen_accepts_comma_separated_and_repeated_addresses() {
        let comma = Cli::parse_from(["web-search-mcp", "--listen", "127.0.0.1:9000,[::1]:9000"]);
        assert_eq!(
            comma.listen,
            vec![
                "127.0.0.1:9000".parse().unwrap(),
                "[::1]:9000".parse().unwrap()
            ]
        );

        let repeated = Cli::parse_from([
            "web-search-mcp",
            "--listen",
            "127.0.0.1:9001",
            "--listen",
            "[::1]:9001",
        ]);
        assert_eq!(
            repeated.listen,
            vec![
                "127.0.0.1:9001".parse().unwrap(),
                "[::1]:9001".parse().unwrap()
            ]
        );
    }
}
