# Blood engine migration

- Phase 0 status: design and audit complete at baseline `d87da37816ef82ca008f119e5a74776eea1df58c`
- Phase 1 base: `6625ca096758379be7a914f0c2da081a73c205a1`
- Blood release pin: `v0.0.28` at `c3b7430d145ebedb7248e0b92a86780d14c8c211`
- Phase 1 scope: isolated runtime-control foundation only; no HTTP/HTTPS or BitTorrent transfer behavior

Rust remains the production/default implementation. Blood is experimental, optional, disabled by default, and excluded from release packaging. Phase 1 adds a real isolated Blood package plus an opt-in supervised communication path without routing downloads to it.

## Decision

Keep the GPUI application, SQLite schema/repositories, browser and remote bridges, release packaging, and both working Rust engines unchanged. Treat the app worker as the orchestration and policy owner. Phase 1 implements only a bounded, supervised lifecycle process on the one validated target; it is not a production provider and does not weaken the remaining portability gates.

The first future transfer candidate is a small HTTP vertical slice, not BitTorrent. The pinned Rust `librqbit` engine remains the production BitTorrent implementation.

## Deliverables

- [Implementation audit and responsibility map](audit.md)
- [Blood maturity assessment](blood-maturity.md)
- [Coexistence architecture and diagram](architecture.md)
- [Stable engine contract](engine-contract.md)
- [Migration risk register](risks.md)
- [Rust benchmark baseline and methodology](benchmarks.md)
- [Validation report](validation.md)
- [Concrete Phase 1 plan](phase-1-plan.md)
- [Phase 1 implementation and validation report](phase-1-report.md)
- [Phase 2 HTTP plan](phase-2-http-plan.md)

## Non-goals

- A complete Blood HTTP or BitTorrent engine
- A database migration or a new on-disk format
- A cross-language ABI chosen without a working compiler proof
- Replacing `reqwest`, `rustls`, `librqbit`, Tokio, GPUI, SQLx, or existing packaging
- Enabling Blood in production, default Rust CI jobs, releases, or installers

## Phase gates

1. **Toolchain gate:** use the official pinned compiler installer, verify the release digest, and run `blood --version`, `check`, `lint`, `test`, and a release build in isolated CI.
2. **Portability gate:** validate process/library loading and cleanup separately on every claimed target. A Linux result does not imply Windows or macOS support.
3. **Contract gate:** exercise lifecycle/error/version/event semantics against the Rust adapter and isolated Blood runtime before adding transfers.
4. **Safety gate:** keep Rust as the default; an unavailable experimental foundation creates no Blood task. Never switch an eventual task's provider in the middle of work.
5. **Performance/integrity gate:** compare controlled results with the baseline methodology; no promotion is based on command latency or loopback throughput alone.

No later gate may reinterpret Blood's pre-alpha or unaudited TLS warnings as production readiness.
