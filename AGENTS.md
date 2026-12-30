# AGENTS.md — contributor & AI-agent guide

Guidance for developers and AI coding agents working **on** this repository.
For user-facing usage see [README.md](README.md) and [docs/](docs/):
- [docs/configuration.md](docs/configuration.md) — CLI / env configuration reference
- [docs/providers.md](docs/providers.md) — provider tools, limits, errors and retry rules
- [docs/packaging.md](docs/packaging.md) — Docker / RPM / DEB / tar.xz packaging internals

## Project at a glance

- Name: `web-search-mcp` (Rust binary + library crate). License: `AGPL-3.0-only`.
  `Cargo.toml` currently has `publish = false` (repo intended for crates.io/GitHub
  `Hammerklavier-cn/web-search-mcp` later).
- Rust edition 2024, `rust-version = "1.88"`. Toolchain file pins `stable` with
  `rustfmt` + `clippy`. Verified locally on Rust 1.100 (`x86_64-pc-windows-gnu`)
  and CI on Ubuntu + Windows `stable`.
- Goal: high-performance MCP server for web search & fetch, multi-tenant HTTP
  (API keys supplied by clients per request in HTTP headers, converted to each
  upstream provider's auth format) plus local stdio mode.
- Stack: `rmcp` 3.17 (official MCP Rust SDK), `tokio` 1, `axum` 0.8, `reqwest` 0.13
  (rustls), `moka` 0.12 (async cache), `schemars` 1 + `serde` + `serde_json`
  (`raw_value`), `thiserror` 2, `clap` 4 (`derive`, `env`), `zeroize`, `sha2`,
  `tower` / `tower-http`, `tracing` + `tracing-subscriber`.

## Non-negotiable technical invariants

Do **not** break these without explicit user instruction:

1. **`ferritls-rustls` is the ONLY TLS backend.**
   - `Cargo.toml`:
     - `rustls = { version = "0.23", default-features = false, features = ["std", "tls12", "custom-provider"] }`
     - `ferritls-rustls = { version = "0.10", default-features = false, features = ["tls12", "simd"] }`
     - `ferritls-backend-x86_64 = "0.10"` only under `[target.'cfg(target_arch = "x86_64")'.dependencies]`
     - `reqwest` has `default-features = false` and `rustls-no-provider` (never
       `default-tls` or `rustls-tls` which pulls ring/aws-lc).
     - dev-dependency `rmcp` client features use `reqwest-tls-no-provider` so
       tests don't drag in another TLS backend via reqwest either.
   - `deny.toml` explicitly bans `native-tls`, `openssl`, `openssl-sys`, `ring`,
     `aws-lc-rs`, `aws-lc-sys`. Keep `cargo deny check bans` green after touching
     dependencies.
   - `src/tls.rs` `install()` registers `ferritls_backend_x86_64` AES/SHA backends
     on x86_64 (logs warning and falls back to pure-Rust AEAD/hash if unavailable)
     and installs `ferritls_rustls::default_provider()` as process-default
     rustls `CryptoProvider`.
   - `tls::install()` is **not idempotent**: `install_default()` returns `Err` if
     a provider is already installed. `main()` calls it once before building any
     `AppContext`/`reqwest` client. Tests call `let _ = tls::install();` in shared
     setup helpers so parallel tests in one binary tolerate `AlreadyInstalled`.
   - Trust roots come from `webpki_roots::TLS_SERVER_ROOTS` (embedded roots —
     system CA files are not consulted). Trust store is extended via
     `RootCertStore.roots` directly (`anchor` has no `.der` field). Client config
     uses `ClientConfig::builder_with_provider(...)` (not deprecated `builder()`).
2. **`RUSTC_BOOTSTRAP=1` via `.cargo/config.toml` is required.**
   - ferritls's `simd` feature uses `#![feature(portable_simd)]` (`core::simd`).
   - `.cargo/config.toml` sets `[env] RUSTC_BOOTSTRAP = "1"`, so every `cargo`
     invocation (dev, tests, subagents, CI) builds on stable rustc.
   - ferritls's default features are disabled (default `simd` setup otherwise
     trips stable rustc with E0554 in combinations we don't use). Do not switch
     back to default features or remove `.cargo/config.toml`.
3. **Pure-Rust dependency hygiene & performance focus.**
   - HTTP compression features are `gzip` (pure-Rust `miniz_oxide`) and `brotli`
     (pure-Rust `brotli` crate). `zstd` was deliberately **removed** because it
     pulls `zstd-sys` (compiles C sources via `cc`), requiring a C toolchain and
     complicating cross/musl builds.
   - Avoid over-engineering (e.g. `simd-json` is intentionally not used); keep
     `serde_json` (with `raw_value`). High performance comes from HTTP/2
     connection pooling, a single shared `UpstreamClient`, stateless serving,
     and bounded concurrency.
   - Keep `reqwest` feature set explicit (`rustls-no-provider`, `http2`,
     `charset`, `json`, `brotli`, `gzip`, `query`). Note `system-proxy` is
     currently **not** enabled (`HTTP_PROXY`/`HTTPS_PROXY` ignored by reqwest);
     tests never rely on env proxy settings for upstream requests.
4. **Credential security (`src/credentials.rs`, `src/tools_common.rs`).**
   - `ApiKey` derives `Zeroize` + `ZeroizeOnDrop`; `Debug` and `Display` are
     `[REDACTED]`. Never call `secret()` for anything except constructing the
     upstream auth header; never log it or put it in error messages.
   - Cache keys and rate-limiter buckets use `ApiKey::fingerprint()` (SHA-256),
     never raw keys. Never log request bodies (image base64 up to 32 MiB).
5. **Stateless Streamable HTTP (`src/server/http.rs`).**
   - `StreamableHttpServerConfig` uses `.with_legacy_session_mode(false)` and
     `.with_json_response(true)` (`LocalSessionManager` passed as required
     placeholder; no server-side session state is kept).
   - `/deepseek` max body 48 MiB (image base64); `/brave` max body 2 MiB.
   - Both MCP routes use `.with_allowed_hosts(allowed_hosts)` where
     `allowed_hosts` = `["localhost", "127.0.0.1", "::1"]` + `cfg.allowed_hosts`.
   - `GET /healthz` is a plain axum route (`200 "ok"`), outside rmcp Host checks.
   - Global layers: `ConcurrencyLimitLayer::new(cfg.max_concurrency)` and
     `TraceLayer::new_for_http()`. Graceful shutdown on `ctrl_c` (`SIGINT`).
6. **Feature independence of shared code (`src/lib.rs`, `src/tools_common.rs`).**
   - Cargo features:
     - `default = ["deepseek", "brave", "http", "stdio"]`
     - `deepseek = []`, `brave = []`
     - `http = ["dep:axum", "dep:tower-http", "rmcp/transport-streamable-http-server"]`
     - `stdio = ["rmcp/transport-io"]`
   - `src/tools.rs` is `#[cfg(feature = "deepseek")]`; `src/tools_brave.rs` is
     `#[cfg(feature = "brave")]`. Shared handler helpers (`resolve_key`,
     `into_tool_result`, `to_structured`) live in feature-independent
     `src/tools_common.rs` (`pub(crate)`) specifically so `--no-default-features
     --features brave,http` compiles without `tools.rs`. Put new cross-provider
     handler helpers there (or in another feature-independent module), never in
     `tools.rs`.

## Architecture and code map

```
src/
├── main.rs            # binary entry: Cli::parse -> tracing to stderr -> tls::install() -> AppContext -> http/stdio
├── lib.rs             # module declarations with feature cfgs
├── config.rs          # clap Cli (flags + env vars) and AppConfig::from_cli
├── context.rs         # AppContext: shared Arc<...> state (config, clients, cache, limiters, provider adapters)
├── tls.rs             # ferritls CryptoProvider + x86_64 AES-NI/SHA-NI backend install
├── credentials.rs     # ApiKey (zeroize on drop, redacted Debug/Display, from_bearer_header, SHA-256 fingerprint)
├── upstream.rs        # UpstreamClient (pooled reqwest::Client; UpstreamClient::new PANICS if tls::install() not called):
│                      #   post_json<B, R>(url: &str, key: &ApiKey, body: &B) -> Authorization: Bearer
│                      #   get_json<R>(url: &str, header_name: HeaderName, header_value: &str, query: &[(String, String)]) -> custom key header
│                      #   shared retry/backoff loop (Retry-After, fallback X-RateLimit-Reset first value = seconds from now)
├── error.rs           # Error enum, from_upstream (parses OpenAI-style `message` and Brave `detail`/`code`),
│                      # is_retryable (408/429/5xx/transport/timeout; Brave RATE_LIMITED vs QUOTA_LIMITED overrides)
├── cache.rs           # moka async cache, CachedResponse, should_use_cache, params_fingerprint
├── ratelimit.rs       # per-key token buckets
├── provider/
│   ├── mod.rs         # unified types (SearchRequest/Result, FetchRequest/Response, ImageSearch*) + capability traits
│   ├── deepseek.rs    # DeepSeek adapter (POST /v1/tools/search and /v1/tools/fetch)
│   └── brave.rs       # Brave adapter (GET /res/v1/web/search, validate_request) — verified against official OpenAPI
├── tools_common.rs    # feature-independent resolve_key / into_tool_result / to_structured
├── tools.rs           # DeepSeek MCP tools (feature `deepseek`): WebSearchArgs, ImageSearchArgs, WebFetchArgs
├── tools_brave.rs     # Brave MCP tools (feature `brave`): BraveSearchArgs
├── server/
│   ├── http.rs        # router(ctx) and serve(ctx): /deepseek, /brave, /healthz
│   └── stdio.rs       # stdio serve(ctx, provider, static_key)
tests/
├── common/mod.rs      # shared test harness (ctx builder with wiremock base URLs, spawn_http_server, mcp_client)
├── *_search.rs / deepseek_fetch.rs / deepseek_image.rs   # provider unit/integration tests against wiremock
├── cache.rs, ratelimit.rs, upstream_retry.rs             # cache/limiter/retry tests
├── e2e_http.rs, e2e_brave.rs, e2e_stdio.rs               # real MCP client (rmcp) end-to-end tests
└── tls_smoke.rs       # #[ignore]d live network smoke test (requires internet access)
scripts/               # build-docker.sh, Dockerfile, Dockerfile.prebuilt, build-rpm.sh,
                       # build-deb.sh, build-tar-xz.sh, build-windows-tar-xz.sh
packaging/             # canonical systemd templates: web-search-mcp.service + web-search-mcp.env
.cargo/config.toml     # sets RUSTC_BOOTSTRAP = "1"
deny.toml              # cargo-deny bans/licenses/advisories/sources policy
.github/workflows/ci.yml  # jobs: fmt, check, clippy, test (ubuntu+windows), packaging smoke
                       # (linux + windows), deny, and release-* jobs (tag v* / workflow_dispatch)
```

### Tool handler pattern (follow for new tools/providers)

All handlers in `tools.rs` / `tools_brave.rs` follow the exact same pipeline:

1. `let key = resolve_key(&self.static_key, &ctx)` — checks
   `ctx.extensions.get::<http::request::Parts>()` for `Authorization: Bearer`
   first, else `static_key` (stdio). Errors go through `into_tool_result`.
2. Map args to unified request struct and call `validate()` locally. `InvalidParam`
   becomes a JSON-RPC protocol error (`ErrorData::invalid_params`, code `-32602`).
3. Acquire local per-key limiter token (`ctx.search_limiter` for DeepSeek
   text/image search, `ctx.fetch_limiter` for fetch, `ctx.brave_search_limiter`
   for Brave search — Brave's limiter is a separate bucket from DeepSeek's).
   Limiting runs **before** cache lookup.
4. `should_use_cache(self.ctx.cache.enabled(), req.use_cache)` → cache `get` by
   `(provider_label, key, params_fingerprint)`. Cache hit returns immediately.
5. Call provider adapter. On `Err(e)` pass to `into_tool_result` (upstream/rate-limit/
   timeout/transport errors become `CallToolResult` with `isError: true` and
   `{"message": ...}` so the model can read them).
6. On success, insert into cache **only when** cache active **and** result non-empty.
7. Return `to_structured(&resp)` (`CallToolResult::structured`, which includes both
   `structuredContent` and JSON text in `content`).

Handler structs (`DeepSeekTools`, `BraveTools`) are cheap `Clone` handles holding
`Arc<AppContext>` + `Option<ApiKey>` + `ToolRouter<Self>`. The stateless HTTP
factory clones/creates a handler per service without losing shared state (cache,
rate limiters, HTTP pool all live in `AppContext`).

### `UpstreamClient` conventions

- Always build `UpstreamClient` after `tls::install()`.
- DeepSeek uses `post_json` (Bearer auth).
- Providers requiring non-Bearer headers (Brave `X-Subscription-Token`) use
  `get_json` with custom key header + query params — convert from the client's
  Bearer token in the adapter, never ask clients for a second header format.
- Error parsing: `Error::from_upstream` understands both DeepSeek
  `{"error":{"message","code",...}}` and Brave
  `{"type":"ErrorResponse","error":{"code","detail","status",...}}` envelopes
  (`message` preferred over `detail`), truncating unknown raw bodies to 512 chars.
- Retry-after precedence: `Retry-After` header (seconds) if present, else first
  comma-separated value of `X-RateLimit-Reset` (seconds from now — Brave semantics).

## Development workflow & quality gates

Run these before declaring a code change complete:

```bash
cargo fmt --all

# Clippy (both all-features and default feature set; CI runs all-features)
cargo clippy --all-targets --all-features -- -D warnings
cargo clippy --all-targets -- -D warnings

# Tests (all unit + wiremock integration + HTTP/stdio e2e tests)
cargo test --all-features

# Feature matrix checks — provider-only and transport-only combinations MUST compile
cargo check --no-default-features --features "deepseek,http"
cargo check --no-default-features --features "brave,http"
cargo check --no-default-features --features "deepseek,stdio"
cargo check --no-default-features --features "brave,stdio"
cargo check --no-default-features --features "deepseek,brave,http,stdio"

# cargo-deny (advisories requires network access to github.com for the RustSec DB)
cargo deny check bans licenses sources
```

Gotchas learned on this repo — don't rediscover them the hard way:

- **`cargo check` rejects `-- -D warnings`** (`error: unexpected argument '-D' found`).
  CI's `check` job uses `RUSTFLAGS: -D warnings` (`RUSTFLAGS="-D warnings" cargo check
  --all-targets --all-features`). `cargo clippy` and `cargo build` do accept
  `-- -D warnings`.
- **Profile key is `opt-level`, not `opt`**: `Cargo.toml` has
  `[profile.test] opt-level = 1` (speeds up crypto/moka/serde tests; note it also
  applies to dependencies compiled in the test profile). Writing `opt = 1` only
  prints a Cargo manifest warning (`unused manifest key`) that rustc's
  `-D warnings` does NOT catch — clippy/CI still pass while doing nothing!
  Release profile uses `lto = "fat"`, `codegen-units = 1`, `strip = "symbols"`.
- **`cargo deny` advisory fetch** requires reaching `github.com` (see network notes
  below for offline environments).
- **Ignored tests**: `tests/tls_smoke.rs` makes a real outbound TLS connection and is
  `#[ignore]`d by default (so offline/CI runs are deterministic). Only run
  `cargo test --test tls_smoke -- --ignored` when internet access to the real
  endpoint is available. Do not leave other tests `#[ignore]`d with stale TODO
  comments — earlier milestone TODO ignores have all been implemented.

### Testing conventions

- Use **`wiremock`** `MockServer` with `.expect(N)` for upstream mocks and assert
  exact paths, methods, auth headers and query params. Local validation tests
  assert **zero** upstream requests via `server.received_requests()` or mock
  expectations.
- End-to-end tests spawn the real axum server on `127.0.0.1:0` (ephemeral port) and
  talk to it with `rmcp`'s real client (`common::mcp_client` for Streamable HTTP
  with optional Bearer header; `tests/e2e_stdio.rs` spawns the compiled binary as
  a child process via `transport-child-process`).
