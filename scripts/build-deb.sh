#!/usr/bin/env bash
# Build a Debian/Ubuntu .deb package for web-search-mcp.
#
# Self-contained: resolves the repository root and package metadata locally,
# either packages an existing Linux ELF binary (--binary) or runs
# `cargo build --release --locked` for source builds, stages a Debian package
# tree in a private temporary directory, and builds the archive with
# `dpkg-deb --root-owner-group -Zxz -z9`. No root privileges are required.
set -euo pipefail
umask 022

SCRIPT_DIR=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
REPO_ROOT=$(cd -- "$SCRIPT_DIR/.." && pwd)
PROG=$(basename -- "${BASH_SOURCE[0]}")
UNIT_TEMPLATE="$REPO_ROOT/packaging/web-search-mcp.service"
ENV_TEMPLATE="$REPO_ROOT/packaging/web-search-mcp.env"

PACKAGE_NAME=web-search-mcp
HOMEPAGE="https://github.com/Hammerklavier-cn/web-search-mcp"
DEFAULT_MAINTAINER="Hammerklavier-cn <hammerklavier-cn@users.noreply.github.com>"
SYNOPSIS="MCP server for web search and fetch (DeepSeek, Brave)"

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

Build a Debian/Ubuntu .deb package for $PACKAGE_NAME. The package installs
/usr/bin/$PACKAGE_NAME, a systemd service, and a default environment file in
/etc/default/$PACKAGE_NAME (preserved across upgrades and plain remove).

Options:
  --binary <path>          Package an existing Linux ELF binary and skip cargo.
  --target <triple>        Cargo target triple for source builds (for example
                           x86_64-unknown-linux-musl). Non-Linux hosts must
                           pass a Linux target when building from source.
  --features <features>    Cargo --features value for source builds
                           (default: Cargo default features).
  --version <ver>          Upstream version (default: [package] version from
                           Cargo.toml). Hyphens are converted to '~' with a
                           warning so the Debian version stays unambiguous.
  --revision <rev>         Debian revision (default: 1).
                           Alias: --release <rev>.
  --arch <arch>            Package architecture: amd64 or arm64 (input also
                           accepts x86_64 and aarch64). Default: inferred from
                           --target, otherwise amd64.
  --depends <deps>         Override the control file Depends field. By
                           default a dynamically linked ELF gets "libc6" and
                           a static ELF gets no Depends line. Use --depends ""
                           to omit Depends explicitly (recommended for static
                           musl builds).
  --maintainer <who>       Override the Maintainer field
                           (default: $DEFAULT_MAINTAINER).
  -o, --output-dir <dir>   Output directory (default: $REPO_ROOT/dist).
  --keep-temp              Keep the temporary staging directory for debugging
                           and print its path.
  -h, --help               Show this help and exit.

Output:
  <output-dir>/${PACKAGE_NAME}_<version>-<revision>_<debarch>.deb

Notes:
  - Run from a repository checkout: systemd unit and environment templates are
    read from packaging/web-search-mcp.service and packaging/web-search-mcp.env.
    Exit codes: 0 success, 1 runtime/build error, 2 invalid CLI usage.
  - Source builds invoke cargo with RUSTC_BOOTSTRAP=1 and respect
    CARGO_TARGET_DIR (default: $REPO_ROOT/target).
  - The archive is built with xz compression (-Zxz) so it installs on both
    current Debian/Ubuntu releases and older releases without zstd support.
  - On a fresh install with systemd running, postinst enables and starts the
    service. Upgrades enable/update the unit and try-restart it if it is
    running. Removing the package stops the service; purging cleans up
    enablement state and /etc/default/$PACKAGE_NAME. Service start failures
    never abort dpkg installation.
  - /etc/default/$PACKAGE_NAME is the single on-disk config file (no duplicate
    template under /usr/share). It is deliberately NOT a dpkg conffile: preinst
    moves an existing copy aside before unpack and postinst restores it, and
    prerm/postrm do the same around file removal on plain remove, so admin edits
    survive upgrades, reinstalls, remove+install and --force-confnew, and only
    purge deletes it. Local unit tweaks belong in systemd drop-ins
    (systemctl edit $PACKAGE_NAME).
  - HTTP mode is multi-tenant: clients pass API keys per request via
    "Authorization: Bearer <key>". No API key is stored in
    /etc/default/$PACKAGE_NAME.

