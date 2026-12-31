#!/usr/bin/env bash
# build-tar-xz.sh - build a reproducible tar.xz binary distribution for
# web-search-mcp (Linux ELF, manual install under a prefix such as /usr/local).
#
# Self-contained: the systemd unit, environment example, and install.sh are
# generated inside this script; it only writes the final .tar.xz to the output
# directory (and a temporary staging directory that is cleaned up on exit).
#
# Requires GNU tar (for --sort=name, --mode=, --owner/--group) and xz.
# Works on Linux natively and on MSYS2 (where --binary lets you package an
# already-built Linux ELF).
set -euo pipefail
umask 022

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd -- "$SCRIPT_DIR/.." && pwd)"
PROG="$(basename -- "${BASH_SOURCE[0]}")"
UNIT_TEMPLATE="$REPO_ROOT/packaging/web-search-mcp.service"
ENV_TEMPLATE="$REPO_ROOT/packaging/web-search-mcp.env"

BINARY=""
TARGET=""
FEATURES=""
VERSION=""
ARCH=""
VARIANT=""
OUT_DIR=""
KEEP_TEMP=0
TMP_ROOT=""

die() {
  printf '%s: error: %s\n' "$PROG" "$*" >&2
  exit 1
}

die_usage() {
  printf '%s: error: %s\n' "$PROG" "$*" >&2
  printf "Try '%s --help' for more information.\n" "$PROG" >&2
  exit 2
}

