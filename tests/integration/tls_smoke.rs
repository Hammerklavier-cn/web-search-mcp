//! Network smoke test proving the ferritls-only TLS stack works end to end.
//! Run manually: `cargo test --test integration tls_smoke -- --ignored`

#[tokio::test]
#[ignore = "network smoke test: cargo test --test integration tls_smoke -- --ignored"]
async fn ferritls_https_works() {
    let _ = web_search_mcp::tls::install();

    // Same construction the UpstreamClient uses: bundled Mozilla roots only,
    // rustls ClientConfig built on the installed ferritls provider. We use the
    // explicit builder_with_provider() (the `custom-provider` feature deprecates
    // the implicit builder()) and pull the process-default provider that
    // tls::install() set up.
    let mut roots = rustls::RootCertStore::empty();
    roots
        .roots
        .extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let provider = rustls::crypto::CryptoProvider::get_default()
        .expect("tls::install() must run before building a client")
        .clone();
    let tls_config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("safe default TLS versions")
        .with_root_certificates(roots)
        .with_no_client_auth();
    let client = reqwest::Client::builder()
        .tls_backend_preconfigured(tls_config)
        .build()
        .expect("client builds with ferritls provider");

    let resp = client
        .get("https://example.com")
        .send()
        .await
        .expect("TLS handshake + request");
    assert!(resp.status().is_success(), "status: {}", resp.status());
}
