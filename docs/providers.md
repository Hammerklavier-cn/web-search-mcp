# Providers, tools and upstream semantics

How unified tool calls map onto upstream search APIs (DeepSeek, Brave, Tavily,
Kagi, Firecrawl, Exa, Bocha, Zhipu, Serper, You.com, Linkup, Jina and SearXNG),
their exact parameter limits, result shapes, and error/retry behavior.

All tool handlers return **structured results**: JSON serialized into
`structuredContent` (and mirrored in `content` as JSON text).


## 供应商总览（共 13 家）

所有供应商均提供客户端 `Authorization: Bearer <key>` 到上游鉴权的转换（SearXNG 可无 Key）。返回值统一为 `SearchResponse` / `FetchResponse` / `ImageSearchResponse` 结构（见各节与下方 DeepSeek/Brave 字段说明）；各供应商 `count` 上限和工具入参按自家规则在本地校验。

| 路由 / stdio `--provider` | Feature flag | 工具 | 上游鉴权头 | `count` 范围 |
|---|---|---|---|---|
| `/deepseek` | `deepseek` | `web_search`, `image_search`（文生图/以图搜图）, `web_fetch` | `Authorization: Bearer` | 1–50 |
| `/brave` | `brave` | `web_search` | `X-Subscription-Token` | 1–20 |
| `/tavily` | `tavily` | web_search, web_fetch | `Bearer` | 1–20 |
| `/kagi` | `kagi` | web_search, web_fetch | `Bearer` | 1–1024 |
| `/firecrawl` | `firecrawl` | web_search, web_fetch | `Bearer` | 1–50 |
| `/exa` | `exa` | web_search, web_fetch | `x-api-key` | 1–100 |
| `/bocha` | `bocha` | web_search | `Bearer` | 1–50 |
| `/zhipu` | `zhipu` | web_search | `Bearer` | 1–50（搜狗 10–50 步长10） |
| `/serper` | `serper` | web_search, image_search（文生图） | `X-API-KEY` | 1–50 |
| `/youcom` | `youcom` | web_search | `X-API-Key` | 1–100 |
| `/linkup` | `linkup` | web_search | `Bearer` | 1–20 |
| `/jina` | `jina` | web_search, web_fetch | `Bearer` | 1–20 |
| `/searxng` | `searxng` | web_search | `可选/无需 Key` | 1–50（本地截断） |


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

---

# 其他供应商详细参考

## Tavily（`POST /tavily`，stdio `--provider tavily`）

Feature flag：`tavily`。默认上游 Base URL `https://api.tavily.com`（`TAVILY_BASE_URL` / `--tavily-base-url` 覆盖）。面向 LLM 的网页搜索与网页正文提取，提供 `web_search` 与 `web_fetch`。

认证与配置：
- HTTP 模式：客户端携带 `Authorization: Bearer <Tavily API Key>`，服务端原样转发为上游 `Authorization: Bearer <key>`。
- stdio 模式：`TAVILY_API_KEY`（或 `--tavily-api-key`）。
- 本地 QPS：`WSM_TAVILY_SEARCH_QPS`（默认 `20`）、`WSM_TAVILY_FETCH_QPS`（默认 `25`）。缓存 provider 名为 `"tavily"`，搜索指纹包含 `SearchRequest` 与 Tavily 专属选项。

### 上游端点

| 能力 | 方法与路径 | 请求体 |
| --- | --- | --- |
| 搜索（`web_search`） | `POST {base}/search` | `query`, `max_results`, `search_depth`, `topic`, `time_range`, `include_raw_content` 等 |
| 正文提取（`web_fetch`） | `POST {base}/extract` | `{"urls":[url],"extract_depth":"basic","format":"markdown"}` |

### `web_search` 参数

| 参数 | 类型 | 默认 | 说明 / 限制 |
| --- | --- | --- | --- |
| `query` | string | 必填 | 1–10000 字符，不可全为空白；建议 400 字符以内 |
| `count` | integer | 上游默认 10 | 1–20（映射上游 `max_results`） |
| `need_content` | boolean | `false` | 为 `true` 时上游 `include_raw_content="markdown"`，填充 `content` 字段 |
| `search_depth` | string | `basic` | `basic` / `fast` / `ultra-fast` / `advanced` |
| `topic` | string | `general` | `general` / `news`（附带 `published_date`）/ `finance` |
| `time_range` | string | — | `day` / `week` / `month` / `year`（亦接受 `d` / `w` / `m` / `y`） |
| `include_domains` | string[] | — | 限定域名，最多 300 项（裸域名、无空白、无协议前缀） |
| `exclude_domains` | string[] | — | 排除域名，最多 150 项，格式同上 |
| `use_cache` | boolean | 服务端默认 | `false` 强制绕过缓存 |

