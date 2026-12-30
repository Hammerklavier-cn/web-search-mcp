//! Jina Reader / Search adapter (scaffold stub — replaced by provider subagent).

use async_trait::async_trait;

use crate::credentials::ApiKey;
use crate::error::Error;
use crate::provider::{FetchProvider, FetchRequest, FetchResponse};
use crate::provider::{SearchProvider, SearchRequest, SearchResponse};
use crate::upstream::UpstreamClient;

#[derive(Clone)]
pub struct JinaProvider {
    _client: UpstreamClient,
    _base_url: String,
}

impl JinaProvider {
    pub fn new(client: UpstreamClient, base_url: impl Into<String>) -> Self {
        Self {
            _client: client,
            _base_url: base_url.into(),
        }
    }

    pub fn with_search_base_url(self, _search_base_url: impl Into<String>) -> Self {
        self
    }
}

#[async_trait]
impl SearchProvider for JinaProvider {
    async fn search(&self, _key: &ApiKey, _req: &SearchRequest) -> Result<SearchResponse, Error> {
        unimplemented!("provider adapter stub")
    }
}

#[async_trait]
impl FetchProvider for JinaProvider {
    async fn fetch(&self, _key: &ApiKey, _req: &FetchRequest) -> Result<FetchResponse, Error> {
        unimplemented!("provider adapter stub")
    }
}