- Test harness helpers call `let _ = web_search_mcp::tls::install();` before
  constructing clients (see `tests/common/mod.rs`).
- Always include `tools_common`-driven error-shape assertions when changing
  handlers: `InvalidParam`/`MissingCredentials` are `Err(ErrorData)` (`-32602`),
  everything else is `Ok(CallToolResult { is_error: Some(true), ... })`.

### Adding a new provider (checklist)

1. Add a Cargo feature `<name> = []` (and include it in `default` only if it should
   be on by default); add route config in `src/server/http.rs` under
   `#[cfg(feature = "<name>")]` and stdio branch in `src/server/stdio.rs` and
   `src/main.rs`.
2. Add `ProviderKind::<Name>` in `src/config.rs` with `--<name>-api-key` (`<NAME>_API_KEY`)
   and `--<name>-base-url` (`<NAME>_BASE_URL`) env-backed CLI fields if needed.
3. Implement adapter in `src/provider/<name>.rs` implementing the capability
   traits from `src/provider/mod.rs`, mapping upstream JSON to unified types.
   Use `UpstreamClient::post_json` / `get_json`. Implement `validate_request` for
   all upstream parameter limits and enforce them locally before HTTP calls.
4. If `Error::from_upstream` / `is_retryable` doesn't understand the provider's
   error envelope or rate-limit codes, extend them carefully (keep keys out of
   messages) and update retry tests (`tests/upstream_retry.rs`).
