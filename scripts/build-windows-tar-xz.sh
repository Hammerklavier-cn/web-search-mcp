#!/usr/bin/env bash
# build-windows-tar-xz.sh - reproducible tar.xz binary distribution for
# web-search-mcp on Windows (PE32+ AMD64, e.g. x86_64-pc-windows-gnu built with
# the MSYS2 UCRT64 toolchain).
#
# Self-contained: stages web-search-mcp.exe together with README.md and LICENSE
# inside a private temporary directory and writes a single .tar.xz to the output
# directory. Requires GNU tar and xz. On Windows MSYS2 (UCRT64 shell) both are
# provided by the base MSYS2 installation.
set -euo pipefail
umask 022

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd -- "$SCRIPT_DIR/.." && pwd)"
PROG="$(basename -- "${BASH_SOURCE[0]}")"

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
  cat <<EOF
Usage: $PROG [OPTIONS]

Build a reproducible Windows tar.xz release archive for web-search-mcp:

  <output-dir>/web-search-mcp-<version>-windows-amd64[-<variant>].tar.xz

containing a single top-level directory:

  web-search-mcp-<version>-windows-amd64[-<variant>]/
  ├── web-search-mcp.exe    (0755, PE32+ AMD64 executable)
  ├── README.md             (0644)
  └── LICENSE               (0644)

