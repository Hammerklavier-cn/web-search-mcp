//! TLS backend installation: ferritls as the ONE rustls CryptoProvider.
//!
//! Call [`install`] exactly once, at the very start of `main`, BEFORE any
//! reqwest client (or other TLS user) is constructed. reqwest reads the
//! process-default provider at client-build time.
//!
//! On x86_64 we additionally register the `ferritls-backend-x86_64` hardware
//! backends (AES-NI / SHA-NI) for throughput; other architectures use the pure
//! Rust core. Registration failures (unsupported CPU, self-test failure) are
//! logged and tolerated — never fail startup because of the accelerator.
//!
//! See `deny.toml`: native-tls/openssl/ring/aws-lc-rs are banned from the
//! dependency graph.

/// Install ferritls as the process-default rustls CryptoProvider.
///
/// Returns `Err` only if another provider was already installed (call twice).
pub fn install() -> Result<(), String> {
    #[cfg(target_arch = "x86_64")]
    {
        if let Err(e) = ferritls_backend_x86_64::install() {
            tracing::warn!("AES-NI backend unavailable ({e:?}); using pure-Rust AEAD");
        }
        if let Err(e) = ferritls_backend_x86_64::install_hash() {
            tracing::warn!("SHA-NI backend unavailable ({e:?}); using pure-Rust hashing");
        }
    }
    ferritls_rustls::default_provider()
        .install_default()
        .map_err(|_| "another rustls CryptoProvider is already installed".to_string())
}
