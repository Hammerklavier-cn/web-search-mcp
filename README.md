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

## Packaging

Self-contained packaging scripts live in `scripts/`. They run without root and
default to writing artifacts into `dist/` (gitignored), overridable with
`-o`/`--output-dir`.

| Target | Script / file | Artifact | Build dependency |
|---|---|---|---|
| Docker image | `scripts/build-docker.sh` (`scripts/Dockerfile`) | `web-search-mcp:<version>` tag | `docker` (uses `buildx` when available) |
| RPM | `scripts/build-rpm.sh` | `web-search-mcp-<ver>-<rel>.<arch>.rpm` | `rpmbuild` (`rpm-build`), Linux |
| DEB | `scripts/build-deb.sh` | `web-search-mcp_<ver>-<rev>_<arch>.deb` | `dpkg-deb`, Linux |
| tar.xz | `scripts/build-tar-xz.sh` | `web-search-mcp-<ver>-linux-<arch>.tar.xz` | GNU `tar` + `xz` (Linux or MSYS2) |

Shared options across `build-rpm.sh`, `build-deb.sh` and `build-tar-xz.sh`
(all support `--help` and `--opt=value`):
- `--binary <path>`: package an already-built Linux ELF binary (skips cargo).
- `--target <triple>` / `--features <list>`: source-build options for
  `cargo build --release --locked` (run from the repo root; non-Linux hosts must
  pass a Linux `--target` or use `--binary`).
- `--version <ver>` (default from `Cargo.toml`), `--arch` (`x86_64`/`amd64` or
  `aarch64`/`arm64`, normalized per format; inferred from `--target` or `x86_64`).

Packaging scripts verify ELF magic and `e_machine` before packaging so a Windows
`.exe` or wrong-arch binary is rejected. Because TLS is pure Rust with embedded
`webpki-roots` CA certificates and all compression codecs are pure Rust, a
`musl` target produces a fully static binary that runs on any Linux distribution:

```bash
rustup target add x86_64-unknown-linux-musl
scripts/build-tar-xz.sh --target x86_64-unknown-linux-musl
scripts/build-deb.sh --target x86_64-unknown-linux-musl   # static binary -> no Depends line
scripts/build-rpm.sh --target x86_64-unknown-linux-musl
scripts/build-docker.sh --tag web-search-mcp:dev
# Direct Dockerfile usage (context must be repo root):
docker build -f scripts/Dockerfile -t web-search-mcp:0.1.0 .
```

Per-format installation notes:

- **Docker** (`scripts/Dockerfile`): multi-stage `rust:1-bookworm` →
  `debian:bookworm-slim`, runs as non-root UID/GID 10001, `ENTRYPOINT` is
  `/usr/local/bin/web-search-mcp`. Defaults to `WSM_LISTEN=0.0.0.0:8080` (so the
  container port is reachable) and `HEALTHCHECK` on `/healthz`. No API keys in
  the image. `docker run --rm -p 8080:8080 web-search-mcp:0.1.0`; for stdio:
  `docker run --rm -i -e DEEPSEEK_API_KEY web-search-mcp:0.1.0 --transport stdio --provider deepseek`.
- **RPM**: installs `/usr/bin/web-search-mcp`, hardened unit
  `/usr/lib/systemd/system/web-search-mcp.service` and `%config(noreplace)`
  `/etc/sysconfig/web-search-mcp`. Fresh installs only run `systemctl daemon-reload`
  (RHEL/Fedora convention — not enabled or started automatically); upgrades
  `try-restart` a running service. Enable explicitly after reviewing config:
  `sudo systemctl enable --now web-search-mcp`.
- **DEB**: installs `/usr/bin/web-search-mcp`, unit
  `/lib/systemd/system/web-search-mcp.service` and `/etc/default/web-search-mcp`
  (a dpkg conffile). Compressed with `xz` (not `zstd`) for compatibility with
  older `dpkg`. On a running systemd, `postinst` enables and starts on fresh
  install and `try-restarts` on upgrade (failures never abort `dpkg`); purge
  cleans enablement state. `sudo apt install ./dist/web-search-mcp_..._amd64.deb`.
- **tar.xz**: single top-level dir containing `bin/web-search-mcp`, `README.md`,
  `LICENSE`, `systemd/web-search-mcp.service`, `config/web-search-mcp.env.example`
  and an `install.sh` helper. Archives are reproducible (`SOURCE_DATE_EPOCH`
  supported; fixed uid/gid 0 and 0755/0644 modes). Inside the extracted folder:
  `sudo ./install.sh` (installs to `/usr/local` + unit in `/etc/systemd/system`),
  `./install.sh --prefix /opt/wsm --destdir /tmp/stage` for staged installs,
  `--no-systemd` for binary+docs only. Rewrites `ExecStart=` to match `--prefix`
  and **never overwrites** an existing `/etc/web-search-mcp/web-search-mcp.env`.
  It writes files only and never calls `systemctl`.

All packaged systemd units run hardened (`DynamicUser=yes`, `NoNewPrivileges`,
`ProtectSystem=strict`, `ProtectHome`, kernel/control-group protections, address
family restriction, empty `CapabilityBoundingSet`, `Restart=on-failure`) with
`ExecStart` free of `--listen`-style CLI flags so `EnvironmentFile` `WSM_*` values
take effect. Config files default to `WSM_LISTEN=127.0.0.1:8080` (loopback only);
to expose remotely set `WSM_LISTEN=0.0.0.0:8080` and `WSM_ALLOWED_HOSTS` for your
hostname, and never put provider API keys in them (HTTP mode takes keys per
request via `Authorization: Bearer`). Binding to ports <1024 requires extra
capabilities or a reverse proxy.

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
scripts/             # Docker / rpm / deb / tar.xz packaging scripts (see Packaging)
```

## License

AGPL-3.0-only — see [LICENSE](LICENSE).