上游固定发送 `include_favicon: true`。Brave 专用字段（`country`、`search_lang`、`freshness`、`safesearch`、`offset`）及 `ori_question`/`localization` 会被忽略。

### `web_fetch` 参数

| 参数 | 类型 | 默认 | 说明 / 限制 |
| --- | --- | --- | --- |
| `url` | string | 必填 | 仅 `http`/`https`，含主机名，不含用户名/密码，≤ 8192 字符 |
| `use_cache` | boolean | 服务端默认 | `false` 强制绕过缓存 |

### 结果映射

Search → `SearchResult`：
- `title` ← `title`，`url` ← `url`
- `snippet` ← `content`，`summary` ← `content`（为空时回退到截断至 2000 字符的 `raw_content`）
- `content` ← 仅 `need_content=true` 时的 `raw_content`，否则 `""`
- `site_name` ← `url` 的 host（去 `www.`），`site_icon` ← `favicon`，`date` ← `published_date`
- `rerank_score` / `authority` ← `null`（Tavily 0–1 `score` 不映射到 DeepSeek 0–3 量表）

Extract → `FetchResponse`：`title` ← 匹配请求 URL 的结果（否则首条结果）的 `title`，`content` ← `raw_content`。若 `results` 为空且 `failed_results` 含错误，返回不可重试的 `Error::Upstream`（`status: 200`，`code: "EXTRACT_FAILED"`），工具层表现为 `is_error: true`。

### 错误与重试

- 常见错误包 `{"detail":{"error":"..."}}`（以及 `{"error":{"code","message"}}`、FastAPI 422 `detail` 数组）由适配器规范化为清晰消息。
- 重试：408 / 429 / 5xx 及传输/超时错误按退避重试（429 遵守 `Retry-After`）；400 / 401 / 403 / 432–434 等其余 4xx 不重试。错误消息绝不包含 API Key。
---

## Kagi（`POST /kagi`，stdio `--provider kagi`）

Feature flag：`kagi`。默认上游 Base URL `https://kagi.com`（`KAGI_BASE_URL` 覆盖）。基于 Kagi 官方 v1 OpenAPI（仅 v1 接口，非旧版 `/api/v0/*`）。提供 `web_search` 与 `web_fetch`。

- 鉴权：客户端 `Authorization: Bearer <key>`（stdio 为 `KAGI_API_KEY`）原样作为上游 Bearer 头发送。
- 上游端点：`POST {base}/api/v1/search`（搜索）、`POST {base}/api/v1/extract`（提取）。
- 本地 QPS：`WSM_KAGI_SEARCH_QPS`（默认 `20`）、`WSM_KAGI_FETCH_QPS`（默认 `25`）。

### `web_search` 参数

| 字段 | 类型 | 默认 | 约束 / 映射 |
|---|---|---|---|
| `query` | string | 必填 | 1–10,000 Unicode 字符，非全空白（映射 `query`） |
| `count` | integer | 上游默认 | **1–1024**（Kagi `limit` 上限为 1024） |
| `country` | string | 上游默认 | 2 位 ISO 国家码，转大写映射 `filters.region` |
| `freshness` | string | — | `pd`/`pw`/`pm`/`py` 或 `YYYY-MM-DDtoYYYY-MM-DD`，映射 `filters.after`/`filters.before` |
| `safesearch` | string | — | `off` → `safe_search=false`；`moderate`/`strict` → `true` |
| `offset` | integer | 0 | 0–9，映射 1 基 `page = offset + 1` |
| `workflow` | string | `search` | `search` / `news` / `images` / `videos` / `podcasts`（决定读取 `data.search`/`news`/`image`/`video`/`podcast`） |
| `timeout` | number | 上游默认 | 0.5–4 秒，映射 `timeout` |
| `lens_id` | string | — | Kagi Lens ID 或分享 URL |
| `use_cache` | boolean | 服务端默认 | 缓存键包含统一请求与 Kagi 选项 |

`search_lang` 本地校验但不发送（v1 无语言过滤参数）。

### `web_fetch` 参数

| 字段 | 类型 | 必填 | 约束 / 说明 |
|---|---|---|---|
| `url` | string | 是 | HTTP/HTTPS、含主机、无 userinfo、≤ 8192 字符；**Kagi Extract 上游要求 HTTPS**，HTTP 会被上游拒绝 |
| `use_cache` | boolean | 否 | 单请求缓存控制（仅缓存非空正文） |

请求体 `{"pages":[{"url":"<url>"}],"format":"json"}`。`content` ← 对应 URL 的 `data[].markdown`；Extract 不返回标题，`title` 取 Markdown 首个非空行若是 H1（`# 标题`）则提取，否则 `""`。单页 `error` 且无 Markdown 时返回工具级错误。

### 结果映射

