# Packaging guide

Packaging scripts live in `scripts/`. Shared Linux service and environment
templates live in `packaging/` (single source of truth). None of the scripts need
root privileges to *build* a package; outputs go to `dist/` by default (which is
gitignored). All scripts support `--help` and `--opt=value` syntax, and use exit
codes `0` (success), `1` (runtime/build failure), `2` (invalid CLI usage).

| Target | Script | Default artifact | Static files used | Tool requirement |
|---|---|---|---|---|
| Docker | `scripts/build-docker.sh` | Image tag `web-search-mcp:<version>` | `scripts/Dockerfile`, `.dockerignore` | `docker` (uses `buildx` if available) |
| RPM | `scripts/build-rpm.sh` | `dist/web-search-mcp-<ver>-<rel>.<rpmarch>.rpm` | `packaging/web-search-mcp.service`, `packaging/web-search-mcp.env` | `rpmbuild` (`rpm-build`), Linux |
| DEB | `scripts/build-deb.sh` | `dist/web-search-mcp_<ver>-<rev>_<debarch>.deb` | `packaging/web-search-mcp.service`, `packaging/web-search-mcp.env` | `dpkg-deb` (≥ 1.19 for `--root-owner-group`) |
| tar.xz | `scripts/build-tar-xz.sh` | `dist/web-search-mcp-<ver>-linux-<arch>.tar.xz` | `packaging/web-search-mcp.service`, `packaging/web-search-mcp.env` (`install.sh` body generated inline) | GNU `tar` + `xz` |

All scripts set `umask 022` and verify their static input files (`README.md`,
`LICENSE` and, for Linux packages, the `packaging/` templates) plus required
packaging tools (`rpmbuild`, `dpkg-deb`, `tar`/`xz`) **before** running `cargo
build`, so a missing tool or template fails in milliseconds instead of after a
long compile.

## Canonical `packaging/` templates

- **`packaging/web-search-mcp.service`**: canonical systemd unit and the single
  place for all shared unit directives (hardening, restart policy, dependencies).
  It is a **complete, valid unit file with no placeholders** — you can drop it
  straight into `/etc/systemd/system/` or a package for manual `/usr/local`
  installs (`ExecStart=/usr/local/bin/web-search-mcp`,
  `EnvironmentFile=-/etc/web-search-mcp/web-search-mcp.env`). It passes
  `systemd-analyze verify` directly (given the binary exists).
- **`packaging/web-search-mcp.env`**: canonical systemd `EnvironmentFile` defaults
  and commented examples (`WSM_LISTEN=127.0.0.1:8080` active, everything else
  commented, API-key policy notes). Packages ship it verbatim (or byte-identical
  copy) to their respective env file paths.

How each format uses them (no heredoc copies inside scripts):

| Format | Unit handling | Env file handling |
|---|---|---|
| RPM | `render_unit` (`awk` via `ENVIRON`) replaces only `ExecStart=` and `EnvironmentFile=` lines from the canonical file, preserving all other lines and comments, then asserts line-count equality and exact directive presence. | Byte-identical copy to `/etc/sysconfig/web-search-mcp` (`%config(noreplace)`). |
| DEB | Same `render_unit` mechanism. | Byte-identical copy to `/etc/default/web-search-mcp` (dpkg conffile). |
| tar.xz | **Copied verbatim** from canonical file (defaults already match `/usr/local`); `install.sh` inside the archive rewrites `ExecStart=` at install time if `--prefix` is non-default. | Byte-identical copy to `config/web-search-mcp.env.example`; `install.sh` installs it to `/etc/web-search-mcp/web-search-mcp.env` only if absent. |

`render_unit` uses `awk` with `ENVIRON` rather than `sed` so paths containing
`&`, `|` or `/` are never treated as replacement pattern syntax.

## Common conventions (`build-rpm.sh`, `build-deb.sh`, `build-tar-xz.sh`)

### Binary sourcing and ELF safety

Every script accepts either:

- `--binary <path>` — package an already-built Linux ELF binary directly (skips
  `cargo build`).
- Source build (no `--binary`):
  `cargo build --release --locked [--target <triple>] [--features <list>]`
  run in the repo root with `RUSTC_BOOTSTRAP=1` exported (unless already set),
  honoring `CARGO_TARGET_DIR`. On non-Linux hosts (`uname -s` != `Linux`) a source
  build is refused unless a Linux `--target` triple is explicitly supplied, so a
  Windows `.exe` is never accidentally built and packaged.

