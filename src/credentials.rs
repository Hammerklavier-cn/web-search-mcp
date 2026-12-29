//! Per-request API credentials.
//!
//! Security contract:
//! - Keys exist only for the lifetime of a request; they are never persisted.
//! - `Debug`/`Display` are redacted; never log `secret()`.
//! - Cache keys and rate-limiter buckets use [`ApiKey::fingerprint`] (SHA-256),
//!   never the raw key.

use std::fmt;

use sha2::{Digest, Sha256};
use zeroize::{Zeroize, ZeroizeOnDrop};

/// A provider API key, redacted in all formatting and zeroized on drop.
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct ApiKey(String);

impl ApiKey {
    pub fn new(raw: impl Into<String>) -> Self {
        Self(raw.into())
    }

    /// The raw secret. Use ONLY to build the upstream `Authorization` header.
    pub fn secret(&self) -> &str {
        &self.0
    }

    /// SHA-256 fingerprint; safe for logs, cache keys and rate-limiter buckets.
    pub fn fingerprint(&self) -> [u8; 32] {
        let mut hasher = Sha256::new();
        hasher.update(self.0.as_bytes());
        hasher.finalize().into()
    }

    /// Parse an `Authorization: Bearer <key>` header value.
    /// Returns `None` when the scheme is not `Bearer` (case-insensitive) or the
    /// token is empty/whitespace.
    pub fn from_bearer_header(value: &str) -> Option<Self> {
        let (scheme, token) = value.split_once(' ')?;
        if !scheme.eq_ignore_ascii_case("bearer") {
            return None;
        }
        let token = token.trim();
        if token.is_empty() {
            return None;
        }
        Some(Self::new(token))
    }
}

impl fmt::Debug for ApiKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ApiKey([REDACTED])")
    }
}

impl fmt::Display for ApiKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[REDACTED]")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bearer_parsing() {
        assert_eq!(
            ApiKey::from_bearer_header("Bearer sk-123")
                .unwrap()
                .secret(),
            "sk-123"
        );
        assert_eq!(
            ApiKey::from_bearer_header("bearer sk-123")
                .unwrap()
                .secret(),
            "sk-123"
        );
        assert!(ApiKey::from_bearer_header("Basic sk-123").is_none());
        assert!(ApiKey::from_bearer_header("Bearer   ").is_none());
        assert!(ApiKey::from_bearer_header("sk-123").is_none());
    }

    #[test]
    fn redacted_formatting() {
        let key = ApiKey::new("sk-super-secret");
        assert_eq!(format!("{key:?}"), "ApiKey([REDACTED])");
        assert_eq!(format!("{key}"), "[REDACTED]");
    }

    #[test]
    fn fingerprint_is_stable_and_key_dependent() {
        let a = ApiKey::new("a").fingerprint();
        assert_eq!(a, ApiKey::new("a").fingerprint());
        assert_ne!(a, ApiKey::new("b").fingerprint());
    }
}
