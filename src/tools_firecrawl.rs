//! Firecrawl MCP tools (scaffold stub — replaced by provider subagent).

use std::sync::Arc;

use rmcp::ServerHandler;
use rmcp::model::{ServerCapabilities, ServerConfig};

use crate::context::AppContext;
use crate::credentials::ApiKey;

#[derive(Clone)]
pub struct FirecrawlTools {
    ctx: Arc<AppContext>,
    static_key: Option<ApiKey>,
}

impl FirecrawlTools {
    pub fn new(ctx: Arc<AppContext>, static_key: Option<ApiKey>) -> Self {
        Self { ctx, static_key }
    }
}

impl ServerHandler for FirecrawlTools {
    fn get_info(&self) -> ServerConfig {
        let _ = (&self.ctx, &self.static_key);
        let mut info = ServerConfig::new(ServerCapabilities::builder().enable_tools().build());
        info.server_info.name = "web-search-mcp (firecrawl)".to_string();
        info.server_info.version = env!("CARGO_PKG_VERSION").into();
        info
    }
}
