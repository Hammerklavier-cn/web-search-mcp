#!/usr/bin/env bash
# Build the Leptos CSR web UI into web/dist for embedding into the binary.
set -euo pipefail

usage() {
  cat <<'EOF'
Usage: scripts/build-web.sh [OPTIONS]

Build the web/ Leptos CSR frontend with Trunk into web/dist/.

Options:
      --debug          Build a debug (unminified) bundle instead of --release
      --no-locked      Do not pass --locked to Cargo/Trunk
      --no-wasm-opt    Skip wasm-opt optimization (debug builds skip it anyway)
  -h, --help           Show this help and exit

Prerequisites:
  - wasm32-unknown-unknown Rust target: rustup target add wasm32-unknown-unknown
  - trunk (0.21+): cargo binstall -y trunk   (or cargo install --locked trunk)

Output: web/dist/ (embedded into the server binary by `src/web.rs` / rust-embed).
EOF
}

RELEASE=1
LOCKED=1
WASM_OPT=1

while [[ $# -gt 0 ]]; do
  case "$1" in
    --debug) RELEASE=0 ;;
    --no-locked) LOCKED=0 ;;
    --no-wasm-opt) WASM_OPT=0 ;;
    -h|--help) usage; exit 0 ;;
    *)
      echo "error: unknown option '$1'" >&2
      usage >&2
      exit 2
      ;;
  esac
  shift
done

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT/web"

if ! command -v trunk >/dev/null 2>&1; then
  echo "error: 'trunk' not found. Install with: cargo binstall -y trunk" >&2
  exit 1
fi

ARGS=()
if [[ "$RELEASE" -eq 1 ]]; then
  ARGS+=(--release)
fi
if [[ "$LOCKED" -eq 1 ]]; then
  ARGS+=(--locked)
fi
if [[ "$WASM_OPT" -eq 0 ]]; then
  export RUSTFLAGS="${RUSTFLAGS:-} -C target-feature=-bulk-memory"
fi

trunk build "${ARGS[@]}"
test -f "$ROOT/web/dist/index.html"
echo "Built web UI into $ROOT/web/dist"
