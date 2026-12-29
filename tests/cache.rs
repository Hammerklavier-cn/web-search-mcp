//! Result cache semantics (M2 cache task).
//! Remove the `#[ignore]` attributes when `Cache` is implemented.

mod common;

use std::time::Duration;

use web_search_mcp::cache::{params_fingerprint, Cache, CacheConfig, CachedResponse};
use web_search_mcp::credentials::ApiKey;
use web_search_mcp::provider::SearchResponse;

fn enabled_cache() -> Cache {
    Cache::new(&CacheConfig {
        enabled: true,
        ttl: Duration::from_secs(60),
        max_entries: 100,
    })
}

fn sample() -> CachedResponse {
    CachedResponse::Search(
        serde_json::from_value::<SearchResponse>(common::sample_search_response()).unwrap(),
    )
}

#[tokio::test]
#[ignore = "M2 cache task: Cache"]
async fn disabled_by_default_is_noop() {
    let cache = Cache::new(&CacheConfig::default());
    assert!(!cache.enabled());
    let key = ApiKey::new("k");
    let fp = params_fingerprint(&serde_json::json!({"query": "x"}));
    cache.insert("deepseek", &key, &fp, sample()).await;
    assert!(cache.get("deepseek", &key, &fp).await.is_none());
}

#[tokio::test]
#[ignore = "M2 cache task: Cache"]
async fn roundtrip_when_enabled() {
    let cache = enabled_cache();
    assert!(cache.enabled());
    let key = ApiKey::new("k");
    let fp = params_fingerprint(&serde_json::json!({"query": "x"}));
    cache.insert("deepseek", &key, &fp, sample()).await;
    let hit = cache.get("deepseek", &key, &fp).await.expect("cache hit");
    match hit {
        CachedResponse::Search(resp) => assert_eq!(resp.results.len(), 1),
        other => panic!("unexpected: {other:?}"),
    }
}

#[tokio::test]
#[ignore = "M2 cache task: Cache"]
async fn isolated_per_key_and_params_and_provider() {
    let cache = enabled_cache();
    let key_a = ApiKey::new("a");
    let key_b = ApiKey::new("b");
    let fp1 = params_fingerprint(&serde_json::json!({"query": "x"}));
    let fp2 = params_fingerprint(&serde_json::json!({"query": "y"}));
    cache.insert("deepseek", &key_a, &fp1, sample()).await;

    assert!(
        cache.get("deepseek", &key_b, &fp1).await.is_none(),
        "other key"
    );
    assert!(
        cache.get("deepseek", &key_a, &fp2).await.is_none(),
        "other params"
    );
    assert!(
        cache.get("brave", &key_a, &fp1).await.is_none(),
        "other provider"
    );
    assert!(cache.get("deepseek", &key_a, &fp1).await.is_some());
}

#[test]
fn fingerprint_is_deterministic() {
    let a = params_fingerprint(&serde_json::json!({"query": "x", "count": 5}));
    let b = params_fingerprint(&serde_json::json!({"query": "x", "count": 5}));
    let c = params_fingerprint(&serde_json::json!({"query": "x", "count": 6}));
    assert_eq!(a, b);
    assert_ne!(a, c);
}
