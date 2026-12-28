# Testing plan and status

## Automated coverage

The workspace includes unit tests for domain task validation, progress and
statistics, configuration parsing/validation, protocol/status serialization,
scheduler limits, event delivery and platform filesystem behavior.

Phase 2 adds:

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
- SQLite migration, settings round-trip, task CRUD, transaction and corrupt
  database tests.
- UI state helper tests for navigation, filtering, saved/demo rows, formatting
  and command handling.

Phase 3 adds BitTorrent v1 parser/metainfo tests, output-path and positioned-I/O
tests, session reconciliation coverage, and SQLite tests for torrent metadata
round trips, replacement, corrupt stored paths and cascading task deletion.
The CI workflow runs formatting, Clippy with warnings denied, workspace tests
and release builds on Windows, Ubuntu 24.04 and macOS 15 Intel. Ubuntu also runs the
zbus regression check and native graphical launch/window/close smoke test.

## CI evidence

The historical Phase 2 PR run
[#58](https://github.com/anilreddy/nexus-download-manager/actions/runs/52225771649)
and post-merge run
[#59](https://github.com/anilreddy/nexus-download-manager/actions/runs/52232253155)
both completed successfully. They are HTTP-era evidence, not a Phase 3
BitTorrent result. Phase 3 CI runs on this branch; consult the current
pull-request checks for the latest result.

The Linux smoke test proves application startup, visible-window creation,
screenshot capture and clean window-close handling. It does not exercise a
BitTorrent transfer or replace manual desktop acceptance. The current macOS
leg uses the Intel runner; macOS arm64 validation remains outstanding.

## Manual desktop acceptance — still required

Automated mock-server tests do not exercise the real desktop interaction.
On each supported OS, run the application in a graphical session and verify:

1. Dark, light and System appearance, including persistence after restart.
2. All sidebar destinations, empty states and populated download rows.
3. Add Download validation for empty/invalid URLs and valid HTTP/HTTPS URLs.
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
13. Add a valid BitTorrent v1 torrent and, where supported, a magnet; verify
    metadata is saved and startup recovery leaves the task paused.
14. Transfer a known fixture from a controlled peer/tracker, verify the bytes,
    then pause, resume, cancel and remove its saved metadata without deleting
    completed files.
15. Exercise torrent concurrency and speed-limit settings and verify that a
    failed cancellation does not silently remove the saved task.

Capture screenshots only from a running, validated build. The CI screenshot is
an automated smoke artifact and has not been visually reviewed; Windows and
macOS screenshots/manual checks remain outstanding.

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
