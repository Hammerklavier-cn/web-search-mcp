# web-search-mcp

## Overview

A high-performance [MCP](https://modelcontextprotocol.io/) server written in Rust
that exposes web **search & fetch** tools backed by upstream search providers.
The server supports **17 providers**, each gated by a Cargo feature of the same
name (`deepseek` … `ollama`), routed at `POST /<provider>` in HTTP mode and
selected with `--provider <id>` in stdio mode:

| # | Provider | HTTP route / stdio `--provider` | Tools exposed | Upstream auth (MCP client always sends `Authorization: Bearer <key>` if keyed) | Highlights |
|---:|---|---|---|---|---|
| 1 | DeepSeek | `/deepseek` / `deepseek` | `web_search`, `image_search`, `web_fetch` | `Bearer` (`DEEPSEEK_API_KEY`) | Web search, text-to-image & image-to-image search, page fetch, with relevance (`rerank_score`) and domain authority scores. |
| 2 | Brave Search | `/brave` / `brave` | `web_search` | `X-Subscription-Token` | Independent web index; extra snippets merged into `summary`. No standalone free plan since Feb 2026 (plans include $5/mo credit, credit card required). |
| 3 | Tavily | `/tavily` / `tavily` | `web_search`, `web_fetch` | `Bearer` or **Keyless** (`X-Tavily-Access-Mode: keyless`) | Search + Extract for LLMs. **Works without an API key** (Keyless mode, per-IP upstream limits); free Researcher plan also offers 1,000 credits/mo with no credit card. |
| 4 | Kagi | `/kagi` / `kagi` | `web_search`, `web_fetch` | `Bearer` | Kagi high-quality search and page extraction (Search API + Extract API); paid account API key required. |
| 5 | Firecrawl | `/firecrawl` / `firecrawl` | `web_search`, `web_fetch` | `Bearer` or **Keyless** (no auth header) | Search and page-to-Markdown scrape. **Works without an API key** via official v2 Keyless endpoints (per-IP daily caps); free API key grant available. |
| 6 | Exa | `/exa` / `exa` | `web_search`, `web_fetch` | `x-api-key` | Semantic / neural search and page content extraction (client `Bearer` converted to `x-api-key`). Free Starter allowance on signup (amount per Exa console). |
| 7 | Bocha (博查) | `/bocha` / `bocha` | `web_search` | `Bearer` | Bocha AI web search with long summaries (`summary` field). |
| 8 | Zhipu (智谱) | `/zhipu` / `zhipu` | `web_search` | `Bearer` | Zhipu AI web search (`open.bigmodel.cn` `web_search` endpoint). |
| 9 | Serper.dev | `/serper` / `serper` | `web_search`, `image_search` | `X-API-KEY` | Google web search and text-to-image search (`image_search` takes text only, no reverse-image search or page fetch). One-time signup grant of 2,500 queries (not monthly). |
| 10 | You.com | `/youcom` / `youcom` | `web_search` | `X-API-Key` | You.com Search API (`ydc-index.io`, GET request converted from `Bearer`). For You.com's keyless 100 queries/day tier, see official remote MCP below. |
| 11 | Linkup | `/linkup` / `linkup` | `web_search`, `web_fetch` | `Bearer` | Search with `depth` (`flash`/`fast`/`standard`/`deep`) and long extracted passages; `web_fetch` returns full-page Markdown (`title` empty because upstream omits it). |
| 12 | Jina Reader / Search | `/jina` / `jina` | `web_search`, `web_fetch` | `Bearer` | Jina Search (`s.jina.ai`) and Jina Reader (`r.jina.ai`) Markdown page fetch; separate `JINA_SEARCH_BASE_URL` / `JINA_BASE_URL` overrides. |
| 13 | SearXNG | `/searxng` / `searxng` | `web_search` | Optional `Bearer` or **no key** | Self-hosted metasearch pointed at your own `SEARXNG_BASE_URL` (JSON format enabled); no API key needed for an open instance, optional token for protected instances. |
| 14 | Staan | `/staan` / `staan` | `web_search` | `Bearer` (`STAAN_API_KEY`) | European index (Qwant/Ecosia stack) with monthly free credits (pricing page lists 2,000/mo; verify console). Markets `fr-fr`, `en-us`, `de-de` only; `count` 1–10. |
| 15 | Marginalia | `/marginalia` / `marginalia` | `web_search` | Optional `API-Key` (**`public` when no key**) | Independent small-web index (blogs, personal sites, plain HTML). **Works without an API key** via shared `public` key; anonymous/free results are **CC-BY-NC-SA 4.0 (non-commercial)**. |
| 16 | Wikipedia | `/wikipedia` / `wikipedia` | `web_search` | **None** (never sends credentials upstream) | **Fully keyless** official MediaWiki REST search across Wikipedia languages via `lang` (`WIKIPEDIA_LANG` default `en`); snippets stripped of HTML, descriptive User-Agent. |
| 17 | Ollama Web Search | `/ollama` / `ollama` | `web_search`, `web_fetch` | `Bearer` (`OLLAMA_API_KEY`) | Ollama's hosted cloud Web Search & Fetch REST API (`ollama.com`, **not** a local Ollama daemon); free Ollama account includes quota (exact limits unpublished); `count` 1–10. |

Full per-provider parameters and limits: [docs/providers.md](docs/providers.md).

### Free / keyless options at a glance

- **No key, official REST**: `/tavily` (keyless mode, search + extract),
  `/firecrawl` (v2 keyless search + scrape, per-IP daily caps), `/wikipedia`
  (Wikipedia entries), `/marginalia` (shared `public` key, non-commercial).
- **Self-hosted**: `/searxng` (point `SEARXNG_BASE_URL` at your own instance with
  JSON format enabled).
- **Free allowances with signup** (require an API key, supported by the routes above):
  - **Tavily**: 1,000 free credits/month, **no credit card** (basic search 1 credit).
  - **Staan**: monthly free credits on Web Search (pricing page lists 2,000 free
    credits/month; check your console) — `fr-fr`/`en-us`/`de-de` markets only.
  - **Exa**: free Starter allowance (check console). **Firecrawl**: free API key
    grant for higher limits. **Ollama**: web search/fetch included with a free
    Ollama account (exact numeric limits unpublished).
  - **Brave**: since Feb 2026 there is no standalone free plan; plans include $5
    monthly credit (~1,000 searches on Search) and **require a credit card**.
  - One-time signup grants (not recurring): **Serper** 2,500 Google queries.
  - Retired: Bing Web Search API (retired Aug 2025); Google Custom Search JSON API
    (closed to new customers, shuts down Jan 1, 2027).
- **Official keyless remote MCP servers (connect directly from your MCP client,
  not proxied by this server)**:
  - Parallel (`web_search`, `web_fetch`): `https://mcp.parallel.ai/mcp`
  - Exa keyless trial (requires direct IPv4 path): `https://mcp.exa.ai/mcp`
  - You.com free profile (100 queries/day): `https://api.you.com/mcp/free`

Key characteristics:

- **Multi-tenant HTTP**: provider is selected by URL path (`/deepseek`, `/brave`,
  `/tavily`, etc.), and each client supplies its own provider API key per request
  via `Authorization: Bearer <key>`. The server converts it to whatever the
  upstream expects (`Bearer`, `X-Subscription-Token`, `x-api-key` for Exa,
  `X-API-KEY` for Serper, `X-API-Key` for You.com, `API-Key` for Marginalia).
  SearXNG, Wikipedia, Marginalia, Tavily and Firecrawl work without a key. Keys
  are never persisted, logged, or used raw as cache keys.
- **Two transports**: stateless **Streamable HTTP** (server-to-server, scalable
  behind a reverse proxy) and **stdio** (local MCP clients, key from environment).
- **Performance & resilience**: pooled HTTP/2 client, retries with backoff only
  on retryable upstream errors, per-key QPS guards, optional short-TTL result
  cache (off by default).
- **Pure-Rust TLS**: `rustls` with the
  [ferritls](https://crates.io/crates/ferritls-rustls) CryptoProvider and embedded
  `webpki-roots` CA certificates; OpenSSL, native-tls, ring and aws-lc are banned.
- **Embedded web UI**: default builds include a Material Design Web UI compiled
  into the binary and served at `/` in HTTP mode — provider cards, tabs, config
  examples and playground selectors render dynamically from `/api/info` and MCP
  `tools/list` for all compiled providers. Disable with `--no-web`.

Deeper reference material:

- [docs/configuration.md](docs/configuration.md) — all CLI flags, environment
  variables, cache/QPS/retry tuning and reverse-proxy notes.
- [docs/providers.md](docs/providers.md) — tool parameters, result fields, limits,
  error codes and retry rules for all supported providers.
- [docs/packaging.md](docs/packaging.md) — building and customizing Docker, RPM,
  DEB and tar.xz packages.
- [AGENTS.md](AGENTS.md) — architecture, invariants and development/testing guide.

License: **AGPL-3.0-only** (see [LICENSE](LICENSE)).

## Installation

Prebuilt packages are published on **GitHub Releases** and multi-arch container
images on **GitHub Container Registry (GHCR)**. You can also build packages
yourself with the scripts in `scripts/` or compile from source
(see [Building from source](#building-from-source)). This crate is not published
to crates.io.

### Prebuilt packages (GitHub Releases)

Download from the repository's **Releases** page (tag `v*`). Every release ships
`SHA256SUMS` (`sha256sum -c SHA256SUMS` to verify):

- **Linux amd64 & arm64**: `.deb` (Debian/Ubuntu), `.rpm` (Fedora/RHEL) and `.tar.xz`.
  - Both **`musl`** (fully static, runs on any distro, no `libc6` dependency) and
    **`gnu`** (dynamic glibc ≥ 2.35, built on Ubuntu 22.04) flavours are provided.
  - **amd64** additionally has **`x86-64-v3`** (AVX2) and **`x86-64-v4`** (AVX-512)
    builds (tagged `gnu.v3`/`gnu.v4`/`musl.v3`/`musl.v4` in package names or
    `x86-64-v3`/`x86-64-v4` in tar.xz names). Use only on CPUs that support them;
    the default un-suffixed build is portable baseline.
- **Windows amd64 (`x86_64-pc-windows-gnu`, MSYS2 UCRT64 toolchain)**: `.tar.xz`
  archives (`web-search-mcp-<ver>-windows-amd64[-x86-64-v3|-x86-64-v4].tar.xz`)
  containing `web-search-mcp.exe`, `README.md` and `LICENSE`. Extract and run
  `web-search-mcp.exe` (uses UCRT, Windows 10+, no MinGW DLLs needed).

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
Default listen addresses are `127.0.0.1:8080` and `[::1]:8080` (IPv4 + IPv6 loopback only).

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

Prebuilt multi-arch image (`linux/amd64` + `linux/arm64`, static musl binary on
Debian slim) from GHCR:

```bash
docker pull ghcr.io/hammerklavier-cn/web-search-mcp:latest   # or :0.1.0 / :0.2.0-rc.1
docker run --rm -p 8080:8080 ghcr.io/hammerklavier-cn/web-search-mcp:latest
```

Releases push tags `<version>` always and `<major>.<minor>` + `latest` for stable
releases (prereleases never overwrite `latest`). See
[docs/packaging.md](docs/packaging.md#releases-tag-push-and-manual-dispatch-in-ciyml)
for release tags (`v*`), manual workflow dispatch and GHCR details.

To build the image locally from source instead, use the helper script (context is
the repo root):

```bash
./scripts/build-docker.sh --tag web-search-mcp:0.1.0
# equivalent to: docker build -f scripts/Dockerfile -t web-search-mcp:0.1.0 .
```

Run a locally built image:

```bash
docker run --rm -p 8080:8080 web-search-mcp:0.1.0
```

Images default to HTTP on `0.0.0.0:8080`, non-root user, `/healthz` healthcheck.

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
TAVILY_API_KEY=tvly-...  web-search-mcp --transport stdio --provider tavily
# All 17 --provider values: deepseek|brave|tavily|kagi|firecrawl|exa|bocha|zhipu|serper|youcom|linkup|jina|searxng|staan|marginalia|wikipedia|ollama
```

Common runtime flags (full table in [docs/configuration.md](docs/configuration.md)):

- `--listen <addr>` (`WSM_LISTEN`): HTTP listen address (default `127.0.0.1:8080,[::1]:8080`, comma-separated or repeatable for multiple addresses).
- `--allowed-host <host1,host2>` (`WSM_ALLOWED_HOSTS`): extra `Host` header values
  allowed on MCP endpoints (loopback always allowed). Set this when accessing the
  server via a public domain name.
- `--cache-enabled` (`WSM_CACHE_ENABLED=true`): turn on the server-side result
  cache (off by default). On the CLI `--cache-enabled` is a boolean switch — pass
  it without a value.
- Logs go to **stderr** (safe for stdio mode); set `RUST_LOG=debug` to change level.

### HTTP endpoints and authentication

| Route | `Authorization` header sent by MCP client | Tools exposed |
|---|---|---|
| `POST /deepseek` | `Bearer <DeepSeek API key>` | `web_search`, `image_search`, `web_fetch` |
| `POST /brave` | `Bearer <Brave API key>` | `web_search` |
| `POST /tavily` | optional (`Bearer <key>` for account quota; omit for official Keyless) | `web_search`, `web_fetch` |
| `POST /kagi` | `Bearer <Kagi API key>` | `web_search`, `web_fetch` |
| `POST /firecrawl` | optional (`Bearer <key>` for account quota; omit for official Keyless) | `web_search`, `web_fetch` |
| `POST /exa` | `Bearer <Exa API key>` | `web_search`, `web_fetch` |
| `POST /bocha` | `Bearer <Bocha API key>` | `web_search` |
| `POST /zhipu` | `Bearer <Zhipu API key>` | `web_search` |
| `POST /serper` | `Bearer <Serper API key>` | `web_search`, `image_search` (text-to-image) |
| `POST /youcom` | `Bearer <You.com API key>` | `web_search` |
| `POST /linkup` | `Bearer <Linkup API key>` | `web_search`, `web_fetch` |
| `POST /jina` | `Bearer <Jina API key>` | `web_search`, `web_fetch` |
| `POST /searxng` | optional (`Bearer <token>` for protected instances, or none) | `web_search` |
| `POST /staan` | `Bearer <Staan API key>` | `web_search` |
| `POST /marginalia` | optional (omit → upstream `API-Key: public`; `Bearer <key>` → personal `API-Key`) | `web_search` |
| `POST /wikipedia` | none required (never forwarded upstream) | `web_search` |
| `POST /ollama` | `Bearer <Ollama API key>` | `web_search`, `web_fetch` |
| `GET /healthz` | none required | Liveness probe, returns `200 ok` |

In HTTP mode a missing or malformed `Authorization` header on a key-required
provider route is rejected as an MCP invalid-params error without calling the
upstream provider (the key-optional routes listed above accept no header). When
exposing keyless routes to untrusted networks, remember anonymous callers share
your server's egress IP quota; protect them with a reverse proxy if needed. Only
terminate TLS at a trusted reverse proxy in production: clients' provider keys
arrive in the `Authorization` header on every request.

### Embedded web UI

In HTTP mode with default features (`web` feature), the binary serves a Material
Design Web UI at `/` directly from embedded assets: overview (`/`), quick-start
guide (`/guide`), package download selector (`/download`), online MCP playground
(`/playground`), documentation (`/docs`), and instance status (`/status`), plus
non-sensitive JSON metadata at `GET /api/info`. MCP endpoints (`/deepseek`,
`/brave`) and `/healthz` behave exactly as before.

Disable it at runtime with `--no-web` or `WSM_WEB_ENABLED=false` (`--web=false`).
To work on the frontend, run `scripts/build-web.sh` (Trunk + `wasm32-unknown-unknown`
target) to rebuild `web/dist`, then rebuild the Rust binary so the new assets are
embedded.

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
[docs/providers.md](docs/providers.md). Note that `/brave` (and other search-only
endpoints) only provides `web_search` and results do not contain full page bodies
(`content` is empty). Providers with `web_fetch` return Markdown page bodies.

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

Default features are all 17 provider features (`deepseek`, `brave`, `tavily`,
`kagi`, `firecrawl`, `exa`, `bocha`, `zhipu`, `serper`, `youcom`, `linkup`, `jina`,
`searxng`, `staan`, `marginalia`, `wikipedia`, `ollama`) plus `http`, `stdio`
and `web`. To embed the
full web UI (rather than the placeholder page `build.rs` writes when `web/dist`
has not been built), run `scripts/build-web.sh` (requires `trunk` and the
`wasm32-unknown-unknown` target) before `cargo build --release`. To build a
smaller feature subset without the web UI, e.g. only Brave over HTTP:

```bash
cargo build --release --no-default-features --features "brave,http"
```

To produce packages, run the scripts in `scripts/` (on Linux, or pass `--binary`
for prebuilt Linux binaries). See [docs/packaging.md](docs/packaging.md) and each
script's `--help` for details. Developer workflows (tests, clippy, feature matrix,
cargo-deny and contribution conventions) live in [AGENTS.md](AGENTS.md).