5. Wire provider clients/fields into `AppContext` (`src/context.rs`) and create
   tools in `src/tools_<name>.rs` (gated on `feature = "<name>"` in `src/lib.rs`,
   importing shared helpers from `tools_common`).
6. Add tests: provider mapping + boundary validation (zero HTTP on invalid
   input), error codes and retry behavior, `e2e_http.rs`/`e2e_<name>.rs` routing
   isolation, and feature-matrix `cargo check` (provider-only build!).
7. Update `README.md` (brief user-facing mention only) and the detailed reference
   docs (`docs/configuration.md`, `docs/providers.md`, `docs/packaging.md` if
   packaging/unit files change — unit env files mention supported env vars).
8. Check `deny.toml` licenses/bans if any new crates are added.

### Packaging notes for maintainers

- Packaging scripts live under `scripts/`; **systemd unit and environment
  templates live in `packaging/`** (`web-search-mcp.service` and
  `web-search-mcp.env`) and are the **single source of truth** — do NOT re-inline
  unit/env heredocs into build scripts. Change shared hardening directives only in
  `packaging/web-search-mcp.service` and env defaults/comments only in
  `packaging/web-search-mcp.env`.
  - The canonical unit must stay directly valid (no `@PLACEHOLDER@` tokens) and
    default to manual `/usr/local` paths.
  - RPM/DEB build scripts render it via `render_unit` (rewriting only `ExecStart=`
    and `EnvironmentFile=` with `awk` + `ENVIRON`) and ship the canonical env file
    verbatim; tar.xz copies both verbatim. If you change the directive lines the
    scripts expect (`^ExecStart=`, `^EnvironmentFile=` — each must appear exactly
    once as a non-comment line), update `render_unit` and its sanity checks too.
