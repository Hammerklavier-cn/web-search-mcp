//! web-search-mcp binary entry point.

use clap::Parser;
use web_search_mcp::config::{AppConfig, Cli, Transport};
use web_search_mcp::context::AppContext;
use web_search_mcp::credentials::ApiKey;
use web_search_mcp::tls;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let cli = Cli::parse();

    // Logs ALWAYS go to stderr: in stdio mode stdout is the MCP channel.
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .with_writer(std::io::stderr)
        .init();

    // Must run before ANY reqwest client is built (process-default provider).
    tls::install()?;

    let ctx = AppContext::new(AppConfig::from_cli(&cli))?;

    match cli.transport {
        Transport::Http => {
            #[cfg(feature = "http")]
            {
                web_search_mcp::server::http::serve(ctx).await?;
            }
            #[cfg(not(feature = "http"))]
            return Err("binary built without the `http` feature".into());
        }
        Transport::Stdio => {
            #[cfg(feature = "stdio")]
            {
                use web_search_mcp::config::ProviderKind;
                let key = match cli.provider {
                    ProviderKind::Deepseek => cli.deepseek_api_key.map(ApiKey::new),
                    ProviderKind::Brave => cli.brave_api_key.map(ApiKey::new),
                    ProviderKind::Tavily => cli.tavily_api_key.map(ApiKey::new),
                    ProviderKind::Kagi => cli.kagi_api_key.map(ApiKey::new),
                    ProviderKind::Firecrawl => cli.firecrawl_api_key.map(ApiKey::new),
                    ProviderKind::Exa => cli.exa_api_key.map(ApiKey::new),
                    ProviderKind::Bocha => cli.bocha_api_key.map(ApiKey::new),
                    ProviderKind::Zhipu => cli.zhipu_api_key.map(ApiKey::new),
                    ProviderKind::Serper => cli.serper_api_key.map(ApiKey::new),
                    ProviderKind::Youcom => cli.youcom_api_key.map(ApiKey::new),
                    ProviderKind::Linkup => cli.linkup_api_key.map(ApiKey::new),
                    ProviderKind::Jina => cli.jina_api_key.map(ApiKey::new),
                    ProviderKind::Searxng => cli.searxng_api_key.map(ApiKey::new),
                    ProviderKind::Staan => cli.staan_api_key.map(ApiKey::new),
                    ProviderKind::Marginalia => cli.marginalia_api_key.map(ApiKey::new),
                    ProviderKind::Ollama => cli.ollama_api_key.map(ApiKey::new),
                    ProviderKind::Wikipedia => None,
                };
                web_search_mcp::server::stdio::serve(ctx, cli.provider, key).await?;
            }
            #[cfg(not(feature = "stdio"))]
            return Err("binary built without the `stdio` feature".into());
        }
    }
    Ok(())
}
