//! Integration test suite.
//!
//! All integration tests live in this single test target so Cargo links ONE
//! test executable instead of one per file (on Windows GNU each link is
//! hundreds of MB with debug info). Run everything with `cargo test`, or
//! filter by module/test name, e.g. `cargo test --test integration tls_smoke`.

mod common;

mod bocha_search;
mod brave_search;
mod cache;
mod deepseek_fetch;
mod deepseek_image;
mod deepseek_search;
mod e2e_bocha;
mod e2e_brave;
mod e2e_exa;
mod e2e_firecrawl;
mod e2e_http;
mod e2e_jina;
mod e2e_kagi;
mod e2e_keyless;
mod e2e_linkup;
mod e2e_marginalia;
mod e2e_ollama;
mod e2e_searxng;
mod e2e_serper;
mod e2e_staan;
mod e2e_stdio;
mod e2e_tavily;
mod e2e_wikipedia;
mod e2e_youcom;
mod e2e_zhipu;
mod exa_fetch;
mod exa_search;
mod firecrawl_fetch;
mod firecrawl_search;
mod jina_fetch;
mod jina_search;
mod kagi_fetch;
mod kagi_search;
mod linkup_fetch;
mod linkup_search;
mod marginalia_search;
mod multi_provider_http;
mod ollama_fetch;
mod ollama_search;
mod ratelimit;
mod searxng_search;
mod serper_image;
mod serper_search;
mod staan_search;
mod tavily_fetch;
mod tavily_search;
mod tls_smoke;
mod upstream_retry;
mod web_ui;
mod wikipedia_search;
mod youcom_search;
mod zhipu_search;