- Packaging script conventions: default output dir `dist/` (gitignored);
  `umask 022`; check static input files and build tools **before** invoking
  `cargo build`; exit codes `0` success, `1` runtime/build failure, `2` CLI usage
  error; LF line endings; ELF magic + `e_machine` check before packaging (Windows
  `.exe` and wrong-arch binaries are rejected, and on Windows hosts source builds
  without a Linux `--target` refuse to run).
- Keep executable bit (`chmod +x`) on shell scripts in git — on Windows
  (`core.fileMode=false`), after staging run `git update-index --chmod=+x
  scripts/<script>.sh` so git records mode `100755`.
- `scripts/build-tar-xz.sh` also accepts optional `--variant <label>` (appended to
  `TOP_NAME` and filename; omitted = unchanged default name) used by CI to label
  musl/gnu and microarch flavours.
- `scripts/build-windows-tar-xz.sh` packages Windows PE AMD64 `.exe` archives
  (plain `.tar.xz` with `web-search-mcp.exe`, `README.md`, `LICENSE` — **no**
  systemd unit or `install.sh`). Validates `MZ` + `PE\0\0` + `Machine=0x8664` via
  POSIX `od`; same exit-code (`0/1/2`) and reproducible GNU tar conventions.
- `scripts/Dockerfile.prebuilt` packages prebuilt static musl binaries from
  `linux/${TARGETARCH}/web-search-mcp` in its build context (runtime stage matches
  `scripts/Dockerfile`). Local `scripts/Dockerfile` source builds are unchanged.