Examples:
  $PROG --binary ./web-search-mcp
  $PROG --target x86_64-unknown-linux-musl --depends ""
  $PROG --target aarch64-unknown-linux-musl --arch arm64
  $PROG --binary ./web-search-mcp --version 0.1.0 --revision 2 \\
        --maintainer "Jane Doe <jane@example.com>"

After installing:
  sudo apt install ./${PACKAGE_NAME}_0.1.0-1_amd64.deb
  sudoedit /etc/default/$PACKAGE_NAME
  sudo systemctl status $PACKAGE_NAME
  curl http://127.0.0.1:8080/healthz
  journalctl -u $PACKAGE_NAME -f
  sudo systemctl disable --now $PACKAGE_NAME
EOF
}

require_value() {
    # $1 = option name, $2 = remaining argument count
    if [[ $2 -lt 2 ]]; then
        die_usage "option '$1' requires a value"
    fi
}

abs_path() {
    local p=$1
    case "$p" in
        /*|[A-Za-z]:[\\/]*) printf '%s\n' "$p" ;;
        *) printf '%s\n' "$PWD/$p" ;;
    esac
}

read_version() {
    # Read version from the [package] table only, ignoring comments and quotes.
    awk '
        /^[[:space:]]*\[/ {
            in_package = ($0 ~ /^[[:space:]]*\[package\][[:space:]]*(#.*)?$/)
            next
        }
        in_package && /^[[:space:]]*version[[:space:]]*=/ {
            line = $0
            sub(/^[^=]*=[[:space:]]*/, "", line)
            sub(/[[:space:]]*#.*$/, "", line)
            sub(/[[:space:]]+$/, "", line)
            if (line ~ /^".*"$/ || line ~ /^\047.*\047$/) {
                line = substr(line, 2, length(line) - 2)
            }
            print line
            exit
        }
    ' "$REPO_ROOT/Cargo.toml"
}

normalize_upstream_version() {
    local v=$1
    if [[ -z "$v" ]]; then
        die_usage "upstream version must not be empty"
    fi
    if [[ "$v" == *$'\n'* || "$v" == *$'\r'* ]]; then
        die_usage "upstream version must be a single line"
    fi
    if [[ "$v" == *-* ]]; then
        # dpkg only treats the last '-' as the revision separator and '_' is
        # not a legal Debian version character. '~' is the Debian-native
        # pre-release separator and sorts before the plain version.
        printf "warning: upstream version '%s' contains '-'; replacing '-' with '~' -> '%s'\n" \
            "$v" "${v//-/\~}" >&2
        v="${v//-/\~}"
    fi
    if [[ ! "$v" =~ ^[0-9][A-Za-z0-9.+~]*$ ]]; then
        die_usage "invalid upstream version '$1' (normalized: '$v'): it must start with a digit and contain only ASCII letters, digits, '+', '.', or '~' ('-' is converted to '~')"
    fi
    printf '%s\n' "$v"
}

# ---------- Globals used by the cleanup trap ----------
TMP_ROOT=""
OUTPUT_TMP=""
KEEP_TEMP=0

cleanup() {
    local rc=$?
    trap - EXIT
    if [[ -n "${OUTPUT_TMP:-}" && -e "${OUTPUT_TMP:-}" ]]; then
        rm -f -- "$OUTPUT_TMP" || true
    fi
    if [[ -n "${TMP_ROOT:-}" && "$TMP_ROOT" != "/" && -d "${TMP_ROOT:-}" ]]; then
        if [[ "${KEEP_TEMP:-0}" -eq 1 ]]; then
            printf 'Temporary build directory kept: %s\n' "$TMP_ROOT" >&2
        else
            rm -rf -- "$TMP_ROOT" || true
        fi
    fi
    exit "$rc"
}

trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
trap 'exit 129' HUP

# ---------- Parse arguments ----------
BINARY=""
BINARY_SET=0
TARGET=""
FEATURES=""
VERSION_INPUT=""
VERSION_SET=0
REVISION="1"
ARCH_INPUT=""
DEPENDS_SET=0
DEPENDS_INPUT=""
OUTPUT_DIR="$REPO_ROOT/dist"
MAINTAINER="$DEFAULT_MAINTAINER"

