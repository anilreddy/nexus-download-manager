# BloodFlow Download Manager

**Powered by Blood.**

A desktop download manager for Windows, macOS and Linux, written in [Blood](https://github.com/anomalyco/blood).

## Status: pre-release, and nothing is published

**There is no downloadable build.** The two NEXUS beta releases were withdrawn on 2026-12-30 — the
exact inventory is in [`docs/legacy-rust/release-inventory.md`](docs/legacy-rust/release-inventory.md) —
and the first BloodFlow release is deliberately held back until three things are verified rather than
assumed: a native window, download functionality end to end, and platform builds. The gate list and
the versioning scheme are in
[`blood/docs/bloodflow-release-plan.md`](blood/docs/bloodflow-release-plan.md).

Nothing below is aspirational. Each claim links to the test or the record that supports it, and the
things this build cannot do are listed with the reason.

## Two implementations, one product

| | Status | Where |
| --- | --- | --- |
| **Blood** — the active implementation | **Active.** The product is this. Built and tested by CI on Linux, Windows and macOS. | [`blood/`](blood/workspace.blood) |
| **Rust** — the retired implementation | **Archived.** It shipped the NEXUS betas. Kept to be read; not built, packaged or published. | [`crates/`](crates/) · [`LEGACY-RUST.md`](LEGACY-RUST.md) |

The Rust tree stays in the repository, with its documentation under
[`docs/legacy-rust/`](docs/legacy-rust/), and it is not part of any active build. Archiving moved no
commits, deleted no history and rewrote nothing.

## What works today

Verified by `blood test` on three platforms, 891 cases, all passing
([the capability statement](blood/docs/blood-supported-features.md) lists every line and the test that
exercises it):

- URL and destination validation, including refusals for names that would escape the directory.
- One real TCP connection with name resolution, one `GET`, and HTTP/1.1 responses with
  `Content-Length`, chunked or close-delimited bodies, streamed in bounded pieces.
- Real files: a staging file, `fsync`, and publication by a single rename once the length on disk
  matches what the server promised.
- Byte ranges, `Content-Range` validation and recovery after an interruption.
- The download queue, its lifecycle, priorities and event bus, proven end to end over a real
  loopback socket.

## What does not work yet, and why

From [`blood/docs/blood-known-limitations.md`](blood/docs/blood-known-limitations.md):

- **No window.** There is no renderer in this workspace: the design system, layout and state model
  exist and are tested, and no pixel has been drawn. A release that needs a native UI is blocked on
  this.
- **No TLS, so no HTTPS.** Every `https` URL is parsed and refused with `tls_unavailable`; no TLS
  stack in the pinned ecosystem passed the audit. Claiming HTTPS support would be false.
- **No BitTorrent** in the active implementation, and no packaging or installers yet.

## Build and test

Blood `0.0.30` is pinned; [`.github/workflows/blood-ci.yml`](.github/workflows/blood-ci.yml) installs
it from the verified release archive and runs the same commands on Linux, Windows and macOS:

```sh
cd blood
blood load .
blood check
blood lint
blood test
blood run nexus.app.main
```

## Releases and tags

- **Published releases: none.** Both NEXUS betas and their 19 assets were deleted; the record states
  what was removed and how it was confirmed.
- **Tags retained:** `v0.5.0-beta.2` and `v0.1.0-beta.1`. They mark the source the betas were built
  from. They no longer carry a download, and they will not be reused: BloodFlow versions start a new
  line (see the release plan).
- The old release pipeline that produced them is archived, with its documentation, under
  [`docs/legacy-rust/beta-release.md`](docs/legacy-rust/beta-release.md).

## Coming from NEXUS

Nothing you already have moves. The data directory keeps its name, `nexus.db` keeps its name,
`NEXUS_DATA_DIR` still points at your data, and an existing configuration file keeps the
`application.name` it was written with. What changed is the product's name and appearance; the full
list, including every identifier the rename deliberately left alone, is in
[the branding migration record](blood/docs/phase2-branding-bloodflow.md).

## Documentation

- [What the Blood implementation supports](blood/docs/blood-supported-features.md) ·
  [what it does not](blood/docs/blood-known-limitations.md)
- [The Blood foundation, phase by phase](blood/docs/README.md)
- [First-release plan and versioning](blood/docs/bloodflow-release-plan.md)
- [Branding migration record](blood/docs/phase2-branding-bloodflow.md)
- [Retired Rust implementation](LEGACY-RUST.md) · [its documentation](docs/legacy-rust/)
- [Migration record from Rust to Blood](docs/blood-migration/README.md)

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).
