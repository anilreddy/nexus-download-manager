# Cross-platform validation

NEXUS targets Windows 10/11, Linux and macOS, but those targets are **not yet
validated in the development sandbox**. No Windows, Linux or macOS build or
screenshot result is claimed here.

## Native prerequisites

### Windows 10/11

- Rust stable 1.100.0 or newer (MSVC target).
- Visual Studio 2022 Build Tools with **Desktop development with C++**, MSVC,
  Windows SDK and CMake.
- A 64-bit Windows host. GPUI's windowing and rendering dependencies are native.

### Ubuntu / Debian Linux

Install a C/C++ compiler, CMake, pkg-config and GPUI's native window/rendering
prerequisites. The GitHub Actions workflow installs the package set used for
its Ubuntu 24.04 job. Validate on the distribution/version you intend to ship;
other distributions may require package-name substitutions.

### macOS

- Xcode Command Line Tools, including Clang and SDKs.
- CMake.
- A supported 64-bit macOS release.

## Verification matrix

The workflow runs formatting, Clippy with warnings denied, all workspace tests
and a release build on `windows-latest`, `ubuntu-24.04`, and `macos-15`.
GitHub-hosted runners are the first automated gate, not a substitute for manual
testing on each shipped OS version.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --all-targets
cargo build --workspace --release
```

For a graphical smoke test, launch `nexus`, exercise both themes, open Add
Download, add and remove saved metadata, reload the app, and verify that demo
records never appear in SQLite. Capture screenshots only from that validated
build and record the OS, architecture, Rust version and GPUI Kit version.

## Current status

| Target | Compile | Tests | Manual UI | Screenshots |
|---|---|---|---|---|
| Windows 10/11 | Pending CI | Pending CI | Pending | Pending |
| Linux | Pending CI | Pending CI | Pending | Pending |
| macOS | Pending CI | Pending CI | Pending | Pending |