while [[ $# -gt 0 ]]; do
    case "$1" in
        --binary)
            require_value "$1" $#
            shift
            [[ -n "$1" ]] || die_usage "option '--binary' requires a non-empty value"
            BINARY="$1"
            BINARY_SET=1
            shift
            ;;
        --binary=*)
            _val=${1#*=}
            [[ -n "$_val" ]] || die_usage "option '--binary' requires a non-empty value"
            BINARY="$_val"
            BINARY_SET=1
            shift
            ;;
        --target)
            require_value "$1" $#
            shift
            [[ -n "$1" ]] || die_usage "option '--target' requires a non-empty value"
            TARGET="$1"
            shift
            ;;
        --target=*)
            _val=${1#*=}
            [[ -n "$_val" ]] || die_usage "option '--target' requires a non-empty value"
            TARGET="$_val"
            shift
            ;;
        --features)
            require_value "$1" $#
            shift
            [[ -n "$1" ]] || die_usage "option '--features' requires a non-empty value"
            FEATURES="$1"
            shift
            ;;
        --features=*)
            _val=${1#*=}
            [[ -n "$_val" ]] || die_usage "option '--features' requires a non-empty value"
            FEATURES="$_val"
            shift
            ;;
        --version)
            require_value "$1" $#
            shift
            [[ -n "$1" ]] || die_usage "option '--version' requires a non-empty value"
            VERSION_INPUT="$1"
            VERSION_SET=1
            shift
            ;;
        --version=*)
            _val=${1#*=}
            [[ -n "$_val" ]] || die_usage "option '--version' requires a non-empty value"
            VERSION_INPUT="$_val"
            VERSION_SET=1
            shift
            ;;
        --revision|--release)
            _opt=$1
            require_value "$_opt" $#
            shift
            [[ -n "$1" ]] || die_usage "option '$_opt' requires a non-empty value"
            REVISION="$1"
            shift
            ;;
        --revision=*|--release=*)
            _val=${1#*=}
            [[ -n "$_val" ]] || die_usage "option '${1%%=*}' requires a non-empty value"
            REVISION="$_val"
            shift
            ;;
        --arch)
            require_value "$1" $#
            shift
            [[ -n "$1" ]] || die_usage "option '--arch' requires a non-empty value"
            ARCH_INPUT="$1"
            shift
            ;;
        --arch=*)
            _val=${1#*=}
            [[ -n "$_val" ]] || die_usage "option '--arch' requires a non-empty value"
            ARCH_INPUT="$_val"
            shift
            ;;
        --depends)
            require_value "$1" $#
            shift
            DEPENDS_SET=1
            DEPENDS_INPUT="$1"
            shift
            ;;
        --depends=*)
            DEPENDS_SET=1
            DEPENDS_INPUT=${1#*=}
            shift
            ;;
        -o|--output-dir)
            _opt=$1
            require_value "$_opt" $#
            shift
            [[ -n "$1" ]] || die_usage "option '$_opt' requires a non-empty value"
            OUTPUT_DIR="$1"
            shift
            ;;
        --output-dir=*)
            _val=${1#*=}
            [[ -n "$_val" ]] || die_usage "option '--output-dir' requires a non-empty value"
            OUTPUT_DIR="$_val"
            shift
            ;;
        --maintainer)
            require_value "$1" $#
            shift
            [[ -n "$1" ]] || die_usage "option '--maintainer' requires a non-empty value"
            MAINTAINER="$1"
            shift
            ;;
        --maintainer=*)
            _val=${1#*=}
            [[ -n "$_val" ]] || die_usage "option '--maintainer' requires a non-empty value"
            MAINTAINER="$_val"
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
            if [[ $# -gt 0 ]]; then
                die_usage "unexpected argument: $1"
            fi
            ;;
        *)
            die_usage "unknown argument: $1"
            ;;
    esac
done

# ---------- Validate metadata ----------
if [[ "$VERSION_SET" -eq 1 ]]; then
    RAW_VERSION="$VERSION_INPUT"
else
    if [[ ! -f "$REPO_ROOT/Cargo.toml" ]]; then
        die "Cargo.toml not found at $REPO_ROOT/Cargo.toml; cannot determine version (use --version)"
    fi
    RAW_VERSION=$(read_version)
    if [[ -z "$RAW_VERSION" ]]; then
        die "could not determine [package] version from $REPO_ROOT/Cargo.toml (use --version)"
    fi
fi
UPSTREAM_VERSION=$(normalize_upstream_version "$RAW_VERSION")

if [[ ! "$REVISION" =~ ^[A-Za-z0-9.+~]+$ ]]; then
    die_usage "invalid Debian revision '$REVISION': it must be non-empty and contain only ASCII letters, digits, '+', '.', or '~'"
fi

if [[ -n "$MAINTAINER" && ( "$MAINTAINER" == *$'\n'* || "$MAINTAINER" == *$'\r'* ) ]]; then
    die_usage "maintainer must be a single line"
fi

if [[ "$DEPENDS_SET" -eq 1 ]]; then
    if [[ "$DEPENDS_INPUT" == *$'\n'* || "$DEPENDS_INPUT" == *$'\r'* ]]; then
        die_usage "option '--depends' must be a single line"
    fi
    if [[ -n "$DEPENDS_INPUT" && -z "${DEPENDS_INPUT//[[:space:]]/}" ]]; then
        die_usage "option '--depends' must not be blank; pass --depends \"\" to omit the Depends field"
    fi
fi

# ---------- Resolve package architecture ----------
if [[ -n "$ARCH_INPUT" ]]; then
    case "$ARCH_INPUT" in
        amd64|x86_64) DEBARCH=amd64 ;;
        arm64|aarch64) DEBARCH=arm64 ;;
        *)
            die_usage "unsupported --arch '$ARCH_INPUT' (supported: amd64, x86_64, arm64, aarch64)"
            ;;
    esac