- CI has a `packaging smoke (linux)` job (`ubuntu-latest`) that runs real `dpkg-deb`,
  `rpmbuild` and `tar` builds using `/usr/bin/true` copied as an ELF fixture (no
  Rust compile) and `systemd-analyze verify --root=...` with stub target files on
  the canonical and packaged units. A `packaging smoke (windows)` job
  (`packaging-windows`, `windows-latest` + `msys2/setup-msys2` UCRT64) runs the same
  script checks and builds a Windows `.tar.xz` from `C:/Windows/System32/hostname.exe`
  as a PE fixture. Run the Linux job's exact shell block locally (in WSL `/tmp`,
  with `dpkg-deb` and a non-root `rpmbuild` wrapper) after changing packaging
  scripts or `packaging/` files, and keep `docs/packaging.md` in sync.
- **Release jobs in `ci.yml`** (`release-prep`, `release-linux`, `release-windows`,
  `release-publish`, `release-docker`) trigger on tags `v*` or manual
  `workflow_dispatch` (`tag`, `draft` inputs) and only after all CI jobs pass.
  - Tag version must match `Cargo.toml` version (`clap` prints `CARGO_PKG_VERSION`).
  - Linux matrix: `ubuntu-22.04` (amd64) and `ubuntu-22.04-arm` (arm64) on `*-gnu`
    and `*-musl` targets; amd64 has baseline + `x86-64-v3` + `x86-64-v4`
    (`-C target-cpu=...`). Musl uses **rustc's self-contained musl** (default
    `cc` linker driver, **no** `musl-gcc` override, **no** `-C link-arg=-static`)
    and asserts no ELF `INTERP` and no `DT_NEEDED`. Never combine system
    `musl-gcc` + `-C link-arg=-static`: `musl-gcc.specs` picks dynamic `Scrt1.o`
    instead of `rcrt1.o` under `-static`, producing an `EXEC` that segfaults on
    startup (exit 139). Variant distinctiveness in deb/rpm metadata comes from
    `--revision "1+<pkg_rel>"` (`+`/`.` separators, no `-`/`_`) and
    `--release "1.<pkg_rel>"` — keep inside each script's regex.
  - Windows matrix: `windows-latest` + `msys2/setup-msys2` (`msystem: UCRT64`,
    `path-type: inherit`, `mingw-w64-ucrt-x86_64-gcc`) and
    `CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER="$(cygpath -m "$(command -v gcc.exe)")"`
    for `x86_64-pc-windows-gnu` (UCRT-linked, no MinGW DLLs). `setup-msys2`
    defaults to `release: true` (fresh install in a temp dir, **not** `C:\msys64`),
    so never hardcode `C:/msys64/...` in `msys2 {0}` steps. Cargo from rustup
    needs `$HOME/.cargo/bin` on `PATH` inside that shell.
  - Never execute `x86-64-v4` binaries on CI runners without checking CPU flags
    (`avx512f`/`bw`/`dq`/`vl` on Linux; Windows v3/v4 only checked, not executed).
  - Docker publish targets GHCR (`ghcr.io/<owner-lowercased>/web-search-mcp`)
    multi-arch `linux/amd64,linux/arm64` from **baseline musl** binaries via
    `scripts/Dockerfile.prebuilt` and `GITHUB_TOKEN` (`packages: write`).
  - **Node 20 was removed from GitHub runners (Sept 2026)**: new/modified steps
    must use Node 24 action majors (`actions/checkout@v5`,
    `actions/upload-artifact@v7`, `actions/download-artifact@v7`,
    `softprops/action-gh-release@v3`, `docker/*-action` v4/v6/v7 Node 24 majors).
    Check `runs.using` in upstream `action.yml` before bumping action versions.