usage() {
  cat <<'EOF'
Usage: scripts/build-tar-xz.sh [OPTIONS]

Build a reproducible tar.xz release archive for web-search-mcp:

  <output-dir>/web-search-mcp-<version>-linux-<arch>.tar.xz

containing a single top-level directory:

  web-search-mcp-<version>-linux-<arch>/
  ├── bin/
  │   └── web-search-mcp                 (0755, Linux ELF binary)
  ├── config/
  │   └── web-search-mcp.env.example     (0644)
  ├── systemd/
  │   └── web-search-mcp.service         (0644)
  ├── install.sh                         (0755, manual install helper)
  ├── LICENSE                            (0644)
  └── README.md                          (0644)

Options:
  --binary <path>       Use an existing Linux ELF binary instead of building
                        with cargo.
  --target <triple>     Rust target triple passed to `cargo build --target`
                        (e.g. x86_64-unknown-linux-musl). Must be a Linux
                        target; also used to infer --arch when omitted.
  --features <list>     Passed to `cargo build --features <list>`.
                        Default: crate default features.
  --version <ver>       Override the version (default: version of the
                        [package] section in Cargo.toml, currently 0.1.0).
                        Allowed characters: A-Z a-z 0-9 . + ~ _ -
  --arch <arch>         Package architecture: x86_64 (alias amd64) or
                        aarch64 (alias arm64). Defaults to the --target
                        triple prefix, or x86_64 if --target is not given.
                        Must match the binary's ELF e_machine.
  --variant <label>     Optional variant label appended to the archive name
                        and top-level directory (for example musl or
                        musl-x86-64-v3), producing
                        web-search-mcp-<version>-linux-<arch>-<label>.tar.xz.
                        Allowed characters: A-Z a-z 0-9 . _ - (no leading
                        '.' or '..'). Default: no suffix.
  -o, --output-dir <dir>
                        Output directory (default: <repo>/dist). Created if
                        missing.
  --keep-temp           Keep the temporary staging directory for debugging
                        and print its path on exit.
  -h, --help            Show this help and exit.

  `--opt=value` forms are accepted. Exit codes: 0 success, 1 runtime/build
  error, 2 invalid CLI usage. Templates are read from packaging/ in the
  repository checkout.

Build behavior:
  * Without --binary, the script runs:
        RUSTC_BOOTSTRAP=1 cargo build --release --locked \
            [--target <triple>] [--features <list>]
    from the repository root and packages the resulting binary from
    $CARGO_TARGET_DIR (default: <repo>/target) under
    [<triple>/]release/web-search-mcp.
  * On non-Linux hosts (e.g. MSYS2/Windows), cargo builds are refused unless a
    Linux --target is given, so a Windows PE binary is never packaged. Pass
    --binary <Linux ELF> or --target x86_64-unknown-linux-musl.
  * Before packaging, the binary is checked for the ELF magic (7f454c46) and
    its e_machine must match the selected architecture (62=x86_64, 183=aarch64).
  * RUSTC_BOOTSTRAP defaults to 1 if not already set (ferritls uses
    core::simd; .cargo/config.toml sets this too).

musl static build recommendation:
  The crate uses pure-Rust TLS (rustls + ferritls, webpki-roots embedded CA
  bundle) and pure-Rust decompression, so a musl target produces a fully
  static, distro-independent ELF:

      rustup target add x86_64-unknown-linux-musl
      scripts/build-tar-xz.sh --target x86_64-unknown-linux-musl

  (For aarch64 use aarch64-unknown-linux-musl with a suitable linker, e.g.
  cargo-zigbuild or a cross toolchain.)

install.sh usage (inside the extracted archive):
  The archive includes an install.sh that copies files into a prefix
  (default /usr/local) and therefore needs root for the default prefix:

      tar -xJf web-search-mcp-<version>-linux-<arch>.tar.xz
      cd web-search-mcp-<version>-linux-<arch>
      sudo ./install.sh                      # PREFIX=/usr/local
      sudo ./install.sh --prefix /opt/wsm    # custom prefix, unit updated
      ./install.sh --prefix /opt/wsm --destdir /tmp/stage   # staging root
      ./install.sh --no-systemd              # binary + docs only

  It installs:
      <prefix>/bin/web-search-mcp                         (0755)
      <prefix>/share/doc/web-search-mcp/{README.md,LICENSE}
      /etc/systemd/system/web-search-mcp.service          (ExecStart rewritten
                                                          to <prefix>/bin/;
                                                          local edits kept,
                                                          new saved to .new)
      /etc/web-search-mcp/web-search-mcp.env              (only if absent)

Manual installation without install.sh:
  1. sudo install -D -m 0755 bin/web-search-mcp /usr/local/bin/web-search-mcp
  2. sudo install -D -m 0644 README.md LICENSE \
         /usr/local/share/doc/web-search-mcp/  (copy each file there)
  3. sudo install -D -m 0644 systemd/web-search-mcp.service \
         /etc/systemd/system/web-search-mcp.service
     (edit ExecStart= if you install the binary outside /usr/local/bin)
  4. sudo install -D -m 0644 config/web-search-mcp.env.example \
         /etc/web-search-mcp/web-search-mcp.env
  5. sudo systemctl daemon-reload
     sudo systemctl enable --now web-search-mcp

Runtime notes:
  * HTTP mode (default): listens on WSM_LISTEN (default 127.0.0.1:8080,[::1]:8080).
    Routes: POST /deepseek, POST /brave, GET /healthz.
    API keys are supplied per request by clients via
    `Authorization: Bearer <key>`; no key is stored in the env file.
  * Exposing the server beyond loopback: set WSM_LISTEN and
    WSM_ALLOWED_HOSTS (comma-separated extra Host header values; loopback is
    always allowed).
  * Other settings: WSM_CACHE_ENABLED, WSM_CACHE_TTL_SECS, RUST_LOG, etc.
    See config/web-search-mcp.env.example.

Reproducibility:
  Archives are built with GNU tar (--format=gnu --sort=name
  --mtime=@${SOURCE_DATE_EPOCH:-0} --owner=0 --group=0 --numeric-owner
  --no-recursion) using three explicit-mode fragments (dirs 0755, executables
  0755, data files 0644) joined via `tar --concatenate` so modes do not depend
  on staging filesystem quirks, then compressed with `xz -9 -T1`. Set
  SOURCE_DATE_EPOCH (seconds since the Unix epoch) to embed a release
  timestamp; identical inputs produce byte-identical .tar.xz files.

Requirements: GNU tar and xz (install xz-utils if xz is missing).
EOF
}