elif [[ -n "$TARGET" ]]; then
    case "$TARGET" in
        x86_64-*) DEBARCH=amd64 ;;
        aarch64-*) DEBARCH=arm64 ;;
        *)
            die_usage "cannot infer Debian architecture from --target '$TARGET'; pass --arch amd64 or --arch arm64"
            ;;
    esac
else
    DEBARCH=amd64
fi

if [[ -n "$TARGET" && "$TARGET" != *linux* ]]; then
    die_usage "--target '$TARGET' is not a Linux target; .deb packages require a Linux ELF binary"
fi

# ---------- Preflight checks ----------
if [[ "$BINARY_SET" -eq 0 ]]; then
    HOST_OS=$(uname -s 2>/dev/null || printf 'unknown')
    if [[ "$HOST_OS" != "Linux" && -z "$TARGET" ]]; then
        die "building from source on $HOST_OS requires a Linux --target triple (for example x86_64-unknown-linux-musl) or --binary <linux-elf>; refusing to build a non-Linux executable"
    fi
fi

if ! command -v dpkg-deb >/dev/null 2>&1; then
    die "dpkg-deb not found. Run this script on Debian/Ubuntu (or inside a Debian/Ubuntu container or WSL) and install the 'dpkg' package."
fi

for _req in "$REPO_ROOT/README.md" "$REPO_ROOT/LICENSE" "$UNIT_TEMPLATE" "$ENV_TEMPLATE"; do
    if [[ ! -f "$_req" ]]; then
        die "required file not found: $_req"
    fi
done

# ---------- Obtain the binary ----------
if [[ "$BINARY_SET" -eq 1 ]]; then
    BINARY=$(abs_path "$BINARY")
    if [[ ! -e "$BINARY" ]]; then
        die "binary not found: $BINARY"
    fi
    if [[ ! -f "$BINARY" ]]; then
        die "binary is not a regular file: $BINARY"
    fi
    if [[ ! -r "$BINARY" ]]; then
        die "binary is not readable: $BINARY"
    fi
    printf 'Using existing binary: %s\n' "$BINARY" >&2
