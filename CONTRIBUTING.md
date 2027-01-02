# Contributing to BloodFlow

BloodFlow is written in Blood `0.0.30`. The Rust implementation under `crates/` is archived
([`LEGACY-RUST.md`](LEGACY-RUST.md)): changes belong in `blood/`, not in the archive.

## Development loop

1. Install Blood `0.0.30`. CI installs it from the vendor's release archive and verifies it against
   `SHA256SUMS.txt`; do the same rather than trusting `latest`.
2. Run the loop from the workspace root:

   ```sh
   cd blood
   blood load .
   blood check
   blood lint
   blood test
   ```

3. `blood lint` must be clean. A warning is a finding to fix, not a flag to silence: the CI job fails
   on the first one, which is how the archive's own `needless_clone` was caught.
4. Add a test for every behaviour change. The workspace's standard is that a claim in a document
   names the test that proves it; if there is no test, say "not implemented" instead.
5. Keep capabilities at zero. `blood` packages here declare `caps: []` unless a phase report argues
   for a specific capability, and a test proves what it does. A new dependency is a design decision,
   not a convenience.

## What not to do

- **Do not add Rust.** No `Cargo.toml`, no crate, no build script, no vendored Rust in `blood/`. The
  active application has no Rust dependency and must not gain one.
- **Do not edit the archive** to make a change land. If the archived Rust behaviour is the
  specification, port the behaviour and test it in Blood.
- **Do not claim a capability from a document.** No screenshots of a window that cannot open, no
  TLS/HTTPS claim while `tls_unavailable` is what the code returns, no benchmark that was not run.
- **Do not publish a release.** The first official release is gated on the checks in
  [`blood/docs/bloodflow-release-plan.md`](blood/docs/bloodflow-release-plan.md); publishing by hand
  is not a substitute for them.
- **Do not rename the data.** `<data dir>/NEXUS`, `nexus.db`, `NEXUS_DATA_DIR` and the `NEXUS_*`
  overrides are user data, not branding. They are still read: a rename of one of them is a migration
  that reads the old name first, and it starts by editing
  `legacy_identifiers()` in [`blood/bloodflow/ui/src/product.blood`](blood/bloodflow/ui/src/product.blood),
  not by running a find-and-replace. See
  [`blood/docs/bloodflow-identity.md`](blood/docs/bloodflow-identity.md).
- **Do not spell the product name in a new file.** It comes from `product.blood`, so a window title, an
  installer and a release note cannot disagree about what the application is called.

## Pull requests

Describe which platforms were actually built and tested — a Windows-only result is not a
cross-platform validation. Do not commit databases, screenshots, credentials or generated build
artifacts: the tracked icon rasters are the one exception, and
[`assets/icons/README.md`](assets/icons/README.md) says how they are regenerated.

## License

Contributions are accepted under GPL-3.0-or-later, the repository's licence.
