# Rust → Blood migration register

The register is the working record of the migration. One row per component: what exists in Rust
today, what is intended to replace it in Blood, what Blood must be able to do first, its external
dependencies, the acceptance criteria that retire the Rust code, and the current status.

**Rules this phase keeps, without exception:**

- no Rust code was removed, commented out or made unused;
- no Rust dependency was added;
- Rust stays the default and only provider for every user-visible behaviour;
- nothing in this register authorises a Blood→`main` merge.

Status vocabulary: **built** (written in Blood, not yet compiled here), **planned** (design only),
**blocked** (a named capability or approval is missing). Nothing is "done" in this phase.

## 1. Foundation

| Component | Current Rust | Intended Blood | Required capabilities | External deps | Acceptance criteria | Status |
| --- | --- | --- | --- | --- | --- | --- |
| Identifiers | `nexus-core` task/request id newtypes over `Uuid` | `bloodflow.core.TaskId` / `RequestId`, `IdSource` | none | none | canonical text round trip; nil rejected; uniqueness in-process | **built** |
| Domain states | `nexus-core::DownloadStatus` (8 states) | `bloodflow.core.State` (10 states incl. `pausing`/`cancelling`) + `Command` transition table | none | none | transition table total and exhaustively tested | **built** |
| Errors | `nexus-core::engine::EngineError` (5 variants) | `bloodflow.core.EngineError` with 17 stable codes + `describe` | none | none | every code has stable text and a retryability rule | **built** |
| Requests | `nexus-core` create validation | `bloodflow.core.CreateRequest` + `validate` | none | none | traversal/device-name/scheme/size/digest rejection tested | **built** |
| Capabilities | implied by engine presence | `bloodflow.core.Capabilities` + `ProviderInfo` + contract version | none | none | a provider cannot advertise a capability by omission | **built** |
| Configuration | `nexus-core` config structs + `nexus-app` loading | `bloodflow.config` (types, defaults, rules) + `from_env` overrides | `.Env` (declared by the caller) | none (file source deferred to `pkg/config`) | defaults valid, every rejected field named | **built** |
| Logging | `tracing` subscriber in `nexus-app` | `bloodflow.runtime.Stderr` (`std.Log` layer) | `.Clock`, `.Stdio` | none | level filtering, redaction, one record per emit, spans answered honestly | **built** |
| Events | `nexus-core::events::EngineEvent` | `bloodflow.runtime.Event`/`EventKind` + `Bus` | none | none | coalescing, counted drops, closed-bus refusal | **built** |
| Shutdown | application watch signal + engine shutdown | `bloodflow.runtime.ShutdownCoordinator` + `Session.stop_with_engine` | none | none | idempotent request, ordered phases, saturating deadline, event-then-close ordering | **built** |
| Engine contract | `nexus-core::engine::DownloadEngine` trait + `EngineRegistry` | `bloodflow.engine.DownloadEngine` service | none | none | 15 conformance tests over the fixture | **built** |
| App lifecycle | `crates/nexus-app` main + Tokio worker | `bloodflow.session.Session` + `bloodflow.app.main` | `.Clock`, `.Env`, `.Stdio` | none | config → sink → start → stop, exit codes stable | **built** |

## 2. Transfer engines

| Component | Current Rust | Intended Blood | Required capabilities | External deps | Acceptance criteria | Status |
| --- | --- | --- | --- | --- | --- | --- |
| HTTP/HTTPS engine | `nexus-http`: client, probing, ranges, segments, retry, resume | `bloodflow.engine.Http` (`DownloadEngine.Http` layer) | `.Net`, `.Fs`, `.Clock`, `.Random` | Blood `pkg/http` (must be assessed), TLS decision below | 12 conformance cases + real-network acceptance on every supported host, no whole-file buffering, resumable after kill | **planned** (Phase 2) |
| TLS | `rustls` via `nexus-http` | platform TLS or an approved Blood TLS | `.Net` + TLS provider | undecided | certificate validation cannot be disabled; no unaudited crypto carries user traffic | **blocked** |
| BitTorrent engine | `nexus-torrent` over `librqbit` | `bloodflow.engine.Swarm` | `.Net`, `.Fs`, `.Random`, `.Clock` | none acceptable yet | v1 metainfo + magnet parity, strict path validation, no unverified metadata persisted | **blocked** (Phase 3) |
| Segmented scheduler | `nexus-http` segment planner | inside `bloodflow.engine.Http` using `std.tasks` | `.Net` | none | deterministic plan under `SimClock`; one worker per task invariant proven | **planned** |

## 3. Persistence and platform

| Component | Current Rust | Intended Blood | Required capabilities | External deps | Acceptance criteria | Status |
| --- | --- | --- | --- | --- | --- | --- |
| Storage | `nexus-storage`: SQLx pool, `sqlx::migrate!`, repositories | `bloodflow.storage` | `.Db` (Blood SQLite surface must be assessed) | none yet | same schema, same migration chain, crash-ordering proven, no destructive migration | **planned** (Phase 3) |
| Platform services | `nexus-platform`: paths, notifications, filesystem adapters | `bloodflow.platform` | `.Fs`, `.Process` (notifications) | none | path resolution parity on all three hosts, no notification silently dropped | **planned** (Phase 3) |
| Remote management | `nexus-remote`: authenticated loopback API, OpenAPI, rate limit | `bloodflow.integration` (remote side) | `.Net`, `.Clock`, `.Random` | none | parity of auth, rate limiting and refusal behaviour; off by default | **planned** (Phase 4) |
| Browser integration | `nexus-browser`: authenticated loopback endpoints | `bloodflow.integration` (browser side) | `.Net`, `.Random` | native-messaging host contract | submission dedupe survives reopen, loopback-only, no URLs logged | **planned** (Phase 4) |
| Maintenance | `nexus-maintenance`: diagnostics, storage maintenance, signed update checks | `bloodflow.platform` / `bloodflow.integration` | `.Fs`, `.Net` | signing keys | no silent install or destructive repair; redacted diagnostics parity | **planned** (Phase 4) |

## 4. Presentation

| Component | Current Rust | Intended Blood | Required capabilities | External deps | Acceptance criteria | Status |
| --- | --- | --- | --- | --- | --- | --- |
| Desktop UI | `nexus-ui` on GPUI | `bloodflow.ui` | window, render, input, a11y, tray, notifications | no permanent GPUI dependency allowed | see `phase1-desktop-ui-feasibility.md`; a Blood window must pass input/a11y acceptance on all three hosts | **blocked** |
| Benchmarks | criterion benches in `nexus-http` | `bloodflow.benchmarks` | `.Clock`, `.Fs` | none | parity within a stated tolerance, recorded per host | **planned** (Phase 5) |

## 5. Retirement conditions

A row retires its Rust implementation only when all of the following hold:

1. The Blood implementation passes the row's acceptance criteria **in CI on every supported
   host**, with the run recorded.
2. The corresponding conformance cases in `docs/blood-migration/engine-contract.md` pass against
   the Blood provider, not only against the fixture.
3. A feature flag can select either implementation, and both are exercised for one release.
4. Rollback is a flag change, not a revert, and the flag defaults to Rust until the next phase
   says otherwise.
5. No user-visible behaviour regresses: the same database, the same files, the same resume points.

Until then Rust is not "legacy": it is the product.
