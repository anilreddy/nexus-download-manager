# Screenshots

> **ARCHIVED — describes the retired Rust implementation.**
>
> Active development of BloodFlow is the Blood workspace in [`blood/`](../../../blood/workspace.blood).
> This document is kept as a historical record: it is not maintained, and it describes no shipped
> feature. See [`LEGACY-RUST.md`](../../../LEGACY-RUST.md) for what was archived and where it lives.

Screenshots must come from a running, validated build and be reviewed before
being represented as UI validation.

For Phase 3 implementation commit `b93877a`, CI run
[`52264319285`](https://github.com/anilreddy/nexus-download-manager/actions/runs/52264319285)
passed Ubuntu's native startup, visible-window, nonempty-screenshot and close
checks. The Actions API confirms that the workflow uploaded artifact
`nexus-linux-ui-52264319285` (artifact ID `18038460198`), which is configured to
contain `nexus-linux.png`, `metrics.json` and smoke logs.

The artifact has **not** been downloaded and visually reviewed in the development
sandbox. Its presence and the successful smoke step do not establish visual
correctness, and no current timing measurement is claimed here. The script does
not create, pause, resume or delete a torrent.

Windows and macOS screenshot captures remain pending, as does the full manual
interaction checklist in [Testing and acceptance](../testing.md).

## Current interface capture

For PR #9, CI run `52325232083` uploaded artifact
`nexus-linux-ui-52325232083` (artifact ID `18063561262`). The artifact metadata
was available, but both the GitHub API and `gh run download` routes failed while
following the Azure-hosted download redirect with `EOF`. The screenshot was
therefore not downloaded or visually reviewed, and no image is embedded in the
README as a substitute.

After a validated capture is available, review the actual window and record the
OS, architecture, Rust version and GPUI Kit version before adding it to the
README. A CI artifact's presence is not visual acceptance.