`web_search`：`title`/`url` 同名；`snippet` ← `snippet`（回退 `description`），`summary` 同 `snippet`；`content` ← `""`；`site_name` ← `props.group_id`（非空时）；`date` ← `time`；`site_icon`/`rerank_score`/`authority` 为 `null`（Kagi 的 `image` 是结果缩略图，不作为 favicon）。

### 错误与重试

- 错误封装 `{"meta":...,"data":null,"error":[{"code","url","message","location"}]}`（有时为 `errors` 数组），共享 `Error::from_upstream` 提取首个条目的 `message`/`code`。
- `400`/`401`/`403` 等 4xx 不重试；`408`/`429`/`5xx`/超时按共享策略退避重试（尊重 `Retry-After`）。错误信息不包含 API Key。
---

## Firecrawl（`POST /firecrawl`，stdio `--provider firecrawl`）

Feature flag：`firecrawl`。上游 Base URL 默认 `https://api.firecrawl.dev`（`FIRECRAWL_BASE_URL` 覆盖）。提供 `web_search` 与 `web_fetch`，使用 **v2 API**（v1 已下线返回 HTTP 410）。客户端 `Authorization: Bearer <key>` 原样转发为 Firecrawl Bearer 鉴权；stdio 使用 `FIRECRAWL_API_KEY`。

- 本地 QPS：`WSM_FIRECRAWL_SEARCH_QPS`（默认 `20`）、`WSM_FIRECRAWL_FETCH_QPS`（默认 `25`）。

### `web_search` 参数（`POST {base}/v2/search`）

| 参数 | 类型 | 必填 | 说明 |
| --- | --- | --- | --- |
| `query` | string | 是 | 1–500 字符，非全空白；支持 `site:`、`filetype:` 等操作符 |
| `count` | integer | 否 | 1–50（上游默认 10，上游最大 100，本服务上限 50） |
| `country` | string | 否 | 2 位 ISO 国家码，发送时转大写（默认 `US`） |
| `freshness` | string | 否 | `pd`/`pw`/`pm`/`py` 或 `YYYY-MM-DDtoYYYY-MM-DD`，映射为 Firecrawl `tbs`（`qdr:d` 等或 `cdr:1,cd_min:MM/DD/YYYY,...`） |
| `safesearch` | string | 否 | `off` / `moderate` / `strict`，映射为 `safe` 布尔值 |
| `need_content` | boolean | 否 | 默认 `false`；为 `true` 时发送 `scrapeOptions: {"formats":["markdown"]}` 并填充结果 `content` |
| `use_cache` | boolean | 否 | 单请求缓存控制 |

`search_lang` 本地校验但不转发；非 0 `offset` 本地拒绝（不支持分页）。

### `web_fetch` 参数（`POST {base}/v2/scrape`）

| 参数 | 类型 | 必填 | 说明 |
| --- | --- | --- | --- |
| `url` | string | 是 | HTTP/HTTPS、含 host、无 userinfo、≤ 8192 字符 |
| `use_cache` | boolean | 否 | 单请求缓存控制 |

请求体 `{"url":"...","formats":["markdown"]}`；结果 `content` ← `data.markdown`，`title` ← `data.metadata.title`（支持字符串或数组，数组以 `, ` 连接）。

### 结果映射与错误

- `title` ← `title`（回退 `metadata.title`），`snippet` ← `description`（回退约 300 字符 Markdown 摘要），`summary` ← `description`（回退 Markdown），`content` 仅 `need_content=true` 时有值；`site_name`/`site_icon`/`date` 取自 `metadata` 字段；`rerank_score`/`authority` 为 `null`。
- 本地非法参数（`InvalidParam`）和缺 Key（`MissingCredentials`）返回协议错误；非 2xx 和 2xx 中 `success:false` 或带 `error` 映射为上游错误（不含 Key）。`400/401/402/403/404` 不重试，`408/429/5xx` 退避重试（尊重 `Retry-After`）。
---

## Exa（`POST /exa`，stdio `--provider exa`）

Feature flag：`exa`。默认上游 Base URL `https://api.exa.ai`（`EXA_BASE_URL` 覆盖）。提供 `web_search` 与 `web_fetch`。

- 上游端点：`POST {base}/search` 和 `POST {base}/contents`
- 上游鉴权：`x-api-key: <key>`。HTTP 模式客户端的 `Authorization: Bearer <key>` 由适配器转换为 `x-api-key` 头；stdio 使用 `EXA_API_KEY`。
- 本地 QPS：`WSM_EXA_SEARCH_QPS`（默认 `20`）、`WSM_EXA_FETCH_QPS`（默认 `25`）。

### `web_search` 参数