Before packaging, all three scripts verify with POSIX `od` (no `file` needed):

- ELF magic `7f454c46` (`0x7f` + `ELF`); rejects Windows PE (`MZ`) etc.
- `e_machine` field (offset 18): `62` (`0x3e`, x86_64) or `183` (`0xb7`, aarch64),
  and reject if it disagrees with the selected `--arch`.

### Shared options

- `--binary <path>`, `--target <triple>`, `--features <list>`
- `--version <ver>` — default parsed with `awk` from the `[package]` section of
  `Cargo.toml`.
- `--arch <arch>` — accepts `x86_64`/`amd64` and `aarch64`/`arm64`. Default:
  explicit `--arch`, else inferred from `--target` prefix, else `x86_64`.
  Each format normalizes to its native arch label (`x86_64`/`aarch64` for RPM and
  tar.xz; `amd64`/`arm64` for DEB). RPM/DEB run on `x86_64` and `aarch64`/`arm64`
  (pure Rust deps; only `ferritls-backend-x86_64` is target-gated to x86_64 in
  `Cargo.toml`).
- `-o` / `--output-dir <dir>` — default `<repo>/dist` (created if missing; relative
  paths are relative to the current working directory).
- `--keep-temp` — keep temporary build/staging directories for debugging and
  print their paths on exit (by default they are removed via an `EXIT` trap).
- `-h` / `--help` — print usage and exit `0`; unknown flags or malformed option
  values exit `2` (with a `Try '<script> --help'` hint on stderr).

### Static musl builds (recommended for portable packages)

Dependencies are pure Rust (rustls + ferritls TLS with embedded `webpki-roots` CA
certificates, pure-Rust gzip/brotli decompression, moka, tokio) — no OpenSSL, ring
or `zstd-sys`. Building for musl produces a fully static binary with no shared
library requirements:

```bash
rustup target add x86_64-unknown-linux-musl
scripts/build-tar-xz.sh --target x86_64-unknown-linux-musl
scripts/build-deb.sh    --target x86_64-unknown-linux-musl   # omits Depends when no INTERP
scripts/build-rpm.sh    --target x86_64-unknown-linux-musl   # rpmbuild auto-Requires on static binary is minimal
```

On a system without `rustup` musl target support, build natively on Linux with
`cargo build --release` (glibc binary) and pass `--binary target/release/web-search-mcp`
to any script. Cross-building `aarch64` requires a suitable linker (e.g. a cross
GCC toolchain or `cargo-zigbuild`).

## Docker (`scripts/Dockerfile`, `scripts/build-docker.sh`)

### Dockerfile design

- Multi-stage build with build context = **repository root**:
  - Builder: `FROM rust:1-bookworm AS builder`, `ENV RUSTC_BOOTSTRAP=1`,
    `WORKDIR /build`. Copies only `Cargo.toml`, `Cargo.lock`, `.cargo/` and `src/`
    (Cargo auto-discovers no tests dir and builds lib+bin cleanly), runs
    `cargo build --release --locked`. Note `.cargo/config.toml` is also copied so
    the repository's cargo config applies.
  - Runtime: `FROM debian:bookworm-slim` (same Debian 12 / glibc as builder).
    Installs `ca-certificates` and `curl` (for `HEALTHCHECK`; the binary itself
    uses embedded webpki roots), creates system user/group `web-search-mcp`
    with fixed UID/GID `10001` (no home directory, `nologin` shell), copies binary
    to `/usr/local/bin/web-search-mcp` mode `0755`.
  - Runtime defaults: `ENV WSM_LISTEN=0.0.0.0:8080` (overrides binary's loopback
    default so container port mapping works) and `RUST_LOG=info`; `EXPOSE 8080`;
    `USER 10001:10001`; `HEALTHCHECK` runs
    `curl -fsS "http://127.0.0.1:${WSM_LISTEN##*:}/healthz"` in shell form — the
    POSIX parameter expansion runs at container runtime so overriding `WSM_LISTEN`
    with a custom port (e.g. `-e WSM_LISTEN=0.0.0.0:9090`) automatically updates
    the healthcheck port too.
  - Entrypoint: exec form `ENTRYPOINT ["/usr/local/bin/web-search-mcp"]` with no
    `CMD`, so signals reach PID 1 directly, default transport stays HTTP, and
    appended arguments (`--transport stdio`, etc.) pass straight through.