else
    if ! command -v cargo >/dev/null 2>&1; then
        die "cargo not found; install Rust or pass --binary <linux-elf>"
    fi

    TARGET_DIR=$(abs_path "${CARGO_TARGET_DIR:-$REPO_ROOT/target}")
    cargo_args=(build --release --locked)
    if [[ -n "$TARGET" ]]; then
        cargo_args+=(--target "$TARGET")
    fi
    if [[ -n "$FEATURES" ]]; then
        cargo_args+=(--features "$FEATURES")
    fi

    printf 'Building with cargo: %s (target dir: %s)\n' "${cargo_args[*]}" "$TARGET_DIR" >&2
    (
        cd -- "$REPO_ROOT"
        CARGO_TARGET_DIR="$TARGET_DIR" RUSTC_BOOTSTRAP="${RUSTC_BOOTSTRAP:-1}" \
            cargo "${cargo_args[@]}"
    )

    if [[ -n "$TARGET" ]]; then
        BINARY="$TARGET_DIR/$TARGET/release/$PACKAGE_NAME"
    else
        BINARY="$TARGET_DIR/release/$PACKAGE_NAME"
    fi
    if [[ ! -f "$BINARY" ]]; then
        die "cargo build succeeded but the expected binary was not found: $BINARY"
    fi
    if [[ ! -r "$BINARY" ]]; then
        die "built binary is not readable: $BINARY"
    fi
fi

# ---------- Validate ELF and detect architecture ----------
ELF_ARCH=""
detect_elf_arch() {
    local bin=$1 magic raw
    local -a bytes=()

    magic=$(od -An -tx1 -N4 -- "$bin" | tr -d ' \n')
    if [[ "$magic" != "7f454c46" ]]; then
        die "ELF validation failed for $bin: expected ELF magic 7f454c46, got '${magic:-<empty>}'"
    fi

    raw=$(od -An -tu1 -j18 -N2 -- "$bin" | tr '\n' ' ')
    read -r -a bytes <<< "$raw" || true
    if [[ ${#bytes[@]} -lt 1 ]]; then
        die "ELF validation failed for $bin: file is too short to contain the ELF machine field"
    fi

    case "${bytes[0]}" in
        62) ELF_ARCH=amd64 ;;
        183) ELF_ARCH=arm64 ;;
        *)
            die "unsupported ELF machine '${bytes[0]}' for $bin: only x86_64 (amd64) and AArch64 (arm64) ELF binaries are supported"
            ;;
    esac
}

detect_elf_arch "$BINARY"
if [[ "$ELF_ARCH" != "$DEBARCH" ]]; then
    die "ELF architecture mismatch: $BINARY is $ELF_ARCH (ELF machine), but the package architecture is $DEBARCH; pass --arch $ELF_ARCH or use a matching binary/target"
fi

# ---------- Resolve Depends ----------
DEPENDS_VALUE=""
if [[ "$DEPENDS_SET" -eq 1 ]]; then
    DEPENDS_VALUE="$DEPENDS_INPUT"
else
    if command -v readelf >/dev/null 2>&1; then
        phdrs=$(readelf -l -- "$BINARY" 2>/dev/null || true)
        if [[ "$phdrs" == *INTERP* ]]; then
            DEPENDS_VALUE="libc6"
            if [[ "$phdrs" == *ld-musl* ]]; then
                printf "warning: %s uses the musl dynamic loader; default Depends: libc6 may be wrong. Override with --depends (or --depends \"\" for a fully static binary).\n" \
                    "$BINARY" >&2
            fi
        else
            DEPENDS_VALUE=""
            printf 'info: %s is statically linked (no ELF INTERP segment); omitting Depends.\n' "$BINARY" >&2
        fi
    else
        DEPENDS_VALUE="libc6"
        printf "warning: readelf not found; defaulting to Depends: libc6. Use --depends \"\" for a fully static (musl) binary or --depends '<expr>' to override.\n" >&2
    fi
fi

# ---------- Stage the package tree in a private native temp directory ----------
# Always stage on the native /tmp filesystem (never on the output filesystem):
# chmod/modes are unreliable on drvfs (/mnt/c) and output dirs may be remote.
TMP_ROOT=$(mktemp -d /tmp/web-search-mcp-deb.XXXXXX)
PKG_DIR="$TMP_ROOT/pkg"
TMP_OUT_DIR="$TMP_ROOT/out"
mkdir -p -- "$PKG_DIR" "$TMP_OUT_DIR"
chmod 0755 -- "$PKG_DIR"

for _dir in \
    DEBIAN \
    usr usr/bin \
    usr/share usr/share/doc "usr/share/doc/$PACKAGE_NAME" \
    lib lib/systemd lib/systemd/system \
    etc etc/default; do
    install -d -m 0755 -- "$PKG_DIR/$_dir"
done

FINAL_NAME="${PACKAGE_NAME}_${UPSTREAM_VERSION}-${REVISION}_${DEBARCH}.deb"
TMP_OUT_DEB="$TMP_OUT_DIR/$FINAL_NAME"