## Local development machine quirks (this Windows environment)

These apply when running in the current developer's environment (MSYS2 bash on
Windows with WSL2):

- **Shell / paths**:
  - Host Rust target is `x86_64-pc-windows-gnu` — plain `cargo build` produces
    `web-search-mcp.exe` (Windows PE), not a Linux ELF.
  - `python` is **native Windows Python**: pass Windows paths (`C:/...`), not MSYS
    `/c/...` paths, to `open()`. `python3` command may not exist (`python` does).
  - Temporary scratch files should go in `C:\msys64\tmp\opencode\` (MSYS
    `/c/msys64/tmp/opencode/`), not left inside the repo. Clean them up when done.
- **Network / proxy**:
  - `crates.io` and `static.crates.io` are directly reachable.
  - `github.com` and Brave domains (`*.search.brave.com`) are **not directly
    reachable** without a proxy. Local proxy at **`http://127.0.0.1:10808`**
    works (both HTTP proxy mode and `socks5h://127.0.0.1:10808`).
  - To fetch RustSec advisories: `HTTPS_PROXY=http://127.0.0.1:10808 HTTP_PROXY=http://127.0.0.1:10808 cargo deny check advisories`.
  - To query Brave docs: `curl -sL -x http://127.0.0.1:10808 https://api-dashboard.search.brave.com/openapi.json`
    (old `/app/documentation/...` URLs 308-redirect; Svelte pages embed content in
    script data blocks).
