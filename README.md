# web-search-mcp

## Overview

A high-performance [MCP](https://modelcontextprotocol.io/) server written in Rust
that exposes web **search & fetch** tools backed by upstream search providers.
Supported providers:

- **DeepSeek** ([Search](https://api-docs.deepseek.com/zh-cn/guides/search/) +
  [Fetch](https://api-docs.deepseek.com/zh-cn/guides/fetch/)) — web search, image
  search (text-to-image and image-to-image), and page fetch.
- **Brave Search** — web search (no public fetch endpoint).

Key characteristics:

- **Multi-tenant HTTP**: provider is selected by URL path (`/deepseek`, `/brave`),
  and each client supplies its own provider API key per request via
  `Authorization: Bearer <key>`. The server converts it to whatever the upstream
  expects (`Bearer` for DeepSeek, `X-Subscription-Token` for Brave). Keys are
  never persisted, logged, or used raw as cache keys.
- **Two transports**: stateless **Streamable HTTP** (server-to-server, scalable
  behind a reverse proxy) and **stdio** (local MCP clients, key from environment).
- **Performance & resilience**: pooled HTTP/2 client, retries with backoff only
  on retryable upstream errors, per-key QPS guards, optional short-TTL result
  cache (off by default).
- **Pure-Rust TLS**: `rustls` with the
  [ferritls](https://crates.io/crates/ferritls-rustls) CryptoProvider and embedded
  `webpki-roots` CA certificates; OpenSSL, native-tls, ring and aws-lc are banned.

Deeper reference material:

- [docs/configuration.md](docs/configuration.md) — all CLI flags, environment
  variables, cache/QPS/retry tuning and reverse-proxy notes.
- [docs/providers.md](docs/providers.md) — tool parameters, result fields, limits,
  error codes and retry rules for DeepSeek and Brave.
- [docs/packaging.md](docs/packaging.md) — building and customizing Docker, RPM,
  DEB and tar.xz packages.
- [AGENTS.md](AGENTS.md) — architecture, invariants and development/testing guide.

License: **AGPL-3.0-only** (see [LICENSE](LICENSE)).

## Installation

This repository does not publish prebuilt binaries to crates.io; install from a
package you build with the scripts in `scripts/` (or build the binary directly —
see [Building from source](#building-from-source)).

### Linux packages (`.rpm`, `.deb`, `.tar.xz`)

Build a package on a Linux machine (or pass `--binary` pointing to a Linux ELF
binary built elsewhere), then install it:

```bash
# Build (writes into ./dist/)
scripts/build-rpm.sh            # or scripts/build-deb.sh / scripts/build-tar-xz.sh

# Install
sudo dnf install ./dist/web-search-mcp-*.rpm       # Fedora / RHEL / Rocky / Alma
sudo apt install ./dist/web-search-mcp_*_amd64.deb # Debian / Ubuntu
```

Packages install `web-search-mcp` with a hardened systemd service and an env file
(`/etc/sysconfig/web-search-mcp` for RPM, `/etc/default/web-search-mcp` for DEB).
Default listen address is `127.0.0.1:8080` (loopback only).

For the `.tar.xz` archive (or manual installs to `/usr/local` or another prefix):

```bash
tar -xJf dist/web-search-mcp-0.1.0-linux-x86_64.tar.xz
cd web-search-mcp-0.1.0-linux-x86_64

sudo ./install.sh                     # installs to /usr/local + systemd unit
# or install only the binary and docs (no systemd files):
sudo ./install.sh --no-systemd
# or just copy/run bin/web-search-mcp directly from anywhere.
```

For a fully manual setup you can also grab the ready-to-use unit directly from
[`packaging/web-search-mcp.service`](packaging/web-search-mcp.service) (defaults to
`/usr/local/bin/web-search-mcp` and `/etc/web-search-mcp/web-search-mcp.env`).

### Docker

Build the image locally with the helper script (context is the repo root):

```bash
./scripts/build-docker.sh --tag web-search-mcp:0.1.0
# equivalent to: docker build -f scripts/Dockerfile -t web-search-mcp:0.1.0 .
```

Run it (image defaults to HTTP on `0.0.0.0:8080`, non-root user, `/healthz` healthcheck):

```bash
docker run --rm -p 8080:8080 web-search-mcp:0.1.0
```

### From source

On Linux, macOS or Windows with a Rust toolchain installed:

```bash
cargo install --path . --locked
```

This places `web-search-mcp` in your Cargo bin directory (`~/.cargo/bin`).

## Usage

### Running the server

**HTTP mode (default)** — multi-tenant; clients send keys per request:

```bash
web-search-mcp --listen 0.0.0.0:8080
# or via environment:
WSM_LISTEN=0.0.0.0:8080 WSM_ALLOWED_HOSTS=mcp.example.com web-search-mcp
```

**stdio mode** — single provider selected by `--provider`, key from env:

```bash
DEEPSEEK_API_KEY=sk-... web-search-mcp --transport stdio --provider deepseek
BRAVE_API_KEY=BSA...    web-search-mcp --transport stdio --provider brave
```

Common runtime flags (full table in [docs/configuration.md](docs/configuration.md)):

- `--listen <addr>` (`WSM_LISTEN`): HTTP listen address (default `127.0.0.1:8080`).
- `--allowed-host <host1,host2>` (`WSM_ALLOWED_HOSTS`): extra `Host` header values
  allowed on MCP endpoints (loopback always allowed). Set this when accessing the
  server via a public domain name.
- `--cache-enabled` (`WSM_CACHE_ENABLED=true`): turn on the server-side result
  cache (off by default). On the CLI `--cache-enabled` is a boolean switch — pass
  it without a value.
- Logs go to **stderr** (safe for stdio mode); set `RUST_LOG=debug` to change level.

### HTTP endpoints and authentication

| Route | `Authorization` header | Tools exposed |
|---|---|---|
| `POST /deepseek` | `Bearer <DeepSeek API key>` | `web_search`, `image_search`, `web_fetch` |
| `POST /brave` | `Bearer <Brave API key>` | `web_search` |
| `GET /healthz` | none required | Liveness probe, returns `200 ok` |

In HTTP mode a missing or malformed `Authorization` header is rejected as an MCP
invalid-params error without calling the upstream provider. Only terminate TLS
at a trusted reverse proxy in production: clients' provider keys arrive in the
`Authorization` header on every request.

### Configuring MCP clients

For a Streamable HTTP client (keys travel with each request):

```json
{
  "mcpServers": {
    "deepseek-search": {
      "type": "http",
      "url": "http://127.0.0.1:8080/deepseek",
      "headers": { "Authorization": "Bearer sk-your-deepseek-key" }
    },
    "brave-search": {
      "type": "http",
      "url": "http://127.0.0.1:8080/brave",
      "headers": { "Authorization": "Bearer BSA-your-brave-key" }
    }
  }
}
```

For a local stdio client:

```json
{
  "mcpServers": {
    "deepseek-search": {
      "command": "web-search-mcp",
      "args": ["--transport", "stdio", "--provider", "deepseek"],
      "env": { "DEEPSEEK_API_KEY": "sk-your-deepseek-key" }
    }
  }
}
```

### Quick check with curl

`web-search-mcp` replies to MCP HTTP POSTs with plain JSON (`application/json`).
This example lists Brave tools without calling Brave upstream:

```bash
curl -s http://127.0.0.1:8080/healthz

curl -s -X POST http://127.0.0.1:8080/brave \
  -H "Authorization: Bearer $BRAVE_API_KEY" \
  -H "Content-Type: application/json" \
  -H "Accept: application/json, text/event-stream" \
  -d '{"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}'
```

To call a tool, use MCP `tools/call` with `params.name` and `params.arguments`
(for example `{"name":"web_search","arguments":{"query":"rust http2","count":5}}`).
Full tool parameters, result fields and limits are documented in
[docs/providers.md](docs/providers.md). Note that `/brave` only provides
`web_search` and its results do not contain full page bodies (`content` is empty).

### Cache per request

When the server has caching enabled (`--cache-enabled`), every tool accepts an
optional `use_cache` boolean argument: omitted/`true` reads from and writes to the
cache (only non-empty successful results are cached), while `use_cache: false`
forces a fresh upstream call. Cache entries are isolated per provider and per API
key.

## Building from source

Requirements:

- Stable Rust via `rustup` (MSRV `1.88`; CI uses `stable`).
- ferritls's `simd` feature uses `core::simd` (`portable_simd`), enabled on stable
  with `RUSTC_BOOTSTRAP=1`. This is already set in `.cargo/config.toml`, so plain
  `cargo` commands pick it up automatically — nothing extra to run.
- No C libraries or OpenSSL development headers are needed.

Build a release binary:

```bash
cargo build --release --locked
# Binary at target/release/web-search-mcp (or web-search-mcp.exe on Windows)
./target/release/web-search-mcp --help
```

Default features are `deepseek`, `brave`, `http` and `stdio`. To build a smaller
feature subset, e.g. only Brave over HTTP:

```bash
cargo build --release --no-default-features --features "brave,http"
```

To produce packages, run the scripts in `scripts/` (on Linux, or pass `--binary`
for prebuilt Linux binaries). See [docs/packaging.md](docs/packaging.md) and each
script's `--help` for details. Developer workflows (tests, clippy, feature matrix,
cargo-deny and contribution conventions) live in [AGENTS.md](AGENTS.md).