# DEBIAN/control (Description continuation lines must begin with one space;
# blank lines in the extended description are represented by " .").
{
    printf 'Package: %s\n' "$PACKAGE_NAME"
    printf 'Version: %s-%s\n' "$UPSTREAM_VERSION" "$REVISION"
    printf 'Section: net\n'
    printf 'Priority: optional\n'
    printf 'Architecture: %s\n' "$DEBARCH"
    printf 'Maintainer: %s\n' "$MAINTAINER"
    printf 'Homepage: %s\n' "$HOMEPAGE"
    if [[ -n "$DEPENDS_VALUE" ]]; then
        printf 'Depends: %s\n' "$DEPENDS_VALUE"
    fi
    printf 'Description: %s\n' "$SYNOPSIS"
    cat <<'EOF'
 A high-performance Model Context Protocol (MCP) server exposing web search
 and fetch tools for upstream providers such as DeepSeek and Brave.
 .
 In HTTP mode (the default), clients supply provider API keys per request
 via the Authorization: Bearer header; no keys are stored on the server.
 stdio mode reads DEEPSEEK_API_KEY and BRAVE_API_KEY from the environment.
 .
 The package installs a hardened systemd service listening on 127.0.0.1:8080
 and [::1]:8080 by default, configured through /etc/default/web-search-mcp.
EOF
} > "$PKG_DIR/DEBIAN/control"
chmod 0644 -- "$PKG_DIR/DEBIAN/control"

# Maintainer scripts: POSIX sh, deb-systemd-helper/deb-systemd-invoke based.
# Service failures are tolerated so package configuration/removal never breaks
# because systemd is absent (chroot/container) or the port is already in use.
cat > "$PKG_DIR/DEBIAN/preinst" <<'EOF'
#!/bin/sh
set -e

# /etc/default/web-search-mcp is a regular payload file, NOT a dpkg conffile, so
# dpkg would overwrite it during unpack. Move any existing admin copy aside
# before unpack (covers upgrades, reinstalls and install-after-remove) and let
# postinst move it back over the freshly unpacked default.
case "${1:-}" in
    install|upgrade)
        ROOT="${DPKG_ROOT:-}"
        ENV_FILE="$ROOT/etc/default/web-search-mcp"
        KEEP="$ENV_FILE.dpkg-preserve"
        if { [ -e "$ENV_FILE" ] || [ -L "$ENV_FILE" ]; } &&
           { [ ! -e "$KEEP" ] && [ ! -L "$KEEP" ]; }; then
            mv "$ENV_FILE" "$KEEP"
        fi
        ;;
esac

exit 0
EOF
chmod 0755 -- "$PKG_DIR/DEBIAN/preinst"

cat > "$PKG_DIR/DEBIAN/postinst" <<'EOF'
#!/bin/sh
set -e

UNIT=web-search-mcp.service

if [ "${1:-}" = "configure" ]; then
    # Restore the admin's environment file moved aside by preinst over the
    # default copy unpacked by dpkg (preserving content, mode, owner and
    # symlink state). Fresh installs keep the default unpacked from payload.
    # The file is not a conffile, so dpkg never prompts and options such as
    # --force-confnew never touch it. DPKG_ROOT is honored for staged/offline
    # installs (empty during normal installs).
    ROOT="${DPKG_ROOT:-}"
    ENV_FILE="$ROOT/etc/default/web-search-mcp"
    KEEP="$ENV_FILE.dpkg-preserve"
    if [ -e "$KEEP" ] || [ -L "$KEEP" ]; then
        mv -f "$KEEP" "$ENV_FILE"
    fi

    # Enable the unit on fresh installs and keep it enabled on upgrades,
    # while respecting an explicit administrator disable (was-enabled).
    # deb-systemd-helper also works when systemd is not running.
    if command -v deb-systemd-helper >/dev/null 2>&1; then
        deb-systemd-helper unmask "$UNIT" >/dev/null 2>&1 || true
        if deb-systemd-helper --quiet was-enabled "$UNIT"; then
            deb-systemd-helper enable "$UNIT" >/dev/null 2>&1 || true
        else
            deb-systemd-helper update-state "$UNIT" >/dev/null 2>&1 || true
        fi
    fi

    # With a running systemd: reload units, start on fresh install, or
    # try-restart an already running service on upgrade. Failure to start
    # must not abort dpkg configuration.
    if [ -d /run/systemd/system ]; then
        if command -v systemctl >/dev/null 2>&1; then
            systemctl daemon-reload >/dev/null 2>&1 || true
        fi
        if command -v deb-systemd-invoke >/dev/null 2>&1; then
            if [ -n "${2:-}" ]; then
                deb-systemd-invoke try-restart "$UNIT" >/dev/null 2>&1 || true
            else
                deb-systemd-invoke start "$UNIT" >/dev/null 2>&1 || true
            fi
        fi
    fi
