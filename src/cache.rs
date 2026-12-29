//! Optional short-TTL result cache (moka), isolated per API key.
//!
//! Semantics (agreed with the user):
//! - Server-side switch `enabled`, DEFAULT OFF. When off, all cache ops are no-ops.
//! - Per-request tool parameter `use_cache`: `None` → follow server default
//!   (i.e. cache when enabled); `Some(false)` → bypass read AND write for this
//!   request; `Some(true)` → use cache when enabled. See [`should_use_cache`].
//! - Only successful, NON-EMPTY results are cached (the caller in `tools.rs`
//!   decides; empty results are free upstream and caching them hides fresh content).
//! - Cache keys: (provider name, SHA-256 of API key, SHA-256 of canonical
//!   request params). Raw keys never enter the cache.
//! - TTL semantics: moka `time_to_live` (expire after write).

use std::time::Duration;

use moka::future::Cache as MokaCache;
use sha2::{Digest, Sha256};

use crate::credentials::ApiKey;
use crate::provider::{FetchResponse, ImageSearchResponse, SearchResponse};

#[derive(Debug, Clone)]
pub struct CacheConfig {
    pub enabled: bool,
    pub ttl: Duration,
    pub max_entries: u64,
}

impl Default for CacheConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            ttl: Duration::from_secs(300),
            max_entries: 10_000,
        }
    }
}

/// Cached upstream responses. Clone is required by moka.
#[derive(Debug, Clone)]
pub enum CachedResponse {
    Search(SearchResponse),
    Image(ImageSearchResponse),
    Fetch(FetchResponse),
}

/// (provider, key fingerprint, params fingerprint)
type CacheKey = (&'static str, [u8; 32], [u8; 32]);

#[derive(Clone)]
pub struct Cache {
    inner: Option<MokaCache<CacheKey, CachedResponse>>,
}

impl Cache {
    /// Build the cache. When `cfg.enabled == false`, `inner` is `None` and
    /// every operation is a cheap no-op.
    ///
    /// Implementation notes (M2 cache task): moka builder with
    /// `.max_capacity(cfg.max_entries)` and `.time_to_live(cfg.ttl)`.
    pub fn new(cfg: &CacheConfig) -> Self {
        if !cfg.enabled {
            return Self { inner: None };
        }
        let cache = MokaCache::builder()
            .max_capacity(cfg.max_entries)
            .time_to_live(cfg.ttl)
            .build();
        Self { inner: Some(cache) }
    }

    pub fn enabled(&self) -> bool {
        self.inner.is_some()
    }

    pub async fn get(
        &self,
        provider: &'static str,
        key: &ApiKey,
        params: &[u8; 32],
    ) -> Option<CachedResponse> {
        let cache = self.inner.as_ref()?;
        cache.get(&(provider, key.fingerprint(), *params)).await
    }

    pub async fn insert(
        &self,
        provider: &'static str,
        key: &ApiKey,
        params: &[u8; 32],
        value: CachedResponse,
    ) {
        if let Some(cache) = &self.inner {
            cache
                .insert((provider, key.fingerprint(), *params), value)
                .await;
        }
    }
}

/// Resolve the per-request `use_cache` parameter against the server switch.
pub fn should_use_cache(enabled: bool, use_cache: Option<bool>) -> bool {
    enabled && use_cache.unwrap_or(true)
}

/// SHA-256 over the canonical JSON encoding of the request params.
/// Callers pass the *provider request struct* (serialized with serde_json);
/// field order is deterministic because serde serializes structs in declaration order.
pub fn params_fingerprint(params: &impl serde::Serialize) -> [u8; 32] {
    let bytes = serde_json::to_vec(params).expect("request params must be serializable");
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    hasher.finalize().into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn use_cache_resolution() {
        assert!(!should_use_cache(false, None));
        assert!(!should_use_cache(false, Some(true)));
        assert!(should_use_cache(true, None));
        assert!(should_use_cache(true, Some(true)));
        assert!(!should_use_cache(true, Some(false)));
    }
}
