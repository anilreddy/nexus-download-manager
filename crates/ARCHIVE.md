# ARCHIVED — the Rust implementation of NEXUS / BloodFlow

**This directory is not part of the product any more.**

Everything under `crates/` is the retired Rust implementation. It shipped the NEXUS betas, it was
frozen when BloodFlow moved to the Blood language, and it is kept for reference only.

- **Active implementation:** [`blood/`](../blood/workspace.blood) — seventeen Blood packages, pinned
  to Blood `0.0.30`, built and tested by `.github/workflows/blood-ci.yml` on Linux, Windows and macOS.
- **What was archived and why:** [`LEGACY-RUST.md`](../LEGACY-RUST.md).
- **Its documentation:** [`docs/legacy-rust/`](../docs/legacy-rust/).

Rules that hold for this directory:

1. It is not compiled by any workflow in this repository, and nothing in `blood/` depends on it.
2. It is not deleted, moved or rewritten: archiving is a label on history, not a rewrite of it.
3. Do not add to it. A change to behaviour belongs in `blood/`; a correction to the record belongs in
   a note, not in the archived code.

If you are here to port something to Blood, read the Rust as a specification of what the behaviour
was — then check the Blood tests, because they are what the product is now held to.
