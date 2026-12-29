# web-search-mcp

High-performance MCP server for web **search & fetch** providers. Providers:
DeepSeek ([Search](https://api-docs.deepseek.com/zh-cn/guides/search/) +
[Fetch](https://api-docs.deepseek.com/zh-cn/guides/fetch/)) and Brave Web Search;
more can be added behind the provider traits.

- **Multi-tenant HTTP**: the provider is selected by URL path, the API key travels
  per request in `Authorization: Bearer <key>` and is converted to whatever the
  upstream expects (Bearer for DeepSeek, `X-Subscription-Token` for Brave). Keys
  are never stored, logged, or cached in raw form.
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

| Route | Auth | Upstream | Tools |
|---|---|---|---|
| `POST /deepseek` | `Authorization: Bearer <DeepSeek key>` | `api.deepseek.com` | `web_search`, `image_search`, `web_fetch` |
| `POST /brave` | `Authorization: Bearer <Brave key>` | `api.search.brave.com` | `web_search` |
| `GET /healthz` | — | liveness probe | — |

Notes:
- `web_search` on `/deepseek` supports `need_content` (page bodies), `ori_question`
  and `localization`; `image_search` supports text-to-image and image-to-image.
- `/brave` exposes `web_search` only (Brave has no public web-fetch endpoint).
  Brave tool params: `country`, `search_lang`, `freshness` (`pd`/`pw`/`pm`/`py` or
  `YYYY-MM-DDtoYYYY-MM-DD`), `safesearch`, `offset` (0-9), `count` (**1-20**).
  Query length limit is 600 characters / 75 words (per official OpenAPI).
  Brave results carry no full page body; `summary` combines `description` with
  `extra_snippets` (`extra_snippets=true` requested upstream) for model reading.
  Retry behavior follows Brave's rate-limit guide: only per-second `RATE_LIMITED`
  (429) is retried (after the first `X-RateLimit-Reset` value); `QUOTA_LIMITED`
  (monthly quota), `CREDIT_EXHAUSTED` (402) etc. are not retried.

## Run

```bash
# HTTP (default): keys come from clients, per request
cargo run --release -- --listen 0.0.0.0:8080 --allowed-host mcp.example.com

# stdio (local client): provider via --provider, key from env
DEEPSEEK_API_KEY=sk-... cargo run --release -- --transport stdio --provider deepseek
BRAVE_API_KEY=BSA... cargo run --release -- --transport stdio --provider brave
```

Key flags / env vars: `--cache-enabled` (`WSM_CACHE_ENABLED`, default off),
`--cache-ttl-secs`, `--search-qps` / `--fetch-qps` (local DeepSeek guards),
`--brave-search-qps` (`WSM_BRAVE_SEARCH_QPS`, local per-key guard, default 20 —
Brave's Search plan capacity is 50 req/s; `X-RateLimit-Limit` reports your plan),
`--request-timeout-secs`, `--max-retries`, `--allowed-host` (`WSM_ALLOWED_HOSTS`),
`DEEPSEEK_BASE_URL` / `BRAVE_BASE_URL` (override for tests/proxies). See `--help`.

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
├── provider/        # vendor adapters behind unified traits (deepseek.rs, brave.rs)
├── upstream.rs      # shared reqwest client (POST/GET) + retry policy
├── tls.rs           # ferritls CryptoProvider installation
├── credentials.rs   # per-request API keys (redacted, zeroized)
├── cache.rs         # optional moka result cache, per-key isolation
├── ratelimit.rs     # per-key token buckets
├── tools.rs         # DeepSeek MCP tool surface (rmcp macros)
├── tools_brave.rs   # Brave MCP tool surface (web_search)
├── server/          # http.rs (/deepseek, /brave), stdio.rs
└── config.rs        # CLI + env configuration
tests/               # wiremock + rmcp-client integration tests
```

## License

AGPL-3.0-only — see [LICENSE](LICENSE).