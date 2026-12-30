# Coexistence architecture

## Principles

1. Rust remains the production implementation and default provider.
2. Blood is optional, experimental, and selected only before creating a task.
3. The app worker owns orchestration, policy, SQLite, browser/remote integration, notifications and UI projection.
4. An engine owns transfer execution and ephemeral protocol state, not product-wide persistence or scheduling policy.
5. Status snapshots are authoritative. Events are bounded, lossy wake-up hints.
6. No task changes provider after creation. Recovery uses the provider recorded in app-owned metadata only after a future schema decision; Phase 0 makes no schema change.
7. Fail closed before task creation. Do not silently retry an already-started Blood transfer in Rust, because duplicate writers could corrupt a file.
8. No cross-language mechanism is implemented until toolchain and ABI gates pass.

## Target logical architecture

```mermaid
flowchart LR
    UI[GPUI desktop UI] -->|bounded commands| APP[App worker / orchestrator]
    BROWSER[Authenticated browser bridge] --> APP
    REMOTE[Optional remote API] --> APP
    APP --> POLICY[Queues, schedules, rules, limits]
    APP --> DB[(Rust SQLx / SQLite)]
    APP --> CONTRACT[Stable engine contract]
    CONTRACT --> RHTTP[Rust HTTP adapter\ndefault]
    CONTRACT --> RTORRENT[Rust librqbit adapter\ndefault]
    CONTRACT -. feature flag + explicit opt-in .-> BHTTP[Blood HTTP prototype\ndisabled]
    RHTTP --> FILES[Validated file paths / outputs]
    RTORRENT --> FILES
    BHTTP -. only after ABI proof .-> FILES
    RHTTP -. advisory events .-> APP
    RTORRENT -. advisory events .-> APP
    BHTTP -. advisory events .-> APP
    APP -->|latest snapshot| UI
```

The dotted Blood edges are design placeholders, not current code.

## Ownership split

### App worker remains responsible for

- validating user intent and assigning task IDs;
- protocol/provider selection and feature flags;
- queue/schedule/rule decisions and global product policy;
- SQLite transactions and schema evolution;
- destination authorization and final path policy;
- browser/remote deduplication and authentication;
- user-supplied integrity requirements and notification policy;
- recovery enumeration and structured recovery reports;
- converting engine snapshots to UI/remote views;
- deciding whether an experimental provider is available before `create`.

### Engine provider is responsible for

- protocol negotiation and transfer execution;
- bounded streaming and protocol-specific retries;
- pause/cancel cooperation;
- resumable protocol state returned as opaque, versioned bytes or typed neutral fields;
- file writes only to host-authorized paths/handles;
- monotonic task revisions and authoritative status/statistics snapshots;
- draining/checkpointing its own active work on shutdown.

### Rust-only responsibilities for the foreseeable future

- GPUI and native window lifecycle;
- SQLite access and migrations;
- `librqbit` session and torrent storage adapter;
- production HTTPS through reqwest/rustls;
- update signature verification and maintenance backup/restore;
- OS notifications, app paths and release packaging.

## Integration options considered

| Option | Benefits | Costs/risks | Decision |
|---|---|---|---|
| Separate local HTTP service | Language-neutral and process isolation | New authenticated service, ports, serialization, lifecycle, duplicate remote surface and file-handle problems | Reject for initial integration |
| Child process over stdio | Better crash isolation; portable executable shape | Framing, backpressure, cancellation, path authority, process supervision and packaging | Keep only as fallback if FFI is unsafe/unavailable |
| In-process C ABI shared library | Lowest command latency; official Blood supports C exports and shared libraries on documented desktop targets | ABI safety, Blood runtime/trap handling, unload/versioning and platform packaging must be proven | Preferred experiment after gates, not yet selected for production |
| Rust calling a Blood static library | Simple deployment where supported | No documented Windows staticlib and no macOS x64 staticlib | Not cross-platform enough |
| Reimplement app/database in Blood | Removes boundary | Violates incremental scope and risks working UI/storage/release paths | Reject |
| Rust TLS callbacks into Blood transfer logic | Keeps audited TLS | Complex ownership/cancellation callback surface; may erase migration value | Do not add without measurements showing a clear benefit |

## Why no bridge in Phase 0

A bridge is justified only when both sides can be built and a concrete data flow exists. The audit environment could not execute Blood, Blood's official TLS is unsuitable for production, and no Phase 0 Blood implementation needs app data. Adding an ABI now would freeze untested layouts and error semantics while introducing packaging obligations. The language-neutral contract is sufficient design work.

## Provider selection

The future selection algorithm should be explicit and front-loaded:

1. User or developer enables an experimental provider flag.
2. App checks provider availability/version/capabilities.
3. App validates the task against that provider before reserving output.
4. App records the choice in an app-owned task envelope only after a schema design is approved.
5. App calls `create`, then `start` when queue policy permits.
6. If steps 2–5 fail before `start`, the user may explicitly choose the Rust provider. No automatic mid-command ambiguity.
7. After `start`, provider failure leaves a recoverable/failed task with its own checkpoint. The provider never changes in place.

Until provider identity is persisted safely, Blood tasks must be disposable test fixtures and must not survive app restart.

## Event and state model

Current HTTP events can be dropped and torrent event emission can wait behind a full queue. Coexistence must not make event delivery a correctness requirement.

- Every command returns a result and current revision.
- `status` returns the authoritative snapshot for one task.
- `statistics` returns a snapshot, not a delta.
- Events contain task ID, revision and kind and merely tell the host to refresh.
- A host that detects a revision gap refreshes; it does not reconstruct state from missing events.
- Durable state changes are acknowledged only after the responsible owner has checkpointed them.

This model works in process, over C ABI polling, or over a future child-process transport without changing lifecycle semantics.

## Persistence transition strategy

Current Rust engines directly use `DownloadRepository`. Removing that in one change would be risky. Use adapters:

- **Phase 1:** stable contract wraps current Rust engines without changing their persistence behavior. Blood prototype has no app persistence and uses fixtures only.
- **Later:** introduce a host persistence port and move one HTTP checkpoint path at a time, with parity tests against existing SQLite rows/files.
- **Only then:** permit recoverable Blood tasks. Keep schema changes in a separate reviewed phase.

## Failure containment

- Provider health is checked before creation and exposed in diagnostics without secrets.
- Paths are app-authorized; future ABI messages do not contain arbitrary database paths or tokens.
- Every buffer/length and enum discriminant is validated at a C boundary.
- Blood traps are converted to a stable `provider_fault` result and the instance is quarantined. Official docs warn some FFI traps may leak call-owned heap memory, so repeated trap recovery must not be assumed safe.
- Shutdown has a deadline and a structured report. The app does not close SQLite until Rust engines have checkpointed; a future Blood prototype cannot participate in durable recovery until it can meet the same rule.

## Feature flag requirements

A future flag must be:

- absent or false by default;
- developer/experimental, not silently enabled by config migration;
- scoped to HTTP fixture tasks at first;
- ignored when the provider binary/library is missing or version-incompatible;
- excluded from release packaging until platform gates pass;
- visible in diagnostics and task inspection, but never include secrets.
