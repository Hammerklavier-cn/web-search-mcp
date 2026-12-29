//! Network smoke test proving the ferritls-only TLS stack works end to end.
//! Run manually: `cargo test --test tls_smoke -- --ignored`

#[tokio::test]
#[ignore = "network smoke test: cargo test --test tls_smoke -- --ignored"]
async fn ferritls_https_works() {
    web_search_mcp::tls::install().unwrap();

    // Same construction the UpstreamClient uses: bundled Mozilla roots only,
    // rustls ClientConfig built on the process-default (ferritls) provider.
    let mut roots = rustls::RootCertStore::empty();
    roots
        .roots
        .extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let tls_config = rustls::ClientConfig::builder()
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
