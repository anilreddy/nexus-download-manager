# Testing plan and status

## Implemented test sources and CI status

The workspace includes unit tests for task validation, progress and statistics,
configuration parsing/validation, protocol/status serialization, scheduler
limits, event delivery, and platform filesystem behavior. Phase 2 adds unit
tests for URL validation/redaction, Content-Disposition and Content-Range
parsing, segment boundaries, retry policy, speed tracking, filename
sanitisation and safe paths, plus 18 integration tests against a local mock
HTTP server (normal, segmented, redirects, chunked, no-length, range
rejection, invalid Content-Range, ETag change on resume, disconnect/retry,
pause/resume, cancel, concurrent, restart recovery, unicode filename,
progress events, disk-write failure) and two benchmark tests. SQLx integration tests
cover migrations, settings round trips, task insert/update/list/delete,
transactions and corrupt database detection. UI state code has pure helpers for
navigation, filtering, visible saved/demo rows, formatting and command handling,
including stale/matching directory-save acknowledgement cases and byte-format
boundaries.

The vendored zbus tests additionally cover received messages with unknown header
fields, invalid field code zero, and unknown primary-header flags. The dedicated
Linux zbus backport step passed in GitHub Actions run `52149107142`.

That run executed `cargo test --workspace --all-targets` successfully on Windows,
Ubuntu and macOS with Rust 1.100.0. It also passed `cargo clippy --workspace
--all-targets -- -D warnings`, `cargo fmt --all -- --check`, and release builds on
all three operating systems. These are CI test passes; the sandbox itself still
cannot resolve crates.io dependencies directly.

Ubuntu's native graphical smoke step also passed in that run. It launched the
real application on a private X11 server, found a visible window titled `NEXUS`,
captured a nonempty screenshot, sent a native window-close request, and observed
exit code `0`. This is an automated smoke test, not the manual interaction
checklist below or validation on every shipped OS version.

## Required validation

The commands above are the CI validation commands. On a machine with a graphical
session, additionally validate:

1. Dark, light and System appearance, including persistence after restart.
2. All nine sidebar destinations and their empty/loaded states.
3. Add Download validation for empty fields, bad directory and valid metadata; a valid HTTP URL starts a real download.
4. Saved task survives restart; demo task does not. Paused downloads resume after restart.
9. Pause stops network use and Resume completes the file byte-identically; Cancel removes the temp file.
10. Segmented and single-stream downloads of the same file are byte-identical.
5. Remove Download removes only persisted metadata and leaves files untouched.
6. Settings and task errors return to the UI without a panic or blocked frame.
7. Clean shutdown with a full/closed command channel and no worker leak.
8. Small window sizes do not panic or hide essential controls.

Screenshots must be captured from a running, validated build. The
`docs/screenshots` directory is a destination for those artifacts, not evidence
that screenshots exist. The Linux CI artifact was generated, but its contents
were not visually reviewed in the development sandbox; Windows and macOS
screenshots remain pending.
