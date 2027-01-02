# This repository has two implementations. The Rust one is archived.

> **BloodFlow is built in Blood.** The active implementation is the workspace in
> [`blood/`](blood/workspace.blood): seventeen Blood packages, pinned to Blood `0.0.30`, tested on
> Linux, Windows and macOS by [`.github/workflows/blood-ci.yml`](.github/workflows/blood-ci.yml).
>
> **The Rust implementation in [`crates/`](crates/) is LEGACY / ARCHIVED.** It shipped the NEXUS betas
> and it stays here to be read, not to be built. No workflow in this repository compiles it, packages
> it or publishes it, and nothing in `blood/` depends on it.

## What was archived, exactly

| Path | What it is | Files |
| --- | --- | --- |
| `crates/nexus-app` | GPUI window, application entry, updater wiring, Windows icon resource | 9 `.rs` + `build.rs` |
| `crates/nexus-ui` | GPUI screens, layout, components, theme tokens | 17 `.rs` |
| `crates/nexus-core` | domain models, configuration, task lifecycle, phase contracts | 21 `.rs` |
| `crates/nexus-http` | HTTP/HTTPS engine, segmentation, resume, retries | 11 `.rs` |
| `crates/nexus-torrent` | BitTorrent v1 over a backported `librqbit` | 4 `.rs` |
| `crates/nexus-storage` | SQLite persistence, migrations, snapshots | 7 `.rs` |
| `crates/nexus-platform` | data/config/cache directories, `NEXUS_DATA_DIR`, `nexus.db` | 5 `.rs` |
| `crates/nexus-browser` | authenticated loopback browser bridge | 1 `.rs` |
| `crates/nexus-remote` | optional authenticated remote dashboard and API | 9 `.rs` |
| `crates/nexus-maintenance` | update checking, verification and staged install | 4 `.rs` |
| `crates/nexus-app/build.rs` | embeds `assets/icons/nexus-app-icon.ico` into the Windows binary | 1 |
| `Cargo.toml`, `Cargo.lock`, `rustfmt.toml` | the archived workspace: 10 members, version `0.5.0-beta.2`, GPL-3.0-or-later | 3 |
| `vendor/rqbit`, `vendor/zbus` | vendored Rust dependencies used only by the archived workspace | 2.5 MB + 821 KB |
| `scripts/validate_packages.py`, `scripts/release_metadata.py` | packaging validation and Ed25519 update metadata for `NEXUS-*` assets | 2 |
| `.github/scripts/ui-smoke.sh` | X11 window smoke test for the GPUI app | 1 |
| `.github/scripts/zbus-backport-check.sh` | `cargo test` regression check for the zbus backport | 1 |
| `docs/legacy-rust/**` | the archived implementation's documentation, banners added, content preserved | 17 |

88 Rust source files in total, across 10 crates. Every one of them is untouched: archived is not
deleted, and no file was moved out of `crates/` or `vendor/`.

## Why it is archived

BloodFlow is the product and Blood is the implementation language. The Rust application is what the
NEXUS betas were built from — the betas themselves are retired (see
[`docs/legacy-rust/release-inventory.md`](docs/legacy-rust/release-inventory.md)) — and keeping two
live implementation languages would mean two sets of behaviour, two security stories and two release
pipelines. One of them had to become the archive. The migration record for that decision is
[`docs/blood-migration/`](docs/blood-migration/README.md) and
[`blood/docs/README.md`](blood/docs/README.md).

## The guarantee: nothing active builds it

Verified in this tree, not asserted:

- `.github/workflows/` contains one workflow, `blood-ci.yml`, and it invokes only Blood verbs
  (`blood load`, `check`, `lint`, `test`, `run`, `build`). `grep -rn cargo .github/workflows` returns
  nothing.
- The two scripts that do invoke `cargo` (`.github/scripts/zbus-backport-check.sh`, and the Rust
  commands quoted in the archived testing guide) are not referenced by any workflow.
- `blood/workspace.blood` declares no dependency on any Rust crate: `caps: []`, no `package.lock`, no
  fetch step, nothing to link.
- The root `Cargo.toml` is not a member of, or a dependency of, the Blood workspace, and Blood's
  build accepts a workspace root only inside `blood/`.

So the only way to compile the archive is to ask for it explicitly, on purpose.

## If you want to build the archive anyway

It needs a stable Rust toolchain with edition 2024 and the native GPUI dependencies for your
platform; the archived guide is [`docs/legacy-rust/cross-platform.md`](docs/legacy-rust/cross-platform.md).
Two things to know before you try:

- **Nothing verifies it.** The Rust CI (`ci.yml`) was removed when the Rust tree was frozen; a green
  run is not available and is not claimed.
- **Its dependency pins are historical.** `Cargo.lock` is the lockfile from the last beta
  (`v0.5.0-beta.2`, built from `4910e8f`); `vendor/rqbit` and `vendor/zbus` are the reviewed
  backports of that era. Treat any build as a research exercise, not a supported artifact.

## What is *not* archived

- `blood/` — the active implementation, and the only thing CI builds.
- `assets/icons/bloodflow-*.svg` — the BloodFlow marks.
- `assets/icons/nexus-app-icon*.{png,ico}` — the BloodFlow pixels under legacy file names; they are
  referenced by the archived `build.rs`/`app.rs` and by the packaging notes, and they are regenerated
  by `assets/icons/rasterize.py`.
- `browser-extensions/` — the extension sources are plain JavaScript and are independent of Rust; they
  talk to the loopback bridge over HTTP.
- `docs/blood-migration/` — the migration record.
- Every commit, tag, branch and pull request. Archiving is a label, not a rewrite: no history was
  rewritten to produce this notice.
