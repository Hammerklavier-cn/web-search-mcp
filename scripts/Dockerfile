# syntax=docker/dockerfile:1
#
# web-search-mcp container image (multi-stage, pure-Rust TLS; no OpenSSL needed).
#
# Build (context MUST be the repository root):
#   docker build -f scripts/Dockerfile -t web-search-mcp:0.1.0 .
#   # or simply:
#   scripts/build-docker.sh
#
# Base images:
#   Builder uses `rust:1-bookworm` (stable 1.x, follows latest stable).
#   Runtime uses `debian:bookworm-slim` (same Debian 12 / glibc as builder).
#   Pin a specific patch tag (e.g. rust:1.88-bookworm) if you need reproducibility.
#
# Runtime defaults:
#   - Listens on HTTP 0.0.0.0:8080 (WSM_LISTEN is overridden from the binary's
#     127.0.0.1 default so the port is reachable from outside the container).
#   - HTTP mode is multi-tenant: API keys are supplied per request by the client
#     via `Authorization: Bearer <key>`. No API keys are baked into the image.
#     Routes: POST /deepseek, POST /brave, GET /healthz (used by HEALTHCHECK).
#   - The embedded Web UI (built from web/ with Trunk and compiled into the
#     binary) is served at GET / alongside /api/info and static SPA assets.
#     Pass `--no-web` (or -e WSM_WEB_ENABLED=false) to disable it at runtime.
#   - If you expose the MCP endpoint under a non-loopback hostname, set
#     WSM_ALLOWED_HOSTS (comma-separated) for the Host-header allowlist.
#   - Note: reqwest is built without system-proxy support, so HTTP(S)_PROXY
#     environment variables are not honored.
#
# Example (HTTP):
#   docker run --rm -p 8080:8080 web-search-mcp:0.1.0
#   # open http://localhost:8080/ for the embedded Web UI
#
# Example (stdio; provider key comes from the environment, pass -i for stdin):
#   docker run --rm -i -e DEEPSEEK_API_KEY \
#     web-search-mcp:0.1.0 --transport stdio --provider deepseek
#
# Release binary is built with the committed Cargo.lock and default features
# (deepseek, brave, http, stdio, web). `scripts/build-docker.sh` is the supported
# wrapper; `tests/` is not needed to build the release binary.

# ---------- Web UI builder (Leptos CSR -> web/dist) ----------
FROM rust:1-bookworm AS web-builder

ENV RUSTC_BOOTSTRAP=1
RUN rustup target add wasm32-unknown-unknown

# Install prebuilt musl Trunk binary (avoids a slow source build of Trunk).
ARG TRUNK_VERSION=0.22.3
RUN curl -fSL --retry 3 \
      "https://github.com/trunk-rs/trunk/releases/download/v${TRUNK_VERSION}/trunk-x86_64-unknown-linux-musl.tar.gz" \
      -o /tmp/trunk.tar.gz \
    && tar -xzf /tmp/trunk.tar.gz -C /usr/local/bin trunk \
    && chmod 0755 /usr/local/bin/trunk \
    && rm -f /tmp/trunk.tar.gz \
    && trunk --version

WORKDIR /build/web
COPY web/Cargo.toml web/Cargo.lock web/Trunk.toml web/index.html ./
COPY web/src ./src
COPY web/styles ./styles
COPY web/favicon.svg ./favicon.svg

RUN trunk build --release --locked

# ---------- Builder ----------
FROM rust:1-bookworm AS builder

# ferritls-rustls `simd` feature uses core::simd (portable_simd), nightly-only
# unless opted in. .cargo/config.toml already sets this; keep it here as well.
ENV RUSTC_BOOTSTRAP=1
WORKDIR /build

COPY Cargo.toml Cargo.lock build.rs ./
COPY .cargo ./.cargo
COPY src ./src
COPY --from=web-builder /build/web/dist ./web/dist

RUN cargo build --release --locked

# ---------- Runtime ----------
FROM debian:bookworm-slim

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl \
    && rm -rf /var/lib/apt/lists/*

# Non-root system user/group with fixed IDs.
RUN groupadd --system --gid 10001 web-search-mcp \
    && useradd --system --uid 10001 --gid 10001 --no-create-home \
       --shell /usr/sbin/nologin web-search-mcp

COPY --from=builder --chmod=0755 /build/target/release/web-search-mcp /usr/local/bin/web-search-mcp

# Bind all interfaces inside the container; logs go to stderr (RUST_LOG filter).
ENV WSM_LISTEN=0.0.0.0:8080 \
    RUST_LOG=info

EXPOSE 8080
USER 10001:10001

# Shell form: expanded at container runtime so overriding WSM_LISTEN's port
# (including a comma-separated address list) also updates the healthcheck port.
HEALTHCHECK --interval=30s --timeout=3s --start-period=5s --retries=3 \
    CMD first="${WSM_LISTEN%%,*}"; curl -fsS "http://127.0.0.1:${first##*:}/healthz" >/dev/null || exit 1

# exec form: signals (e.g. SIGTERM) go straight to the server process (PID 1);
# no CMD on purpose so extra arguments (e.g. --transport stdio) are passed through
# while the binary's own default transport remains HTTP.
ENTRYPOINT ["/usr/local/bin/web-search-mcp"]
