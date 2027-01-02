# Testing and acceptance

> **ARCHIVED — describes the retired Rust implementation.**
>
> Active development of BloodFlow is the Blood workspace in [`blood/`](../../blood/workspace.blood).
> This document is kept as a historical record: it is not maintained, and it describes no shipped
> feature. See [`LEGACY-RUST.md`](../../LEGACY-RUST.md) for what was archived and where it lives.

## Evidence baseline

This document separates checks of the current Phase 3 revision from historical
HTTP-era evidence and work that has not been performed.

| Evidence | Result and scope |
| --- | --- |
| Phase 3 PR #6 / implementation baseline `b93877a` | Open against `main`; **not merged or released**. |
| CI run [`52264319285`](https://github.com/anilreddy/nexus-download-manager/actions/runs/52264319285) | Passed for that exact implementation commit: Ubuntu, Windows, macOS Intel and the locked-dependency advisory scan. |
| Ubuntu automated native graphical smoke in that run | Startup and visible-window checks, nonempty screenshot, native close handling and exit code `0` passed. This does not exercise BitTorrent creation, pause, resume or deletion. |
| Dependency advisory scan in that run | Passed with six allowed unmaintained-crate warnings. The warnings remain recorded; a clean scan is not a warning-free audit. |
| Historical runs `52150149734`, `52225771649`, `52232253155`, `52203719540` | Earlier Phase 1/2 evidence only. Their earlier smoke timings and platform results do not validate the later BitTorrent revision. |

The macOS CI job uses GitHub's Intel `macos-15-intel` runner. The cancelled
arm64 attempts did not execute tests and are infrastructure failures, not test
failures. No macOS arm64 validation is claimed.

## Automated coverage

The workspace includes unit tests for domain task validation, progress and
statistics, configuration parsing/validation, protocol/status serialization,
scheduler limits, event delivery and platform filesystem behavior.

Phase 2 coverage includes:

- URL validation, redirect safety and credential redaction tests.
- Content-Disposition filename and Content-Range parsing/validation tests.
- Segment boundary, retry policy, speed tracking, filename sanitisation and
  safe-path tests.
- 18 integration tests against a local mock HTTP server covering normal and
  segmented downloads, redirects, chunked/no-length responses, range
  rejection, invalid range metadata, ETag changes on resume, disconnect/retry,
  pause/resume, cancel, concurrency, restart recovery, Unicode filenames,
  progress events and disk-write failure.
- Two benchmark tests for transfer throughput, pause latency and recovery.
  These use loopback mock-server observations, not real-network benchmarks.
- SQLite migration, settings round-trip, task CRUD, transaction and corrupt
  database tests.
- UI state helper tests for navigation, filtering, saved/demo rows, formatting
  and command handling.

Phase 3 adds BitTorrent v1 parser/metainfo tests, output-path and positioned-I/O
tests, session reconciliation coverage, and SQLite tests for torrent metadata
round trips, replacement, corrupt stored paths and cascading task deletion.
Companion-cleanup failure paths and metadata rollback coverage remain
incomplete.

The current workflow runs formatting, Clippy with warnings denied, workspace
tests and release builds on Windows, Ubuntu 24.04 and macOS 15 Intel. Ubuntu
also runs the zbus regression check and native graphical launch/window/close
smoke test. See [the CI workflow](the `ci.yml` workflow as it existed then) and
[toolchain workflow](the `phase-3-toolchain.yml` workflow as it existed then). A successful
automated run is not a substitute for the manual checklist below.

## Manual desktop acceptance — still required

Automated mock-server tests and the launch smoke do not exercise real desktop
interaction or a controlled BitTorrent swarm. On each supported OS, run the
application in a graphical session and verify:

1. Dark, light and System appearance, including persistence after restart.
2. All sidebar destinations, empty states and populated download rows.
3. Add Download validation for empty/invalid URLs, bad directories and valid
   HTTP/HTTPS URLs.
4. A real HTTP download completes and the saved file matches the known fixture.
5. Pause stops transfer progress, and Resume completes the same file correctly.
6. Segmented and single-stream downloads produce byte-identical files.
7. Restart while a download is active; it is restored safely and can resume.
8. Cancel removes the partial file when the configured cleanup option is enabled.
9. Retry works after a transient server failure; permanent errors are surfaced.
10. Speed limits, concurrency settings, filtering and task removal behave as
    documented.
11. Errors do not expose URL credentials or sensitive local paths.
12. Small window sizes and clean application shutdown do not panic or hang.
13. Add a valid BitTorrent v1 torrent and a magnet; verify metadata is saved and
    startup recovery leaves the task paused.
14. Transfer a known fixture from a controlled peer/tracker, verify the bytes,
    then pause, resume, cancel and remove its saved metadata without deleting
    completed files.
15. Exercise torrent concurrency and speed-limit settings and verify that a
    failed cancellation does not silently remove the saved task.
16. Add and remove saved metadata, reload the app, and verify that demo records
    never appear in SQLite.

Capture screenshots only from a running, validated build. The current CI
screenshot artifact has not been visually reviewed; Windows and macOS screenshots
and manual checks remain outstanding. See [Screenshots](screenshots/README.md)
for artifact provenance.

## Additional outstanding validation

- Exercise the active HTTP shutdown checkpoint and oversized-partial recovery on
  a real application restart, then resume the same partial file.
- Validate runtime diagnostics retention and redacted exports, SQLite backup
  alias rejection/rollback, and signed-update tamper rejection on a desktop build.
- Exercise unresolved-metadata and interrupted-torrent recovery on a real
  application restart. The upstream unresolved-metadata deletion path still has
  an `expect` panic hazard; the BloodFlow guard and reconciliation behavior have not
  been real-network tested.
- Measure real-network HTTP and BitTorrent performance and record hardware,
  network, torrent and methodology. Do not reuse Phase 2 loopback measurements
  as real-network or BitTorrent benchmarks.
- Validate macOS arm64 on an actual arm64 runner or device.
- Complete merge/release validation and sign-off only after the preceding
  acceptance work is addressed.
- In-memory SQLite migration checks are supplemental; they do not replace the
  Rust repository tests or a real transfer.

Native auto-start and login-window visibility also remain unvalidated by these
builds. Native operating-system notification delivery requires a separate
hands-on check on each target desktop.

## Running checks locally

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --all-targets
cargo build --workspace --release
```

Use `cargo test -p nexus-http --test benchmarks -- --nocapture` to run the
loopback benchmark observations. Real-network performance must be measured
separately.
