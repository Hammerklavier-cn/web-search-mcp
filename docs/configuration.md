# Configuration reference

`web-search-mcp` is configured via CLI flags and environment variables (clap).
CLI flags take precedence over environment variables; both take precedence over
built-in defaults. Run `web-search-mcp --help` for the authoritative list.

## Full reference

| CLI flag | Environment variable | Default | Scope | Description |
|---|---|---|---|---|
| `--transport <http\|stdio>` | `WSM_TRANSPORT` | `http` | both | Transport to serve. |
| `--listen <addr>` | `WSM_LISTEN` | `127.0.0.1:8080` | HTTP | Listen socket address. |
| `--provider <deepseek\|brave>` | `WSM_PROVIDER` | `deepseek` | stdio | Provider served in stdio mode (HTTP routes by path instead). |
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

Environment-only setting:

- `RUST_LOG` (default `info`): `tracing_subscriber::EnvFilter` directive string
  (e.g. `info`, `debug`, `web_search_mcp=trace`). **All logs are written to stderr**
  — never stdout — so stdio mode's MCP JSON-RPC channel on stdout stays clean.

## Key resolution: HTTP vs stdio

- **HTTP mode**: keys arrive per request in `Authorization: Bearer <key>` (scheme
  `Bearer` is case-insensitive; token is trimmed and must be non-empty). The key
  used belongs to whoever sent the HTTP request; `--deepseek-api-key` /
  `--brave-api-key` env vars are ignored on HTTP requests because `resolve_key`
  finds HTTP request headers in the tool context. Missing or malformed headers
  return a `MissingCredentials` MCP error without touching upstream.
- **stdio mode**: a single static key is read at startup from `--deepseek-api-key`
  / `DEEPSEEK_API_KEY` (when `--provider deepseek`) or `--brave-api-key` /
  `BRAVE_API_KEY` (when `--provider brave`). stdio mode also accepts an
  `Authorization` header if injected by a client, falling back to the static key.

## Caching (`src/cache.rs`)

- Storage is an in-process `moka` async cache, bounded by `max_entries` and TTL
  `cache_ttl_secs`. It is **off by default**.
- `should_use_cache(server_enabled, use_cache)` is
  `server_enabled && use_cache.unwrap_or(true)`:
  - If server caching is disabled, per-request `use_cache` cannot turn it on.
  - If server caching is enabled, requests use the cache unless they pass
    `use_cache: false` (which skips both cache lookup and cache insert).
- Cache keys combine the provider label (`"deepseek"` / `"brave"`), the caller's
  **SHA-256 key fingerprint** (`ApiKey::fingerprint`), and a SHA-256 fingerprint
  of the canonical JSON-serialized unified request struct
  (`params_fingerprint`). Two callers with different API keys never share cache
  entries, and raw API keys never appear in cache keys.
- Only **successful, non-empty** responses are inserted into the cache.

## Local QPS guards (`src/ratelimit.rs`)

Token-bucket limiters run **per API key** (isolated per caller) and are checked
*after* parameter validation and *before* cache lookup. `AppContext` keeps three
separate buckets (`src/context.rs`):

- `search_limiter` (`--search-qps`): DeepSeek text & image search (shared DeepSeek
  search quota).
- `fetch_limiter` (`--fetch-qps`): DeepSeek `web_fetch`.
- `brave_search_limiter` (`--brave-search-qps`): Brave `web_search` (separate
  upstream, separate quota).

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

- `localhost`, `127.0.0.1` and `::1` are always allowed on `/deepseek` and `/brave`.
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
  `providers`, `cache_enabled`, `max_concurrency`, `web_enabled`, `repo_url`).
  No API keys or secrets are included.
- Responses use a strict Content-Security-Policy (`script-src 'self'
  'wasm-unsafe-eval'`, no script `'unsafe-inline'`): Trunk's inline module loader
  is extracted and served from `/__loader.js`. Hashed `.wasm`/`.js` assets are
  cached immutably; HTML is `no-cache`.
- MCP endpoints (`POST /deepseek`, `POST /brave`) and `GET /healthz` are
  unaffected and never shadowed by the web router. Unmatched paths (including
  typos like `/deepsekk`) return **404**, never SPA HTML.
- `--no-web`, `--web=false`, or `WSM_WEB_ENABLED=false` disables the UI while
  keeping MCP endpoints and `/healthz` working. If compiled without the `web`
  feature, no web UI is served (and `--web` is hidden and defaults to `false`).

## Outbound HTTP proxy note

`reqwest` is compiled with `default-features = false` and **without** its
`system-proxy` feature. Consequently `HTTP_PROXY` / `HTTPS_PROXY` environment
variables are **not** honored by upstream requests in the current build. In
networks that require a forward proxy, either place a transparent proxy in front
or enable reqwest's `system-proxy` feature in `Cargo.toml` (and rebuild).

## Logging and observability

- `tracing` emits to stderr (`EnvFilter` via `RUST_LOG`). Never write to stdout.
- `tower_http::trace::TraceLayer` logs HTTP request/response spans.
- API keys implement redacted `Debug`/`Display` and `ZeroizeOnDrop`; do not log
  `ApiKey::secret()` or request bodies (image `image_base64` payloads can be tens
  of MiB).