- `.dockerignore` excludes `.git`, `.github`, `target`, `dist`, `tests`,
  `deny.toml`, `rust-toolchain.toml`, editor noise — deliberately **keeps**
  `.cargo/`, `src/`, `Cargo.toml` and `Cargo.lock`. Excluding `rust-toolchain.toml`
  avoids the container's rustup installing extra components (`clippy`/`rustfmt`).

### Wrapper options

`--tag` (repeatable; default `web-search-mcp:<version>`), `--platform` (default
`linux/amd64`), `--push`, `--no-cache`, `--pull`, `--build-arg KEY=VALUE`
(repeatable), `-f`/`--file` (default `scripts/Dockerfile`), `--context` (default
repo root), `--dry-run`.

- With `docker buildx`: runs `docker buildx build ... --load` (default) or
  `--push` (with `--push` flag) — never both at once. Multi-arch builds or
  cross-platform builds use buildx as usual.
- Without buildx: falls back to `docker build` (loads locally by default) and runs
  `docker push` per tag if `--push` was given.
- `--dry-run` prints the fully shell-quoted `buildx` command without requiring
  docker or a running daemon.

Running examples:

```bash
docker run --rm -p 8080:8080 web-search-mcp:0.1.0
docker run --rm -i -e DEEPSEEK_API_KEY web-search-mcp:0.1.0 --transport stdio --provider deepseek
docker run --rm -e WSM_LISTEN=0.0.0.0:8080 -e WSM_ALLOWED_HOSTS=mcp.example.com \
  -p 8080:8080 web-search-mcp:0.1.0
```

## RPM (`scripts/build-rpm.sh`)

### Package layout and spec details

- `%{_bindir}/web-search-mcp` (`/usr/bin/web-search-mcp`, 0755, `root:root`)
- `%{_unitdir}/web-search-mcp.service` (`/usr/lib/systemd/system/...`, 0644; falls
  back to `/usr/lib/systemd/system` when `_unitdir` macro is undefined)
- `%attr(0644,root,root) %config(noreplace) %{_sysconfdir}/sysconfig/web-search-mcp`
- `%doc` `README.md` and `LICENSE` under `%{_defaultdocdir}/web-search-mcp/`
- Metadata: `License: AGPL-3.0-only`, `Release: %{release_num}` (passed via
  `--define`, default `1`, no automatic `.dist` suffix — script renames/copies the
  found `.rpm` deterministically to `<ver>-<rel>.<rpmarch>.rpm`).
- `%global debug_package %{nil}` and `%global _build_id_links none` (avoid empty
  debuginfo subpackages or build-id symlink trees for an externally built binary).
- Cross-arch packaging: script passes `--target <rpmarch>` to `rpmbuild` and wraps
  `BuildArch:` in `%if "%{_target_cpu}" == "%{?_host_cpu}"` so rpmbuild's host
  `BuildArch` compatibility check doesn't reject cross-arch packages.
- ELF `Requires`/`Provides` are left to rpmbuild's automatic generators (`glibc`
  binaries get `libc.so.6` versioned deps; static musl binaries need none).

### Scriptlets (POSIX `/bin/sh`, no systemd macro dependency)

- `%post`: `systemctl daemon-reload` (if `systemctl` exists); on upgrade (`$1 >= 2`)
  `systemctl try-restart web-search-mcp.service`. Fresh install (`$1 = 1`) does
  **not** enable or start the service (RHEL/Fedora convention).
- `%preun`: on full removal (`$1 = 0`, not upgrade) stops the service.
- `%postun`: `systemctl daemon-reload`.
- Scriptlets never fail the transaction on systemd errors (`|| :`).

### Options specific to RPM

`--release <rel>` (default `1`, `[A-Za-z0-9.]` only). Version `-` is replaced by
`_` with a warning (RPM `Version` cannot contain `-`).

Build in private `$TOPDIR` inside `mktemp -d`: never touches `~/rpmbuild`, no
`Source0` tarball required, runs without root.

## DEB (`scripts/build-deb.sh`)

### Package layout and control fields

- `usr/bin/web-search-mcp` (0755)
- `lib/systemd/system/web-search-mcp.service` (0644, Debian convention path)
- `etc/default/web-search-mcp` (0644) — dpkg automatically treats files under
  `/etc` as conffiles, so no `DEBIAN/conffiles` file is emitted (edits preserved
  across upgrades).
- `usr/share/doc/web-search-mcp/README.md` and
  `usr/share/doc/web-search-mcp/copyright` — machine-readable copyright format
  embedding the full `LICENSE` text (Debian's `common-licenses` does not ship an
  `AGPL-3` file, so embedding is self-contained and safe everywhere).
