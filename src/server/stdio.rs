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
    }
}
