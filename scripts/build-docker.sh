#!/usr/bin/env bash
# Build (and optionally push) the web-search-mcp container image.
#
# Self-contained: resolves the repository root and package version from
# Cargo.toml with POSIX tools only, then drives `docker buildx build` (or falls
# back to `docker build`). The Docker build context is the repository root.
set -euo pipefail

SCRIPT_DIR=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
REPO_ROOT=$(cd -- "$SCRIPT_DIR/.." && pwd)

PROG=$(basename -- "${BASH_SOURCE[0]}")

die() {
    printf 'error: %s\n' "$*" >&2
    exit 1
}
die_usage() {
    printf 'error: %s\n' "$*" >&2
    printf "Try '%s --help' for more information.\n" "$PROG" >&2
    exit 2
}

usage() {
    cat <<EOF
Usage: $PROG [OPTIONS]

Build the web-search-mcp container image using scripts/Dockerfile with the
repository root as the Docker build context.

Options:
  --tag <name:tag>        Image tag; may be repeated. Default if none given:
                          web-search-mcp:<version> (version from Cargo.toml).
  --platform <plat>       Target platform passed to docker buildx/build
                          (default: linux/amd64).
  --push                  Push the built image(s) to a registry instead of
                          loading them into the local daemon (never passes
                          both --load and --push).
  --no-cache              Do not use the Docker build cache.
  --pull                  Always attempt to pull a newer base image.
  --build-arg KEY=VALUE   Build argument; may be repeated.
  -f, --file <path>       Dockerfile path. Relative paths are resolved against
                          the current working directory. A bare/default path
                          is \$REPO_ROOT/scripts/Dockerfile.
                          (default: $REPO_ROOT/scripts/Dockerfile)
  --context <dir>         Build context directory. Relative paths are resolved
                          against the current working directory.
                          (default: $REPO_ROOT)
  --dry-run               Print the docker command that would run (with shell
                          quoting) and exit 0. Does not execute docker and does
                          not require docker or a running daemon. Assumes the
                          buildx path.
  -h, --help              Show this help and exit.

Notes:
  - Prefers \`docker buildx build\` when \`docker buildx version\` succeeds:
    uses \`--load\` by default, or \`--push\` with --push.
  - Without buildx, falls back to \`docker build\` (+ \`docker push\` per tag
    when --push is given).
  - The image serves HTTP on 0.0.0.0:8080 by default. HTTP mode is
    multi-tenant: provider API keys are passed per request via
    \`Authorization: Bearer <key>\` and are never baked into the image.
  - Set WSM_ALLOWED_HOSTS (comma-separated) when exposing the MCP endpoint
    under a non-loopback hostname (Host-header allowlist).
  - \`--opt=value\` forms are also accepted for options that take a value.

Examples:
  $PROG
  $PROG --tag registry.example.com/me/web-search-mcp:0.1.0 --tag web-search-mcp:latest
  $PROG --platform linux/arm64 --tag web-search-mcp:arm64 --no-cache --pull
  $PROG --push --tag ghcr.io/me/web-search-mcp:0.1.0 \\
        --build-arg KEY=VALUE
  $PROG --dry-run --push --tag example/web-search-mcp:dev

After a successful build:
  docker run --rm -p 8080:8080 web-search-mcp:0.1.0
  docker run --rm -i -e DEEPSEEK_API_KEY web-search-mcp:0.1.0 \\
        --transport stdio --provider deepseek
EOF
}

require_value() {
    # $1 = option name, $2 = remaining arg count
    if [[ $2 -lt 2 ]]; then
        die_usage "option '$1' requires a value"
    fi
}

# ---------- Parse arguments ----------
TAGS=()
PLATFORM="linux/amd64"
PUSH=0
NO_CACHE=0
PULL=0
BUILD_ARGS=()
DOCKERFILE="$REPO_ROOT/scripts/Dockerfile"
CONTEXT="$REPO_ROOT"
DRY_RUN=0

while [[ $# -gt 0 ]]; do
    case "$1" in
        --tag)
            require_value "$1" $#
            shift
            [[ -n "$1" ]] || die_usage "option '--tag' requires a non-empty value"
            TAGS+=("$1")
            shift
            ;;
        --tag=*)
            val=${1#*=}
            [[ -n "$val" ]] || die_usage "option '--tag' requires a non-empty value"
            TAGS+=("$val")
            shift
            ;;
        --platform)
            require_value "$1" $#
            shift
            [[ -n "$1" ]] || die_usage "option '--platform' requires a non-empty value"
            PLATFORM="$1"
            shift
            ;;
        --platform=*)
            val=${1#*=}
            [[ -n "$val" ]] || die_usage "option '--platform' requires a non-empty value"
            PLATFORM="$val"
            shift
            ;;
        --push)
            PUSH=1
            shift
            ;;
        --no-cache)
            NO_CACHE=1
            shift
            ;;
        --pull)
            PULL=1
            shift
            ;;
        --build-arg)
            require_value "$1" $#
            shift
            [[ -n "$1" ]] || die_usage "option '--build-arg' requires a non-empty value"
            BUILD_ARGS+=("$1")
            shift
            ;;
        --build-arg=*)
            val=${1#*=}
            [[ -n "$val" ]] || die_usage "option '--build-arg' requires a non-empty value"
            BUILD_ARGS+=("$val")
            shift
            ;;
        -f|--file)
            opt=$1
            require_value "$opt" $#
            shift
            [[ -n "$1" ]] || die_usage "option '$opt' requires a non-empty value"
            DOCKERFILE="$1"
            shift
            ;;
        --file=*)
            val=${1#*=}
            [[ -n "$val" ]] || die_usage "option '--file' requires a non-empty value"
            DOCKERFILE="$val"
            shift
            ;;
        --context)
            require_value "$1" $#
            shift
            [[ -n "$1" ]] || die_usage "option '--context' requires a non-empty value"
            CONTEXT="$1"
            shift
            ;;
        --context=*)
            val=${1#*=}
            [[ -n "$val" ]] || die_usage "option '--context' requires a non-empty value"
            CONTEXT="$val"
            shift
            ;;
        --dry-run)
            DRY_RUN=1
            shift
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        --)
            shift
            if [[ $# -gt 0 ]]; then
                die_usage "unexpected argument: $1"
            fi
            ;;
        *)
            die_usage "unknown argument: $1"
            ;;
    esac
done

# ---------- Resolve version and default tag ----------
read_version() {
    awk -F'"' '
        /^\[package\][[:space:]]*$/ { p = 1; next }
        /^\[/ { p = 0 }
        p && /^version[[:space:]]*=/ { print $2; exit }
    ' "$REPO_ROOT/Cargo.toml"
}

if [[ ${#TAGS[@]} -eq 0 ]]; then
    VERSION=$(read_version)
    if [[ -z "$VERSION" ]]; then
        die "could not determine package version from $REPO_ROOT/Cargo.toml"
    fi
    TAGS+=("web-search-mcp:$VERSION")
fi

for tag in "${TAGS[@]}"; do
    if [[ -z "$tag" || "$tag" =~ [[:space:]] ]]; then
        die_usage "invalid --tag '$tag': must be non-empty and contain no whitespace"
    fi
done
if [[ "$PLATFORM" =~ [[:space:]] ]]; then
    die_usage "invalid --platform '$PLATFORM': must not contain whitespace"
fi

# ---------- Resolve paths (relative paths are relative to cwd) ----------
abs_path() {
    local p=$1
    case "$p" in
        /*|[A-Za-z]:[\\/]*) printf '%s\n' "$p" ;;
        *) printf '%s\n' "$PWD/$p" ;;
    esac
}
DOCKERFILE=$(abs_path "$DOCKERFILE")
CONTEXT=$(abs_path "$CONTEXT")

if [[ ! -f "$DOCKERFILE" ]]; then
    die "Dockerfile not found: $DOCKERFILE"
fi
if [[ ! -d "$CONTEXT" ]]; then
    die "build context directory not found: $CONTEXT"
fi

# Canonicalize (removes trailing '/.', '/..' and symlinks) now that both exist.
CONTEXT=$(cd -- "$CONTEXT" && pwd)
dockerfile_dir=$(cd -- "$(dirname -- "$DOCKERFILE")" && pwd)
DOCKERFILE="$dockerfile_dir/$(basename -- "$DOCKERFILE")"

# ---------- Command helpers ----------
print_cmd() {
    local out="" a
    for a in "$@"; do
        out+="${out:+ }$(printf '%q' "$a")"
    done
    printf '%s\n' "$out"
}

run_cmd() {
    print_cmd "$@"
    "$@"
}

# Build the buildx command line (also used for --dry-run).
buildx_cmd=(
    docker buildx build
    --platform "$PLATFORM"
    -f "$DOCKERFILE"
)
for t in "${TAGS[@]}"; do
    buildx_cmd+=(-t "$t")
done
for ba in "${BUILD_ARGS[@]}"; do
    buildx_cmd+=(--build-arg "$ba")
done
if [[ $NO_CACHE -eq 1 ]]; then
    buildx_cmd+=(--no-cache)
fi
if [[ $PULL -eq 1 ]]; then
    buildx_cmd+=(--pull)
fi
if [[ $PUSH -eq 1 ]]; then
    buildx_cmd+=(--push)
else
    buildx_cmd+=(--load)
fi
buildx_cmd+=("$CONTEXT")

if [[ $DRY_RUN -eq 1 ]]; then
    print_cmd "${buildx_cmd[@]}"
    exit 0
fi

# ---------- Preflight checks (non-dry-run only) ----------
if ! command -v docker >/dev/null 2>&1; then
    die "docker is not installed or not in PATH. Install Docker (Desktop or Engine: https://docs.docker.com/get-docker/) and make sure 'docker' is on your PATH."
fi

if ! docker info >/dev/null 2>&1; then
    die "cannot reach the Docker daemon. Start Docker Engine / Docker Desktop, or check DOCKER_HOST (e.g. export DOCKER_HOST=unix:///var/run/docker.sock)."
fi

# ---------- Execute ----------
if docker buildx version >/dev/null 2>&1; then
    run_cmd "${buildx_cmd[@]}"
else
    # Fallback: classic docker build (loads into the local daemon by default).
    build_cmd=(
        docker build
        --platform "$PLATFORM"
        -f "$DOCKERFILE"
    )
    for t in "${TAGS[@]}"; do
        build_cmd+=(-t "$t")
    done
    for ba in "${BUILD_ARGS[@]}"; do
        build_cmd+=(--build-arg "$ba")
    done
    if [[ $NO_CACHE -eq 1 ]]; then
        build_cmd+=(--no-cache)
    fi
    if [[ $PULL -eq 1 ]]; then
        build_cmd+=(--pull)
    fi
    build_cmd+=("$CONTEXT")

    run_cmd "${build_cmd[@]}"

    if [[ $PUSH -eq 1 ]]; then
        for t in "${TAGS[@]}"; do
            run_cmd docker push "$t"
        done
    fi
fi

# ---------- Next steps ----------
primary_tag=${TAGS[0]}
printf '\nDone: %s\n' "${TAGS[*]}"
printf 'Run (HTTP, multi-tenant; clients send Authorization: Bearer <provider key>):\n'
printf '  docker run --rm -p 8080:8080 %s\n' "$primary_tag"
printf 'Run (stdio; reads DEEPSEEK_API_KEY / BRAVE_API_KEY from the environment):\n'
printf '  docker run --rm -i -e DEEPSEEK_API_KEY %s --transport stdio --provider deepseek\n' "$primary_tag"
printf 'Note: set -e WSM_ALLOWED_HOSTS=<host1,host2> when using a non-loopback hostname.\n'