fi

exit 0
EOF
chmod 0755 -- "$PKG_DIR/DEBIAN/postinst"

cat > "$PKG_DIR/DEBIAN/prerm" <<'EOF'
#!/bin/sh
set -e

UNIT=web-search-mcp.service

# On removal stop the service and move the non-conffile env file aside before
# dpkg deletes package files; postrm on remove puts it back (purge deletes it).
# Upgrades leave the process running: postinst performs a try-restart after the
# new binary and unit are in place.
if [ "${1:-}" = "remove" ]; then
    if [ -d /run/systemd/system ] && command -v deb-systemd-invoke >/dev/null 2>&1; then
        deb-systemd-invoke stop "$UNIT" >/dev/null 2>&1 || true
    fi
    ROOT="${DPKG_ROOT:-}"
    ENV_FILE="$ROOT/etc/default/web-search-mcp"
    KEEP="$ENV_FILE.dpkg-preserve"
    if { [ -e "$ENV_FILE" ] || [ -L "$ENV_FILE" ]; } &&
       { [ ! -e "$KEEP" ] && [ ! -L "$KEEP" ]; }; then
        mv "$ENV_FILE" "$KEEP"
    fi
fi

exit 0
EOF
chmod 0755 -- "$PKG_DIR/DEBIAN/prerm"

cat > "$PKG_DIR/DEBIAN/postrm" <<'EOF'
#!/bin/sh
set -e

UNIT=web-search-mcp.service

# Put back the env file moved aside in preinst/prerm on plain remove or on
# aborted install/upgrade (Debian policy 10.7.3: keep config on remove).
case "${1:-}" in
    remove|abort-install|abort-upgrade)
        ROOT="${DPKG_ROOT:-}"
        KEEP="$ROOT/etc/default/web-search-mcp.dpkg-preserve"
        if [ -e "$KEEP" ] || [ -L "$KEEP" ]; then
            mv -f "$KEEP" "$ROOT/etc/default/web-search-mcp"
        fi
        ;;
esac

# Drop enablement state and local config on purge so a later reinstall is clean.
case "${1:-}" in
    purge)
        rm -f "${DPKG_ROOT:-}/etc/default/web-search-mcp" \
              "${DPKG_ROOT:-}/etc/default/web-search-mcp.dpkg-preserve"
        if command -v deb-systemd-helper >/dev/null 2>&1; then
            deb-systemd-helper purge "$UNIT" >/dev/null 2>&1 || true
            deb-systemd-helper unmask "$UNIT" >/dev/null 2>&1 || true
        fi
        ;;
esac

# Reload systemd after unit files or enablement links changed.
case "${1:-}" in
    remove|purge|upgrade|abort-install|disappear)
        if [ -d /run/systemd/system ] && command -v systemctl >/dev/null 2>&1; then
            systemctl daemon-reload >/dev/null 2>&1 || true
        fi
        ;;
esac

exit 0
EOF
chmod 0755 -- "$PKG_DIR/DEBIAN/postrm"

# Render unit from canonical packaging/web-search-mcp.service, overriding only
# ExecStart= and EnvironmentFile=. No CLI flags in ExecStart so EnvironmentFile
# settings take effect.
render_unit() {
    local src=$1 dst=$2 exec_start=$3 env_file=$4
    UNIT_EXEC_START="$exec_start" UNIT_ENV_FILE="$env_file" awk '
        BEGIN { es = ENVIRON["UNIT_EXEC_START"]; ef = ENVIRON["UNIT_ENV_FILE"] }
        /^ExecStart=/       { print "ExecStart=" es; next }
        /^EnvironmentFile=/ { print "EnvironmentFile=" ef; next }
        { print }
    ' "$src" > "$dst" || die "failed to render unit from $src"
    chmod 0644 -- "$dst"
    if [[ "$(wc -l < "$src")" -ne "$(wc -l < "$dst")" ]] ||
       [[ "$(grep -c '^ExecStart=' "$dst")" -ne 1 ]] ||
       ! grep -Fxq -- "ExecStart=$exec_start" "$dst" ||
       ! grep -Fxq -- "EnvironmentFile=$env_file" "$dst"; then
        die "rendered unit failed sanity checks: $dst"
    fi
}