Options:
  --binary <path>       Use an existing Windows PE32+ AMD64 binary instead of
                        building with cargo.
  --target <triple>     Rust target triple passed to cargo build --target
                        (default for source builds: x86_64-pc-windows-gnu).
                        Must be a Windows target (triple containing 'windows');
                        also used to infer --arch when omitted.
  --features <list>     Passed to cargo build --features <list>.
                        Default: crate default features.
  --version <ver>       Override the version (default: [package] version in
                        Cargo.toml). Allowed: A-Z a-z 0-9 . + ~ _ -
  --arch <arch>         Package architecture: amd64 (alias x86_64). Default:
                        inferred from --target, otherwise amd64. Must match
                        the PE machine type (0x8664 AMD64).
  --variant <label>     Optional label appended to archive name and top-level
                        directory (e.g. x86-64-v3 or x86-64-v4). Allowed:
                        A-Z a-z 0-9 . _ - (no leading '.' or '..').
  -o, --output-dir <dir>
                        Output directory (default: <repo>/dist). Created if
                        missing.
  --keep-temp           Keep the temporary staging directory for debugging
                        and print its path on exit.
  -h, --help            Show this help and exit.

  \`--opt=value\` forms are accepted. Exit codes: 0 success, 1 runtime/build
  error, 2 invalid CLI usage.

Build behavior:
  * Without --binary, runs cargo build --release --locked --target <triple>
    (default triple x86_64-pc-windows-gnu) in the repository root with
    RUSTC_BOOTSTRAP=1 exported (needed by ferritls core::simd) and packages
    target/<triple>/release/web-search-mcp.exe.
  * Always pass an explicit GNU target (--target x86_64-pc-windows-gnu) and use
    the MSYS2 UCRT64 gcc linker so the binary uses the Universal C Runtime
    (UCRT) and needs no MinGW runtime DLLs:
      msys2/setup-msys2 (msystem: UCRT64) + CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER
  * Before packaging, the binary is checked with POSIX od for 'MZ' magic, a
    valid 'PE\\0\\0' header offset and e_machine/ImageFileHeader Machine =
    0x8664 (AMD64). ELF binaries and non-AMD64 executables are rejected.

Reproducibility:
  Uses GNU tar (--format=gnu --sort=name --mtime=@\${SOURCE_DATE_EPOCH:-0}
  --owner=0 --group=0 --numeric-owner --no-recursion) with explicit-mode
  fragments (0755 for directory + .exe, 0644 for docs) concatenated via
  'tar --concatenate', compressed with 'xz -9 -T1', and verified with xz -t.
EOF
}

need_value() {
  if (($# < 2)); then
    die_usage "option $1 requires a value"
  fi
}

abs_path() {
  local p=$1
  case "$p" in
    /*|[A-Za-z]:[\\/]*) printf '%s\n' "$p" ;;
    *) printf '%s\n' "$PWD/$p" ;;
  esac
}

normalize_arch() {
  case "$1" in
    amd64|x86_64) printf 'amd64' ;;
    *) return 1 ;;
  esac
}

infer_arch_from_target() {
  case "$1" in
    x86_64-*|amd64-*) printf 'amd64' ;;
    *) return 1 ;;
  esac
}

read_cargo_package_version() {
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
  ' "$1"
}

# Validate PE32+ AMD64 executable using POSIX od (no `file`/objdump required).
validate_pe_amd64() {
  local bin="$1"
  local size magic hdr pe_off
  local -a h=() pe=()

  [[ -f "$bin" ]] || die "binary not found or not a regular file: $bin"
  [[ -r "$bin" ]] || die "binary is not readable: $bin"

  size="$(wc -c < "$bin" | tr -d ' \t\r\n')"
  [[ "$size" =~ ^[0-9]+$ ]] || die "could not read file size: $bin"
  if ((size < 64)); then
    die "not a PE binary (file smaller than DOS header: $size bytes): $bin"
  fi

  magic="$(od -An -tx1 -N2 -- "$bin" | tr -d ' \t\r\n')"
  [[ "$magic" == "4d5a" ]] || die "not a Windows PE binary (expected MZ magic 4d5a, got '$magic'): $bin"

  read -r -a h <<< "$(od -An -tu1 -j60 -N4 -- "$bin")" || true
  if ((${#h[@]} < 4)); then
    die "could not read PE header offset field from: $bin"
  fi
  pe_off=$(( h[0] + h[1] * 256 + h[2] * 65536 + h[3] * 16777216 ))
  if ((pe_off < 64 || pe_off + 6 > size)); then
    die "invalid PE header offset ($pe_off) for file of $size bytes: $bin"
  fi

  read -r -a pe <<< "$(od -An -tu1 -j"$pe_off" -N6 -- "$bin")" || true
  if ((${#pe[@]} < 6)); then
    die "could not read PE signature and machine fields from: $bin"
  fi
  if [[ "${pe[0]}" != 80 || "${pe[1]}" != 69 || "${pe[2]}" != 0 || "${pe[3]}" != 0 ]]; then
    die "invalid PE signature at offset $pe_off (expected 'PE\\0\\0'): $bin"
  fi
  local machine=$(( pe[4] + pe[5] * 256 ))
  if ((machine != 0x8664)); then
    printf '%s: error: unsupported PE machine type 0x%x (expected 0x8664 AMD64): %s\n' \
      "$PROG" "$machine" "$bin" >&2
    exit 1
  fi
}

cleanup() {
  local rc=$?
  trap - EXIT
  if [[ -n "${TMP_ROOT:-}" && -d "${TMP_ROOT:-}" ]]; then
    if ((KEEP_TEMP)); then
      printf '%s: kept temporary directory: %s\n' "$PROG" "$TMP_ROOT" >&2
    else
      rm -rf -- "$TMP_ROOT" || true
    fi
  fi
  exit "$rc"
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
        die_usage "unexpected argument: $1"
      fi
      break
      ;;
    *)
      die_usage "unknown option: $1"
      ;;
  esac
done

# ------------------------------- validate options ---------------------------

OUT_DIR="${OUT_DIR:-$REPO_ROOT/dist}"
if [[ -z "${OUT_DIR//[[:space:]]/}" ]]; then
  die_usage "--output-dir must not be empty"
fi

if [[ -n "$TARGET" && "$TARGET" != *windows* ]]; then
  die_usage "--target must be a Windows target (triple containing 'windows'); got: $TARGET"
fi

if [[ -n "$FEATURES" && -z "${FEATURES//[[:space:]]/}" ]]; then
  die_usage "--features must not be empty (omit it to use default features)"
fi

if [[ -n "$ARCH" ]]; then
  NORMALIZED_ARCH="$(normalize_arch "$ARCH")" \
    || die_usage "unsupported --arch '$ARCH'; only amd64 (x86_64) is supported"
elif [[ -n "$TARGET" ]]; then
  NORMALIZED_ARCH="$(infer_arch_from_target "$TARGET")" \
    || die_usage "cannot infer architecture from --target '$TARGET'; pass --arch amd64"
else
  NORMALIZED_ARCH="amd64"
fi

if [[ -n "$VERSION" ]]; then
  if [[ ! "$VERSION" =~ ^[A-Za-z0-9.+~_-]+$ ]]; then
    die_usage "invalid --version '$VERSION': only [A-Za-z0-9.+~_-] are allowed"
  fi
elif [[ -f "$REPO_ROOT/Cargo.toml" ]]; then
  VERSION="$(read_cargo_package_version "$REPO_ROOT/Cargo.toml")"
  [[ "$VERSION" =~ ^[A-Za-z0-9.+~_-]+$ ]] \
    || die "failed to read valid [package] version from Cargo.toml; pass --version <ver>"
else
  die "Cargo.toml not found at $REPO_ROOT/Cargo.toml and --version was not given"
fi

VARIANT_SUFFIX=""
if [[ -n "$VARIANT" ]]; then
  if [[ ! "$VARIANT" =~ ^[A-Za-z0-9._-]+$ || "$VARIANT" == .* || "$VARIANT" == *..* ]]; then
    die_usage "invalid --variant '$VARIANT': only [A-Za-z0-9._-] are allowed; must not start with '.' or contain '..'"
  fi
  VARIANT_SUFFIX="-$VARIANT"
fi

# ------------------------------- requirements -------------------------------

command -v tar >/dev/null 2>&1 || die "tar not found in PATH"
TAR_VERSION_LINE="$(tar --version 2>/dev/null | head -n 1 || true)"
if [[ "$TAR_VERSION_LINE" != *"GNU tar"* ]]; then
  die "GNU tar is required (found: '${TAR_VERSION_LINE:-unknown}')"
fi
command -v xz >/dev/null 2>&1 || die "xz not found in PATH; install xz (MSYS2 package 'xz')"

for tool in od tr awk cp chmod mktemp mkdir mv rm wc; do
  command -v "$tool" >/dev/null 2>&1 || die "required tool not found in PATH: $tool"
done

for _req in "$REPO_ROOT/README.md" "$REPO_ROOT/LICENSE"; do
  [[ -f "$_req" ]] || die "required file not found: $_req"
done

# ------------------------------- obtain binary ------------------------------

if [[ -n "$BINARY" ]]; then
  BIN_PATH="$(abs_path "$BINARY")"
else
  [[ -n "$TARGET" ]] || TARGET="x86_64-pc-windows-gnu"
  command -v cargo >/dev/null 2>&1 || die "cargo not found in PATH"

  export RUSTC_BOOTSTRAP="${RUSTC_BOOTSTRAP:-1}"
  CARGO_ARGS=(build --release --locked --target "$TARGET")
  if [[ -n "$FEATURES" ]]; then
    CARGO_ARGS+=(--features "$FEATURES")
  fi

  printf '%s: building with cargo: cargo %s\n' "$PROG" "${CARGO_ARGS[*]}" >&2
  (cd -- "$REPO_ROOT" && cargo "${CARGO_ARGS[@]}")

  TARGET_DIR="${CARGO_TARGET_DIR:-$REPO_ROOT/target}"
  case "$TARGET_DIR" in
    /*|[A-Za-z]:[\\/]*) ;;
    *) TARGET_DIR="$REPO_ROOT/$TARGET_DIR" ;;
  esac
  BIN_PATH="$TARGET_DIR/$TARGET/release/web-search-mcp.exe"
  [[ -f "$BIN_PATH" ]] || die "cargo build succeeded but binary not found at: $BIN_PATH"
fi

validate_pe_amd64 "$BIN_PATH"

# ------------------------------- staging & archive --------------------------

trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
trap 'exit 129' HUP

TMP_ROOT="$(mktemp -d "${TMPDIR:-/tmp}/web-search-mcp-win-tarxz.XXXXXX")"

TOP_NAME="web-search-mcp-${VERSION}-windows-${NORMALIZED_ARCH}${VARIANT_SUFFIX}"
OUT_NAME="${TOP_NAME}.tar.xz"
STAGE_PARENT="$TMP_ROOT/stage"
STAGE_DIR="$STAGE_PARENT/$TOP_NAME"

mkdir -p -- "$STAGE_DIR"
cp -- "$BIN_PATH" "$STAGE_DIR/web-search-mcp.exe"
chmod 0755 "$STAGE_DIR/web-search-mcp.exe"
cp -- "$REPO_ROOT/README.md" "$STAGE_DIR/README.md"
cp -- "$REPO_ROOT/LICENSE" "$STAGE_DIR/LICENSE"
chmod 0644 "$STAGE_DIR/README.md" "$STAGE_DIR/LICENSE"

SOURCE_DATE_EPOCH_VAL="${SOURCE_DATE_EPOCH:-0}"
if [[ ! "$SOURCE_DATE_EPOCH_VAL" =~ ^[0-9]+$ ]]; then
  die "SOURCE_DATE_EPOCH must be a non-negative integer; got: $SOURCE_DATE_EPOCH_VAL"
fi

mkdir -p -- "$OUT_DIR"
[[ -d "$OUT_DIR" ]] || die "output directory is not a directory: $OUT_DIR"
OUT_PATH="$OUT_DIR/$OUT_NAME"
TMP_TARXZ="$TMP_ROOT/$OUT_NAME.partial"

COMMON_TAR_ARGS=(
  --format=gnu
  --sort=name
  --mtime="@${SOURCE_DATE_EPOCH_VAL}"
  --owner=0 --group=0 --numeric-owner
  --no-recursion
)

FRAG_EXEC="$TMP_ROOT/frag-exec.tar"
FRAG_DATA="$TMP_ROOT/frag-data.tar"
FULL_TAR="$TMP_ROOT/full.tar"

# Executable + directory: 0755
tar "${COMMON_TAR_ARGS[@]}" --mode='u=rwx,go=rx' \
    -cf "$FRAG_EXEC" -C "$STAGE_PARENT" \
    "$TOP_NAME/" "$TOP_NAME/web-search-mcp.exe"

# Data files: 0644
tar "${COMMON_TAR_ARGS[@]}" --mode='u=rw,go=r' \
    -cf "$FRAG_DATA" -C "$STAGE_PARENT" \
    "$TOP_NAME/LICENSE" "$TOP_NAME/README.md"

cp -- "$FRAG_EXEC" "$FULL_TAR"
tar --force-local --concatenate -f "$FULL_TAR" "$FRAG_DATA"
rm -f -- "$FRAG_EXEC" "$FRAG_DATA"

xz -9 -T1 -c -- "$FULL_TAR" > "$TMP_TARXZ"
xz -t -- "$TMP_TARXZ" || die "xz integrity check failed for generated archive"

tar -tf "$TMP_TARXZ" > "$TMP_ROOT/entries.txt" || die "failed to read generated tar archive"
grep -Fxq -- "$TOP_NAME/web-search-mcp.exe" "$TMP_ROOT/entries.txt" \
  || die "generated archive is missing $TOP_NAME/web-search-mcp.exe"

mv -f -- "$TMP_TARXZ" "$OUT_PATH"
printf 'Built %s\n' "$OUT_PATH"
printf 'Extract with: tar -xJf %s  (then run %s/web-search-mcp.exe --help)\n' "$OUT_NAME" "$TOP_NAME"
