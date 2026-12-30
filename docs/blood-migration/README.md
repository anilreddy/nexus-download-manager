# Blood engine migration: Phase 0

- Status: design and audit only
- Repository baseline: `d87da37816ef82ca008f119e5a74776eea1df58c` (`main`, inspected 2026-12-30)
- Blood release inspected: `v0.0.28` at `c3b7430d145ebedb7248e0b92a86780d14c8c211`
- Blood `dev` snapshot also checked: `9ca4140d830f4156a996405667dd38dd7c425660` (observed 2026-12-30)

Phase 0 does **not** replace any Rust implementation. Blood remains experimental, optional, and disabled by default. No Blood workspace is checked in because no Blood compiler could be installed and executed in the audit environment; the exact blocker is in the validation report.

## Phase 1

Phase 1 is implemented on the migration branch under `blood/`, and its reports live there:
[`blood/docs`](../../blood/docs/README.md) holds the validation report, the runtime/concurrency
assessment, the cross-platform report, the storage compatibility plan, the desktop UI feasibility
report, the Rust migration register and the Phase 2 plan. The earlier statement above still holds
for the product: no Rust code was replaced, no database changed, and the Blood workspace is not
built in a release. Unlike Phase 0, the workspace is now checked in — and it is still unbuilt here,
because the pinned toolchain could not be downloaded. `.github/workflows/blood-ci.yml` is the
verification path, and it runs only for migration branches.

## Decision

Keep the GPUI application, SQLite schema/repositories, browser and remote bridges, release packaging, and both working Rust engines unchanged. Treat the app worker as the orchestration and policy owner. Define a transport-neutral engine contract now, but add no FFI, subprocess, or network bridge until a later feasibility gate proves that an official pinned Blood toolchain can build and test a trivial library on every required desktop target.

The first migration candidate is a small HTTP vertical slice, not BitTorrent. The pinned Rust `librqbit` engine remains the production BitTorrent implementation.

## Deliverables

- [Implementation audit and responsibility map](audit.md)
- [Blood maturity assessment](blood-maturity.md)
- [Coexistence architecture and diagram](architecture.md)
- [Stable engine contract](engine-contract.md)
- [Migration risk register](risks.md)
- [Rust benchmark baseline and methodology](benchmarks.md)
- [Validation report](validation.md)
- [Concrete Phase 1 plan](phase-1-plan.md)

## Non-goals

- A complete Blood HTTP or BitTorrent engine
- A database migration or a new on-disk format
- A cross-language ABI chosen without a working compiler proof
- Replacing `reqwest`, `rustls`, `librqbit`, Tokio, GPUI, SQLx, or existing packaging
- Enabling Blood in production, CI, releases, or installers by default

## Phase gates

1. **Toolchain gate:** install the official pinned Blood compiler, verify its checksum, and run `blood --version`, `blood check`, and `blood test` locally and in isolated CI.
2. **Portability gate:** prove a no-network C ABI smoke library can be built and loaded on Linux x86-64, Windows x86-64, macOS arm64, and the supported macOS Intel path or document a product decision that removes that target.
3. **Contract gate:** run the same lifecycle conformance suite against a Rust fake, the Rust HTTP adapter, and the isolated Blood prototype.
4. **Safety gate:** keep Rust as the default and automatically fall back before task creation if the experimental provider is unavailable. Never switch providers in the middle of a task.
5. **Performance/integrity gate:** compare controlled results with the baseline methodology; no promotion based only on loopback throughput.

No later gate may reinterpret Blood's pre-alpha or unaudited TLS warnings as production readiness.
