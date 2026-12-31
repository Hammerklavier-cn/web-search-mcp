# Configuration reference

`web-search-mcp` is configured via CLI flags and environment variables (clap).
CLI flags take precedence over environment variables; both take precedence over
built-in defaults. Run `web-search-mcp --help` for the authoritative list.

## Full reference

| CLI flag | Environment variable | Default | Scope | Description |
|---|---|---|---|---|
| `--transport <http\|stdio>` | `WSM_TRANSPORT` | `http` | both | Transport to serve. |
| `--listen <addr>` | `WSM_LISTEN` | `127.0.0.1:8080,[::1]:8080` | HTTP | Listen socket address(es). Comma-separated or repeatable for multiple addresses (IPv4 + IPv6 loopback by default). |
| `--provider <name>` | `WSM_PROVIDER` | `deepseek` | stdio | Provider served in stdio mode: `deepseek`, `brave`, `tavily`, `kagi`, `firecrawl`, `exa`, `bocha`, `zhipu`, `serper`, `youcom`, `linkup`, `jina`, `searxng`, `staan`, `marginalia`, `wikipedia`, `ollama` (HTTP routes by path `/<name>` instead). |
| `--deepseek-api-key <key>` | `DEEPSEEK_API_KEY` | unset | stdio | DeepSeek API key for stdio mode (HTTP uses per-request `Authorization` header). Env value is hidden in `--help` output. |
| `--deepseek-base-url <url>` | `DEEPSEEK_BASE_URL` | `https://api.deepseek.com` | both | DeepSeek API base URL (trailing `/` stripped). Override for tests/proxies. |
| `--brave-api-key <key>` | `BRAVE_API_KEY` | unset | stdio | Brave API key for stdio mode. Env value is hidden in `--help` output. |
| `--brave-base-url <url>` | `BRAVE_BASE_URL` | `https://api.search.brave.com` | both | Brave API base URL (trailing `/` stripped). Override for tests/proxies. |
| `--cache-enabled` (switch) | `WSM_CACHE_ENABLED` | `false` | both | Enable the in-memory result cache. **On the CLI pass `--cache-enabled` with no value** (`ArgAction::SetTrue`); in env/systemd set `WSM_CACHE_ENABLED=true`. |
| `--cache-ttl-secs <secs>` | `WSM_CACHE_TTL_SECS` | `300` | both | Cache entry time-to-live. |
| `--cache-max-entries <n>` | `WSM_CACHE_MAX_ENTRIES` | `10000` | both | Maximum number of cached entries (moka capacity bound). |
| `--request-timeout-secs <secs>` | `WSM_REQUEST_TIMEOUT_SECS` | `60` | both | Per-attempt upstream HTTP request timeout. |
| `--max-retries <n>` | `WSM_MAX_RETRIES` | `2` | both | Number of upstream retries *after* the first attempt (retryable errors only). `0` disables retries. |
| `--search-qps <qps>` | `WSM_SEARCH_QPS` | `100` | both | Local per-key QPS guard for DeepSeek text & image search. |
| `--fetch-qps <qps>` | `WSM_FETCH_QPS` | `25` | both | Local per-key QPS guard for DeepSeek fetch. |
| `--brave-search-qps <qps>` | `WSM_BRAVE_SEARCH_QPS` | `20` | both | Local per-key QPS guard for Brave web search. |
| `--max-concurrency <n>` | `WSM_MAX_CONCURRENCY` | `512` | HTTP | Maximum concurrent in-flight MCP requests (`ConcurrencyLimitLayer` on MCP routes). |
| `--allowed-host <h1,h2>` | `WSM_ALLOWED_HOSTS` | empty | HTTP | Additional allowed `Host` header values on MCP routes (comma-separated env, or repeatable CLI flag). |
| `--web[=<bool>]` | `WSM_WEB_ENABLED` | `true` | HTTP | Serve the embedded web UI on `/` (requires cargo feature `web`, default on). Pass `--web=false` or `--web false` to disable. |
| `--no-web` (switch) | — | `false` | HTTP | Disable serving the embedded web UI (overrides `--web` and `WSM_WEB_ENABLED`); MCP endpoints and `/healthz` remain available. |
| `-h, --help` | — | — | both | Print help (includes current env var defaults). |
| `-V, --version` | — | — | both | Print version. |


