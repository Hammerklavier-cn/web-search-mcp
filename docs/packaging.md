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
| Linux tar.xz | `scripts/build-tar-xz.sh` | `dist/web-search-mcp-<ver>-linux-<arch>[-<variant>].tar.xz` | `packaging/web-search-mcp.service`, `packaging/web-search-mcp.env` (`install.sh` body generated inline) | GNU `tar` + `xz` |
| Windows tar.xz | `scripts/build-windows-tar-xz.sh` | `dist/web-search-mcp-<ver>-windows-amd64[-<variant>].tar.xz` | `README.md`, `LICENSE` (no systemd files) | GNU `tar` + `xz` (MSYS2 UCRT64 works) |
| Docker (prebuilt, CI) | `scripts/Dockerfile.prebuilt` | Image with prebuilt static musl binary per `TARGETARCH` | Binaries staged at `linux/<arch>/web-search-mcp` in context | `docker buildx` |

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
| RPM | `render_unit` (`awk` via `ENVIRON`) replaces only `ExecStart=` and `EnvironmentFile=` lines from the canonical file, preserving all other lines and comments, then asserts line-count equality and exact directive presence. | Byte-identical copy to `/etc/sysconfig/web-search-mcp` (`%config(noreplace)` — local edits kept on upgrade, new defaults written as `.rpmnew`). |
| DEB | Same `render_unit` mechanism. | Byte-identical copy to `/usr/share/web-search-mcp/web-search-mcp.env`; `postinst` copies it to `/etc/default/web-search-mcp` **only if absent** (deliberately **not** a dpkg conffile — see DEB section below). |
| tar.xz | **Copied verbatim** from canonical file (defaults already match `/usr/local`); `install.sh` inside the archive rewrites `ExecStart=` at install time if `--prefix` is non-default, and updates `/etc/systemd/system/web-search-mcp.service` only if unmodified (otherwise saves `<unit>.new`). | Byte-identical copy to `config/web-search-mcp.env.example`; `install.sh` installs it to `/etc/web-search-mcp/web-search-mcp.env` only if absent. |

`render_unit` uses `awk` with `ENVIRON` rather than `sed` so paths containing
`&`, `|` or `/` are never treated as replacement pattern syntax.

## Common conventions (`build-rpm.sh`, `build-deb.sh`, `build-tar-xz.sh`)

### Binary sourcing and ELF safety

`build-rpm.sh`, `build-deb.sh` and `build-tar-xz.sh` accept either:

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
- `--variant <label>` — **only `build-tar-xz.sh` and `build-windows-tar-xz.sh`**.
  Optional label (allowed `[A-Za-z0-9._-]`, must not start with `.` or contain
  `..`) appended to the archive filename and top-level directory:
  `web-search-mcp-<ver>-linux-<arch>-<label>.tar.xz` or
  `web-search-mcp-<ver>-windows-amd64-<label>.tar.xz`. Omit it for the unchanged
  default filename. CI uses this to distinguish musl/gnu and x86-64-v3/v4 builds
  without overloading `--arch` (ELF `e_machine` stays `62`/`183`).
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
  - Web builder: `FROM rust:1-bookworm AS web-builder`, `ENV RUSTC_BOOTSTRAP=1`,
    adds the `wasm32-unknown-unknown` rustup target and downloads the prebuilt
    musl `trunk` release binary into `/usr/local/bin` (no slow source build of
    Trunk). Copies the minimal frontend inputs (`web/Cargo.toml`,
    `web/Cargo.lock`, `web/Trunk.toml`, `web/index.html`, `web/src`,
    `web/styles`, `web/favicon.svg`) and runs `trunk build --release --locked`
    to produce `/build/web/dist`.
  - Builder: `FROM rust:1-bookworm AS builder`, `ENV RUSTC_BOOTSTRAP=1`,
    `WORKDIR /build`. Copies `Cargo.toml`, `Cargo.lock`, `build.rs`, `.cargo/`,
    `src/` and `web/dist` from `web-builder`, then runs
    `cargo build --release --locked` so `rust-embed` compiles the real web UI
    into the binary. Note `.cargo/config.toml` is also copied so the
    repository's cargo config applies.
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
- `.dockerignore` excludes `.git`, `.github`, `target`, root `dist`, `tests`,
  `deny.toml`, `rust-toolchain.toml`, editor noise — deliberately **keeps**
  `.cargo/`, `src/`, `build.rs`, `web/` (sources for `web-builder`), `Cargo.toml`
  and `Cargo.lock`. Excluding `rust-toolchain.toml` avoids the container's rustup
  installing extra components (`clippy`/`rustfmt`).
