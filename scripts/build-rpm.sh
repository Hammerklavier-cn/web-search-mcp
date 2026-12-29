#!/usr/bin/env bash
# Build an RPM package for web-search-mcp without requiring root.
#
# Self-contained: the systemd unit, /etc/sysconfig default file and the RPM
# spec are generated inside a private temporary directory (never ~/rpmbuild).
# The binary is validated as a Linux ELF matching the requested architecture
# before rpmbuild is invoked.
set -euo pipefail

PACKAGE="web-search-mcp"
PROJECT_URL="https://github.com/Hammerklavier-cn/web-search-mcp"

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)"
REPO_ROOT="$(cd -- "$SCRIPT_DIR/.." && pwd -P)"

BINARY=""
TARGET=""
FEATURES=""
VERSION=""
RELEASE="1"
ARCH=""
OUTPUT_DIR=""
KEEP_TEMP=0

die() {
  printf 'error: %s\n' "$*" >&2
  exit 1
}

warn() {
  printf 'warning: %s\n' "$*" >&2
}

info() {
  printf '==> %s\n' "$*"
}

print_help() {
  cat <<EOF
Usage: scripts/build-rpm.sh [OPTIONS]

Build a .rpm package for web-search-mcp without root (uses a private rpmbuild
_topdir in a temporary directory, never ~/rpmbuild).

Options:
  --binary <path>        Package an existing Linux ELF binary instead of
                         building with cargo.
  --target <triple>      Rust target triple passed to \`cargo build --target\`
                         (e.g. x86_64-unknown-linux-musl). Non-Linux hosts
                         must pass a Linux target for source builds.
  --features <features>  Value passed to \`cargo build --features\`
                         (default: crate default features).
  --version <ver>        Override package version (default: [package] version
                         from Cargo.toml). '-' is replaced with '_' (rpm
                         Version cannot contain '-').
  --release <rel>        RPM Release (default: 1; allowed: [A-Za-z0-9.]).
  --arch <arch>          Target architecture: x86_64 (alias amd64) or aarch64
                         (alias arm64). Default: --arch if given, else
                         inferred from --target, else x86_64. Must match the
                         ELF e_machine of the binary.
  -o, --output-dir <dir> Output directory (default: <repo>/dist). Created if
                         missing. Final name:
                         web-search-mcp-<version>-<release>.<rpmarch>.rpm
  --keep-temp            Keep the temporary build directory for debugging and
                         print its path on exit.
  -h, --help             Show this help and exit.

  \`--opt=value\` forms are also accepted for options that take a value.

Installed files:
  /usr/bin/web-search-mcp
  /etc/sysconfig/web-search-mcp                     (%config(noreplace), 0644)
  /usr/lib/systemd/system/web-search-mcp.service     (systemd unit, 0644)
  /usr/share/doc/web-search-mcp/README.md            (%doc, 0644)
  /usr/share/doc/web-search-mcp/LICENSE              (%doc, 0644)

Install behavior:
  - Fresh install runs systemctl daemon-reload only: the service is NOT enabled
    or started automatically (RHEL/Fedora convention), so you can review the
    config file first.
  - Upgrades try-restart an already running service; removal stops it.
  - Requires rpmbuild on the build machine (install 'rpm-build' on RHEL/Fedora,
    'rpm-build' on openSUSE). Does not require root to build.

Examples:
  # Build a static musl binary from source on Linux and package it
  scripts/build-rpm.sh --target x86_64-unknown-linux-musl

  # Package an existing Linux ELF binary
  scripts/build-rpm.sh --binary ./web-search-mcp --version 1.2.3 --release 7 -o ./dist

  # Package an aarch64 Linux ELF binary
  scripts/build-rpm.sh --binary ./web-search-mcp-aarch64 --arch arm64

After installing:
  1. Review /etc/sysconfig/web-search-mcp (default WSM_LISTEN=127.0.0.1:8080).
     HTTP mode is multi-tenant: clients pass provider API keys per request via
     'Authorization: Bearer <key>'; no API key is configured server-side.
     To listen beyond loopback set WSM_LISTEN=0.0.0.0:8080 and, for non-loopback
     hostnames, WSM_ALLOWED_HOSTS=mcp.example.com (loopback is always allowed).
     Ports below 1024 need extra capabilities or a reverse proxy in front.
  2. sudo systemctl enable --now web-search-mcp
  3. curl http://127.0.0.1:8080/healthz    # returns 'ok'

Build notes:
  - Without --binary, runs 'cargo build --release --locked' (plus --target /
    --features when given) in the repo root with RUSTC_BOOTSTRAP=1 exported
    (needed by ferritls's core::simd), honoring CARGO_TARGET_DIR.
  - Recommended: musl static target (x86_64-unknown-linux-musl or
    aarch64-unknown-linux-musl). The binary uses pure-Rust TLS (rustls + ferritls)
    with embedded webpki-roots CA certificates, so it does not depend on the
    host's glibc version or system CA bundle.
  - Before calling rpmbuild, the binary is checked via od for ELF magic
    (7f454c46) and e_machine (62=x86_64, 183=aarch64). Non-Linux executables
    (such as Windows .exe) and arch mismatches are rejected.
EOF
}

# ---------------------------------------------------------------------------
# Parse arguments
# ---------------------------------------------------------------------------
while [ "$#" -gt 0 ]; do
  case "$1" in
    --binary)
      [ "$#" -ge 2 ] || die "--binary 需要一个参数"
      [ -n "$2" ] || die "--binary 不能为空"
      BINARY="$2"
      shift 2
      ;;
    --binary=*)
      BINARY="${1#*=}"
      [ -n "$BINARY" ] || die "--binary 不能为空"
      shift
      ;;
    --target)
      [ "$#" -ge 2 ] || die "--target 需要一个参数"
      [ -n "$2" ] || die "--target 不能为空"
      TARGET="$2"
      shift 2
      ;;
    --target=*)
      TARGET="${1#*=}"
      [ -n "$TARGET" ] || die "--target 不能为空"
      shift
      ;;
    --features)
      [ "$#" -ge 2 ] || die "--features 需要一个参数"
      [ -n "$2" ] || die "--features 不能为空"
      FEATURES="$2"
      shift 2
      ;;
    --features=*)
      FEATURES="${1#*=}"
      [ -n "$FEATURES" ] || die "--features 不能为空"
      shift
      ;;
    --version)
      [ "$#" -ge 2 ] || die "--version 需要一个参数"
      [ -n "$2" ] || die "--version 不能为空"
      VERSION="$2"
      shift 2
      ;;
    --version=*)
      VERSION="${1#*=}"
      [ -n "$VERSION" ] || die "--version 不能为空"
      shift
      ;;
    --release)
      [ "$#" -ge 2 ] || die "--release 需要一个参数"
      [ -n "$2" ] || die "--release 不能为空"
      RELEASE="$2"
      shift 2
      ;;
    --release=*)
      RELEASE="${1#*=}"
      [ -n "$RELEASE" ] || die "--release 不能为空"
      shift
      ;;
    --arch)
      [ "$#" -ge 2 ] || die "--arch 需要一个参数"
      [ -n "$2" ] || die "--arch 不能为空"
      ARCH="$2"
      shift 2
      ;;
    --arch=*)
      ARCH="${1#*=}"
      [ -n "$ARCH" ] || die "--arch 不能为空"
      shift
      ;;
    -o|--output-dir)
      [ "$#" -ge 2 ] || die "$1 需要一个参数"
      [ -n "$2" ] || die "$1 不能为空"
      OUTPUT_DIR="$2"
      shift 2
      ;;
    --output-dir=*|-o=*)
      OUTPUT_DIR="${1#*=}"
      [ -n "$OUTPUT_DIR" ] || die "$1 不能为空"
      shift
      ;;
    --keep-temp)
      KEEP_TEMP=1
      shift
      ;;
    -h|--help)
      print_help
      exit 0
      ;;
    --)
      shift
      if [ "$#" -gt 0 ]; then
        die "不接受位置参数: $1（使用 --help 查看帮助）"
      fi
      break
      ;;
    -*)
      die "未知选项: $1（使用 --help 查看帮助）"
      ;;
    *)
      die "不接受位置参数: $1（使用 --help 查看帮助）"
      ;;
  esac
done

# ---------------------------------------------------------------------------
# Version / Release / Arch
# ---------------------------------------------------------------------------
if [ -z "$VERSION" ]; then
  [ -f "$REPO_ROOT/Cargo.toml" ] || die "未找到 $REPO_ROOT/Cargo.toml，无法解析版本号"
  VERSION="$(
    awk '
      {
        line = $0
        sub(/\r$/, "", line)
        t = line
        gsub(/^[ \t]+|[ \t]+$/, "", t)
        if (t ~ /^\[.*\]$/) {
          in_pkg = (t == "[package]")
          next
        }
        if (in_pkg && t ~ /^version[ \t]*=/) {
          v = t
          sub(/^version[ \t]*=[ \t]*/, "", v)
          sub(/[ \t]*#.*$/, "", v)
          gsub(/[" \t]/, "", v)
          print v
          exit
        }
      }
    ' "$REPO_ROOT/Cargo.toml"
  )"
  [ -n "$VERSION" ] || die "无法从 $REPO_ROOT/Cargo.toml 的 [package] 段解析 version"
fi

case "$VERSION" in
  *-*)
    warn "RPM Version 不能包含 '-'，已将版本号 '$VERSION' 中的 '-' 替换为 '_'"
    VERSION="${VERSION//-/_}"
    ;;
esac
if ! [[ "$VERSION" =~ ^[A-Za-z0-9._+]+$ ]]; then
  die "非法版本号: $VERSION（RPM Version 仅允许字母、数字、'.'、'_'、'+'，不能含空白或其它字符）"
fi

if ! [[ "$RELEASE" =~ ^[A-Za-z0-9.]+$ ]]; then
  die "非法 --release: $RELEASE（仅允许 [A-Za-z0-9.]）"
fi

normalize_arch() {
  case "$1" in
    x86_64|amd64)
      printf 'x86_64\n'
      ;;
    aarch64|arm64)
      printf 'aarch64\n'
      ;;
    *)
      return 1
      ;;
  esac
}

RPMARCH=""
if [ -n "$ARCH" ]; then
  RPMARCH="$(normalize_arch "$ARCH")" || die "不支持的 --arch: $ARCH（支持: x86_64/amd64、aarch64/arm64）"
elif [ -n "$TARGET" ]; then
  case "$TARGET" in
    x86_64-*)
      RPMARCH="x86_64"
      ;;
    aarch64-*)
      RPMARCH="aarch64"
      ;;
    *)
      die "无法从 --target '$TARGET' 推断目标架构，请显式传入 --arch x86_64|aarch64"
      ;;
  esac
else
  RPMARCH="x86_64"
fi

# ---------------------------------------------------------------------------
# Temporary directory cleanup
# ---------------------------------------------------------------------------
WORK_DIR=""
cleanup() {
  local rc=$?
  trap - EXIT
  if [ "$KEEP_TEMP" -eq 1 ] && [ -n "$WORK_DIR" ]; then
    printf '==> 已保留临时构建目录: %s\n' "$WORK_DIR" >&2
  elif [ -n "$WORK_DIR" ] && [ -d "$WORK_DIR" ]; then
    rm -rf -- "$WORK_DIR"
  fi
  exit "$rc"
}
trap cleanup EXIT

# ---------------------------------------------------------------------------
# Obtain the binary (prebuilt or via cargo)
# ---------------------------------------------------------------------------
if [ -n "$BINARY" ]; then
  [ -f "$BINARY" ] || die "--binary 指定的文件不存在或不是普通文件: $BINARY"
  [ -r "$BINARY" ] || die "--binary 指定的文件不可读: $BINARY"
  BIN="$(cd -- "$(dirname -- "$BINARY")" && pwd -P)/$(basename -- "$BINARY")"
else
  host_os="$(uname -s)"
  if [ "$host_os" != "Linux" ]; then
    case "$TARGET" in
      *linux*)
        ;;
      *)
        die "当前主机不是 Linux（uname -s = $host_os），直接 cargo build 会产出非 Linux 二进制；请在 Linux 上运行，或传入 --binary <Linux ELF>，或显式指定 --target x86_64-unknown-linux-musl"
        ;;
    esac
  fi

  command -v cargo >/dev/null 2>&1 || die "未找到 cargo，无法从源码构建；请安装 Rust 工具链或使用 --binary <Linux ELF>"

  cargo_args=(build --release --locked)
  if [ -n "$TARGET" ]; then
    cargo_args+=(--target "$TARGET")
  fi
  if [ -n "$FEATURES" ]; then
    cargo_args+=(--features "$FEATURES")
  fi

  info "构建源码: (cd $REPO_ROOT && RUSTC_BOOTSTRAP=${RUSTC_BOOTSTRAP:-1} cargo ${cargo_args[*]})"
  (
    cd -- "$REPO_ROOT" && RUSTC_BOOTSTRAP="${RUSTC_BOOTSTRAP:-1}" cargo "${cargo_args[@]}"
  ) || die "cargo build 失败"

  target_dir="${CARGO_TARGET_DIR:-$REPO_ROOT/target}"
  case "$target_dir" in
    /*|[A-Za-z]:[\\/]*)
      ;;
    *)
      target_dir="$REPO_ROOT/$target_dir"
      ;;
  esac
  if [ -n "$TARGET" ]; then
    BIN="$target_dir/$TARGET/release/$PACKAGE"
  else
    BIN="$target_dir/release/$PACKAGE"
  fi
  [ -f "$BIN" ] || die "cargo build 完成但未找到二进制文件: $BIN"
fi

# ---------------------------------------------------------------------------
# Validate that the binary is a Linux ELF for the requested architecture
# ---------------------------------------------------------------------------
validate_elf() {
  local bin="$1"
  local requested_arch="$2"
  local magic b0 b1 machine expected

  [ -f "$bin" ] || die "二进制不存在或不是普通文件: $bin"

  magic="$(od -An -tx1 -N4 -- "$bin" | tr -d ' \n')"
  if [ "$magic" != "7f454c46" ]; then
    die "不是 Linux ELF 二进制（期望 ELF 魔数 7f454c46，实际为 '${magic:-<空>}'）: $bin"
  fi

  # e_machine: 2-byte little-endian field at offset 18.
  set -- $(od -An -tu1 -j18 -N2 -- "$bin")
  b0="${1:-}"
  b1="${2:-}"
  if [ -z "$b0" ] || [ -z "$b1" ]; then
    die "无法读取 ELF e_machine 字段（文件过短）: $bin"
  fi
  machine=$(( b0 + b1 * 256 ))

  case "$requested_arch" in
    x86_64)
      expected=62
      ;;
    aarch64)
      expected=183
      ;;
    *)
      die "内部错误: 未知目标架构 $requested_arch"
      ;;
  esac

  if [ "$machine" -ne "$expected" ]; then
    die "ELF 架构与目标架构不符：--arch $requested_arch 需要 e_machine=$expected，但二进制 e_machine=$machine: $bin"
  fi
}

validate_elf "$BIN" "$RPMARCH"

# ---------------------------------------------------------------------------
# Require rpmbuild only after argument/binary validation
# ---------------------------------------------------------------------------
command -v rpmbuild >/dev/null 2>&1 || die "未找到 rpmbuild（RHEL/Fedora 安装 rpm-build，openSUSE 安装 rpm-build）"

# ---------------------------------------------------------------------------
# Private rpmbuild topdir + payload staging
# ---------------------------------------------------------------------------
WORK_DIR="$(mktemp -d "${TMPDIR:-/tmp}/web-search-mcp-rpm.XXXXXX")" || die "无法创建临时目录"
TOPDIR="$WORK_DIR/rpmbuild"
PAYLOAD_DIR="$WORK_DIR/payload"
mkdir -p -- \
  "$TOPDIR/BUILD" \
  "$TOPDIR/RPMS" \
  "$TOPDIR/SOURCES" \
  "$TOPDIR/SPECS" \
  "$TOPDIR/SRPMS" \
  "$TOPDIR/BUILDROOT" \
  "$PAYLOAD_DIR"

[ -f "$REPO_ROOT/README.md" ] || die "未找到 $REPO_ROOT/README.md"
[ -f "$REPO_ROOT/LICENSE" ] || die "未找到 $REPO_ROOT/LICENSE"

install -m 0755 -- "$BIN" "$PAYLOAD_DIR/$PACKAGE"
install -m 0644 -- "$REPO_ROOT/README.md" "$PAYLOAD_DIR/README.md"
install -m 0644 -- "$REPO_ROOT/LICENSE" "$PAYLOAD_DIR/LICENSE"

# systemd unit: HTTP mode, no CLI flags so EnvironmentFile's WSM_* values apply.
cat > "$PAYLOAD_DIR/web-search-mcp.service" <<'EOF'
[Unit]
Description=web-search-mcp MCP server (HTTP)
Documentation=https://github.com/Hammerklavier-cn/web-search-mcp
After=network-online.target
Wants=network-online.target

[Service]
Type=simple
ExecStart=/usr/bin/web-search-mcp
EnvironmentFile=-/etc/sysconfig/web-search-mcp
Restart=on-failure
RestartSec=2s
DynamicUser=yes
NoNewPrivileges=yes
PrivateTmp=yes
ProtectSystem=strict
ProtectHome=yes
ProtectKernelTunables=yes
ProtectKernelModules=yes
ProtectControlGroups=yes
RestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX
CapabilityBoundingSet=

[Install]
WantedBy=multi-user.target
EOF
chmod 0644 -- "$PAYLOAD_DIR/web-search-mcp.service"

# /etc/sysconfig/web-search-mcp: systemd EnvironmentFile syntax (KEY=value, no export).
cat > "$PAYLOAD_DIR/web-search-mcp.env" <<'EOF'
# Configuration for web-search-mcp.
# This file uses systemd EnvironmentFile syntax: KEY=value (no `export`).
#
# The packaged service runs in HTTP mode (multi-tenant). DeepSeek/Brave API
# keys are supplied by each client on every request in the
# "Authorization: Bearer <key>" header, so no API key is stored here.
# (DEEPSEEK_API_KEY / BRAVE_API_KEY are only used by `--transport stdio`.)
#
# Listen address. Defaults to loopback only; use 0.0.0.0:8080 (or a specific
# address) to accept remote connections. Ports below 1024 (e.g. 80/443) need
# extra privileges/capabilities, or put a reverse proxy in front.
WSM_LISTEN=127.0.0.1:8080
#
# Extra allowed Host header values, comma-separated. Loopback is always allowed.
# Set this when exposing the server under a public hostname / reverse proxy.
# WSM_ALLOWED_HOSTS=mcp.example.com
#
# Optional result cache (disabled by default).
# WSM_CACHE_ENABLED=true
# WSM_CACHE_TTL_SECS=300
#
# Log filter (e.g. info, debug, web_search_mcp=debug).
# RUST_LOG=info
EOF
chmod 0644 -- "$PAYLOAD_DIR/web-search-mcp.env"

# ---------------------------------------------------------------------------
# Generate the spec file (no placeholders: values are expanded here)
# ---------------------------------------------------------------------------
SPEC="$TOPDIR/SPECS/web-search-mcp.spec"

cat > "$SPEC" <<EOF
%global debug_package %{nil}
%global _build_id_links none
%{!?_unitdir:%global _unitdir /usr/lib/systemd/system}

Name:           $PACKAGE
Version:        $VERSION
Release:        %{release_num}
Summary:        High-performance MCP server for web search and fetch (DeepSeek, Brave)
License:        AGPL-3.0-only
URL:            $PROJECT_URL

# rpmbuild only accepts a BuildArch that is compatible with the build host;
# for cross-arch packaging let --target set the package architecture instead.
%if "%{_target_cpu}" == "%{?_host_cpu}"
BuildArch:      $RPMARCH
%endif

EOF

cat >> "$SPEC" <<'EOF'
%description
web-search-mcp is a high-performance Model Context Protocol (MCP) server for
web search and fetch providers (DeepSeek and Brave).

HTTP mode (the default) is multi-tenant: clients select the provider by URL
path (/deepseek or /brave) and pass their API key on every request in the
"Authorization: Bearer <key>" header. A GET /healthz endpoint is provided for
liveness checks. A stdio mode is also available for local MCP clients.

%prep
:

%build
:

%install
install -D -m 0755 "%{_payload_dir}/web-search-mcp" "%{buildroot}%{_bindir}/web-search-mcp"
install -D -m 0644 "%{_payload_dir}/web-search-mcp.service" "%{buildroot}%{_unitdir}/web-search-mcp.service"
install -D -m 0644 "%{_payload_dir}/web-search-mcp.env" "%{buildroot}%{_sysconfdir}/sysconfig/web-search-mcp"
install -D -m 0644 "%{_payload_dir}/README.md" "%{buildroot}%{_defaultdocdir}/web-search-mcp/README.md"
install -D -m 0644 "%{_payload_dir}/LICENSE" "%{buildroot}%{_defaultdocdir}/web-search-mcp/LICENSE"

%preun
if [ "${1:-}" = "0" ]; then
    if command -v systemctl >/dev/null 2>&1; then
        systemctl stop web-search-mcp.service >/dev/null 2>&1 || :
    fi
fi

%post
if command -v systemctl >/dev/null 2>&1; then
    systemctl daemon-reload >/dev/null 2>&1 || :
    if [ -n "${1:-}" ] && [ "$1" -ge 2 ]; then
        systemctl try-restart web-search-mcp.service >/dev/null 2>&1 || :
    fi
fi

%postun
if command -v systemctl >/dev/null 2>&1; then
    systemctl daemon-reload >/dev/null 2>&1 || :
fi

%files
%attr(0755,root,root) %{_bindir}/web-search-mcp
%attr(0644,root,root) %config(noreplace) %{_sysconfdir}/sysconfig/web-search-mcp
%attr(0644,root,root) %{_unitdir}/web-search-mcp.service
%doc %{_defaultdocdir}/web-search-mcp/README.md
%doc %{_defaultdocdir}/web-search-mcp/LICENSE
EOF

# ---------------------------------------------------------------------------
# Build RPM in the private topdir
# ---------------------------------------------------------------------------
info "构建 RPM: $PACKAGE-$VERSION-$RELEASE.$RPMARCH"
rpmbuild -bb \
  --define "_topdir $TOPDIR" \
  --define "_payload_dir $PAYLOAD_DIR" \
  --define "release_num $RELEASE" \
  --target "$RPMARCH" \
  "$SPEC"

# Locate the generated main package (never guess a dist suffix).
RPM_DIR="$TOPDIR/RPMS/$RPMARCH"
built_rpm=""
if [ -d "$RPM_DIR" ]; then
  shopt -s nullglob
  rpm_files=("$RPM_DIR"/*.rpm)
  shopt -u nullglob
  if [ "${#rpm_files[@]}" -gt 0 ]; then
    for f in "${rpm_files[@]}"; do
      case "$(basename -- "$f")" in
        *debuginfo*|*debugsource*)
          continue
          ;;
      esac
      built_rpm="$f"
      break
    done
  fi
fi
[ -n "$built_rpm" ] || die "rpmbuild 结束但未在 $RPM_DIR 下找到生成的 .rpm 文件"

# ---------------------------------------------------------------------------
# Copy final RPM to the output directory
# ---------------------------------------------------------------------------
if [ -z "$OUTPUT_DIR" ]; then
  OUTPUT_DIR="$REPO_ROOT/dist"
fi
mkdir -p -- "$OUTPUT_DIR" || die "无法创建输出目录: $OUTPUT_DIR"
OUTPUT_DIR="$(cd -- "$OUTPUT_DIR" && pwd -P)"
OUT_NAME="$PACKAGE-$VERSION-$RELEASE.$RPMARCH.rpm"
DEST="$OUTPUT_DIR/$OUT_NAME"
cp -f -- "$built_rpm" "$DEST" || die "无法复制 RPM 到 $DEST"
[ -s "$DEST" ] || die "生成的 RPM 为空: $DEST"
info "RPM 已生成: $DEST"