need_value() {
  if (($# < 2)); then
    die_usage "option $1 requires a value"
  fi
}

# ------------------------------- argument parsing ---------------------------

while (($# > 0)); do
  case "$1" in
    --binary)
      need_value "$@"
      [[ -n "$2" ]] || die_usage "option --binary requires a non-empty value"
      BINARY="$2"
      shift 2
      ;;
    --binary=*)
      BINARY="${1#*=}"
      [[ -n "$BINARY" ]] || die_usage "option --binary requires a non-empty value"
      shift
      ;;
    --target)
      need_value "$@"
      [[ -n "$2" ]] || die_usage "option --target requires a non-empty value"
      TARGET="$2"
      shift 2
      ;;
    --target=*)
      TARGET="${1#*=}"
      [[ -n "$TARGET" ]] || die_usage "option --target requires a non-empty value"
      shift
      ;;
    --features)
      need_value "$@"
      [[ -n "$2" ]] || die_usage "option --features requires a non-empty value"
      FEATURES="$2"
      shift 2
      ;;
    --features=*)
      FEATURES="${1#*=}"
      [[ -n "$FEATURES" ]] || die_usage "option --features requires a non-empty value"
      shift
      ;;
    --version)
      need_value "$@"
      [[ -n "$2" ]] || die_usage "option --version requires a non-empty value"
      VERSION="$2"
      shift 2
      ;;
    --version=*)
      VERSION="${1#*=}"
      [[ -n "$VERSION" ]] || die_usage "option --version requires a non-empty value"
      shift
      ;;
    --arch)
      need_value "$@"
      [[ -n "$2" ]] || die_usage "option --arch requires a non-empty value"
      ARCH="$2"
      shift 2
      ;;
    --arch=*)
      ARCH="${1#*=}"
      [[ -n "$ARCH" ]] || die_usage "option --arch requires a non-empty value"
      shift
      ;;
    --variant)
      need_value "$@"
      [[ -n "$2" ]] || die_usage "option --variant requires a non-empty value"
      VARIANT="$2"
      shift 2
      ;;
    --variant=*)
      VARIANT="${1#*=}"
      [[ -n "$VARIANT" ]] || die_usage "option --variant requires a non-empty value"
      shift
      ;;
    -o|--output-dir)
      need_value "$@"
      [[ -n "$2" ]] || die_usage "option $1 requires a non-empty value"
      OUT_DIR="$2"
      shift 2
      ;;
    --output-dir=*)
      OUT_DIR="${1#*=}"
      [[ -n "$OUT_DIR" ]] || die_usage "option --output-dir requires a non-empty value"
      shift
      ;;
    --keep-temp)
      KEEP_TEMP=1
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    --)
      shift
      if (($# > 0)); then
        die_usage "unexpected positional argument: $1"
      fi
      break
      ;;
    -*)
      die_usage "unknown option: $1"
      ;;
    *)
      die_usage "unexpected positional argument: $1"
      ;;
  esac
done

# ------------------------------- helper functions ---------------------------

normalize_arch() {
  local raw="$1"
  case "$raw" in
    x86_64|amd64) printf 'x86_64' ;;
    aarch64|arm64) printf 'aarch64' ;;
    *) return 1 ;;
  esac
}

infer_arch_from_target() {
  local triple="$1"
  case "$triple" in
    x86_64-*|amd64-*) printf 'x86_64' ;;
    aarch64-*|arm64-*) printf 'aarch64' ;;
    *) return 1 ;;
  esac
}