| 参数 | 类型 / 范围 | 默认 | 说明 / Exa 字段 |
| --- | --- | --- | --- |
| `query` | string，1–10000 字符，非全空白 | 必填 | `query`；支持自然语言语义提问 |
| `count` | integer，1–100 | 10 | `numResults`（本地上限 100） |
| `search_type` | `auto` / `lite` / `deep-lite` / `deep` 等 | `auto` | `type`（`lite` 不支持 `summary`） |
| `category` | `company` / `publication` / `news` / `personal site` / `financial report` / `people` | — | `category` |
| `include_domains` / `exclude_domains` | string[]，≤1200 项 | — | `includeDomains` / `excludeDomains` |
| `start_published_date` / `end_published_date` | ISO 8601 日期/时间 | — | 起始不得晚于结束 |
| `country` | 2 位 ISO 国家码 | — | 转为大写 `userLocation` |
| `highlights` | boolean | `true` | `contents.highlights` |
| `highlights_max_characters` | integer，1–1000000 | — | 与 `highlights: false` 互斥 |
| `need_content` | boolean | `false` | 为 `true` 时请求 `contents.text` 并填充 `content` |
| `text_max_characters` | integer，1–1000000 | `20000` | 仅在 `need_content=true` 时生效 |
| `summary` | boolean | `false` | 请求 Exa LLM 摘要（额外计费） |
| `summary_query` | string，1–10000 字符 | — | 自定义摘要引导词，隐含启用摘要 |
| `use_cache` | boolean | 服务端默认 | 缓存键包含请求与 `ExaSearchOptions` |

Exa 搜索无分页，`offset`/`freshness`/`safesearch`/`search_lang`/`ori_question`/`localization` 被忽略。

### `web_fetch` 参数与结果映射

- 参数：`url`（HTTP/HTTPS、含 host、无 userinfo、**1–2048 字符**）、`use_cache`。
- 抓取固定发送 `{"urls":[url],"text":{"maxCharacters":100000}}`，取 `results[0].title`/`text`；若 `results` 为空（含 `statuses[]` 报告 URL 级失败）或缺 `text`，返回空 `FetchResponse` 且不写入缓存。
- Search 映射：`snippet` ← `highlights` 拼接（无则取 `text` 前 300 字符加 `…`），`summary` ← `summary` 或 highlights + `text` 前 600 字符，`content` ← 仅 `need_content=true` 时的 `text`，`site_name` ← `author` 或 URL host，`site_icon` ← `favicon`，`date` ← `publishedDate`，`rerank_score`/`authority` 为 `null`。

### 错误、重试与限流

- Exa 错误体 `{"requestId":"...","error":"...","tag":"..."}`，`error` 字符串直接透出且不包含 API Key。
- `400/401/402/403/404` 不重试；`429` 与 `5xx` 自动重试（429 尊重 `Retry-After`）。官方 QPS 按套餐 10–50 不等，本地默认搜索 20 QPS、抓取 25 QPS，可通过 `WSM_EXA_SEARCH_QPS` 按套餐调整。
---

## 博查 AI Search（`POST /bocha`，stdio `--provider bocha`）

Feature flag：`bocha`。上游 Base URL 默认 `https://api.bochaai.com`（环境变量 `BOCHA_BASE_URL`，官方文档域名 `https://api.bocha.cn` 同样可用）。

认证与传输：客户端 `Authorization: Bearer <key>` 原样转发为博查 `Authorization: Bearer <key>`（`UpstreamClient::post_json`）。stdio 模式使用 `BOCHA_API_KEY`。

- 上游端点：`POST {base}/v1/web-search`
- `/bocha` **只暴露 `web_search`**（博查无公开网页抓取接口）。
- 本地环境变量：`BOCHA_API_KEY`（stdio 模式）、`BOCHA_BASE_URL`、`WSM_BOCHA_SEARCH_QPS`（默认 `20`）。

### `web_search` 参数

| 参数 | 类型 | 必填 | 说明 |
| --- | --- | --- | --- |
| `query` | string | 是 | 搜索词，1–10000 个 Unicode 字符，不能全为空白 |
| `count` | integer | 否 | 返回条数，1–50（博查默认 10；实际返回数量可能小于指定值） |
| `freshness` | string | 否 | 时间范围：`noLimit`（默认）、`oneDay`、`oneWeek`、`oneMonth`、`oneYear`、单日 `YYYY-MM-DD` 或区间 `YYYY-MM-DD..YYYY-MM-DD` |
| `summary` | boolean | 否 | 是否返回长文本摘要，默认 `true`；设为 `false` 时不请求摘要 |
| `include` | string | 否 | 限定搜索域名，多个域名用 `\|` 或 `,` 分隔，最多 100 个（如 `qq.com,m.163.com`） |
| `exclude` | string | 否 | 排除搜索域名，格式同 `include`，最多 100 个 |
| `use_cache` | boolean | 否 | 是否使用服务端结果缓存（需服务端启用缓存）；`false` 强制跳过缓存 |