- `control` fields: `Package`, `Version: <upstream>-<revision>`,
  `Section: net`, `Priority: optional`, `Architecture` (`amd64` or `arm64`),
  `Maintainer`, `Homepage`, optional `Depends`, multi-line `Description` with
  properly space-prefixed continuation lines and ` .` blank lines.
- Built with `dpkg-deb --root-owner-group -Zxz -z9 --build`:
  - `--root-owner-group` gives `root:root` ownership without root.
  - `-Zxz` forces `xz` compression. Debian 13's `dpkg-deb` defaults to `zstd`,
    which older systems (e.g. Ubuntu 20.04 `dpkg` 1.19) cannot unpack; `xz` works
    on all supported Debian/Ubuntu releases.

### Maintainer scripts (`#!/bin/sh`, `set -e`, mode 0755, `exit 0`)

Use `deb-systemd-helper` and `deb-systemd-invoke` (shipped in the `dpkg` package on
all supported Debian/Ubuntu systems). Service failures are tolerated (`|| true`)
so chroot installs or busy ports never abort `dpkg`:

- `postinst` on `configure`: unmask; if `deb-systemd-helper was-enabled` (which
  checks recorded statefile links on disk and is true on first install), `enable`,
  else `update-state` (respects an administrator's prior `disable`). When systemd
  is running (`/run/systemd/system` present): `daemon-reload`, then start on fresh
  install (`$2` empty) or `try-restart` on upgrade (`$2` non-empty).
- `prerm` on `remove`: `deb-systemd-invoke stop`. Upgrades leave the process
  running until `postinst` performs `try-restart`.
- `postrm`: on `purge` runs `deb-systemd-helper purge` and `unmask`; on
  `remove|purge|upgrade|abort-install|disappear` runs `daemon-reload` when systemd
  is present.

### Options specific to DEB

- `--revision <rev>` (alias `--release <rev>`, default `1`, `[A-Za-z0-9.+~]`).
- `--version` with `-` replaces `-` with `~` (e.g. `1.2-rc1` → `1.2~rc1`, which is
  valid Debian version syntax and sorts before `1.2`).
- `--maintainer "<Name <email>>"` (default
  `Hammerklavier-cn <hammerklavier-cn@users.noreply.github.com>`).
- `--depends <expr>` — override `Depends:` (use `--depends ""` to omit it).
  Default auto-detection uses `readelf -l` (when available): ELF with `INTERP`
  segment defaults to `Depends: libc6` (warns if musl dynamic loader detected);
  static ELF omits `Depends`. Without `readelf`, defaults to `libc6` with a warning.

## tar.xz (`scripts/build-tar-xz.sh`)

### Archive contents and layout

Single top-level directory `web-search-mcp-<version>-linux-<arch>/` containing
exactly these entries (plus directory entries):

```
├── bin/web-search-mcp                 (0755)
├── config/web-search-mcp.env.example  (0644)
├── systemd/web-search-mcp.service     (0644; ExecStart=/usr/local/bin/web-search-mcp)
├── install.sh                         (0755)
├── LICENSE                            (0644)
└── README.md                          (0644)
```

### Reproducibility and permission normalization

- GNU tar flags: `--format=gnu --sort=name --mtime=@${SOURCE_DATE_EPOCH:-0}
  --owner=0 --group=0 --numeric-owner --no-recursion`.
- Modes are set explicitly on three fragments — directories (`0755`), executables
  (`bin/web-search-mcp`, `install.sh` at `0755`), and data files (`0644`) — combined
  with `tar --concatenate` (removes intermediate end-of-archive markers). A single
  `--mode='u=rwX,go=rX'` would fail on filesystems that misreport execute bits
  (MSYS `/tmp` noacl reports `chmod +x` ELF files as 0644; WSL drvfs `/mnt/c`
  reports all files as 0777), and GNU tar's `--mode` is global (last one wins), not
  positional. Concatenating explicit-mode fragments guarantees `0755`/`0644` and
  `0/0` ownership on every filesystem.
- Compressed with `xz -9 -T1`, verified with `xz -t` before moving atomically into
  `--output-dir`. Setting `SOURCE_DATE_EPOCH` (seconds since epoch) embeds a fixed
  timestamp; identical inputs yield byte-identical `.tar.xz` files.

### `install.sh` (inside the extracted archive)

Writes files only; never calls `systemctl`. Locates its own directory via
`BASH_SOURCE` so it can be run from any working directory.

Options:
- `--prefix <abs-path>` (default `/usr/local`; must be absolute; trailing `/` stripped)
- `--destdir <dir>` (overrides `DESTDIR` environment variable; trailing `/` stripped)
- `--no-systemd` (install only binary and docs; skip unit and env file)
- `-h` / `--help`

Paths written (under `<destdir>`):
- `<prefix>/bin/web-search-mcp` (`install -D -m 0755`)
- `<prefix>/share/doc/web-search-mcp/README.md` and `LICENSE` (`0644`)
- `/etc/systemd/system/web-search-mcp.service` (`0644`; local admin unit path picked
  up by systemd on all distros without colliding with rpm/deb paths in
  `/usr/lib` or `/lib`). The `ExecStart=` line is rewritten with `awk` (via
  `ENVIRON`, safe against regex metacharacters like `&`, `|`, `/`) to
  `<prefix>/bin/web-search-mcp` so non-default prefixes work.
- `/etc/web-search-mcp/web-search-mcp.env` (`0644`, copied from
  `config/web-search-mcp.env.example` **only if the destination does not already
  exist** — existing admin configuration is never overwritten; a notice is printed).

After running `install.sh` manually on a host (outside staging `DESTDIR`), apply
with `systemctl daemon-reload && systemctl enable --now web-search-mcp`.

## Shared systemd unit design

All three Linux package formats derive from `packaging/web-search-mcp.service`,
differing only in `ExecStart` binary path and `EnvironmentFile` path:

| Format | `ExecStart` | `EnvironmentFile` (`-` prefix = optional) |
|---|---|---|
| Canonical (`packaging/`) | `/usr/local/bin/web-search-mcp` | `-/etc/web-search-mcp/web-search-mcp.env` |
| RPM | `/usr/bin/web-search-mcp` (rendered) | `-/etc/sysconfig/web-search-mcp` (rendered) |
| DEB | `/usr/bin/web-search-mcp` (rendered) | `-/etc/default/web-search-mcp` (rendered) |
| tar.xz (`install.sh`) | `<prefix>/bin/web-search-mcp` (rewritten if non-default) | `-/etc/web-search-mcp/web-search-mcp.env` |

Common unit directives:

- `Type=simple`, `Restart=on-failure`, `RestartSec=2s`
- `After=network-online.target`, `Wants=network-online.target`, `WantedBy=multi-user.target`
- `ExecStart` contains **no CLI flags**: in clap CLI flags override env vars, so
  leaving them out ensures `EnvironmentFile` `WSM_*` settings (including
  `WSM_TRANSPORT` defaulting to `http`) all take effect.
- Sandbox/hardening: `DynamicUser=yes`, `NoNewPrivileges=yes`, `PrivateTmp=yes`,
  `ProtectSystem=strict`, `ProtectHome=yes`, `ProtectKernelTunables=yes`,
  `ProtectKernelModules=yes`, `ProtectControlGroups=yes`,
  `RestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX`, `CapabilityBoundingSet=`
  (empty). The cache is in-memory (`moka`), so no writable state directory is
  needed, and TLS trust roots are embedded so no system CA files are required.
- Binding to ports `< 1024` will fail under an empty `CapabilityBoundingSet`;
  use a port ≥1024 behind a reverse proxy (e.g. 8080 or 8443), or run the binary
  manually without the unit's sandbox. `EnvironmentFile` files use systemd syntax
  (`KEY=value`, `#` comments, **no** `export` prefix); files are read by systemd
  before dropping privileges so root-owned `0644` works fine with `DynamicUser=yes`.

## Continuous integration (`packaging` job in `.github/workflows/ci.yml`)

CI runs a `packaging smoke (linux)` job on `ubuntu-latest` that needs **no Rust
build** (runs in seconds using a copy of `/usr/bin/true` as a genuine x86_64 Linux
ELF fixture):

- Checks `bash -n`, LF line endings and `--help` on all `scripts/*.sh`, exit code
  `2` on unknown flags for the Linux package scripts, and `build-docker.sh
  --dry-run`.
- Verifies `packaging/web-search-mcp.service` and every unit produced by packages
  / `install.sh` using **`systemd-analyze verify`** under an isolated `--root`
  directory (with stub target files for `sysinit`, `network-online`, `multi-user`,
  etc. and an executable fixture at the expected `ExecStart` path inside that
  root).
- Builds real `.deb` (`dpkg-deb`), `.rpm` (`rpmbuild`, after `apt-get install rpm`)
  and `.tar.xz` archives and asserts package metadata, file paths and `install.sh`
  staged installation results.