### 各供应商专属配置（HTTP 模式 Key 均按请求传入，stdio 使用 Key 列）

通用 QPS 说明：11 家 scaffold 供应商（`tavily`、`kagi`、`firecrawl`、`exa`、`bocha`、`zhipu`、`serper`、`youcom`、`linkup`、`jina`、`searxng`）都有 `WSM_<NAME>_SEARCH_QPS`（默认 `20`）与 `WSM_<NAME>_FETCH_QPS`（默认 `25`）两个参数。但其中 `bocha`、`zhipu`、`youcom`、`searxng`（以及有 `image_search` 但无 `web_fetch` 的 `serper`）并未暴露 `web_fetch` 工具，其 `--<name>-fetch-qps` / `WSM_<NAME>_FETCH_QPS` 为预留配置，限流桶不会被任何工具消费。`linkup` 自接入 `web_fetch` 后已实际使用 fetch 桶。新增供应商中 `staan`、`marginalia`、`wikipedia` 仅提供 `web_search` 且**没有** `--<name>-fetch-qps` 参数，search QPS 默认值分别为 `20`、`1`、`2`；`ollama` 的 search/fetch QPS 默认分别为 `2`、`5`。另有 `JINA_SEARCH_BASE_URL`（默认 `https://s.jina.ai`，Jina 搜索专用；`JINA_BASE_URL` 默认 `https://r.jina.ai` 用于抓取）。

| `--provider` 值 / 路由后缀 | Key 环境变量 / CLI | Base URL 环境变量与默认值 | QPS 环境变量（默认值） |
|---|---|---|---|
| `deepseek` | `DEEPSEEK_API_KEY` | `DEEPSEEK_BASE_URL`（`https://api.deepseek.com`） | `WSM_SEARCH_QPS`（100）/ `WSM_FETCH_QPS`（25） |
| `brave` | `BRAVE_API_KEY` | `BRAVE_BASE_URL`（`https://api.search.brave.com`） | `WSM_BRAVE_SEARCH_QPS`（20） |
| `tavily` | `TAVILY_API_KEY` / `--tavily-api-key`（可选，留空走 Keyless） | `TAVILY_BASE_URL`（默认 `https://api.tavily.com`） | `WSM_TAVILY_SEARCH_QPS`（20）/ `WSM_TAVILY_FETCH_QPS`（25） |
| `kagi` | `KAGI_API_KEY` / `--kagi-api-key` | `KAGI_BASE_URL`（默认 `https://kagi.com`） | `WSM_KAGI_SEARCH_QPS`（20）/ `WSM_KAGI_FETCH_QPS`（25） |
| `firecrawl` | `FIRECRAWL_API_KEY` / `--firecrawl-api-key`（可选，留空走 Keyless） | `FIRECRAWL_BASE_URL`（默认 `https://api.firecrawl.dev`） | `WSM_FIRECRAWL_SEARCH_QPS`（20）/ `WSM_FIRECRAWL_FETCH_QPS`（25） |
| `exa` | `EXA_API_KEY` / `--exa-api-key` | `EXA_BASE_URL`（默认 `https://api.exa.ai`） | `WSM_EXA_SEARCH_QPS`（20）/ `WSM_EXA_FETCH_QPS`（25） |
| `bocha` | `BOCHA_API_KEY` / `--bocha-api-key` | `BOCHA_BASE_URL`（默认 `https://api.bochaai.com`） | `WSM_BOCHA_SEARCH_QPS`（20）/ `WSM_BOCHA_FETCH_QPS`（25，预留未用） |
| `zhipu` | `ZHIPU_API_KEY` / `--zhipu-api-key` | `ZHIPU_BASE_URL`（默认 `https://open.bigmodel.cn`） | `WSM_ZHIPU_SEARCH_QPS`（20）/ `WSM_ZHIPU_FETCH_QPS`（25，预留未用） |
| `serper` | `SERPER_API_KEY` / `--serper-api-key` | `SERPER_BASE_URL`（默认 `https://google.serper.dev`） | `WSM_SERPER_SEARCH_QPS`（20）/ `WSM_SERPER_FETCH_QPS`（25，预留未用；`image_search` 也走 search 桶） |
| `youcom` | `YOUCOM_API_KEY` / `--youcom-api-key` | `YOUCOM_BASE_URL`（默认 `https://ydc-index.io`） | `WSM_YOUCOM_SEARCH_QPS`（20）/ `WSM_YOUCOM_FETCH_QPS`（25，预留未用） |
| `linkup` | `LINKUP_API_KEY` / `--linkup-api-key` | `LINKUP_BASE_URL`（默认 `https://api.linkup.so`） | `WSM_LINKUP_SEARCH_QPS`（20）/ `WSM_LINKUP_FETCH_QPS`（25，`web_fetch` 实际使用） |
| `jina` | `JINA_API_KEY` / `--jina-api-key` | `JINA_BASE_URL`（默认 `https://r.jina.ai`；搜索 `JINA_SEARCH_BASE_URL` 默认 `https://s.jina.ai`） | `WSM_JINA_SEARCH_QPS`（20）/ `WSM_JINA_FETCH_QPS`（25） |
| `searxng` | `SEARXNG_API_KEY` / `--searxng-api-key`（可选） | `SEARXNG_BASE_URL`（默认 `http://127.0.0.1:8888`） | `WSM_SEARXNG_SEARCH_QPS`（20）/ `WSM_SEARXNG_FETCH_QPS`（25，预留未用） |
| `staan` | `STAAN_API_KEY` / `--staan-api-key`（stdio 必填） | `STAAN_BASE_URL`（默认 `https://api.staan.ai`） | `WSM_STAAN_SEARCH_QPS`（20，仅 search） |
| `marginalia` | `MARGINALIA_API_KEY` / `--marginalia-api-key`（可选，留空用 `public`） | `MARGINALIA_BASE_URL`（默认 `https://api2.marginalia-search.com`） | `WSM_MARGINALIA_SEARCH_QPS`（1，仅 search） |
| `wikipedia` | 无（不支持也不需要 Key） | `WIKIPEDIA_BASE_URL`（默认 `https://{lang}.wikipedia.org`，支持 `{lang}` 占位） | `WSM_WIKIPEDIA_SEARCH_QPS`（2，仅 search） |
| `ollama` | `OLLAMA_API_KEY` / `--ollama-api-key`（stdio 必填） | `OLLAMA_BASE_URL`（默认 `https://ollama.com`） | `WSM_OLLAMA_SEARCH_QPS`（2）/ `WSM_OLLAMA_FETCH_QPS`（5） |