本地校验在请求上游前执行，非法参数直接作为 MCP 协议错误返回（`query` 长度/空白、`count` 不在 1–50、`freshness` 取值或日期格式不合法、`include`/`exclude` 为空或超过 100 项等）。

### 结果映射

| 统一字段 | 博查字段 | 说明 |
| --- | --- | --- |
| `title` | `name` | 网页标题 |
| `url` | `url` | 网页原始地址 |
| `snippet` | `snippet` | 简短描述 |
| `summary` | `summary` | 长文本摘要；缺失或为空时回退到 `snippet` |
| `content` | — | 恒为空字符串（博查摘要不是网页正文） |
| `site_name` | `siteName` | 缺失或为空时回退到 `displayUrl` |
| `site_icon` | `siteIcon` | 网站图标 |
| `date` | `datePublished` / `dateLastCrawled` | 取第一个非空值 |
| `rerank_score` / `authority` | — | 恒为 `null` |

响应中 `data`、`webPages`、`value` 缺失或为 `null` 时按空结果处理。

### 错误与重试

- 错误响应结构：`{"code": "401", "message": "Invalid API KEY", "log_id": "..."}`。
- 常见状态码：`400` 参数错误、`401` Key 无效、`403` 余额不足、`404` 路径错误（均不重试）；`429` 限流、`5xx` 服务端错误按共享策略重试（尊重 `Retry-After`）。
- HTTP 200 但业务 `code` ≠ 200 时 adapter 识别为上游错误并携带 `message`/`msg`，不会当成空结果返回。错误信息不包含 API Key。
---

## 智谱 AI Web Search（`POST /zhipu`，stdio `--provider zhipu`）

Feature flag：`zhipu`。上游 Base URL 默认 `https://open.bigmodel.cn`（`ZHIPU_BASE_URL` 覆盖）。上游端点 `POST {base}/api/paas/v4/web_search`，`Authorization: Bearer <key>` 转发（现代 API Key 直接使用 Bearer，无需旧版 JWT 签名）。仅暴露 **`web_search`**（无页面抓取工具）。stdio 模式读取 `ZHIPU_API_KEY`，本地限流 `WSM_ZHIPU_SEARCH_QPS`（默认 `20`）。

### `web_search` 参数

| 工具参数 | 智谱字段 | 必填 | 说明 |
| --- | --- | --- | --- |
| `query` | `search_query` | 是 | 1–70 个 Unicode 字符，不能全为空白（官方 `maxLength: 70`，本地校验） |
| `count` | `count` | 否 | 1–50，默认 10；当 `search_engine=search_pro_sogou` 时仅允许 `10`/`20`/`30`/`40`/`50` |
| `search_engine` | `search_engine` | 否 | `search_std` / `search_pro`（默认）/ `search_pro_sogou` / `search_pro_quark` |
| `search_recency_filter` | `search_recency_filter` | 否 | `oneDay` / `oneWeek` / `oneMonth` / `oneYear` / `noLimit`（默认） |
| `content_size` | `content_size` | 否 | `medium`（默认）或 `high`（更详细） |
| `use_cache` | — | 否 | 单请求缓存控制 |

内部固定发送 `search_intent: false`。本地参数校验在限流、缓存与 HTTP 调用之前执行。

### 结果映射

- `title` ← `title`，`url` ← `link`（空白 `link` 的结果丢弃）
- `snippet` ← `content` 前 200 个 Unicode 字符（UTF-8 安全截断），`summary` ← `content` 全文
- `content` ← 恒为 `""`（Web Search API 不返回整页正文）
- `site_name` ← `media`（空串转 `null`），`site_icon` ← `icon`，`date` ← `publish_date`
- `rerank_score` / `authority` 恒为 `null`；`search_result` 缺失或为空时返回空 `results`

### 错误与重试

- 错误响应体 `{"error":{"code":"...","message":"..."}}`（兼容字符串与数字 `code`）。
- 常见状态码：`401`（认证失败/过期）、`400`/`403`（参数或权限错误）不重试；`408`/`429`（如 `1302` 速率限制）/`5xx`/超时按共享策略重试（最多 2 次，尊重 `Retry-After`）。
- 若 HTTP 200 响应体仍携带 `error` 对象，作为不可重试的上游错误返回；业务码如 `1701`（并发上限）、`1702`（无可用引擎）、`1703`（引擎未返回数据）。错误消息不包含 API Key。
---

## Serper.dev / Google（`POST /serper`，stdio `--provider serper`）

Feature flag：`serper`。上游 Base URL 默认 `https://google.serper.dev`（`SERPER_BASE_URL` 覆盖）。基于 Serper.dev 的 Google SERP API 提供网页搜索与图片搜索，仅暴露 **`web_search`** 与 **`image_search`**（无 `web_fetch`）。