# Parse `version = "..."` from the [package] section of a Cargo.toml file.
read_cargo_package_version() {
  local toml="$1"
  awk '
    /^[[:space:]]*\[/ {
      in_pkg = ($0 ~ /^[[:space:]]*\[package\][[:space:]]*(#.*)?$/)
      next
    }
    in_pkg && /^[[:space:]]*version[[:space:]]*=/ {
      v = $0
      sub(/^[^=]*=[[:space:]]*/, "", v)
      sub(/[[:space:]]*(#.*)?$/, "", v)
      sub(/^"/, "", v)
      sub(/"$/, "", v)
      sub(/^'\''/, "", v)
      sub(/'\''$/, "", v)
      print v
      exit
    }
  ' "$toml"
}

validate_binary() {
  local bin="$1"
  local want_arch="$2"
  local size magic od_out actual low high
  local -a em=()

  [[ -f "$bin" ]] || die "binary not found or not a regular file: $bin"
  [[ -r "$bin" ]] || die "binary is not readable: $bin"

  size="$(wc -c < "$bin" | tr -d ' \t\r\n')"
  if [[ -z "$size" ]] || ((size < 20)); then
    die "not a valid ELF binary (file too small: ${size:-0} bytes): $bin"
  fi

  magic="$(od -An -tx1 -N4 -- "$bin" | tr -d ' \t\r\n')"
  if [[ "$magic" != "7f454c46" ]]; then
    die "not a Linux ELF binary (ELF magic is '$magic', expected 7f454c46): $bin"
  fi

  # ELF e_machine: 2 bytes at offset 18 (little-endian for x86_64/aarch64).
  od_out="$(od -An -tu1 -j18 -N2 -- "$bin" 2>/dev/null || true)"
  read -r -a em <<< "$od_out" || true
  if ((${#em[@]} < 2)); then
    die "failed to read ELF e_machine field from: $bin"
  fi
  low="${em[0]}"
  high="${em[1]}"
  if [[ ! "$low" =~ ^[0-9]+$ || ! "$high" =~ ^[0-9]+$ ]]; then
    die "failed to parse ELF e_machine field from: $bin"
  fi
  case "$low" in
    62) actual="x86_64" ;;
    183) actual="aarch64" ;;
    *)
      die "unsupported ELF architecture (e_machine=$low); only x86_64 (62) and aarch64 (183) are supported: $bin"
      ;;
  esac
  if [[ "$actual" != "$want_arch" ]]; then
    die "ELF architecture mismatch: binary is $actual (e_machine=$low), but package architecture is $want_arch; check --arch and --binary/--target"
  fi
}

cleanup() {
  if [[ -n "${TMP_ROOT:-}" && -d "${TMP_ROOT:-}" ]]; then
    if ((KEEP_TEMP)); then
      printf 'build-tar-xz.sh: kept temporary directory: %s\n' "$TMP_ROOT" >&2
    else
      rm -rf -- "$TMP_ROOT" || true
    fi
  fi
}

# ------------------------------- validate options ---------------------------

if [[ -n "$OUT_DIR" ]]; then
  if [[ -z "${OUT_DIR//[[:space:]]/}" ]]; then
    die_usage "--output-dir must not be empty"
  fi
else
  OUT_DIR="$REPO_ROOT/dist"
fi

if [[ -n "$TARGET" && "$TARGET" != *linux* ]]; then
  die_usage "--target must be a Linux target (triple containing 'linux', e.g. x86_64-unknown-linux-musl); got: $TARGET"
fi

if [[ -n "$FEATURES" && -z "${FEATURES//[[:space:]]/}" ]]; then
  die_usage "--features must not be empty (omit it to use default features)"
fi

if [[ -n "$ARCH" ]]; then
  if ! NORMALIZED_ARCH="$(normalize_arch "$ARCH")"; then
    die_usage "unsupported --arch '$ARCH'; use x86_64/amd64 or aarch64/arm64"
  fi
elif [[ -n "$TARGET" ]]; then
  if ! NORMALIZED_ARCH="$(infer_arch_from_target "$TARGET")"; then
    die_usage "cannot infer architecture from --target '$TARGET'; pass --arch x86_64 or --arch aarch64 explicitly"
  fi
else
  NORMALIZED_ARCH="x86_64"
fi

VARIANT_SUFFIX=""
if [[ -n "$VARIANT" ]]; then
  if [[ ! "$VARIANT" =~ ^[A-Za-z0-9._-]+$ || "$VARIANT" == .* || "$VARIANT" == *..* ]]; then
    die_usage "invalid --variant '$VARIANT': only [A-Za-z0-9._-] are allowed; must not start with '.' or contain '..'"
  fi
  VARIANT_SUFFIX="-$VARIANT"
fi

if [[ -n "$VERSION" ]]; then
  if [[ ! "$VERSION" =~ ^[A-Za-z0-9.+~_-]+$ ]]; then
    die_usage "invalid --version '$VERSION': only [A-Za-z0-9.+~_-] are allowed (no '/', spaces, or shell-special characters)"
  fi
elif [[ -f "$REPO_ROOT/Cargo.toml" ]]; then
  VERSION="$(read_cargo_package_version "$REPO_ROOT/Cargo.toml")"
  if [[ -z "$VERSION" ]]; then
    die "failed to read [package] version from $REPO_ROOT/Cargo.toml; pass --version <ver>"
  fi
  if [[ ! "$VERSION" =~ ^[A-Za-z0-9.+~_-]+$ ]]; then
    die "invalid version '$VERSION' parsed from Cargo.toml"
  fi
else
  die "Cargo.toml not found at $REPO_ROOT/Cargo.toml and --version was not given"
fi

# ------------------------------- requirements -------------------------------

command -v tar >/dev/null 2>&1 || die "tar not found in PATH"
TAR_VERSION_LINE="$(tar --version 2>/dev/null | head -n 1 || true)"
if [[ "$TAR_VERSION_LINE" != *"GNU tar"* ]]; then
  die "GNU tar is required (found: '${TAR_VERSION_LINE:-unknown}'); this script uses --sort=name, --mode=, --owner/--group"
fi
command -v xz >/dev/null 2>&1 || die "xz not found in PATH; install xz-utils (e.g. 'apt-get install xz-utils' or 'pacman -S xz')"

for tool in od tr awk cp chmod mktemp mkdir mv; do
  command -v "$tool" >/dev/null 2>&1 || die "required tool not found in PATH: $tool"
done

for _req in "$REPO_ROOT/README.md" "$REPO_ROOT/LICENSE" "$UNIT_TEMPLATE" "$ENV_TEMPLATE"; do
  [[ -f "$_req" ]] || die "required file not found: $_req"
done

# ------------------------------- obtain binary ------------------------------

if [[ -n "$BINARY" ]]; then
  BIN_PATH="$BINARY"
else
  HOST_OS="$(uname -s)"
  if [[ "$HOST_OS" != "Linux" && -z "$TARGET" ]]; then
    die "refusing to build without a Linux target on non-Linux host ($HOST_OS): cargo would produce a Windows/other-host binary, not a Linux ELF. Pass --binary <Linux ELF> or --target x86_64-unknown-linux-musl (or another *-linux-* target)."
  fi
  command -v cargo >/dev/null 2>&1 || die "cargo not found in PATH"

  export RUSTC_BOOTSTRAP="${RUSTC_BOOTSTRAP:-1}"

  CARGO_ARGS=(build --release --locked)
  if [[ -n "$TARGET" ]]; then
    CARGO_ARGS+=(--target "$TARGET")
  fi
  if [[ -n "$FEATURES" ]]; then
    CARGO_ARGS+=(--features "$FEATURES")
  fi

  printf 'build-tar-xz.sh: building with cargo: cargo %s\n' "${CARGO_ARGS[*]}" >&2
  (cd -- "$REPO_ROOT" && cargo "${CARGO_ARGS[@]}")

  TARGET_DIR="${CARGO_TARGET_DIR:-$REPO_ROOT/target}"
  if [[ "$TARGET_DIR" != /* && ! "$TARGET_DIR" =~ ^[A-Za-z]:[\\/] ]]; then
    TARGET_DIR="$REPO_ROOT/$TARGET_DIR"
  fi
  if [[ -n "$TARGET" ]]; then
    BIN_PATH="$TARGET_DIR/$TARGET/release/web-search-mcp"
  else
    BIN_PATH="$TARGET_DIR/release/web-search-mcp"
  fi
  if [[ ! -f "$BIN_PATH" ]]; then
    die "cargo build succeeded but expected binary was not found at: $BIN_PATH"
  fi
fi

validate_binary "$BIN_PATH" "$NORMALIZED_ARCH"

# ------------------------------- staging ------------------------------------

TMP_ROOT="$(mktemp -d "${TMPDIR:-/tmp}/web-search-mcp-tarxz.XXXXXX")"
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

TOP_NAME="web-search-mcp-${VERSION}-linux-${NORMALIZED_ARCH}${VARIANT_SUFFIX}"
OUT_NAME="${TOP_NAME}.tar.xz"
STAGE_PARENT="$TMP_ROOT/stage"
STAGE_DIR="$STAGE_PARENT/$TOP_NAME"

mkdir -p -- "$STAGE_DIR/bin" "$STAGE_DIR/config" "$STAGE_DIR/systemd"

cp -- "$BIN_PATH" "$STAGE_DIR/bin/web-search-mcp"
chmod 0755 "$STAGE_DIR/bin/web-search-mcp"

cp -- "$REPO_ROOT/README.md" "$STAGE_DIR/README.md"
chmod 0644 "$STAGE_DIR/README.md"

cp -- "$REPO_ROOT/LICENSE" "$STAGE_DIR/LICENSE"
chmod 0644 "$STAGE_DIR/LICENSE"

# ---- systemd unit and environment example (canonical templates) -----------
# Canonical unit defaults already match manual installs (ExecStart in
# /usr/local/bin and EnvironmentFile in /etc/web-search-mcp/...). install.sh
# rewrites ExecStart= at install time if --prefix is not /usr/local.

cp -- "$UNIT_TEMPLATE" "$STAGE_DIR/systemd/web-search-mcp.service"
chmod 0644 "$STAGE_DIR/systemd/web-search-mcp.service"

cp -- "$ENV_TEMPLATE" "$STAGE_DIR/config/web-search-mcp.env.example"
chmod 0644 "$STAGE_DIR/config/web-search-mcp.env.example"

# ---- install.sh (manual install helper) ------------------------------------

cat > "$STAGE_DIR/install.sh" <<'WSM_INSTALL_SH_EOF'
#!/usr/bin/env bash
# install.sh - install web-search-mcp from this extracted tar.xz archive.
#
# Writes files only; it never runs systemctl. Installs:
#   <prefix>/bin/web-search-mcp                        (0755)
#   <prefix>/share/doc/web-search-mcp/README.md        (0644)
#   <prefix>/share/doc/web-search-mcp/LICENSE          (0644)
#   /etc/systemd/system/web-search-mcp.service         (0644, unless --no-systemd;
#                                                       updated only if unmodified
#                                                       since last install)
#   /etc/web-search-mcp/web-search-mcp.env             (0644, unless --no-systemd;
#                                                       skipped if it already exists)
#
# The systemd unit's ExecStart= is rewritten to the actual absolute path of the
# installed binary (<prefix>/bin/web-search-mcp).
set -euo pipefail

PREFIX="/usr/local"
DESTDIR_OPT=""
DESTDIR_SET=0
INSTALL_SYSTEMD=1

die() {
  printf 'install.sh: error: %s\n' "$*" >&2
  exit 1
}

usage() {
  cat <<'EOF'
Usage: ./install.sh [OPTIONS]

Install web-search-mcp from this extracted archive into a filesystem prefix.

Options:
  --prefix <dir>    Installation prefix (default: /usr/local). Must be an
                    absolute path; affects bin/, share/doc/ and the systemd
                    unit's ExecStart=.
  --destdir <dir>   Staging root; files are written under <dir>/...
                    (default: $DESTDIR if set, otherwise empty).
                    Takes precedence over $DESTDIR.
  --no-systemd      Do not install the systemd unit or environment file.
  -h, --help        Show this help and exit.

Upgrade behavior:
  The environment file is never overwritten if it already exists. The systemd
  unit is updated only if it still matches the template (ignoring ExecStart=);
  if you customized unit directives, your file is kept and the new default is
  written next to it as <unit>.new for manual review.

Examples:
  sudo ./install.sh
  sudo ./install.sh --prefix /opt/wsm
  ./install.sh --prefix /opt/wsm --destdir /tmp/stage
  ./install.sh --no-systemd --prefix /usr/local --destdir /tmp/stage

After installing with systemd support:
  systemctl daemon-reload && systemctl enable --now web-search-mcp
EOF
}

need_value() {
  if (($# < 2)); then
    die "option $1 requires a value"
  fi
}

while (($# > 0)); do
  case "$1" in
    --prefix)
      need_value "$@"
      PREFIX="$2"
      shift 2
      ;;
    --prefix=*)
      PREFIX="${1#*=}"
      shift
      ;;
    --destdir)
      need_value "$@"
      DESTDIR_OPT="$2"
      DESTDIR_SET=1
      shift 2
      ;;
    --destdir=*)
      DESTDIR_OPT="${1#*=}"
      DESTDIR_SET=1
      shift
      ;;
    --no-systemd)
      INSTALL_SYSTEMD=0
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    --)
      shift
      if (($# > 0)); then
        die "unexpected argument: $1 (try --help)"
      fi
      break
      ;;
    -*)
      die "unknown option: $1 (try --help)"
      ;;
    *)
      die "unexpected argument: $1 (try --help)"
      ;;
  esac
done

[[ -n "$PREFIX" ]] || die "--prefix must not be empty"
[[ "$PREFIX" == /* ]] || die "--prefix must be an absolute path (got: $PREFIX)"
if [[ "$PREFIX" != "/" ]]; then
  while [[ "$PREFIX" == */ ]]; do
    PREFIX="${PREFIX%/}"
  done
fi
PREFIX_PATH="${PREFIX%/}"

if ((DESTDIR_SET)); then
  DESTDIR_EFF="$DESTDIR_OPT"
else
  DESTDIR_EFF="${DESTDIR:-}"
fi
while [[ "$DESTDIR_EFF" == */ ]]; do
  DESTDIR_EFF="${DESTDIR_EFF%/}"
done

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
BIN_SRC="$SCRIPT_DIR/bin/web-search-mcp"
DOC_SRC_DIR="$SCRIPT_DIR"
UNIT_SRC="$SCRIPT_DIR/systemd/web-search-mcp.service"
ENV_SRC="$SCRIPT_DIR/config/web-search-mcp.env.example"

[[ -f "$BIN_SRC" ]] || die "missing archive file: $BIN_SRC"
[[ -f "$DOC_SRC_DIR/README.md" ]] || die "missing archive file: $DOC_SRC_DIR/README.md"
[[ -f "$DOC_SRC_DIR/LICENSE" ]] || die "missing archive file: $DOC_SRC_DIR/LICENSE"

BIN_DEST="${DESTDIR_EFF}${PREFIX_PATH}/bin/web-search-mcp"
BIN_ABS="${PREFIX_PATH}/bin/web-search-mcp"
DOC_DEST_DIR="${DESTDIR_EFF}${PREFIX_PATH}/share/doc/web-search-mcp"

install -D -m 0755 "$BIN_SRC" "$BIN_DEST"
install -D -m 0644 "$DOC_SRC_DIR/README.md" "$DOC_DEST_DIR/README.md"
install -D -m 0644 "$DOC_SRC_DIR/LICENSE" "$DOC_DEST_DIR/LICENSE"
printf 'Installed binary: %s\n' "$BIN_DEST"
printf 'Installed docs:   %s/{README.md,LICENSE}\n' "$DOC_DEST_DIR"

if ((INSTALL_SYSTEMD)); then
  [[ -f "$UNIT_SRC" ]] || die "missing archive file: $UNIT_SRC"
  [[ -f "$ENV_SRC" ]] || die "missing archive file: $ENV_SRC"

  UNIT_DEST="${DESTDIR_EFF}/etc/systemd/system/web-search-mcp.service"
  ENV_DEST="${DESTDIR_EFF}/etc/web-search-mcp/web-search-mcp.env"

  # Rewrite ExecStart= to the actual installed binary path. Using awk with the
  # value passed via ENVIRON avoids sed regex/&/| escaping pitfalls for
  # arbitrary prefixes.
  UNIT_TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/web-search-mcp-unit.XXXXXX")"
  trap 'rm -rf -- "$UNIT_TMP_DIR"' EXIT
  UNIT_TMP="$UNIT_TMP_DIR/web-search-mcp.service"
  UNIT_REF="$UNIT_TMP_DIR/reference.service"
  WSM_EXEC_START="$BIN_ABS" awk '
    BEGIN { exe = ENVIRON["WSM_EXEC_START"] }
    /^ExecStart=/ { print "ExecStart=" exe; next }
    { print }
  ' "$UNIT_SRC" > "$UNIT_TMP"
  if ! grep -q '^ExecStart=' "$UNIT_TMP"; then
    die "failed to set ExecStart= in systemd unit template: $UNIT_SRC"
  fi

  if [[ -e "$UNIT_DEST" || -L "$UNIT_DEST" ]]; then
    # Compare against the canonical template with the installed unit's own
    # ExecStart= so prefix differences alone do not count as local edits.
    EXISTING_EXEC="$(awk '/^ExecStart=/ { sub(/^ExecStart=/, ""); print; exit }' "$UNIT_DEST")"
    if [[ -n "$EXISTING_EXEC" ]]; then
      WSM_EXEC_START="$EXISTING_EXEC" awk '
        BEGIN { exe = ENVIRON["WSM_EXEC_START"] }
        /^ExecStart=/ { print "ExecStart=" exe; next }
        { print }
      ' "$UNIT_SRC" > "$UNIT_REF"
    else
      cp -- "$UNIT_SRC" "$UNIT_REF"
    fi
    if cmp -s -- "$UNIT_DEST" "$UNIT_REF"; then
      install -D -m 0644 "$UNIT_TMP" "$UNIT_DEST"
      printf 'Updated unmodified systemd unit: %s (ExecStart=%s)\n' "$UNIT_DEST" "$BIN_ABS"
    else
      # Local unit edits found: never overwrite them. Write the new default
      # beside the existing unit for manual review and merging.
      install -D -m 0644 "$UNIT_TMP" "$UNIT_DEST.new"
      printf 'Keeping modified systemd unit: %s (local edits preserved)\n' "$UNIT_DEST"
      printf '  New default unit saved to: %s.new (review/merge manually)\n' "$UNIT_DEST"
    fi
  else
    install -D -m 0644 "$UNIT_TMP" "$UNIT_DEST"
    printf 'Installed systemd unit: %s (ExecStart=%s)\n' "$UNIT_DEST" "$BIN_ABS"
  fi
  rm -rf -- "$UNIT_TMP_DIR"
  trap - EXIT

  if [[ -e "$ENV_DEST" || -L "$ENV_DEST" ]]; then
    printf 'Keeping existing configuration: %s (not overwritten)\n' "$ENV_DEST"
  else
    install -D -m 0644 "$ENV_SRC" "$ENV_DEST"
    printf 'Installed default configuration: %s\n' "$ENV_DEST"
  fi
fi

if ((INSTALL_SYSTEMD)); then
  cat <<'EOF'

Next steps:
  systemctl daemon-reload && systemctl enable --now web-search-mcp
  If you change WSM_LISTEN to a non-loopback address, also set WSM_ALLOWED_HOSTS in /etc/web-search-mcp/web-search-mcp.env.
EOF
else
  printf '\nNext steps:\n  Run the server manually: %s --listen 127.0.0.1:8080\n' "$BIN_ABS"
fi
WSM_INSTALL_SH_EOF
chmod 0755 "$STAGE_DIR/install.sh"

# ------------------------------- archive ------------------------------------

SOURCE_DATE_EPOCH_VAL="${SOURCE_DATE_EPOCH:-0}"
if [[ ! "$SOURCE_DATE_EPOCH_VAL" =~ ^[0-9]+$ ]]; then
  die "SOURCE_DATE_EPOCH must be a non-negative integer (seconds since epoch); got: $SOURCE_DATE_EPOCH_VAL"
fi

mkdir -p -- "$OUT_DIR"
[[ -d "$OUT_DIR" ]] || die "output directory is not a directory: $OUT_DIR"
OUT_PATH="$OUT_DIR/$OUT_NAME"
TMP_TARXZ="$TMP_ROOT/$OUT_NAME.partial"

# GNU tar: deterministic order, fixed mtime, normalized ownership and modes.
# We build three fragments and concatenate them, each with an explicit --mode=
# symbolic mode ('u=rwx,go=rx' or 'u=rw,go=r'). A single `--mode='u=rwX,go=rX'`
# depends on the execute bits that the staging filesystem reports, which is
# unreliable on noacl filesystems: MSYS2 /tmp reports ELF files as 0644 even
# after chmod +x, and drvfs reports every file as 0777. Explicit per-fragment
# modes guarantee 0755 for dirs/executables and 0644 for data files everywhere.
COMMON_TAR_ARGS=(
  --format=gnu
  --sort=name
  --mtime="@${SOURCE_DATE_EPOCH_VAL}"
  --owner=0 --group=0 --numeric-owner
  --no-recursion
)

FRAG_DIRS="$TMP_ROOT/frag-dirs.tar"
FRAG_EXEC="$TMP_ROOT/frag-exec.tar"
FRAG_DATA="$TMP_ROOT/frag-data.tar"
FULL_TAR="$TMP_ROOT/full.tar"

# Directories: 0755
tar "${COMMON_TAR_ARGS[@]}" --mode='u=rwx,go=rx' \
    -cf "$FRAG_DIRS" -C "$STAGE_PARENT" \
    "$TOP_NAME/" "$TOP_NAME/bin/" "$TOP_NAME/config/" "$TOP_NAME/systemd/"

# Executables: 0755
tar "${COMMON_TAR_ARGS[@]}" --mode='u=rwx,go=rx' \
    -cf "$FRAG_EXEC" -C "$STAGE_PARENT" \
    "$TOP_NAME/bin/web-search-mcp" "$TOP_NAME/install.sh"

# Data files: 0644
tar "${COMMON_TAR_ARGS[@]}" --mode='u=rw,go=r' \
    -cf "$FRAG_DATA" -C "$STAGE_PARENT" \
    "$TOP_NAME/LICENSE" "$TOP_NAME/README.md" \
    "$TOP_NAME/config/web-search-mcp.env.example" \
    "$TOP_NAME/systemd/web-search-mcp.service"

cp -- "$FRAG_DIRS" "$FULL_TAR"
tar --force-local --concatenate -f "$FULL_TAR" "$FRAG_EXEC"
tar --force-local --concatenate -f "$FULL_TAR" "$FRAG_DATA"
rm -f -- "$FRAG_DIRS" "$FRAG_EXEC" "$FRAG_DATA"

xz -9 -T1 -c -- "$FULL_TAR" > "$TMP_TARXZ"

xz -t -- "$TMP_TARXZ" || die "xz integrity check failed for generated archive"
mv -f -- "$TMP_TARXZ" "$OUT_PATH"

printf 'Built %s\n' "$OUT_PATH"
