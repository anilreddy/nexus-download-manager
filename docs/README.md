# Documentation

BloodFlow is built in Blood. The active implementation lives in [`blood/`](../blood/workspace.blood),
and its documentation is the [`blood/docs/`](../blood/docs/README.md) series.

This directory holds only records of what came before:

| Directory | What it is | Status |
| --- | --- | --- |
| [`legacy-rust/`](legacy-rust/) | The retired Rust implementation's documentation, including the beta pipeline and the withdrawal record for the two NEXUS releases. | **Archived.** Read-only history; each file carries a banner. |
| [`blood-migration/`](blood-migration/README.md) | The migration from Rust to Blood: phase 1 planning, the audits, and the validation record. | **Historical record**, still the explanation of why the implementation moved. |

Start here instead:

- [The identity: one name per thing](../blood/docs/bloodflow-identity.md) — the rename map, the package
  boundaries, and the old names that are still read.
- [What the Blood implementation supports](../blood/docs/blood-supported-features.md) and
  [what it does not](../blood/docs/blood-known-limitations.md).
- [The first-release plan](../blood/docs/bloodflow-release-plan.md) — versioning and the gates a
  release has to pass.
- [Why the Rust tree is an archive](../LEGACY-RUST.md).