- 上游端点：`POST {base}/search`（网页）、`POST {base}/images`（图片）。
- 鉴权转换：客户端发送 `Authorization: Bearer <Serper Key>`（stdio 为 `SERPER_API_KEY`），适配器转换为上游 `X-API-KEY: <key>`。
- 本地限流：`web_search` 与 `image_search` 共用 `serper_search_limiter`（同一 Serper 配额，`WSM_SERPER_SEARCH_QPS` 默认 `20`）。

### `web_search` 参数

| 参数 | 类型 | 默认 | 说明 |
|---|---|---|---|
| `query` | string | 必填 | 1–2000 Unicode 字符，非空白；支持 `site:`、`"phrase"` 等 Google 运算符 |
| `count` | integer | 10 | 1–50（本地上限；Serper `num` 上游最大 100） |
| `country` | string | `us` | 2 位 ISO 国家码，大小写不敏感，发送时小写化为 `gl` |
| `search_lang` | string | `en` | 界面语言码（2–8 位字母/数字/`-`，如 `en`、`zh-cn`），小写化为 `hl` |
| `page` | integer | 1 | 1–10，1 基页码（映射 `page`） |
| `use_cache` | boolean | 服务端默认 | `false` 强制跳过缓存 |

### `image_search` 参数（仅文生图）

| 参数 | 类型 | 默认 | 说明 |
|---|---|---|---|
| `query` | string | 必填 | 1–2000 Unicode 字符，非空白 |
| `count` | integer | 10 | 1–50 |
| `country` | string | `us` | 2 位国家码，小写化为 `gl` |
| `search_lang` | string | `en` | 语言码，小写化为 `hl` |
| `use_cache` | boolean | 服务端默认 | 单请求缓存控制 |

Serper 不支持以图搜图：若通过统一接口请求 `ImageToImage` 模式会在本地返回 `InvalidParam`，不发起上游请求。

### 结果映射

- `web_search`（`organic[]`）：`title` ← `title`，`url` ← `link`，`snippet`/`summary` ← `snippet`，`content` ← `""`，`site_name` ← `link` 域名（去 `www.`），`date` ← `date`（如 `"1 day ago"`），`site_icon`/`rerank_score`/`authority` 为 `null`。
- `image_search`（`images[]`）：`image.originurl` 和 `image.url` ← `imageUrl`（**直接图片 URL**，非带过期时间的临时链接），`image.thumbnail_url` ← `thumbnailUrl`（Google 缩略图），`image.image_alt` ← `title`；`url` ← `link`（源页面 URL），`snippet` ← `source`，`summary` ← `"source — title"`，`site_name` ← `source`，`content` ← `[]`。

### 错误与重试

错误体为扁平 JSON `{"message":"Unauthorized...","statusCode":403}`，`Error::from_upstream` 提取顶层 `message`。`400/401/403` 不重试；`429`（Serper 不发 `Retry-After`）和 `5xx`/超时按默认策略重试。错误消息不含 Key。
---

## You.com（`POST /youcom`，stdio `--provider youcom`）

Feature flag：`youcom`。上游 Base URL 默认 `https://ydc-index.io`（`YOUCOM_BASE_URL` 覆盖）。仅暴露 **`web_search`**（无抓取/图片搜索）。

- 上游端点：`GET {base}/v1/search`（官方现推荐 POST `/v1/search`，但 GET 仍可用）。
- 鉴权：客户端 `Authorization: Bearer <key>` 由适配器转换为上游 `X-API-Key: <key>` 头；stdio 使用 `YOUCOM_API_KEY`。
- 本地限流：`WSM_YOUCOM_SEARCH_QPS`（默认 `20`）。

### `web_search` 参数

| 参数 | 类型 | 必填 | 说明 |
|---|---|---|---|
| `query` | string | 是 | 1–10000 字符；支持 `site:`、`filetype:`、引号短语等操作符 |
| `count` | integer | 否 | **1–100**，默认 10 |
| `country` | string | 否 | 两位国家码（`US`/`CN` 等，不支持 `ALL`），发送时转大写 |
| `search_lang` | string | 否 | BCP 47 语言码（2–8 字符如 `zh-hans`），映射为上游 `language` 并转大写 |
| `freshness` | string | 否 | `day` / `week` / `month` / `year` 或 `YYYY-MM-DDtoYYYY-MM-DD`（注意不是 Brave 的 `pd`/`pw`） |
| `safesearch` | string | 否 | `off` / `moderate` / `strict` |
| `offset` | integer | 否 | 0–9 |
| `use_cache` | boolean | 否 | 单请求缓存控制 |

### 结果映射

解析 `results.web`（缺失默认空数组）：`title`/`url` 同名；`snippet` ← `description`（缺失取首个非空 `snippets`）；`summary` ← `description` + `snippets` 换行拼接；`content` ← `""`（GET 不返回正文）；`site_icon` ← `favicon_url`；`date` ← `page_age`；`site_name`/`rerank_score`/`authority` 为 `null`。

