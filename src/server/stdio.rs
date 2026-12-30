//! stdio transport for local MCP clients (single provider, key from env).
//!
//! Implementation contract (M1 server task):
//! - Build the provider's tool handler with the static key:
//!   `DeepSeekTools::new(ctx, key)` for `ProviderKind::Deepseek`.
//! - `use rmcp::ServiceExt; let service = tools.serve(rmcp::transport::stdio()).await?;`
//!   then `service.waiting().await?`.
//! - stdout is the protocol channel: ALL logging must go to stderr (main.rs
//!   already configures tracing that way).

use std::sync::Arc;

use crate::config::ProviderKind;
use crate::context::AppContext;
use crate::credentials::ApiKey;

pub async fn serve(
    ctx: Arc<AppContext>,
    provider: ProviderKind,
    key: Option<ApiKey>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    match provider {
        ProviderKind::Deepseek => {
            #[cfg(feature = "deepseek")]
            {
                use rmcp::ServiceExt;

                use crate::tools::DeepSeekTools;

                let tools = DeepSeekTools::new(ctx, key);
                let service = tools.serve(rmcp::transport::stdio()).await?;
                service.waiting().await?;
                Ok(())
            }
            #[cfg(not(feature = "deepseek"))]
            {
                let _ = (ctx, key);
                Err("binary built without the `deepseek` feature".into())
            }
        }
        ProviderKind::Brave => {
            #[cfg(feature = "brave")]
            {
                use rmcp::ServiceExt;

                use crate::tools_brave::BraveTools;

                let tools = BraveTools::new(ctx, key);
                let service = tools.serve(rmcp::transport::stdio()).await?;
                service.waiting().await?;
                Ok(())
            }
            #[cfg(not(feature = "brave"))]
            {
                let _ = (ctx, key);
                Err("binary built without the `brave` feature".into())
            }
        }
        ProviderKind::Tavily => {
            #[cfg(feature = "tavily")]
            {
                use rmcp::ServiceExt;

                use crate::tools_tavily::TavilyTools;

                let tools = TavilyTools::new(ctx, key);
                let service = tools.serve(rmcp::transport::stdio()).await?;
                service.waiting().await?;
                Ok(())
            }
            #[cfg(not(feature = "tavily"))]
            {
                let _ = (ctx, key);
                Err("binary built without the `tavily` feature".into())
            }
        }
        ProviderKind::Kagi => {
            #[cfg(feature = "kagi")]
            {
                use rmcp::ServiceExt;

                use crate::tools_kagi::KagiTools;

                let tools = KagiTools::new(ctx, key);
                let service = tools.serve(rmcp::transport::stdio()).await?;
                service.waiting().await?;
                Ok(())
            }
            #[cfg(not(feature = "kagi"))]
            {
                let _ = (ctx, key);
                Err("binary built without the `kagi` feature".into())
            }
        }
        ProviderKind::Firecrawl => {
            #[cfg(feature = "firecrawl")]
            {
                use rmcp::ServiceExt;

                use crate::tools_firecrawl::FirecrawlTools;

                let tools = FirecrawlTools::new(ctx, key);
                let service = tools.serve(rmcp::transport::stdio()).await?;
                service.waiting().await?;
                Ok(())
            }
            #[cfg(not(feature = "firecrawl"))]
            {
                let _ = (ctx, key);
                Err("binary built without the `firecrawl` feature".into())
            }
        }
        ProviderKind::Exa => {
            #[cfg(feature = "exa")]
            {
                use rmcp::ServiceExt;

                use crate::tools_exa::ExaTools;

                let tools = ExaTools::new(ctx, key);
                let service = tools.serve(rmcp::transport::stdio()).await?;
                service.waiting().await?;
                Ok(())
            }
            #[cfg(not(feature = "exa"))]
            {
                let _ = (ctx, key);
                Err("binary built without the `exa` feature".into())
            }
        }
        ProviderKind::Bocha => {
            #[cfg(feature = "bocha")]
            {
                use rmcp::ServiceExt;

                use crate::tools_bocha::BochaTools;

                let tools = BochaTools::new(ctx, key);
                let service = tools.serve(rmcp::transport::stdio()).await?;
                service.waiting().await?;
                Ok(())
            }
            #[cfg(not(feature = "bocha"))]
            {
                let _ = (ctx, key);
                Err("binary built without the `bocha` feature".into())
            }
        }
        ProviderKind::Zhipu => {
            #[cfg(feature = "zhipu")]
            {
                use rmcp::ServiceExt;

                use crate::tools_zhipu::ZhipuTools;

                let tools = ZhipuTools::new(ctx, key);
                let service = tools.serve(rmcp::transport::stdio()).await?;
                service.waiting().await?;
                Ok(())
            }
            #[cfg(not(feature = "zhipu"))]
            {
                let _ = (ctx, key);
                Err("binary built without the `zhipu` feature".into())
            }
        }
        ProviderKind::Serper => {
            #[cfg(feature = "serper")]
            {
                use rmcp::ServiceExt;

                use crate::tools_serper::SerperTools;

                let tools = SerperTools::new(ctx, key);
                let service = tools.serve(rmcp::transport::stdio()).await?;
                service.waiting().await?;
                Ok(())
            }
            #[cfg(not(feature = "serper"))]
            {
                let _ = (ctx, key);
                Err("binary built without the `serper` feature".into())
            }
        }
        ProviderKind::Youcom => {
            #[cfg(feature = "youcom")]
            {
                use rmcp::ServiceExt;

                use crate::tools_youcom::YoucomTools;

                let tools = YoucomTools::new(ctx, key);
                let service = tools.serve(rmcp::transport::stdio()).await?;
                service.waiting().await?;
                Ok(())
            }
            #[cfg(not(feature = "youcom"))]
            {
                let _ = (ctx, key);
                Err("binary built without the `youcom` feature".into())
            }
        }
        ProviderKind::Linkup => {
            #[cfg(feature = "linkup")]
            {
                use rmcp::ServiceExt;

                use crate::tools_linkup::LinkupTools;

                let tools = LinkupTools::new(ctx, key);
                let service = tools.serve(rmcp::transport::stdio()).await?;
                service.waiting().await?;
                Ok(())
            }
            #[cfg(not(feature = "linkup"))]
            {
                let _ = (ctx, key);
                Err("binary built without the `linkup` feature".into())
            }
        }
        ProviderKind::Jina => {
            #[cfg(feature = "jina")]
            {
                use rmcp::ServiceExt;

                use crate::tools_jina::JinaTools;

                let tools = JinaTools::new(ctx, key);
                let service = tools.serve(rmcp::transport::stdio()).await?;
                service.waiting().await?;
                Ok(())
            }
            #[cfg(not(feature = "jina"))]
            {
                let _ = (ctx, key);
                Err("binary built without the `jina` feature".into())
            }
        }
        ProviderKind::Searxng => {
            #[cfg(feature = "searxng")]
            {
                use rmcp::ServiceExt;

                use crate::tools_searxng::SearxngTools;

                let tools = SearxngTools::new(ctx, key);
                let service = tools.serve(rmcp::transport::stdio()).await?;
                service.waiting().await?;
                Ok(())
            }
            #[cfg(not(feature = "searxng"))]
            {
                let _ = (ctx, key);
                Err("binary built without the `searxng` feature".into())
            }
        }
        ProviderKind::Staan => {
            #[cfg(feature = "staan")]
            {
                use rmcp::ServiceExt;

                use crate::tools_staan::StaanTools;

                let tools = StaanTools::new(ctx, key);
                let service = tools.serve(rmcp::transport::stdio()).await?;
                service.waiting().await?;
                Ok(())
            }
            #[cfg(not(feature = "staan"))]
            {
                let _ = (ctx, key);
                Err("binary built without the `staan` feature".into())
            }
        }
        ProviderKind::Marginalia => {
            #[cfg(feature = "marginalia")]
            {
                use rmcp::ServiceExt;

                use crate::tools_marginalia::MarginaliaTools;

                let tools = MarginaliaTools::new(ctx, key);
                let service = tools.serve(rmcp::transport::stdio()).await?;
                service.waiting().await?;
                Ok(())
            }
            #[cfg(not(feature = "marginalia"))]
            {
                let _ = (ctx, key);
                Err("binary built without the `marginalia` feature".into())
            }
        }
        ProviderKind::Ollama => {
            #[cfg(feature = "ollama")]
            {
                use rmcp::ServiceExt;

                use crate::tools_ollama::OllamaTools;

                let tools = OllamaTools::new(ctx, key);
                let service = tools.serve(rmcp::transport::stdio()).await?;
                service.waiting().await?;
                Ok(())
            }
            #[cfg(not(feature = "ollama"))]
            {
                let _ = (ctx, key);
                Err("binary built without the `ollama` feature".into())
            }
        }
        ProviderKind::Wikipedia => {
            #[cfg(feature = "wikipedia")]
            {
                use rmcp::ServiceExt;

                use crate::tools_wikipedia::WikipediaTools;

                let tools = WikipediaTools::new(ctx, key);
                let service = tools.serve(rmcp::transport::stdio()).await?;
                service.waiting().await?;
                Ok(())
            }
            #[cfg(not(feature = "wikipedia"))]
            {
                let _ = (ctx, key);
                Err("binary built without the `wikipedia` feature".into())
            }
        }
    }
}
