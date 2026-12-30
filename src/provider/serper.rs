//! Serper (Google) adapter (scaffold stub — replaced by provider subagent).

use async_trait::async_trait;

use crate::credentials::ApiKey;
use crate::error::Error;
use crate::provider::{ImageSearchProvider, ImageSearchRequest, ImageSearchResponse};
use crate::provider::{SearchProvider, SearchRequest, SearchResponse};
use crate::upstream::UpstreamClient;

#[derive(Clone)]
pub struct SerperProvider {
    _client: UpstreamClient,
    _base_url: String,
}

impl SerperProvider {
    pub fn new(client: UpstreamClient, base_url: impl Into<String>) -> Self {
        Self {
            _client: client,
            _base_url: base_url.into(),
        }
    }
}

#[async_trait]
impl SearchProvider for SerperProvider {
    async fn search(&self, _key: &ApiKey, _req: &SearchRequest) -> Result<SearchResponse, Error> {
        unimplemented!("provider adapter stub")
    }
}

#[async_trait]
impl ImageSearchProvider for SerperProvider {
    async fn image_search(
        &self,
        _key: &ApiKey,
        _req: &ImageSearchRequest,
    ) -> Result<ImageSearchResponse, Error> {
        unimplemented!("provider adapter stub")
    }
}