### 错误与重试

`401`/`402`/`403`/`422` 等 4xx 不重试（401 为 `detail`、402 为 `error`/`message` 格式均可解析）；`429`/`5xx`/超时/传输错误按共享策略重试。错误信息不含 API Key。
---

## Linkup（`POST /linkup`，stdio `--provider linkup`）

Feature flag：`linkup`。上游 Base URL 默认 `https://api.linkup.so`（`LINKUP_BASE_URL` 覆盖）。上游端点 `POST {base}/v1/search`，`Authorization: Bearer` 转发。`/linkup` 仅暴露 **`web_search`**。

- 环境变量：`LINKUP_API_KEY`（stdio）、`LINKUP_BASE_URL`、`WSM_LINKUP_SEARCH_QPS`（本地默认 `20`；Linkup 官方文档默认组织限额约 10 QPS，如遇到 429 可将该环境变量调为 `10`）。

### `web_search` 参数

| 字段 | 类型 | 默认值 | 说明 / 限制 |
|---|---|---|---|
| `query` | string | 必填 | 1–10,000 Unicode 字符，非全空白（映射上游 `q`）。 |
| `count` | integer | 上游默认 `10` | **1–20**（映射上游 `maxResults`）。 |
| `depth` | string | `standard` | `flash`（低延迟 Alpha，关键词）/ `fast`（约 1s 单次检索）/ `standard`（单轮 agentic，1–3s）/ `deep`（多轮搜索+抓取，5–30s，成本最高）。 |
| `from_date` | string | — | 起始发布日期 `YYYY-MM-DD`（须晚于 `1970-01-01`）。 |
| `to_date` | string | — | 结束发布日期 `YYYY-MM-DD`；与 `from_date` 同用时须晚于 `from_date`。 |
| `include_domains` | string[] | — | 仅搜索这些裸域名，最多 100 条；不含 scheme/路径/空白。 |
| `exclude_domains` | string[] | — | 排除裸域名；格式同上。 |
| `max_tokens_per_snippet` | integer | — | 每条 snippet 的近似 token 上限（正整数 ≥1）。 |
| `need_content` | boolean | `false` | 为 `true` 时把 Linkup `content` 同时写入结果 `content` 字段；`summary` 始终包含完整 `content`。 |
| `use_cache` | boolean | — | 单请求缓存控制。 |

固定发送上游字段：`outputType: "searchResults"`、`includeImages: false`。

### 结果映射

- `title` ← `name`（兼容 `title`）、`url` ← `url`
- `snippet` ← `content`（≤400 字符取全文，否则取前 200 字符）
- `summary` ← 完整 `content`（Linkup 抽取的查询相关文本，适合模型阅读）
- `content` ← 仅 `need_content=true` 时填 `content`（查询相关片段，不保证整页正文）
- `site_name` ← URL host（去 `www.`），`site_icon` ← `favicon`，`date` ← `publishedAt`
- `rerank_score`、`authority` 恒为 `null`
- `type` 非文本/web 类（如 `image`）或 `url` 为空的结果会被跳过。

### 错误与重试

错误 envelope `{"statusCode":400,"error":{"code":"...","message":"...","details":[...]}}` 或顶层 `{"message":...}`，现有 `Error::from_upstream` 可直接提取。`408/429/5xx`/超时/传输错误自动重试；`400/401/402` 及其他 4xx 不重试（注意 Linkup 的 `429` 也可能表示余额不足，重试耗尽后应检查余额）。
---

## Jina Reader / Search（`POST /jina`，stdio `--provider jina`）

Feature flag：`jina`。上游地址：Reader `https://r.jina.ai`（`JINA_BASE_URL` 覆盖）、Search `https://s.jina.ai`（`JINA_SEARCH_BASE_URL` 覆盖）。提供 `web_search` 与 `web_fetch`。

- 鉴权：客户端 `Authorization: Bearer <key>`（stdio 为 `JINA_API_KEY`）原样转发为上游 Bearer 头。`s.jina.ai` 搜索必须带 Key；`r.jina.ai` 匿名可用但限额更低（适配器始终发送调用方 Key）。
- 官方限额参考：Reader 500 RPM（带 Key）/ 20 RPM（匿名），Search 100 RPM。本地 QPS：`WSM_JINA_SEARCH_QPS`（默认 `20`）、`WSM_JINA_FETCH_QPS`（默认 `25`）。
- JSON 返回由 `Accept: application/json`（`UpstreamClient` 始终发送）控制。

### 上游端点

| 工具 | 上游请求 |
|---|---|
| `web_search` | `GET {search_base}/{百分号编码后的 query}`，如 `https://s.jina.ai/rust%20async` |
| `web_fetch` | `GET {reader_base}/{目标 URL}`（目标 URL 原样追加，查询串保留为外层请求查询串） |