render_unit "$UNIT_TEMPLATE" "$PKG_DIR/lib/systemd/system/web-search-mcp.service" \
    "/usr/bin/web-search-mcp" "-/etc/default/web-search-mcp"

# Ship /etc/default/web-search-mcp once as the live config file. It is NOT
# registered as a dpkg conffile (raw dpkg-deb does not auto-conffile /etc files
# and we emit no DEBIAN/conffiles), so dpkg never prompts about it; preinst/prerm
# move an existing copy aside before unpack/remove and postinst/postrm restore
# it, while purge removes it. No duplicate template in /usr/share is installed.
install -m 0644 -- "$ENV_TEMPLATE" "$PKG_DIR/etc/default/web-search-mcp"

# Binary, README, and machine-readable copyright with the full AGPL-3.0 text.
install -m 0755 -- "$BINARY" "$PKG_DIR/usr/bin/$PACKAGE_NAME"
install -m 0644 -- "$REPO_ROOT/README.md" "$PKG_DIR/usr/share/doc/$PACKAGE_NAME/README.md"

{
    cat <<'EOF'
Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/
Upstream-Name: web-search-mcp
Upstream-Contact: Hammerklavier-cn <hammerklavier-cn@users.noreply.github.com>
Source: https://github.com/Hammerklavier-cn/web-search-mcp

Files: *
Copyright: 2026 Hammerklavier-cn
License: AGPL-3.0-only

License: AGPL-3.0-only
EOF
    awk '{ sub(/\r$/, ""); if ($0 ~ /^[[:space:]]*$/) print " ."; else print " " $0 }' "$REPO_ROOT/LICENSE"
} > "$PKG_DIR/usr/share/doc/$PACKAGE_NAME/copyright"
chmod 0644 -- "$PKG_DIR/usr/share/doc/$PACKAGE_NAME/copyright"

# ---------- Build the .deb ----------
# --root-owner-group: root:root ownership without needing root privileges.
# -Zxz -z9: widely installable xz compression (older dpkg lacks zstd).
printf 'Building Debian archive: %s\n' "$TMP_OUT_DEB" >&2
dpkg-deb --root-owner-group -Zxz -z9 --build "$PKG_DIR" "$TMP_OUT_DEB"

# Copy into the output directory via a temporary file in that same directory,
# then rename atomically. This also works across filesystems (e.g. /mnt/c).
if ! mkdir -p -- "$OUTPUT_DIR"; then
    die "failed to create output directory: $OUTPUT_DIR"
fi
OUTPUT_DIR=$(cd -- "$OUTPUT_DIR" && pwd)
FINAL_DEB="$OUTPUT_DIR/$FINAL_NAME"
OUTPUT_TMP="$OUTPUT_DIR/.${FINAL_NAME}.tmp.$$"
cp -- "$TMP_OUT_DEB" "$OUTPUT_TMP"
mv -f -- "$OUTPUT_TMP" "$FINAL_DEB"
OUTPUT_TMP=""

printf '\nBuilt package: %s\n' "$FINAL_DEB"
printf '  Package:      %s\n' "$PACKAGE_NAME"
printf '  Version:      %s-%s\n' "$UPSTREAM_VERSION" "$REVISION"
printf '  Architecture: %s\n' "$DEBARCH"
if [[ -n "$DEPENDS_VALUE" ]]; then
    printf '  Depends:      %s\n' "$DEPENDS_VALUE"
else
    printf '  Depends:      (none)\n'
fi
printf '\nInspect:   dpkg-deb -I %q\n' "$FINAL_DEB"
printf 'Install:   sudo apt install %q\n' "$FINAL_DEB"
printf 'Configure: sudoedit /etc/default/%s\n' "$PACKAGE_NAME"
printf 'Service:   sudo systemctl status %s\n' "$PACKAGE_NAME"