Wikipedia 专属附加参数：
- `--wikipedia-lang <code>` / `WIKIPEDIA_LANG`（默认 `en`）：维基百科语言代码（2–12 位小写字母或 `-`，如 `en`、`zh`、`simple`、`zh-yue`）；`web_search` 的 `lang` 入参可单次覆盖。
- `--wikipedia-user-agent <ua>` / `WIKIPEDIA_USER_AGENT`：发往 MediaWiki 的 `User-Agent`（默认 `web-search-mcp/<version> (https://github.com/Hammerklavier-cn/web-search-mcp)`，符合 Wikimedia UA 政策）。

Environment-only setting:

- `RUST_LOG` (default `info`): `tracing_subscriber::EnvFilter` directive string
  (e.g. `info`, `debug`, `web_search_mcp=trace`). **All logs are written to stderr**
  — never stdout — so stdio mode's MCP JSON-RPC channel on stdout stays clean.

## Key resolution: HTTP vs stdio

- **HTTP mode**: keys arrive per request in `Authorization: Bearer <key>` (scheme
  `Bearer` is case-insensitive; token is trimmed and must be non-empty). The key
  used belongs to whoever sent the HTTP request; server-side `<NAME>_API_KEY` env
  vars are ignored on HTTP requests because `resolve_key` finds HTTP request
  headers in the tool context. Missing or malformed headers on a key-required
  route return a `MissingCredentials` MCP error without touching upstream.
- **stdio mode**: a single static key is read at startup from `--<name>-api-key`
  / `<NAME>_API_KEY` matching `--provider <name>`. stdio tool handlers also accept
  an injected `Authorization` header when present, falling back to the static key.
