# Screenshots

Screenshots must come from a running, validated build and be reviewed before
being represented as UI validation.

The Ubuntu job in CI run `52149107142` generated `nexus-linux.png` and
`metrics.json` in artifact `nexus-linux-ui-52149107142`. The smoke script verified
a visible `NEXUS` window, a nonempty screenshot, native close handling and exit
code `0`; the published metrics recorded 1050 ms to a visible window and 284 ms
for shutdown after the close request. Artifact download and visual review were
not available in the development sandbox, so no visual correctness claim is
made from that image.

Windows and macOS screenshot captures remain pending, as does the full manual
interaction checklist in [the testing plan](../testing.md).
