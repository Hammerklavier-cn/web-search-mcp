//! Transports: stateless Streamable HTTP (multi-tenant, keys in headers) and
//! stdio (single provider, key from env).

#[cfg(feature = "http")]
pub mod http;
#[cfg(feature = "stdio")]
pub mod stdio;
