//! Shared application context: one per process, captured by the rmcp service
//! factory (which runs per request in stateless mode — keep state HERE, not in
//! tool handler structs).

use std::sync::Arc;

use crate::cache::Cache;
use crate::config::AppConfig;
use crate::error::Error;
use crate::ratelimit::RateLimiter;
use crate::upstream::UpstreamClient;

pub struct AppContext {
    pub cfg: Arc<AppConfig>,
    pub upstream: UpstreamClient,
    pub cache: Cache,
    /// Guards DeepSeek text + image search (shared DeepSeek quota).
    pub search_limiter: RateLimiter,
    pub fetch_limiter: RateLimiter,
    /// Guards Brave search (separate upstream, separate quota).
    pub brave_search_limiter: RateLimiter,
    #[cfg(feature = "deepseek")]
    pub deepseek: crate::provider::deepseek::DeepSeekProvider,
    #[cfg(feature = "brave")]
    pub brave: crate::provider::brave::BraveProvider,
}

impl AppContext {
    pub fn new(cfg: AppConfig) -> Result<Arc<Self>, Error> {
        let upstream = UpstreamClient::new(&cfg.upstream)?;
        Ok(Arc::new(Self {
            search_limiter: RateLimiter::new(cfg.search_qps, cfg.search_qps),
            fetch_limiter: RateLimiter::new(cfg.fetch_qps, cfg.fetch_qps),
            brave_search_limiter: RateLimiter::new(cfg.brave_search_qps, cfg.brave_search_qps),
            cache: Cache::new(&cfg.cache),
            #[cfg(feature = "deepseek")]
            deepseek: crate::provider::deepseek::DeepSeekProvider::new(
                upstream.clone(),
                cfg.deepseek_base_url.clone(),
            ),
            #[cfg(feature = "brave")]
            brave: crate::provider::brave::BraveProvider::new(
                upstream.clone(),
                cfg.brave_base_url.clone(),
            ),
            cfg: Arc::new(cfg),
            upstream,
        }))
    }
}