### `web_search` 参数

| 字段 | 类型 | 默认 | 约束 / 说明 |
|---|---|---|---|
| `query` | string | 必填 | 1–10,000 Unicode 字符，非空白；作为单个路径段百分号编码（`?`、`#`、`/`、空格、中文均编码） |
| `count` | integer | 10 | **1–20**（Jina 上限 20），映射查询参数 `num` |
| `need_content` | boolean | `false` | `false` 时发送 `X-Respond-With: no-content`（更快，`content` 为空）；`true` 时返回页面正文到 `content` |
| `country` | string | — | 两位国家码，映射 `gl` |
| `search_lang` | string | — | 语言码，映射 `hl` |
| `use_cache` | boolean | — | 单请求缓存控制 |

结果映射（响应外层 `{"code":200,"status":20000,"data":[...]}`）：
- `title` ← `title`，`url` ← `url`（空则回退 `finalUrl`）
- `snippet` ← `description`（为空时取 `content` 前 200 字符），`summary` ← 非空 `content` 否则 `description`
- `content` ← 仅 `need_content=true` 时为 `content`，否则 `""`
- `date` ← `publishedTime`；`site_name`、`site_icon`、`rerank_score`、`authority` 为 `null`

### `web_fetch` 参数

| 字段 | 类型 | 必填 | 约束 / 说明 |
|---|---|---|---|
| `url` | string | 是 | HTTP/HTTPS、含主机、无 userinfo、≤ 8192 字符 |
| `use_cache` | boolean | 否 | 单请求缓存控制 |

结果 `{"title":"...","content":"<Markdown>"}`，取自 `data.title` 和 `data.content`（响应外层 `{code, status, data:{...}}`）。

### 错误与重试

- 非 2xx 错误体如 `{"data":null,"code":401,"name":"AuthenticationRequiredError","message":"..."}`，`Error::from_upstream` 解析顶层 `message` 与数字 `code`。
- HTTP 200 但错误信封 `code` 非 2xx 时适配器检查 `code` 并返回 `Error::Upstream`，不会静默返回空结果。
- `401/402/403/422` 不重试；`429`/`5xx`/超时按通用策略重试。错误消息不含 Key。
---

## SearXNG（自托管元搜索，`POST /searxng`，stdio `--provider searxng`）

Feature flag：`searxng`。上游 Base URL 默认 `http://127.0.0.1:8888`（`SEARXNG_BASE_URL` 覆盖）。上游端点 `GET {base}/search`。仅暴露 **`web_search`**。

### 鉴权（默认无需 Key）

- HTTP 客户端调用 `/searxng` 可以**完全省略 `Authorization` 头**。未提供 Key 时服务端用固定哨兵标识仅在本地做限流分桶与缓存分桶，**绝不会向实例发送 `Authorization` 头**。
- 若 SearXNG 部署在需要鉴权的反向代理之后，客户端也可发送 `Authorization: Bearer <token>`（stdio 设置 `SEARXNG_API_KEY`），该 token 会原样作为上游 Bearer 头转发，并按 token 隔离缓存与限流。

### 实例配置要求

必须在 SearXNG 实例的 `settings.yml` 中启用 JSON 格式，否则 `/search?format=json` 会返回 403 或 HTML（本服务将非 JSON 响应报为解码错误）：

```yaml
search:
  formats:
    - html
    - json
```

### `web_search` 参数

| 参数 | 映射 / 约束 | 说明 |
| --- | --- | --- |
| `query` | `q` | 1–10000 Unicode 字符，非全空白 |
| `count` | 本地截断，1–50 | SearXNG 无统一 `count` 参数：拉取默认页后在本地 `truncate(count)`，不向实例发送 |
| `search_lang` | `language` | 2–10 个非空白字符（如 `zh-CN`、`en`） |
| `safesearch` | `safesearch` | `off`→`0`、`moderate`→`1`、`strict`→`2` |
| `offset` | `pageno` | 0–99（0 基偏移），映射为 1 基 `pageno = offset + 1` |
| `use_cache` | — | 单请求缓存控制（匿名请求共享本地匿名缓存桶） |

### 结果映射与限流

- `title` ← `title`，`url` ← `url`（空 `url` 条目跳过），`snippet`/`summary` ← `content`（缺省 `""`），`content` ← `""`
- `site_name` ← `engine` → `engines` 首个非空元素 → URL host，`date` ← `publishedDate`（字符串/数字透传）
- `site_icon`、`rerank_score`、`authority` 恒为 `null`（SearXNG 的 `img_src`/`thumbnail` 是预览图，不作为站点图标）
- 本地限流 `WSM_SEARXNG_SEARCH_QPS`（默认 `20`）；stdio 可选 Key `SEARXNG_API_KEY`。
