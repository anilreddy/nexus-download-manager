# Testing plan and status

## Implemented test sources and CI status

The workspace includes unit tests for task validation, progress and statistics,
configuration parsing/validation, protocol/status serialization, scheduler
limits, event delivery, and platform filesystem behavior. SQLx integration tests
cover migrations, settings round trips, task insert/update/list/delete,
transactions and corrupt database detection. UI state code has pure helpers for
navigation, filtering, visible saved/demo rows, formatting and command handling,
including stale/matching directory-save acknowledgement cases and byte-format
boundaries.

GitHub Actions run `52136322789` executed `cargo test --workspace --all-targets`
successfully on Windows, Ubuntu and macOS with Rust 1.100.0. The same run passed
`cargo clippy --workspace --all-targets -- -D warnings` and
`cargo fmt --all -- --check` on all three operating systems. These are CI test
passes; the sandbox itself still cannot resolve crates.io dependencies directly.

## Required validation

The commands above are the CI validation commands. On a machine with a graphical
session, additionally validate:

1. Dark, light and System appearance, including persistence after restart.
2. All nine sidebar destinations and their empty/loaded states.
3. Add Download validation for empty fields, bad directory and valid metadata.
4. Saved task survives restart; demo task does not.
5. Remove Download removes only persisted metadata and leaves files untouched.
6. Settings and task errors return to the UI without a panic or blocked frame.
7. Clean shutdown with a full/closed command channel and no worker leak.
8. Small window sizes do not panic or hide essential controls.

Screenshots must be captured from a running, validated build. The
`docs/screenshots` directory is a destination for those artifacts, not evidence
that screenshots exist.
