# Providers, tools and upstream semantics

How unified tool calls map onto DeepSeek and Brave upstream APIs, their exact
parameter limits, result shapes, and error/retry behavior.

All tool handlers return **structured results**: JSON serialized into
`structuredContent` (and mirrored in `content` as JSON text).

## MCP error semantics (`src/tools_common.rs`)

Two failure styles are deliberately distinguished:

1. **Protocol errors (`Err(ErrorData)` → JSON-RPC error, typically `-32602`)**:
   - `Error::InvalidParam` — local parameter validation failed.
   - `Error::MissingCredentials` — no valid API key supplied.
   - Parameter validation runs **before** local rate limiting, cache and any HTTP
     call to upstream. Invalid requests never consume upstream quota.
2. **Tool-level errors (`CallToolResult` with `isError: true` and payload
   `{"message": "..."}`)** — model-readable failures:
   - Upstream non-2xx responses (`upstream HTTP <status>: <message>`).
   - Local rate-limit rejections, upstream timeouts, transport and decode errors.

Raw API keys are never included in error messages.

## DeepSeek (`POST /deepseek`, stdio `--provider deepseek`)

Feature flag: `deepseek`. Upstream base URL default `https://api.deepseek.com`
(`DEEPSEEK_BASE_URL` override).

Authentication & transport: client `Authorization: Bearer <key>` is forwarded as
upstream `Authorization: Bearer <key>` (`UpstreamClient::post_json`).

### Upstream endpoints

| Tool | Upstream request |
|---|---|
| `web_search` | `POST {base}/v1/tools/search` |
| `image_search` | `POST {base}/v1/tools/search` (image modes) |
| `web_fetch` | `POST {base}/v1/tools/fetch` |

### `web_search` parameters

| Field | Type | Default | Constraints / notes |
|---|---|---|---|
| `query` | string | required | 1–10,000 Unicode chars, not all whitespace. Search operators (`site:`, `-site:`, `"exact phrase"`, `-keyword`, `lang:zh,en`, `after:YYYY-MM-DD`, `before:YYYY-MM-DD`) passed through verbatim. |
| `count` | integer | `10` (upstream) | 1–50. |
| `ori_question` | string | — | Original user question (helps engine understand intent); ≤ 10,000 chars. |
| `localization` | string | — | IP address used to prefer localized results. |
| `need_content` | boolean | `false` | Include full page body in each result's `content` field (large). |
| `use_cache` | boolean | — | Per-request cache control (see `configuration.md`). |

Result: `{"results": [SearchResult, ...]}` where each item has:

- `title`, `url`
- `snippet` — short excerpt for display (~100–200 chars)
- `summary` — longer summary for model reading (~600–800 chars)
- `content` — full page body (empty string unless `need_content=true` and available)
- `site_name`, `site_icon` (nullable)
- `date` — publish time string (DeepSeek uses RFC 3339 with `+08:00`)
- `rerank_score` — quality signal 0–3 (`>= 1.5` is a good match)
- `authority` — domain authority 0–4 (`-1`/null unknown; `>= 3` highly authoritative)

### `image_search` parameters

| Field | Type | Default | Constraints / notes |
|---|---|---|---|
| `mode` | string | required | `text_to_image` or `image_to_image`. |
| `query` | string | — | Required for `text_to_image`; optional helper text for `image_to_image`. |
| `image_url` | string | — | Query image URL (`image_to_image` only). Exactly one of `image_url` / `image_base64` required for `image_to_image`; both must be omitted for `text_to_image`. |
| `image_base64` | string | — | Query image as **pure standard Base64 without a `data:` prefix**, ≤ 32 MiB decoded (`image_to_image` only). |
| `region` | object | full image | Relative crop region `{x_min?, y_min?, x_max?, y_max?}` with values in `[0, 1]`. |
| `count` | integer | `10` | 1–50. |
| `ori_question` | string | — | Original user question. |
| `localization` | string | — | IP address for localized results. |
| `need_content` | boolean | `false` | Include interleaved text/image `content` blocks in results (large). |
| `use_cache` | boolean | — | Per-request cache control. |

Result: `{"results": [...]}`. Each item includes `title`, `url` (source page URL),
`snippet`, `summary`, `site_name`, `site_icon`, `date`, `rerank_score`,
`authority`, `content` (array of `{"type":"text","text":...}` /
`{"type":"image","img_url":...,"img_alt":...}` blocks; empty array when
`need_content=false`), and `image`:

```json
{
  "originurl": "https://original-site/...",
  "image_alt": "...",
  "url": "https://.../temporary-full-link",
  "thumbnail_url": "https://.../temporary-thumb"
}
```

`image.url` and `image.thumbnail_url` are **temporary DeepSeek-hosted links**
(valid ~7 days, usable without an API key); `originurl` is the original site's URL
(may be absent). `content` blocks (when `need_content=true`) may be large.

### `web_fetch` parameters

| Field | Type | Default | Constraints / notes |
|---|---|---|---|
| `url` | string | required | HTTP/HTTPS URL with host, **no userinfo credentials**, ≤ 8,192 chars. |
| `use_cache` | boolean | — | Per-request cache control. |

Result: `{"title": "...", "content": "<page body as Markdown>"}`.

---

## Brave (`POST /brave`, stdio `--provider brave`)

Feature flag: `brave`. Verified against Brave's official OpenAPI spec
(`https://api-dashboard.search.brave.com/openapi.json`) and rate-limiting guide.

- Upstream endpoint: `GET https://api.search.brave.com/res/v1/web/search`
  (base URL overridable via `BRAVE_BASE_URL`).
