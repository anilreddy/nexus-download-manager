# Testing plan and status

## Implemented test sources (not executed locally)

The workspace includes unit tests for task validation, progress and statistics,
configuration parsing/validation, protocol/status serialization, scheduler
limits, event delivery, and platform filesystem behavior. SQLx integration tests
cover migrations, settings round trips, task insert/update/list/delete,
transactions and corrupt database detection. UI state code has pure helpers for
navigation, filtering, visible saved/demo rows, formatting and command handling,
including stale/matching directory-save acknowledgement cases and byte-format
boundaries.

These are source-level tests only until a full Rust toolchain, registry access
and native dependencies are available. **No test pass is claimed.**

The sandbox did pass `cargo metadata --no-deps` for all seven workspace members
and a Rust 2024 parser/format pass over every `.rs` file. A temporary Rust
1.99.0 compiler also passed a standalone native smoke test, but it is not the
project's pinned 1.100.0 toolchain. An attempted workspace `cargo check` stopped
while downloading the crates.io index because the sandbox's TLS connection to
crates.io failed; it did not resolve dependencies or type-check the project.
Those checks do not type-check GPUI/SQLx APIs or execute the tests.

## Required validation

```sh
cargo test --workspace --all-targets
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
```

On a machine with a graphical session, additionally validate:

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