- **Keyless exceptions**: `/searxng`, `/tavily`, `/firecrawl`, `/marginalia` and
  `/wikipedia` work without any API key. When no Bearer/static key is present:
  - `searxng`: local sentinel for rate-limit/cache only, no `Authorization` sent
    upstream (set `SEARXNG_API_KEY` or send Bearer to authenticate to a protected
    instance, forwarded as Bearer).
  - `tavily`: local sentinel, adapter sends `X-Tavily-Access-Mode: keyless` and no
    `Authorization` header.
  - `firecrawl`: local sentinel, adapter sends no `Authorization` header to
    `/v2/search` or `/v2/scrape`.
  - `marginalia`: local sentinel, adapter sends literal `API-Key: public`
    upstream; a real Bearer/`MARGINALIA_API_KEY` is sent as `API-Key: <key>`.
  - `wikipedia`: adapter never sends any auth header upstream and ignores keys
    for upstream authentication; `key_env` in `/api/info` metadata is `""`.
  For all five keyless modes the local handler behavior is identical: callers
  that supply **no** valid Bearer token share that provider's local anonymous
  sentinel bucket for rate-limiting and caching; callers who **do** supply a
  Bearer token are bucketed/cached by that token's SHA-256 fingerprint locally
  (Wikipedia still never forwards it upstream). A personal API key therefore
  isolates local cache entries and per-key rate-limit buckets by key fingerprint.

## Caching (`src/cache.rs`)

- Storage is an in-process `moka` async cache, bounded by `max_entries` and TTL
  `cache_ttl_secs`. It is **off by default**.
- `should_use_cache(server_enabled, use_cache)` is
  `server_enabled && use_cache.unwrap_or(true)`:
  - If server caching is disabled, per-request `use_cache` cannot turn it on.
  - If server caching is enabled, requests use the cache unless they pass
    `use_cache: false` (which skips both cache lookup and cache insert).
- Cache keys combine the provider label (`"deepseek"`, `"brave"`, `"tavily"`, ... matching its id), the caller's
  **SHA-256 key fingerprint** (`ApiKey::fingerprint`), and a SHA-256 fingerprint
  of the canonical JSON-serialized unified request struct
  (`params_fingerprint`). Two callers with different API keys never share cache
  entries, and raw API keys never appear in cache keys.
- Only **successful, non-empty** responses are inserted into the cache.

## Local QPS guards (`src/ratelimit.rs`)

Token-bucket limiters run **per API key** (isolated per caller) and are checked
*after* parameter validation and *before* cache lookup. `AppContext` keeps separate
buckets per provider and capability (`src/context.rs`):

- `search_limiter` (`--search-qps`): DeepSeek text & image search (shared DeepSeek
  search quota).
- `fetch_limiter` (`--fetch-qps`): DeepSeek `web_fetch`.
- `brave_search_limiter` (`--brave-search-qps`): Brave `web_search`.
- For legacy additional providers `<name>`: `<name>_search_limiter` and
  `<name>_fetch_limiter` (`WSM_<NAME>_SEARCH_QPS` default 20, `WSM_<NAME>_FETCH_QPS`
  default 25). Serper uses `serper_search_limiter` for both text and image search.
- `staan`, `marginalia` and `wikipedia` have only `<name>_search_limiter` (default
  20, 1 and 2 QPS respectively; anonymous callers share the sentinel key bucket).
  `ollama` has `ollama_search_limiter` (2 QPS) and `ollama_fetch_limiter` (5 QPS).

Because they run before the cache, cache hits also consume a local rate-limit
token (protecting the server and upstream equally). Exceeding the local limit
returns a tool-level error (`local rate limit exceeded, retry later`), not an
upstream request.

Defaults vs upstream quotas:

