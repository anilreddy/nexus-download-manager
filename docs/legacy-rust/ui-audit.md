# BloodFlow interface audit

> **ARCHIVED — describes the retired Rust implementation.**
>
> Active development of BloodFlow is the Blood workspace in [`blood/`](../../blood/workspace.blood).
> This document is kept as a historical record: it is not maintained, and it describes no shipped
> feature. See [`LEGACY-RUST.md`](../../LEGACY-RUST.md) for what was archived and where it lives.

## Scope and method

Audited on 2026-12-27 against the Classic Dense direction and the
[BoltTorrent reference](https://github.com/Piwqust/BoltTorrent). The requested
Apple design, Unslop, Hallmark and Impeccable skill packs were not present in
the repository or sandbox. This is a manual code/layout audit, not a claim that
those skills were executed.

## Fixes applied

- Registered an original SVG/PNG BloodFlow application icon with GPUI's X11 window
  icon API and added light/dark documentation marks.
- Added a 960×600 minimum window size to protect the dense table columns.
- Made the toolbar search field flexible instead of fixing it at 260px.
- Changed scrollable pages to size by content and truncated long status text.
- Replaced the Settings hard-coded border with the active semantic palette.
- Tightened Overview cards and the Add Download dialog without changing transfer
  behavior.
- Added live CI/toolchain badges and BoltTorrent-style README structure.

## Validation boundary

No current native screenshot was available for visual review. CI artifact
metadata existed, but the sandbox could not download the Azure-hosted artifact.
The icon was inspected at 256px and 32px; this is not a substitute for reviewing
the running application on Windows, macOS or Linux. Hands-on graphical
acceptance, native Liquid Glass, macOS arm64, real-network performance and
release validation remain outstanding.


## BoltTorrent-inspired workspace refresh

The Phase 4 UI follow-up changes the native workspace toward the supplied
BoltTorrent reference while retaining BloodFlow's own identity and existing
GPUI Kit components:

- A compact status-oriented sidebar with live counts for all, active, queued,
  HTTP, BitTorrent, completed and history views.
- A reduced toolbar with a prominent Add action, flexible search, appearance
  toggle and settings access.
- A compact download list with the existing real task rows and transfer actions.
- A persistent General details panel for the selected task, showing source,
  destination, status, protocol and byte progress.
- A transfer-speed readout in the sidebar and connection/storage status in the
  bottom status bar.

The details panel intentionally exposes only data available from the current
task snapshot. Dedicated peer, tracker, piece, HTTP-source and per-file tabs
are not represented as working controls until the corresponding live data and
actions are exposed by the engines. Browser integration and schedule controls
remain on the Phase 4 implementation branch and are not claimed by this UI
change. A native screenshot and manual interaction review are still required
on each supported desktop platform.
