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
#[cfg(feature = "brave")]
pub mod tools_brave;

#[cfg(any(feature = "http", feature = "stdio"))]
pub mod server;

#[cfg(feature = "web")]
pub mod web;