- The image serves the embedded Web UI at `GET /` (plus `/api/info` and embedded
  static assets) alongside `POST /deepseek`, `POST /brave` and `GET /healthz`.
  Pass `--no-web` or `-e WSM_WEB_ENABLED=false` to the container to disable it.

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
- `%attr(0644,root,root) %config(noreplace) %{_sysconfdir}/sysconfig/web-search-mcp` —
  rpm preserves an admin-modified env file on upgrade (writing the new default
  alongside it as `.rpmnew`), and updates it normally when unmodified. Unit
  files intentionally stay non-`%config` vendor files: local unit overrides
  belong in systemd drop-ins (`systemctl edit web-search-mcp`, written under
  `/etc/systemd/system/web-search-mcp.service.d/`), which rpm never touches.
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
- `usr/share/web-search-mcp/web-search-mcp.env` (0644) — canonical env template.
- `/etc/default/web-search-mcp` (0644) is **not** shipped in the data archive and
  is **not** a dpkg conffile. A conffile under `/etc` causes interactive
  conffile prompts whenever the packaged template changes and can still be
  replaced under `--force-confnew` / noninteractive dpkg options. Instead,
  `postinst` copies the `/usr/share` template to `/etc/default/web-search-mcp`
  only when the file does not already exist:
  - admin edits are never overwritten on upgrade (even with `--force-confnew`),
    and `apt`/`dpkg` never prompt about conffiles;
  - the file survives `remove` (and `remove` + `install`) and is deleted on
    `purge` (both by dpkg for legacy tracked conffiles and by `postrm`);
  - no `DEBIAN/conffiles` file is needed.

**Upgrade compatibility from pre-fix `.deb` packages** (important):

