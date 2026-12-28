# Testing plan and status

## Automated coverage

The workspace includes unit tests for domain task validation, progress and
statistics, configuration parsing/validation, protocol/status serialization,
scheduler limits, event delivery and platform filesystem behavior.

Phase 2 adds:

- URL validation, redirect safety and credential redaction tests.
- Content-Disposition filename and Content-Range parsing/validation tests.
- Segment boundary, retry policy, speed tracking, filename sanitization and
  safe-path tests.
- 18 integration tests against a local mock HTTP server covering normal and
  segmented downloads, redirects, chunked/no-length responses, range rejection,
  invalid range metadata, ETag changes on resume, disconnect/retry,
  pause/resume, cancel, concurrency, restart recovery, Unicode filenames,
  progress events and disk-write failure.
- Two benchmark tests for transfer throughput, pause latency and recovery.
- SQLite migration, settings round-trip, task CRUD, transaction and corrupt
  database tests.
- UI state helper tests for navigation, filtering, saved/demo rows, formatting
  and command handling.

## CI evidence

Phase 2 PR CI run
[#58](https://github.com/anilreddy/nexus-download-manager/actions/runs/52225771649)
passed on Windows, Ubuntu and macOS with Rust 1.100.0. Formatting, Clippy,
workspace tests and release builds passed on all three platforms. The locked
dependency advisory scan passed, and Ubuntu's native graphical smoke and
zbus security regression steps passed.

The post-merge main run
[#59](https://github.com/anilreddy/nexus-download-manager/actions/runs/52232253155)
was still running when this document was updated. Check its final status
before declaring the main-branch validation complete.

## Manual desktop acceptance — still required

Automated mock-server tests do not exercise the real desktop interaction.
On each supported OS, run the application in a graphical session and verify:

1. Dark, light and System appearance, including persistence after restart.
2. All sidebar destinations, empty states and populated download rows.
3. Add Download validation for empty/invalid URLs and valid HTTP/HTTPS URLs.
4. A real download completes and the saved file matches the known fixture.
5. Pause stops transfer progress, and Resume completes the same file correctly.
6. Segmented and single-stream downloads produce byte-identical files.
7. Restart while a download is active; it is restored safely and can resume.
8. Cancel removes the partial file when the configured cleanup option is enabled.
9. Retry works after a transient server failure; permanent errors are surfaced.
10. Speed limits, concurrency settings, filtering and task removal behave as
    documented.
11. Errors do not expose URL credentials or sensitive local paths.
12. Small window sizes and clean application shutdown do not panic or hang.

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