- **WSL Debian 13** (`wsl.exe -d Debian`):
  - Available tools: `dpkg-deb` (1.22, supports `--root-owner-group`), `tar`, `xz`,
    `readelf`, `od`, `stat`, `sha256sum`, `deb-systemd-helper`, `deb-systemd-invoke`,
    `apt-get`/`apt-cache` (apt lists populated).
  - **Missing**: `python3`, `file`, `cargo`, `docker`, `rpmbuild` (system-wide),
    `lintian`, `sudo` passwordless (sudo asks for a password — **never use sudo
    or `apt-get install` in WSL**).
  - Calling WSL from MSYS2 bash reliably:
    - Must prefix `MSYS2_ARG_CONV_EXCL='*'` (otherwise `/mnt/c/...` is rewritten
      to `C:/msys64/mnt/c/...`).
    - Do **not** pass complex single-quoted `bash -c '...'` strings to `wsl.exe`
      (Windows `CreateProcess` command-line parsing ignores single quotes).
      Write a `.sh` file and run:
      `MSYS2_ARG_CONV_EXCL='*' wsl.exe -d Debian bash /mnt/c/msys64/tmp/opencode/<script>.sh`
      Pipe through `tr -d '\r'` to strip CR characters in output.
  - `/mnt/c` is drvfs: file permissions appear as `0777` and `chmod` is a no-op.
    Always do package staging, extraction and permission assertions in WSL's
    native `/tmp` filesystem (`mktemp -d`), and only copy final artifacts out.
  - Testing `deb-systemd-helper` maintainer scripts without touching WSL's real
    system: set `DPKG_ROOT=<temp-root>` **and**
    `DPKG_MAINTSCRIPT_PACKAGE=web-search-mcp` (without the latter, the helper exits
    with `"was not called from dpkg"`). Never run `dpkg -i` on WSL.
  - Getting a **real `rpmbuild` 4.20.1** without root (verified working): inside a
    temp dir in WSL `/tmp`, run `apt-get download` (no root needed) for:
    `rpm librpm10 librpmio10 librpmbuild10 librpmsign10 rpm-common libmagic1t64 libmagic-mgc libdw1t64 libelf1t64 liblua5.3-0 librpm-sequoia-1`,
    unpack all `.deb`s into `$T/root` with `dpkg-deb -x`, then run `rpmbuild` with
    `LD_LIBRARY_PATH` pointing to all `*.so` dirs under `$T/root/usr/lib`,
    `RPM_CONFIGDIR=$T/root/usr/lib/rpm`, `MAGIC=$T/root/usr/share/misc/magic.mgc`,
    and `$T/root/usr/bin` on `PATH`. `elfdeps` then generates real `libc.so.6`
    `Requires` entries. Always clean up `$T` afterwards.
- **Tool availability on Windows host**: `docker`, `rpmbuild`, `dpkg-deb`,
  `shellcheck` are not installed on the Windows host PATH itself; GNU `tar` and
  `xz` are available in MSYS2.
