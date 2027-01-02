# Cross-platform support

> **ARCHIVED — describes the retired Rust implementation.**
>
> Active development of BloodFlow is the Blood workspace in [`blood/`](../../blood/workspace.blood).
> This document is kept as a historical record: it is not maintained, and it describes no shipped
> feature. See [`LEGACY-RUST.md`](../../LEGACY-RUST.md) for what was archived and where it lives.

BloodFlow targets Windows 10/11, Linux and macOS. Hosted-runner results are not a
substitute for validation on each shipped OS version or a manual graphical UI
review.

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

## Current Phase 3 evidence

PR #6 is open against `main`; it has not been merged or released.
For implementation commit `b93877a`, CI run
[`52264319285`](https://github.com/anilreddy/nexus-download-manager/actions/runs/52264319285)
passed its Ubuntu, Windows, macOS Intel and locked-dependency advisory jobs.
That is automated build/test evidence, not platform acceptance sign-off.

| Platform | Current automated evidence | Acceptance limitation |
| --- | --- | --- |
| Ubuntu x86_64 | Tests, release build and native graphical startup/close smoke passed in CI. | No hands-on graphical acceptance or reviewed current screenshot. |
| Windows x86_64 | Tests and release build passed in CI. | No hands-on graphical acceptance or current screenshot review. |
| macOS x86_64 (Intel) | Tests and release build passed using `macos-15-intel`. | No hands-on graphical acceptance or current screenshot review. |
| macOS arm64 | The beta workflow has a native `macos-15` arm64 build job; no successful current-branch package run is claimed yet. | Still requires validation on an arm64 runner or device. |

Earlier Phase 1 runs `52150149734` and `52203719540` passed, but they cover
older Phase 1/2 code. The cancelled arm64 attempts are infrastructure failures,
not test assertions. The general CI workflow uses `macos-15-intel` for its x64
leg; the beta-release workflow additionally uses native `macos-15` for arm64.
Neither automated leg proves hands-on device acceptance.

The Ubuntu smoke verifies startup, a visible window, a nonempty screenshot,
native close handling and exit code `0`. It does **not** create, pause, resume
or delete a torrent. Historical Phase 1/2 smoke timings are not current
performance measurements.

## Verification and platform notes

The workflow runs the local commands listed in [Testing and acceptance](testing.md)
on `windows-latest`, `ubuntu-24.04` and `macos-15-intel`. The Linux job
additionally runs the vendored zbus regression tests and native graphical smoke;
Windows and macOS do not run that Linux-only step.

For graphical acceptance, follow the manual checklist in [Testing and
acceptance](testing.md). Capture screenshots only from a validated build and
record the OS, architecture, Rust version and GPUI Kit version. Native
auto-start, login-window visibility and OS notification integrations are not
validated by these builds.

- Filesystem paths use platform-aware components. Torrent output paths must
  remain beneath the selected download directory; absolute paths, traversal
  and platform-prefix escapes are rejected.
- Atomic rename behavior differs by operating system and filesystem. The HTTP
  engine relies on Rust's platform rename implementation rather than maintaining
  a separate Windows backup/restore protocol.
- The notification port has a native `notify-rust` sink and a tracing
  diagnostic fallback. Native delivery still needs hands-on acceptance on
  each supported desktop; compilation does not prove delivery.
- Native windowing and rendering dependencies come through GPUI Kit; use the
  platform prerequisites listed above. Native auto-start and login-window
  visibility remain follow-up work.

## Classic Dense presentation

The native UI starts on **All Downloads** with a compact sidebar, a dense
transfer table, summary metrics, and the existing dark/light theme controls.
Windows 11 uses GPUI Kit's Mica backdrop and macOS uses its blurred backdrop
with translucent panels. GPUI Kit 1.1.0 does not expose a separate native Liquid
Glass variant, so the macOS treatment is Liquid Glass-inspired rather than a
claim of native macOS 26 Liquid Glass. Linux retains opaque surfaces.

These presentation changes do not establish hands-on graphical acceptance,
reviewed screenshots, macOS arm64 validation, real-network performance, or a
release. Validate the actual window on each target platform before sign-off.