- DeepSeek account limits: 100 QPS search, 25 QPS fetch — local defaults match.
- Brave: Search plan capacity is 50 req/s (`X-RateLimit-Limit` header reports
  your plan's actual limit); local default is a conservative `20`. Lower
  `--brave-search-qps` if your subscription has a lower limit.

## Host header allowlist (DNS rebinding protection)

- `localhost`, `127.0.0.1` and `::1` are always allowed on every MCP route (`/deepseek`, `/brave`, ... `/<provider>`).
- Any public hostname or non-loopback IP in the HTTP `Host` header **must** be
  listed in `--allowed-host` / `WSM_ALLOWED_HOSTS` (comma-separated in env),
  otherwise rmcp rejects requests on the MCP endpoints with an HTTP error.
- `GET /healthz` is a plain axum route outside rmcp's Host check, so load-balancer
  and container healthchecks work regardless of `Host`. Web UI and `/api/info`
  routes are also plain axum routes outside rmcp's Host check.

## Embedded web UI

When compiled with the `web` feature (part of the default feature set; implies
`http`) and enabled at runtime (`--web` / `WSM_WEB_ENABLED`, default `true`):

- HTTP mode serves an embedded single-page UI (Leptos CSR built with Trunk,
  embedded via `rust-embed` at compile time — no runtime filesystem or Node
  dependency) at `/` and the client-side routes `/guide`, `/download`,
  `/playground`, `/docs`, `/status`: overview, quick-start guide, package
  download selector, online MCP playground, documentation, and instance status.
- `GET /api/info` returns non-sensitive JSON metadata (`name`, `version`,
  `providers`, `provider_details` (per-provider `id`, `display_name`, `path`,
  `tools`, `key_env`, `auth_label`, `description`), `cache_enabled`,
  `max_concurrency`, `web_enabled`, `repo_url`). The embedded UI renders provider
  cards/tabs/selectors dynamically from this metadata and live MCP `tools/list`.
  No API keys or secrets are included.
- Responses use a strict Content-Security-Policy (`script-src 'self'
  'wasm-unsafe-eval'`, no script `'unsafe-inline'`): Trunk's inline module loader
  is extracted and served from `/__loader.js`. Hashed `.wasm`/`.js` assets are
  cached immutably; HTML is `no-cache`.
- MCP endpoints (`POST /<provider>`, e.g. `/deepseek`, `/brave`, `/tavily`) and `GET /healthz` are
  unaffected and never shadowed by the web router. Unmatched paths (including
  typos like `/deepsekk`) return **404**, never SPA HTML.
- `--no-web`, `--web=false`, or `WSM_WEB_ENABLED=false` disables the UI while
  keeping MCP endpoints and `/healthz` working. If compiled without the `web`
  feature, no web UI is served (and `--web` is hidden and defaults to `false`).

## Outbound HTTP proxy (system proxy enabled)

`reqwest` is compiled with `default-features = false` and **with** `system-proxy`.
`UpstreamClient` uses `reqwest::Client::builder()`'s default proxy behavior, so
upstream search/fetch requests go through a forward proxy automatically when one
is configured — no extra flags or code changes are needed:

1. **Environment variables first** (case-insensitive): `HTTP_PROXY` / `http_proxy`,
   `HTTPS_PROXY` / `https_proxy`, `ALL_PROXY` / `all_proxy` (fallback for all
   schemes), bypassed by `NO_PROXY` / `no_proxy` (comma-separated hosts, domain
   suffixes, CIDRs or `*`). Use an HTTP proxy URL such as
   `http://127.0.0.1:10808`. SOCKS proxy URLs (`socks5://...`) are **not** supported
   unless reqwest's `socks` feature is also enabled (it is off by default).
2. **OS system proxy settings** (only fill fields not set by env vars): on Windows
   from the current user's registry `Internet Settings` (`ProxyServer`,
   `ProxyOverride` when `ProxyEnable=1`); on macOS from system network proxy
   settings. On Linux no OS-specific proxy backend is used beyond env vars.

Example (systemd EnvironmentFile or shell): set `HTTPS_PROXY=http://127.0.0.1:10808`
and `HTTP_PROXY=http://127.0.0.1:10808` before starting the service, optionally with
`NO_PROXY=localhost,127.0.0.1`. Loopback test targets (`127.0.0.1`) continue to work
with local wiremock test servers.

Note: `http3` is intentionally **not** enabled (`http3` in reqwest 0.13 forces
`aws-lc-rs`/`ring` via `quinn`, which `deny.toml` bans, and QUIC does not traverse
plain HTTP `CONNECT` proxies).

## Logging and observability

- `tracing` emits to stderr (`EnvFilter` via `RUST_LOG`). Never write to stdout.
- `tower_http::trace::TraceLayer` logs HTTP request/response spans.
- API keys implement redacted `Debug`/`Display` and `ZeroizeOnDrop`; do not log
  `ApiKey::secret()` or request bodies (image `image_base64` payloads can be tens
  of MiB).