- Authentication: the server takes the client's `Authorization: Bearer <key>`
  token and sends it as Brave's required header `X-Subscription-Token: <key>`
  (via `UpstreamClient::get_json`).
- `/brave` exposes **only `web_search`** — Brave Search API has no public page-fetch
  endpoint.

### `web_search` parameters

| Field | Type | Default | Constraints / notes |
|---|---|---|---|
| `query` | string | required | 1–600 Unicode characters, not blank, **at most 75 words** (`query.split_whitespace()`). Supports `site:`, `"exact phrase"`, `-word`, `filetype:pdf`. |
| `count` | integer | Brave default `20` | **1–20**. Actual delivered count may be less. |
| `country` | string | Brave default `US` | 2-letter country code (case-insensitive locally; **sent uppercase** to match Brave's uppercase enum) or `ALL` (case-insensitive). |
| `search_lang` | string | Brave default `en` | 2–8 characters locally. Official codes include `en`, `en-gb`, `zh-hans`, `zh-hant`, `ja` (`jp` is a legacy alias), `fr`, `de`, `es`, etc. |
| `freshness` | string | — | `pd` (past day/24h), `pw` (past week), `pm` (past month), `py` (past year), or explicit range `YYYY-MM-DDtoYYYY-MM-DD`. |
| `safesearch` | string | Brave default `moderate` | `off`, `moderate` or `strict`. |
| `offset` | integer | `0` | Zero-based page index **0–9** (use with `count` to paginate; max `count` items per page). |
| `use_cache` | boolean | — | Per-request cache control. |

Fixed upstream query parameters sent by the adapter (`src/provider/brave.rs`):

- `result_filter=web` (web results only)
- `text_decorations=false` (strips `<strong>` highlight tags from snippets)
- `extra_snippets=true` (explicitly requested so Brave returns up to 5 extra
  excerpts per result — without this flag Brave omits `extra_snippets`)

Result: `{"results": [SearchResult, ...]}` using the same `SearchResult` struct as
DeepSeek, with Brave-specific mapping:

- `snippet` = Brave `description`
- `summary` = non-empty `description` followed by non-empty `extra_snippets`
  entries, joined with newlines — the field best suited for model reading
- `content` = always empty (`""`); use DeepSeek `web_fetch` or another fetcher if
  you need page bodies
- `site_name` = `profile.name` (falls back to `profile.long_name`, nullable)
- `site_icon` = `profile.img` (nullable)
- `date` = Brave `page_age` (falls back to `age`, nullable); DeepSeek-specific
  `rerank_score` and `authority` are `null`

### Brave pricing, QPS and rate-limit headers

- Brave Search is sold via prepaid credits: reference price $5 per 1,000 requests
  ($5 free monthly credits included, subject to change — check Brave's pricing
  page for current terms). Search capacity is 50 requests/second by default.
- Brave sends `X-RateLimit-Limit` and `X-RateLimit-Policy` headers describing your
  plan's limits (e.g. `50, 0` = 50 req/s, monthly quota limit).
- `X-RateLimit-Reset` contains comma-separated **seconds from now** until each
  window resets, per-second window first (e.g. `1, 1419704`). `UpstreamClient`
  uses the **first value** as retry delay when `Retry-After` is absent.

### Brave error format and retry rules

Errors use Brave's `ErrorResponse` envelope (also parsed by `Error::from_upstream`):

```json
{
  "type": "ErrorResponse",
  "error": {
    "id": "...",
    "status": 429,
    "code": "RATE_LIMITED",
    "detail": "Request rate limit exceeded for plan"
  }
}
```

Official `APIErrorCode` enum: `INTERNAL`, `QUOTA_LIMITED`, `RATE_LIMITED`,
`SUBSCRIPTION_TOKEN_INVALID`, `SUBSCRIPTION_NOT_FOUND`, `RESOURCE_NOT_ALLOWED`,
`OPTION_NOT_IN_PLAN`, `USAGE_LIMIT_EXCEEDED`, `INVALID_URL`, `CREDIT_EXHAUSTED`.

Notable upstream statuses: `422` for invalid subscription token
(`SUBSCRIPTION_TOKEN_INVALID`) or parameter validation errors, `403`
(`RESOURCE_NOT_ALLOWED` / plan restriction), `402` (`CREDIT_EXHAUSTED`,
`USAGE_LIMIT_EXCEEDED`), `429` for rate/quota limits.

Retry policy follows Brave's official guide (`Error::from_upstream` +
`Error::is_retryable` + `UpstreamClient` retry loop):

- **`RATE_LIMITED` (429)**: retried (up to `--max-retries`), sleeping for
  `X-RateLimit-Reset`'s first value (per-second window reset, ~1s).
- **`QUOTA_LIMITED` (429)**: monthly quota exhausted → **not retried**.
- **`CREDIT_EXHAUSTED` / `USAGE_LIMIT_EXCEEDED` (402)** and other 4xx:
  **not retried** (top up credits or fix parameters/key first).
- Brave does **not** send `Retry-After`; relying on `X-RateLimit-Reset` is required.

## DeepSeek retry rules

Retry on HTTP `408`, `429`, `5xx` and on transport/timeout errors (with backoff,
respecting `Retry-After` when present). Other 4xx responses (e.g. `401` invalid
key, `402` insufficient balance) are **not retried**.

## Adding or modifying parameters

Tool argument structs (`src/tools.rs`, `src/tools_brave.rs`) drive MCP JSON schema
generation via `schemars`: field doc comments become schema descriptions shown to
models. Validation lives on the unified request types / `validate_request`
functions and is unit-tested against boundary values (see `tests/`).
