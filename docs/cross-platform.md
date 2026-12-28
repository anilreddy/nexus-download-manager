# Cross-platform validation

NEXUS targets Windows 10/11, Linux and macOS. GitHub Actions has compiled and
tested the workspace on hosted Windows, Ubuntu 24.04 and macOS 15 runners; the
development sandbox itself cannot perform those builds. Hosted-runner results
are not a substitute for validation on each shipped OS version or a graphical
UI smoke test, and no screenshot result is claimed here.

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

The Linux job additionally runs the vendored zbus regression tests and the
native graphical smoke script. Windows and macOS do not currently run that
Linux-only graphical step.

For a graphical smoke test, launch `nexus`, exercise both themes, open Add
Download, add and remove saved metadata, reload the app, and verify that demo
records never appear in SQLite. Capture screenshots only from that validated
build and record the OS, architecture, Rust version and GPUI Kit version.

## Current status

CI run `52149107142` passed formatting, Clippy, workspace tests and release
builds on all three hosted targets with Rust 1.100.0.

| Target | Compile | Tests | Manual UI | Screenshots |
|---|---|---|---|---|
| Windows 10/11 | CI build passed on `windows-latest`; shipped versions pending | CI tests passed on `windows-latest` | Pending | Pending |
| Linux | CI build passed on `ubuntu-24.04`; shipped versions pending | CI tests and automated graphical smoke passed on `ubuntu-24.04` | Pending | Linux CI artifact generated; visual review pending |
| macOS | CI build passed on `macos-15`; shipped versions pending | CI tests passed on `macos-15` | Pending | Pending |

These CI results are from run `52149107142`. Native auto-start, login-window
visibility, and OS notification integrations remain follow-up work and are not
validated by these builds.