Earlier `.deb` packages also lacked `DEBIAN/conffiles` (raw `dpkg-deb --build` does
**not** auto-generate conffiles — that is debhelper `dh_installdeb`'s job), so
`/etc/default/web-search-mcp` was a **regular (non-conffile) payload file**. On an
upgrade to a package that no longer ships that file, dpkg **deletes it as an
obsolete old-package regular file during unpack** — before `postinst` runs. A
bare `postinst` "copy if absent" therefore loses admin settings exactly once on
the first upgrade from an old package. To prevent that:

- `preinst` on `upgrade` moves an existing `/etc/default/web-search-mcp` (or
  symlink) to `/etc/default/web-search-mcp.dpkg-preserve` before unpack (atomic
  `mv` on the same filesystem, skipping if a backup already exists).
- `postinst` on `configure` moves `.dpkg-preserve` back to
  `/etc/default/web-search-mcp` first; only if neither exists does it install the
  `/usr/share` template (preserving original content, permissions and owner).
- `postrm` on `abort-install|abort-upgrade` restores any leftover
  `.dpkg-preserve` so an aborted upgrade cannot strand the admin's file, and on
  `purge` removes both the env file and any stray backup.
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

- `preinst` on `upgrade`: moves an existing `/etc/default/web-search-mcp` to
  `<file>.dpkg-preserve` so dpkg's removal of dropped regular payload files
  during unpack cannot delete admin edits.
- `postinst` on `configure`: restores `<file>.dpkg-preserve` if present, else
  installs `/etc/default/web-search-mcp` from
  `/usr/share/web-search-mcp/web-search-mcp.env` if (and only if) it does not
  already exist (honoring `DPKG_ROOT` for staged/offline installs), then unmask;
  if `deb-systemd-helper was-enabled` (which checks recorded statefile links on
  disk and is true on first install), `enable`, else `update-state` (respects an
  administrator's prior `disable`). When systemd is running
  (`/run/systemd/system` present): `daemon-reload`, then start on fresh install
  (`$2` empty) or `try-restart` on upgrade (`$2` non-empty).
- `prerm` on `remove`: `deb-systemd-invoke stop`. Upgrades leave the process
  running until `postinst` performs `try-restart`.
- `postrm`: on `abort-install`/`abort-upgrade` restores any leftover `.dpkg-preserve`
  env backup; on `purge` removes `/etc/default/web-search-mcp` (and any stray
  `.dpkg-preserve`) and runs `deb-systemd-helper purge` and `unmask`; on
  `remove|purge|upgrade|abort-install|disappear` runs `daemon-reload` when systemd
  is present.

Local systemd unit customizations (extra `Environment=`, resource limits,
sandbox changes) should be made via drop-ins (`sudo systemctl edit
web-search-mcp`), not by editing `/lib/systemd/system/web-search-mcp.service`,
which is a vendor-managed unit file replaced on package upgrades. Drop-ins under
`/etc/systemd/system/web-search-mcp.service.d/` survive DEB, RPM and tar.xz
upgrades.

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

Single top-level directory `web-search-mcp-<version>-linux-<arch>[-<variant>]/` containing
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
  `<prefix>/bin/web-search-mcp` so non-default prefixes work. On reinstall or
  upgrade `install.sh` renders the new unit to a temp file and compares the
  existing unit against the template with its current `ExecStart=` (so a prefix
  change alone is not treated as a local edit):
  - if unchanged by the admin (or absent), it installs the updated unit normally;
  - if locally modified, it leaves the existing unit untouched and writes the new
    default to `/etc/systemd/system/web-search-mcp.service.new` (with a printed
    notice) for manual review/merging.
- `/etc/web-search-mcp/web-search-mcp.env` (`0644`, copied from
  `config/web-search-mcp.env.example` **only if the destination does not already
  exist** — existing admin configuration is never overwritten; a notice is printed).

After running `install.sh` manually on a host (outside staging `DESTDIR`), apply
with `systemctl daemon-reload && systemctl enable --now web-search-mcp`.

## Windows tar.xz (`scripts/build-windows-tar-xz.sh`)

Packages a Windows PE32+ AMD64 executable (built with `x86_64-pc-windows-gnu`) as
a plain `.tar.xz` archive with **no systemd unit, `install.sh` or config files**:

```
web-search-mcp-<version>-windows-amd64[-<variant>]/
├── web-search-mcp.exe    (0755)
├── README.md             (0644)
└── LICENSE               (0644)
```

### Binary sourcing and PE validation

- `--binary <path>` packages an existing Windows `.exe`; without it, the script
  runs `cargo build --release --locked --target <triple>` where `<triple>`
  defaults to `x86_64-pc-windows-gnu` (never Cargo's implicit MSVC default).
  `--target` must contain `windows` (exit `2` otherwise).
- Before staging, `validate_pe_amd64` checks with POSIX `od` (no `file` or
  `objdump` needed):
  - file is at least 64 bytes and starts with `MZ` (`4d5a`);
  - the 32-bit little-endian `e_lfanew` field at offset 60 points inside the file
    (`64 <= pe_off` and `pe_off + 6 <= size`) to a `PE\0\0` (`50 45 00 00`) signature;
  - `IMAGE_FILE_HEADER.Machine` is `0x8664` (`x86_64` AMD64). Other machines or
    non-PE files (including Linux ELF) fail with exit code `1`.
- Options and exit codes (`0` / `1` / `2`) mirror `build-tar-xz.sh`, including
  `--version`, `--features`, `--arch amd64` (alias `x86_64`), `--variant`,
  `-o`/`--output-dir`, `--keep-temp` and `SOURCE_DATE_EPOCH` reproducibility
  (same fragment-concatenated GNU tar + `xz -9 -T1` + `xz -t` pipeline).

### Recommended MSYS2 UCRT64 toolchain build

On Windows build in an MSYS2 **UCRT64** environment (`msystem: UCRT64` via
`msys2/setup-msys2`) with `mingw-w64-ucrt-x86_64-gcc` installed and:

```bash
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER="$(cygpath -m "$(command -v gcc.exe)")"
cargo build --release --locked --target x86_64-pc-windows-gnu
scripts/build-windows-tar-xz.sh --binary target/x86_64-pc-windows-gnu/release/web-search-mcp.exe
```

Using UCRT64's `gcc.exe` makes the `x86_64-pc-windows-gnu` target link against the
Universal C Runtime (`api-ms-win-crt-*`, in-box on Windows 10+) rather than legacy
`msvcrt.dll`, with no `libgcc_s_seh-1.dll` or `libwinpthread-1.dll` dependencies.
Verify imports with `objdump -p web-search-mcp.exe | grep 'DLL Name'`. CI's
`release-windows` job asserts none of `msvcrt.dll`, `libgcc_s`, `libwinpthread`
or `libstdc++` appear.

**Note on `msys2/setup-msys2` install path:** the action defaults to `release: true`,
which installs a **fresh** MSYS2 into a temporary directory (not necessarily
`C:\msys64`). Inside a `shell: msys2 {0}` step, `/ucrt64/bin` always points at that
installation's UCRT64 bin, so resolve the linker dynamically instead of hardcoding
`C:/msys64/...`:

```bash
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER="$(cygpath -m "$(command -v gcc.exe)")"
```

## Prebuilt-binary Docker image (`scripts/Dockerfile.prebuilt`)

`scripts/Dockerfile` builds from Rust source inside Docker (single- or
multi-platform via QEMU/buildx). `scripts/Dockerfile.prebuilt` instead packages
**already-built static Linux musl binaries** — used by the release workflow so
multi-arch images never compile Rust under QEMU.

Expected build context layout:

```
<context>/
├── Dockerfile                 # copy of scripts/Dockerfile.prebuilt
├── linux/amd64/web-search-mcp # static x86_64 musl ELF
└── linux/arm64/web-search-mcp # static aarch64 musl ELF
```

The Dockerfile declares `ARG TARGETARCH` (BuildKit predefined per `--platform`)
and copies `linux/${TARGETARCH}/web-search-mcp`. Its runtime stage is identical
to `scripts/Dockerfile` (`debian:bookworm-slim`, `ca-certificates` + `curl`,
UID/GID `10001`, `WSM_LISTEN=0.0.0.0:8080`, `RUST_LOG=info`, `/healthz`
`HEALTHCHECK`, `ENTRYPOINT`). Even with prebuilt static binaries, cross-building
`linux/arm64` on an amd64 host needs QEMU registered (`docker/setup-qemu-action`)
because the runtime stage's `apt-get`/`groupadd` steps execute arm64 binaries.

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
  staged installation results, including config-preservation behavior (DEB
  `postinst` creates `/etc/default/web-search-mcp` only when absent, `preinst`
  `upgrade` + `postinst`/`postrm` preserve and abort-restore legacy payload env
  files across unpack, `remove` keeps it and `purge` removes it; RPM env is a
  config file; `install.sh` keeps modified env/unit files and only updates
  unmodified units in place).

The `packaging smoke (windows)` job (`packaging-windows` in `ci.yml`) runs on
`windows-latest` under `msys2 {0}` (UCRT64) with no Rust build. It checks all
`scripts/*.sh` for `bash -n`, LF line endings and `--help` exit `0`, verifies exit
`2` on unknown options for `build-windows-tar-xz.sh`, builds a real Windows
`.tar.xz` from a copy of `C:/Windows/System32/hostname.exe` (genuine AMD64 PE
fixture), checks `xz -t` and extracted files, and asserts non-PE input exits `1`.

## Releases (tag push and manual dispatch in `ci.yml`)

### Triggers and gating

Release jobs run only on:

- **`git tag v0.1.0 && git push origin v0.1.0`** — `push` with tag pattern `v*`.
- **Actions → CI → Run workflow** (`workflow_dispatch`) with optional inputs:
  - `tag` (string): tag to create/update (default `v<Cargo.toml version>`).
    Must match `^v[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$` and pass
    `git check-ref-format`.
  - `draft` (boolean, default `false`): create a **draft** GitHub release and
    **skip** pushing Docker images to GHCR.

`release-prep` has `needs: [fmt, check, clippy, test, packaging, packaging-windows, build-web, deny]`,
so all normal CI gates (plus the `build-web` frontend build) must pass on the
tagged commit before release builds start.

`release-prep` enforces:

1. Tag version (`TAG` without leading `v`) **must equal** `[package].version` in
   `Cargo.toml` (clap's `--version` comes from `CARGO_PKG_VERSION`, so mismatched
   tags would ship binaries reporting the wrong version).
2. If the tag already exists locally (e.g. manual dispatch on an existing tag),
   it must resolve to the commit being built (`github.sha`) — preventing assets
   built from one commit from being uploaded onto another commit's release.
3. Pre-release detection: a version containing `-` (e.g. `0.2.0-rc.1`) sets
   `prerelease=true`, which marks the GitHub release as prerelease, sets
   `make_latest: false`, and omits Docker `X.Y` and `latest` tags.

### Release artifact matrix

Every release package embeds the **same** web UI: a dedicated `build-web` CI job
builds `web/dist` once on `ubuntu-latest` via `scripts/build-web.sh` (Trunk) and
uploads it as the `web-dist` artifact. Both `release-linux` and `release-windows`
download that artifact into `web/dist` before `cargo build --release --locked`,
so `rust-embed` embeds identical assets into every cross-compiled binary. The
release Docker images (`scripts/Dockerfile.prebuilt`) reuse those musl binaries,
so they embed the UI too without any Node/Trunk step inside Docker. Package
layouts (`.deb`, `.rpm`, `.tar.xz`, Windows `.tar.xz`) are **unchanged** — the web
UI lives inside the binary, not in extra static files on disk. Builds without
`web/dist` fall back to a tiny placeholder page from `build.rs`.

Builds run natively on GitHub-hosted runners (repo is public, so `ubuntu-22.04-arm`
ARM64 runners are free):

| Matrix label | Runner | Target triple | Linker / libc | `RUSTFLAGS` | Packages produced |
|---|---|---|---|---|---|
| `amd64-gnu` | `ubuntu-22.04` | `x86_64-unknown-linux-gnu` | system gcc, glibc 2.35 | `-C target-cpu=x86-64` | `.deb`, `.rpm`, `.tar.xz` |
| `amd64-gnu-v3` | `ubuntu-22.04` | `x86_64-unknown-linux-gnu` | glibc | `-C target-cpu=x86-64-v3` | `.deb`, `.rpm`, `.tar.xz` |
| `amd64-gnu-v4` | `ubuntu-22.04` | `x86_64-unknown-linux-gnu` | glibc | `-C target-cpu=x86-64-v4` | `.deb`, `.rpm`, `.tar.xz` |
| `amd64-musl` | `ubuntu-22.04` | `x86_64-unknown-linux-musl` | self-contained musl 1.2.5 + default `cc` | `-C target-cpu=x86-64` | `.deb`, `.rpm`, `.tar.xz` |
| `amd64-musl-v3` | `ubuntu-22.04` | `x86_64-unknown-linux-musl` | self-contained musl 1.2.5 + default `cc` | `-C target-cpu=x86-64-v3` | `.deb`, `.rpm`, `.tar.xz` |
| `amd64-musl-v4` | `ubuntu-22.04` | `x86_64-unknown-linux-musl` | self-contained musl 1.2.5 + default `cc` | `-C target-cpu=x86-64-v4` | `.deb`, `.rpm`, `.tar.xz` |
| `arm64-gnu` | `ubuntu-22.04-arm` | `aarch64-unknown-linux-gnu` | native gcc, glibc 2.35 | *(default)* | `.deb`, `.rpm`, `.tar.xz` |
| `arm64-musl` | `ubuntu-22.04-arm` | `aarch64-unknown-linux-musl` | self-contained musl 1.2.5 + default `cc` | *(default)* | `.deb`, `.rpm`, `.tar.xz` |
| `windows-amd64` | `windows-latest` | `x86_64-pc-windows-gnu` | MSYS2 UCRT64 `gcc.exe` | `-C target-cpu=x86-64` | `.tar.xz` |
| `windows-amd64-v3` | `windows-latest` | `x86_64-pc-windows-gnu` | MSYS2 UCRT64 `gcc.exe` | `-C target-cpu=x86-64-v3` | `.tar.xz` |
| `windows-amd64-v4` | `windows-latest` | `x86_64-pc-windows-gnu` | MSYS2 UCRT64 `gcc.exe` | `-C target-cpu=x86-64-v4` | `.tar.xz` |

Naming scheme (for version `V`):

- **`.deb`** — internal `Architecture` stays `amd64` or `arm64` (Debian has no
  `x86-64-v3` architecture), and `--revision "1+<pkg_rel>"` with
  `pkg_rel ∈ {gnu, gnu.v3, gnu.v4, musl, musl.v3, musl.v4}` gives unique filenames
  and distinct package versions so switching variants works via `apt install
  ./file.deb` (no same-version refusal). Examples:
  `web-search-mcp_<V>-1+gnu_amd64.deb`, `web-search-mcp_<V>-1+musl.v3_amd64.deb`.
  glibc builds pass an exact `--depends "libc6 (>= <min-glibc>)"` computed from
  `objdump -T` symbol versions; musl static builds pass `--depends ""` (no
  `Depends:`). CI asserts `Package` and `Architecture` via `dpkg-deb -f`.
- **`.rpm`** — internal arch stays `x86_64`/`aarch64`; `--release "1.<pkg_rel>"`
  (RPM `Release` allows `.` but not `+`/`_` in our scripts) yields e.g.
  `web-search-mcp-<V>-1.gnu.x86_64.rpm`, `web-search-mcp-<V>-1.musl.v4.x86_64.rpm`.
  CI asserts metadata via `rpm -qp`.
- **Linux `.tar.xz`** — `build-tar-xz.sh --variant` produces e.g.
  `web-search-mcp-<V>-linux-x86_64-musl-x86-64-v3.tar.xz` and
  `web-search-mcp-<V>-linux-aarch64-gnu.tar.xz`, each with systemd unit,
  `config/` env example and `install.sh`.
- **Windows `.tar.xz`** — `web-search-mcp-<V>-windows-amd64.tar.xz`,
  `web-search-mcp-<V>-windows-amd64-x86-64-v3.tar.xz`,
  `web-search-mcp-<V>-windows-amd64-x86-64-v4.tar.xz` (built by
  `scripts/build-windows-tar-xz.sh`; CI checks UCRT-only DLL imports via
  `objdump -p`).

Safety and compatibility notes:

- Linux musl builds use **rustc's self-contained musl** (bundled musl 1.2.5 libc +
  `rcrt1.o` startup) with the **default `cc` linker driver** and no extra link
  flags; they assert **no `INTERP` program header and no `DT_NEEDED` entries**,
  so the binary is a fully static musl static-PIE executable independent of the
  distro's musl version. **Do not** override the linker with Ubuntu's system
  `musl-gcc` or pass `-C link-arg=-static`: `musl-gcc.specs` only selects `rcrt1.o`
  for `-static-pie`, so `-static` picks dynamic-PIE `Scrt1.o` and produces an
  `EXEC` binary mixing dynamic CRT with Rust's static-PIE objects, which
  **segfaults immediately on startup** (verified on `--version`, exit 139).
  Execution smoke tests (`--version`) run only when the
  runner CPU reports the needed flags in `/proc/cpuinfo` (`avx2` for v3;
  `avx512f` + `avx512bw` + `avx512dq` + `avx512vl` for v4). On Windows,
  `x86-64-v3`/`x86-64-v4` executables are **not** executed during CI because
  hosted runners are not guaranteed AVX-512.
- `SOURCE_DATE_EPOCH` is set to the commit timestamp (`git log -1 --format=%ct`)
  for reproducible `.tar.xz` archives.
- `release-publish` downloads `release-bin-*` with `merge-multiple: true`, asserts
  exact counts (8 `.deb` + 8 `.rpm` + 11 `.tar.xz` = 27 files, which also catches
  filename collisions), verifies every file is non-empty, generates and checks
  `SHA256SUMS`, and uploads everything via `softprops/action-gh-release@v3`
  (`generate_release_notes: true`, `fail_on_unmatched_files: true`).
- Per-job `GITHUB_TOKEN` permissions: default workflow permission is
  `contents: read`; only `release-publish` gets `contents: write` and
  `release-docker` gets `contents: read` + `packages: write`. If an organization
  policy caps `GITHUB_TOKEN` permissions below these, releases will fail with
  `403` and require org policy adjustment (or a PAT).

### Docker publishing to GHCR

`release-docker` publishes a **multi-architecture manifest list**
(`linux/amd64` + `linux/arm64`) to:

```
ghcr.io/<repository-owner-lowercased>/web-search-mcp
```

- Uses `secrets.GITHUB_TOKEN` via `docker/login-action` against `ghcr.io` — **no
  extra registry secrets to configure**.
- Packages the **baseline musl** static binaries from `release-bin-amd64-musl`
  and `release-bin-arm64-musl` (baseline `x86-64` so `linux/amd64` containers run
  on any x86_64 CPU) via `scripts/Dockerfile.prebuilt` — Rust is not recompiled
  inside Docker. QEMU (`platforms: arm64`) is used only for the small runtime
  `apt-get`/`groupadd` layers on the arm64 leg.
- Tags (`docker/metadata-action` with `flavor: latest=false`, explicit raw tags):
  - Always: `:<version>` (e.g. `:0.1.0` or `:0.2.0-rc.1`).
  - Non-prerelease only: `:<major>.<minor>` (e.g. `:0.1`) and `:latest`.
  - Draft manual runs: skipped entirely.
- OCI labels and annotations from `metadata-action` are attached to both image
  config and manifest so GHCR links the package to the repository
  (`org.opencontainers.image.source`).
- After pushing, the job inspects the remote manifest with
  `docker buildx imagetools inspect` (asserts both `linux/amd64` and `linux/arm64`
  entries), runs `<image>:<version> --version` and boots the container to verify
  `GET /healthz` returns `ok`.

**Important first-publish step (GHCR visibility):** the first push to a brand-new
GHCR package often creates it with **Private** visibility by default, even in a
public repository. After the first release, open **GitHub → Packages →
`web-search-mcp` → Package settings**:

1. Confirm it is linked to `web-search-mcp` under **Repository access** (should
   happen automatically from `org.opencontainers.image.source`).
2. Under **Danger Zone / Change visibility**, switch to **Public** so users can
   `docker pull` anonymously without logging in to `ghcr.io`.

**Re-running a failed release:** re-running failed jobs from the GitHub Actions UI
is idempotent for normal repositories (`softprops/action-gh-release` updates the
existing release and overwrites same-named assets; GHCR tags are overwritten).
If the repository enables GitHub's *Immutable releases* feature, existing release
assets cannot be replaced — bump the version instead.
