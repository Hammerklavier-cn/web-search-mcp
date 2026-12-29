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
#   - If you expose the MCP endpoint under a non-loopback hostname, set
#     WSM_ALLOWED_HOSTS (comma-separated) for the Host-header allowlist.
#   - Note: reqwest is built without system-proxy support, so HTTP(S)_PROXY
#     environment variables are not honored.
#
# Example (HTTP):
#   docker run --rm -p 8080:8080 web-search-mcp:0.1.0
#
# Example (stdio; provider key comes from the environment, pass -i for stdin):
#   docker run --rm -i -e DEEPSEEK_API_KEY \
#     web-search-mcp:0.1.0 --transport stdio --provider deepseek
#
# Release binary is built with the committed Cargo.lock and default features
# (deepseek, brave, http, stdio). `scripts/build-docker.sh` is the supported
# wrapper; `tests/` is not needed to build the release binary.

# ---------- Builder ----------
FROM rust:1-bookworm AS builder

# ferritls-rustls `simd` feature uses core::simd (portable_simd), nightly-only
# unless opted in. .cargo/config.toml already sets this; keep it here as well.
ENV RUSTC_BOOTSTRAP=1
WORKDIR /build

COPY Cargo.toml Cargo.lock ./
COPY .cargo ./.cargo
COPY src ./src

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

# Shell form: ${WSM_LISTEN##*:} is expanded at container runtime so overriding
# WSM_LISTEN's port via -e WSM_LISTEN=... also updates the healthcheck port.
HEALTHCHECK --interval=30s --timeout=3s --start-period=5s --retries=3 \
    CMD curl -fsS "http://127.0.0.1:${WSM_LISTEN##*:}/healthz" >/dev/null || exit 1

# exec form: signals (e.g. SIGTERM) go straight to the server process (PID 1);
# no CMD on purpose so extra arguments (e.g. --transport stdio) are passed through
# while the binary's own default transport remains HTTP.
ENTRYPOINT ["/usr/local/bin/web-search-mcp"]
