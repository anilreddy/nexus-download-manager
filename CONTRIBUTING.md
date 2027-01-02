# Contributing to BloodFlow

Thank you for contributing. Phase 1 is intentionally limited to the native
shell, domain contracts, persistence, and tests; network transfer engines are
reserved for later phases.

## Development loop

1. Install Rust 1.100.0 or a compatible newer stable toolchain with `rustup`.
2. Install the native prerequisites for your operating system; see
   [cross-platform.md](docs/cross-platform.md).
3. Run `cargo fmt --all` and `cargo test --workspace --all-targets`.
4. Run `cargo clippy --workspace --all-targets -- -D warnings`.
5. Keep core/domain code independent of GPUI and keep database calls out of
   rendering functions.
6. Add tests for behavior changes and update the relevant documentation.

Do not commit local databases, screenshots, credentials, or generated build
artifacts. Pull requests should describe which platforms were actually built
and tested; a Windows-only result is not a cross-platform validation.
