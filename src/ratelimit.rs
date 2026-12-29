//! Per-key token-bucket rate limiting (approximation of account-level QPS).
//!
//! DeepSeek limits are per ACCOUNT (Search 100 QPS shared by text+image,
//! Fetch 25 QPS + per-domain limits), independent of which key is used.
//! Per-key buckets are therefore a best-effort guard, not an exact quota.
//!
//! Contract:
//! - [`RateLimiter::acquire`] waits for a token up to `max_wait`; if the wait
//!   would exceed `max_wait`, return `Error::RateLimited` immediately.
//! - Buckets are keyed by API-key fingerprint and evicted when idle (moka).

use std::sync::Arc;
use std::time::{Duration, Instant};

use moka::future::Cache;
use tokio::sync::Mutex;

use crate::credentials::ApiKey;
use crate::error::Error;

#[derive(Debug)]
struct TokenBucket {
    tokens: f64,
    capacity: f64,
    refill_per_sec: f64,
    last_refill: Instant,
}

/// Token bucket limiter shared across requests; cloneable handle.
#[derive(Clone)]
pub struct RateLimiter {
    buckets: Cache<[u8; 32], Arc<Mutex<TokenBucket>>>,
    qps: u32,
    burst: u32,
    max_wait: Duration,
}

impl RateLimiter {
    /// `qps`: sustained refill rate; `burst`: bucket capacity (>= qps is typical).
    pub fn new(qps: u32, burst: u32) -> Self {
        Self {
            buckets: Cache::builder()
                .max_capacity(100_000)
                .time_to_idle(Duration::from_secs(600))
                .build(),
            qps,
            burst,
            max_wait: Duration::from_secs(2),
        }
    }

    /// Override the maximum time `acquire` may wait before rejecting.
    pub fn with_max_wait(mut self, max_wait: Duration) -> Self {
        self.max_wait = max_wait;
        self
    }

    /// Acquire one token for this key, waiting if needed.
    ///
    /// Implementation notes (M2 task):
    /// - Get-or-create the bucket for `key.fingerprint()` (full bucket on create).
    /// - Lock the bucket, refill from elapsed time (`tokens += elapsed * qps`,
    ///   clamp to capacity), then:
    ///   - tokens >= 1 → consume, return Ok.
    ///   - else compute wait = (1 - tokens) / qps; if wait > max_wait →
    ///     `Error::RateLimited`; else release the lock, sleep(wait), retry
    ///     (loop; re-check under lock to stay fair under concurrency).
    ///
    /// If `qps == 0` the limiter applies no limit (tokens are never refilled
    /// anyway, but a zero refill rate would make the wait calculation
    /// unrepresentable, so requests are allowed immediately).
    pub async fn acquire(&self, key: &ApiKey) -> Result<(), Error> {
        if self.qps == 0 {
            return Ok(());
        }
        // A zero-capacity bucket can never grant a token; reject instead of
        // looping forever on sleep/refill.
        if self.burst == 0 {
            return Err(Error::RateLimited);
        }
        let fingerprint = key.fingerprint();
        loop {
            let burst = self.burst as f64;
            let qps = self.qps as f64;
            let bucket = self
                .buckets
                .get_with(fingerprint, async move {
                    Arc::new(Mutex::new(TokenBucket {
                        tokens: burst,
                        capacity: burst,
                        refill_per_sec: qps,
                        last_refill: Instant::now(),
                    }))
                })
                .await;
            let mut b = bucket.lock().await;
            let now = Instant::now();
            b.tokens = (b.tokens
                + now.duration_since(b.last_refill).as_secs_f64() * b.refill_per_sec)
                .min(b.capacity);
            b.last_refill = now;
            if b.tokens >= 1.0 {
                b.tokens -= 1.0;
                return Ok(());
            }
            let wait = Duration::from_secs_f64((1.0 - b.tokens) / b.refill_per_sec);
            if wait > self.max_wait {
                return Err(Error::RateLimited);
            }
            drop(b); // release the lock BEFORE sleeping
            tokio::time::sleep(wait).await;
        }
    }
}
