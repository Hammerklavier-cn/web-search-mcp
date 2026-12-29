# web-search-mcp

High-performance MCP server for web **search & fetch** providers. DeepSeek first
([Search](https://api-docs.deepseek.com/zh-cn/guides/search/) +
[Fetch](https://api-docs.deepseek.com/zh-cn/guides/fetch/)), Brave and others later.

- **Multi-tenant HTTP**: the provider is selected by URL path, the API key travels
  per request in `Authorization: Bearer <key>` and is forwarded upstream. Keys are
  never stored, logged, or cached in raw form.
- **Stateless Streamable HTTP** (MCP 2026-07-28, legacy clients compatible) —
  horizontally scalable, plus a **stdio** mode for local clients.
- **Rust + tokio + rmcp**: one pooled HTTP/2 client, retry with backoff only on
  retryable upstream errors, per-key QPS guards, optional short-TTL result cache.
- **Pure-Rust TLS**: rustls with the [ferritls](https://crates.io/crates/ferritls-rustls)
  CryptoProvider (AES-NI/SHA-NI accelerated on x86_64, plus `core::simd` vectorization).
  native-tls/OpenSSL/ring/aws-lc-rs are banned by `deny.toml`.
- **Toolchain note**: ferritls's `simd` feature uses `portable_simd` (normally
  nightly-only), enabled on the stable toolchain via `RUSTC_BOOTSTRAP=1` set
  automatically in `.cargo/config.toml`. `rustls` is built with its
  `custom-provider` feature so ferritls is provably the only crypto provider.
  Plain `cargo build` / `cargo test` / `cargo clippy` pick all this up automatically.

## Endpoints

| Route | Auth | Upstream |
|---|---|---|
| `POST /deepseek` | `Authorization: Bearer <DeepSeek key>` | `api.deepseek.com` |
| `GET /healthz` | — | liveness probe |

Tools on `/deepseek`: `web_search`, `image_search` (text-to-image / image-to-image),
`web_fetch`.

## Run

```bash
# HTTP (default): keys come from clients, per request
cargo run --release -- --listen 0.0.0.0:8080 --allowed-host mcp.example.com

# stdio (local client): key from env
DEEPSEEK_API_KEY=sk-... cargo run --release -- --transport stdio
```

Key flags / env vars: `--cache-enabled` (`WSM_CACHE_ENABLED`, default off),
`--cache-ttl-secs`, `--search-qps` / `--fetch-qps` (local guards),
`--request-timeout-secs`, `--max-retries`, `--allowed-host` (`WSM_ALLOWED_HOSTS`),
`DEEPSEEK_BASE_URL` (override for tests/proxies). See `--help`.

## Development

```bash
cargo test --all-features      # unit + integration (wiremock upstream, rmcp e2e)
cargo clippy --all-targets --all-features -- -D warnings
cargo fmt --all
cargo deny check               # bans / licenses / advisories
```

Integration tests for not-yet-implemented parts are `#[ignore]`d with the task
that owns them; implementers remove the attribute.

## Layout

```
src/
├── provider/        # vendor adapters behind unified traits (deepseek.rs)
├── upstream.rs      # shared reqwest client + retry policy
├── tls.rs           # ferritls CryptoProvider installation
├── credentials.rs   # per-request API keys (redacted, zeroized)
├── cache.rs         # optional moka result cache, per-key isolation
├── ratelimit.rs     # per-key token buckets
├── tools.rs         # MCP tool surface (rmcp macros)
├── server/          # http.rs (axum + stateless streamable HTTP), stdio.rs
└── config.rs        # CLI + env configuration
tests/               # wiremock + rmcp-client integration tests
```

## License

AGPL-3.0-only — see [LICENSE](LICENSE).