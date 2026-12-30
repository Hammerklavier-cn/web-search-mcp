//! web-search-mcp: high-performance MCP server for web search & fetch providers.
//!
//! Module map:
//! - `provider`  — vendor adapters behind unified traits (DeepSeek first)
//! - `upstream`  — shared HTTP client, retry/backoff policy
//! - `tls`       — ferritls CryptoProvider installation (the only TLS backend)
//! - `credentials` — per-request API keys, redacted & zeroized
//! - `cache` / `ratelimit` — optional result cache, per-key QPS guards
//! - `config` / `context` — CLI/env configuration and shared state
//! - `tools` / `server` — MCP tool surface and transports (HTTP + stdio)

pub mod cache;
pub mod config;
pub mod context;
pub mod credentials;
pub mod error;
pub mod provider;
pub mod ratelimit;
pub mod tls;
pub(crate) mod tools_common;
pub mod upstream;

#[cfg(feature = "deepseek")]
pub mod tools;
#[cfg(feature = "bocha")]
pub mod tools_bocha;
#[cfg(feature = "brave")]
pub mod tools_brave;
#[cfg(feature = "exa")]
pub mod tools_exa;
#[cfg(feature = "firecrawl")]
pub mod tools_firecrawl;
#[cfg(feature = "jina")]
pub mod tools_jina;
#[cfg(feature = "kagi")]
pub mod tools_kagi;
#[cfg(feature = "linkup")]
pub mod tools_linkup;
#[cfg(feature = "marginalia")]
pub mod tools_marginalia;
#[cfg(feature = "ollama")]
pub mod tools_ollama;
#[cfg(feature = "searxng")]
pub mod tools_searxng;
#[cfg(feature = "serper")]
pub mod tools_serper;
#[cfg(feature = "staan")]
pub mod tools_staan;
#[cfg(feature = "tavily")]
pub mod tools_tavily;
#[cfg(feature = "wikipedia")]
pub mod tools_wikipedia;
#[cfg(feature = "youcom")]
pub mod tools_youcom;
#[cfg(feature = "zhipu")]
pub mod tools_zhipu;

#[cfg(any(feature = "http", feature = "stdio"))]
pub mod server;

#[cfg(feature = "web")]
pub mod web;
