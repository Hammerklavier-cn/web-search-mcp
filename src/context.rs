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
    pub tavily_search_limiter: RateLimiter,
    pub tavily_fetch_limiter: RateLimiter,
    #[cfg(feature = "tavily")]
    pub tavily: crate::provider::tavily::TavilyProvider,
    pub kagi_search_limiter: RateLimiter,
    pub kagi_fetch_limiter: RateLimiter,
    #[cfg(feature = "kagi")]
    pub kagi: crate::provider::kagi::KagiProvider,
    pub firecrawl_search_limiter: RateLimiter,
    pub firecrawl_fetch_limiter: RateLimiter,
    #[cfg(feature = "firecrawl")]
    pub firecrawl: crate::provider::firecrawl::FirecrawlProvider,
    pub exa_search_limiter: RateLimiter,
    pub exa_fetch_limiter: RateLimiter,
    #[cfg(feature = "exa")]
    pub exa: crate::provider::exa::ExaProvider,
    pub bocha_search_limiter: RateLimiter,
    pub bocha_fetch_limiter: RateLimiter,
    #[cfg(feature = "bocha")]
    pub bocha: crate::provider::bocha::BochaProvider,
    pub zhipu_search_limiter: RateLimiter,
    pub zhipu_fetch_limiter: RateLimiter,
    #[cfg(feature = "zhipu")]
    pub zhipu: crate::provider::zhipu::ZhipuProvider,
    pub serper_search_limiter: RateLimiter,
    pub serper_fetch_limiter: RateLimiter,
    #[cfg(feature = "serper")]
    pub serper: crate::provider::serper::SerperProvider,
    pub youcom_search_limiter: RateLimiter,
    pub youcom_fetch_limiter: RateLimiter,
    #[cfg(feature = "youcom")]
    pub youcom: crate::provider::youcom::YoucomProvider,
    pub linkup_search_limiter: RateLimiter,
    pub linkup_fetch_limiter: RateLimiter,
    #[cfg(feature = "linkup")]
    pub linkup: crate::provider::linkup::LinkupProvider,
    pub jina_search_limiter: RateLimiter,
    pub jina_fetch_limiter: RateLimiter,
    #[cfg(feature = "jina")]
    pub jina: crate::provider::jina::JinaProvider,
    pub searxng_search_limiter: RateLimiter,
    pub searxng_fetch_limiter: RateLimiter,
    #[cfg(feature = "searxng")]
    pub searxng: crate::provider::searxng::SearxngProvider,
    pub staan_search_limiter: RateLimiter,
    #[cfg(feature = "staan")]
    pub staan: crate::provider::staan::StaanProvider,
    pub marginalia_search_limiter: RateLimiter,
    #[cfg(feature = "marginalia")]
    pub marginalia: crate::provider::marginalia::MarginaliaProvider,
    pub ollama_search_limiter: RateLimiter,
    pub ollama_fetch_limiter: RateLimiter,
    #[cfg(feature = "ollama")]
    pub ollama: crate::provider::ollama::OllamaProvider,
    pub wikipedia_search_limiter: RateLimiter,
    #[cfg(feature = "wikipedia")]
    pub wikipedia: crate::provider::wikipedia::WikipediaProvider,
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
            tavily_search_limiter: RateLimiter::new(cfg.tavily_search_qps, cfg.tavily_search_qps),
            tavily_fetch_limiter: RateLimiter::new(cfg.tavily_fetch_qps, cfg.tavily_fetch_qps),
            #[cfg(feature = "tavily")]
            tavily: crate::provider::tavily::TavilyProvider::new(
                upstream.clone(),
                cfg.tavily_base_url.clone(),
            ),
            kagi_search_limiter: RateLimiter::new(cfg.kagi_search_qps, cfg.kagi_search_qps),
            kagi_fetch_limiter: RateLimiter::new(cfg.kagi_fetch_qps, cfg.kagi_fetch_qps),
            #[cfg(feature = "kagi")]
            kagi: crate::provider::kagi::KagiProvider::new(
                upstream.clone(),
                cfg.kagi_base_url.clone(),
            ),
            firecrawl_search_limiter: RateLimiter::new(
                cfg.firecrawl_search_qps,
                cfg.firecrawl_search_qps,
            ),
            firecrawl_fetch_limiter: RateLimiter::new(
                cfg.firecrawl_fetch_qps,
                cfg.firecrawl_fetch_qps,
            ),
            #[cfg(feature = "firecrawl")]
            firecrawl: crate::provider::firecrawl::FirecrawlProvider::new(
                upstream.clone(),
                cfg.firecrawl_base_url.clone(),
            ),
            exa_search_limiter: RateLimiter::new(cfg.exa_search_qps, cfg.exa_search_qps),
            exa_fetch_limiter: RateLimiter::new(cfg.exa_fetch_qps, cfg.exa_fetch_qps),
            #[cfg(feature = "exa")]
            exa: crate::provider::exa::ExaProvider::new(upstream.clone(), cfg.exa_base_url.clone()),
            bocha_search_limiter: RateLimiter::new(cfg.bocha_search_qps, cfg.bocha_search_qps),
            bocha_fetch_limiter: RateLimiter::new(cfg.bocha_fetch_qps, cfg.bocha_fetch_qps),
            #[cfg(feature = "bocha")]
            bocha: crate::provider::bocha::BochaProvider::new(
                upstream.clone(),
                cfg.bocha_base_url.clone(),
            ),
            zhipu_search_limiter: RateLimiter::new(cfg.zhipu_search_qps, cfg.zhipu_search_qps),
            zhipu_fetch_limiter: RateLimiter::new(cfg.zhipu_fetch_qps, cfg.zhipu_fetch_qps),
            #[cfg(feature = "zhipu")]
            zhipu: crate::provider::zhipu::ZhipuProvider::new(
                upstream.clone(),
                cfg.zhipu_base_url.clone(),
            ),
            serper_search_limiter: RateLimiter::new(cfg.serper_search_qps, cfg.serper_search_qps),
            serper_fetch_limiter: RateLimiter::new(cfg.serper_fetch_qps, cfg.serper_fetch_qps),
            #[cfg(feature = "serper")]
            serper: crate::provider::serper::SerperProvider::new(
                upstream.clone(),
                cfg.serper_base_url.clone(),
            ),
            youcom_search_limiter: RateLimiter::new(cfg.youcom_search_qps, cfg.youcom_search_qps),
            youcom_fetch_limiter: RateLimiter::new(cfg.youcom_fetch_qps, cfg.youcom_fetch_qps),
            #[cfg(feature = "youcom")]
            youcom: crate::provider::youcom::YoucomProvider::new(
                upstream.clone(),
                cfg.youcom_base_url.clone(),
            ),
            linkup_search_limiter: RateLimiter::new(cfg.linkup_search_qps, cfg.linkup_search_qps),
            linkup_fetch_limiter: RateLimiter::new(cfg.linkup_fetch_qps, cfg.linkup_fetch_qps),
            #[cfg(feature = "linkup")]
            linkup: crate::provider::linkup::LinkupProvider::new(
                upstream.clone(),
                cfg.linkup_base_url.clone(),
            ),
            jina_search_limiter: RateLimiter::new(cfg.jina_search_qps, cfg.jina_search_qps),
            jina_fetch_limiter: RateLimiter::new(cfg.jina_fetch_qps, cfg.jina_fetch_qps),
            #[cfg(feature = "jina")]
            jina: crate::provider::jina::JinaProvider::new(
                upstream.clone(),
                cfg.jina_base_url.clone(),
            )
            .with_search_base_url(cfg.jina_search_base_url.clone()),
            searxng_search_limiter: RateLimiter::new(
                cfg.searxng_search_qps,
                cfg.searxng_search_qps,
            ),
            searxng_fetch_limiter: RateLimiter::new(cfg.searxng_fetch_qps, cfg.searxng_fetch_qps),
            #[cfg(feature = "searxng")]
            searxng: crate::provider::searxng::SearxngProvider::new(
                upstream.clone(),
                cfg.searxng_base_url.clone(),
            ),
            staan_search_limiter: RateLimiter::new(cfg.staan_search_qps, cfg.staan_search_qps),
            #[cfg(feature = "staan")]
            staan: crate::provider::staan::StaanProvider::new(
                upstream.clone(),
                cfg.staan_base_url.clone(),
            ),
            marginalia_search_limiter: RateLimiter::new(
                cfg.marginalia_search_qps,
                cfg.marginalia_search_qps,
            ),
            #[cfg(feature = "marginalia")]
            marginalia: crate::provider::marginalia::MarginaliaProvider::new(
                upstream.clone(),
                cfg.marginalia_base_url.clone(),
            ),
            ollama_search_limiter: RateLimiter::new(cfg.ollama_search_qps, cfg.ollama_search_qps),
            ollama_fetch_limiter: RateLimiter::new(cfg.ollama_fetch_qps, cfg.ollama_fetch_qps),
            #[cfg(feature = "ollama")]
            ollama: crate::provider::ollama::OllamaProvider::new(
                upstream.clone(),
                cfg.ollama_base_url.clone(),
            ),
            wikipedia_search_limiter: RateLimiter::new(
                cfg.wikipedia_search_qps,
                cfg.wikipedia_search_qps,
            ),
            #[cfg(feature = "wikipedia")]
            wikipedia: crate::provider::wikipedia::WikipediaProvider::new(
                upstream.clone(),
                cfg.wikipedia_base_url.clone(),
                cfg.wikipedia_lang.clone(),
                cfg.wikipedia_user_agent.clone(),
            ),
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
