//! Per-key token bucket limiter (M2 ratelimit task).
//! Remove the `#[ignore]` attributes when `RateLimiter::acquire` is implemented.

use std::time::{Duration, Instant};

use web_search_mcp::credentials::ApiKey;
use web_search_mcp::error::Error;
use web_search_mcp::ratelimit::RateLimiter;

#[tokio::test]
#[ignore = "M2 ratelimit task: acquire"]
async fn burst_is_immediate_then_refills() {
    let limiter = RateLimiter::new(10, 2); // 10 qps, burst 2
    let key = ApiKey::new("k");
    let start = Instant::now();
    limiter.acquire(&key).await.unwrap();
    limiter.acquire(&key).await.unwrap();
    assert!(
        start.elapsed() < Duration::from_millis(50),
        "burst must be immediate"
    );

    let start = Instant::now();
    limiter.acquire(&key).await.unwrap(); // must wait ~100ms for a refill
    assert!(
        start.elapsed() >= Duration::from_millis(80),
        "third token must wait for refill"
    );
}

#[tokio::test]
#[ignore = "M2 ratelimit task: acquire"]
async fn rejects_when_wait_exceeds_max_wait() {
    let limiter = RateLimiter::new(1, 1).with_max_wait(Duration::from_millis(50));
    let key = ApiKey::new("k");
    limiter.acquire(&key).await.unwrap();
    let err = limiter.acquire(&key).await.unwrap_err();
    assert!(matches!(err, Error::RateLimited), "unexpected: {err:?}");
}

#[tokio::test]
#[ignore = "M2 ratelimit task: acquire"]
async fn buckets_are_per_key() {
    let limiter = RateLimiter::new(1, 1).with_max_wait(Duration::from_millis(50));
    limiter.acquire(&ApiKey::new("a")).await.unwrap();
    // A different key has its own full bucket.
    limiter.acquire(&ApiKey::new("b")).await.unwrap();
}
