# Screenshots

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
