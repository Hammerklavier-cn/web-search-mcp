//! Tavily adapter (scaffold stub — replaced by provider subagent).

use async_trait::async_trait;

use crate::credentials::ApiKey;
use crate::error::Error;
use crate::provider::{FetchProvider, FetchRequest, FetchResponse};
use crate::provider::{SearchProvider, SearchRequest, SearchResponse};
use crate::upstream::UpstreamClient;

#[derive(Clone)]
pub struct TavilyProvider {
    _client: UpstreamClient,
    _base_url: String,
}

impl TavilyProvider {
    pub fn new(client: UpstreamClient, base_url: impl Into<String>) -> Self {
        Self {
            _client: client,
            _base_url: base_url.into(),
        }
    }
}

#[async_trait]
impl SearchProvider for TavilyProvider {
    async fn search(&self, _key: &ApiKey, _req: &SearchRequest) -> Result<SearchResponse, Error> {
        unimplemented!("provider adapter stub")
    }
}

#[async_trait]
impl FetchProvider for TavilyProvider {
    async fn fetch(&self, _key: &ApiKey, _req: &FetchRequest) -> Result<FetchResponse, Error> {
        unimplemented!("provider adapter stub")
    }
}
