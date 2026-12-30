# Phase 1 implementation and validation report

## Scope and decision

Phase 1 adds a real Blood runtime foundation without download behavior. Rust remains the only HTTP, HTTPS, and BitTorrent transfer implementation. GPUI, SQLite, queue/scheduling, browser and remote bridges, notifications, configuration, recovery, packaging, and release workflows remain Rust-owned.

The implementation uses a supervised child process with bounded newline-delimited JSON rather than the Phase 0 preferred first C ABI experiment. This is a deliberate Phase 1 decision:

- Blood `v0.0.28` has production examples and tests for bounded stdin/stdout framing, JSON derivation, invalid UTF-8, EOF, and broken pipes.
- A process boundary contains compiler/runtime faults and makes forced cleanup observable.
- No pointers, callbacks, host file handles, URLs, credentials, database handles, or trap-prone heap ownership cross an ABI.
- The measured command boundary is not on a transfer data path. Reconsidering a C ABI is deferred until a real Phase 2 transfer design proves command latency matters.

This is not a second download manager. The Blood process has no network or filesystem capability and does not participate in queue policy or persistence.

## Toolchain and reproducible build

| Item | Pin |
|---|---|
| Blood release | `v0.0.28` |
| Release source commit / CI action pin | `c3b7430d145ebedb7248e0b92a86780d14c8c211` |
| Linux x86-64 archive SHA-256 | `6722f48ec0407017595c0539682077132385607710f1657e3766884a6483365b` |
| Package manifest | `blood/nexus-blood-engine/package.blood` |
| Check script | `blood/nexus-blood-engine/scripts/check.sh` |
| CI runner | `ubuntu-24.04`, x86-64 |

The dedicated CI job uses the official setup action pinned to the release commit. Its installer fetches the official checksum manifest, verifies the selected archive before extraction, checks archive paths, smoke-runs the compiler, and installs atomically. CI separately reads release metadata and requires the expected archive digest above. It then runs `blood check`, `blood lint`, `blood test`, and a release build.

Generated Blood stores, object files, and binaries are ignored and are not Cargo workspace members. The normal Rust jobs do not install Blood.

## Implementation map

### Blood package

- `src/protocol.blood`: versioned commands/messages, canonical UUID validation, bounded constants, and JSON codec.
- `src/engine.blood`: pure runtime lifecycle state machine and stable errors.
- `src/main.blood`: bounded stdin reader, stdout protocol writer, sanitized stderr diagnostics, EOF, shutdown, and fatal I/O handling.
- `tests/engine_tests.blood`: initialization, idempotency, invalid configuration/command/version/identifier, cancellation, shutdown, codec, captured stdio, and unsupported download command tests.

The package requests only `.Stdio`. It has no `.Net`, `.Fs`, `.Env`, `.Process`, `.Clock`, `.Random`, `.Db`, `.Scheduler`, TLS, FFI, or dependencies.

### Rust boundary

- `nexus_core::provider`: an app-facing coexistence trait with create/start separation, snapshots/revisions, statistics, shutdown, and sanitized errors. `RustEngineProviderAdapter` proves dormant registration against current Rust engines without replacing the production router.
- `nexus-app` feature `blood-engine`: compiles the optional Blood process supervisor.
- `NEXUS_BLOOD_ENGINE_BIN`: runtime opt-in path. If absent, no Blood configuration is read and no process starts.
- The supervisor owns exactly one child, serializes requests, enforces message and time bounds, validates provider/version/request identity, treats events as advisory, waits for clean shutdown, and kills the child on timeout or drop.

The app never routes downloads to this foundation. A failed explicit opt-in reports that Blood is unavailable while Rust downloads remain available. There is no mid-task fallback because there are no Blood tasks.

## Wire contract

Each input line is one JSON command with:

- `contract_major` (`0`);
- canonical lowercase UUID `request_id`;
- `operation`;
- configuration version (`1`);
- bounded log level (`off`, `error`, or `info`).

Each output line is a structured response or advisory state event with provider identity, lifecycle state, monotonic revision, command/event counters, stable error code, safe message, and retryability. Unknown fields, wrong major versions, wrong identities, oversized lines, malformed JSON, and invalid UUIDs fail closed.

Implemented foundation operations are `initialize`, `probe`, `get_status`, `get_statistics`, `cancel`, and `shutdown`. Statistics expose only true control-plane counters. `create_download`, `start`, `pause`, and `resume` return `unsupported_capability`; no progress, bytes, file output, or download result is fabricated.

Meaningfully exercised transitions are:

```text
uninitialized -> initializing -> ready
uninitialized -> initializing -> failed
ready -> cancelling -> cancelled
live state -> shutting_down
```

The wider contract state vocabulary remains reserved for real transfers.

## Logging, errors, and data exposure

Blood diagnostics use stderr only and include a fixed component name, state, and revision. The process does not log command JSON. Rust logs sanitized child diagnostics and I/O kinds, not command bodies or executable contents. Internal Rust engine strings map to a generic provider error at the coexistence boundary. No URL, credential, token, path, SQLite value, or authorization header is sent to Blood in Phase 1.

## Tests and regressions

The dedicated job validates:

1. Blood check/lint/unit tests/release build;
2. Rust app supervisor Clippy with warnings denied;
3. actual process initialization and two advisory events;
4. repeated initialization, status, statistics, and probe round trips;
5. structured invalid-command rejection;
6. explicit cancellation and shutdown transitions;
7. process exit and cleanup;
8. invalid configuration rejection plus process reaping;
9. 100 sequential communication round trips and initialization timing;
10. release build of `nexus-app` with the optional feature.

The unchanged default Rust matrix still runs formatting, Clippy, all workspace tests, release builds, HTTP benchmarks, Linux UI smoke, zbus backport validation, and Windows/macOS/Linux builds. Tests use no external download server.

## Platform validation and limitations

| Platform | Blood release availability | Phase 1 result | Support claim |
|---|---|---|---|
| Linux x86-64 | Official archive and setup action | Check, lint, tests, release process build, Rust supervisor communication and cleanup in CI | Experimental foundation supported for development/CI only |
| Linux arm64 | Official archive | Not executed by NEXUS Phase 1 | None |
| macOS arm64 | Official archive and setup action | Not executed; NEXUS currently validates macOS Intel | None |
| macOS Intel | No official `v0.0.28` host archive | Default Rust app still validated; Blood not built | Blood unavailable |
| Windows x86-64 | Official archive; official setup action does not automate Windows | Default Rust app still validated; Blood runtime not executed | None |

No support is inferred from an archive existing or another target compiling. Blood is excluded from release installers and beta workflows.

## Overhead measurement

The Rust integration test measures the real persistent child boundary in release Blood code:

- start child and wait through `initializing` to the authoritative `ready` response;
- issue 100 sequential `probe` commands over the same stdin/stdout pipes;
- validate every response;
- report initialization microseconds and probe median/p95/max;
- shut down and wait for process exit.

CI publishes the exact line prefixed `blood-foundation-overhead:` in the job summary and artifact. There is intentionally no machine-independent threshold. Compare only the same runner class and commit. This control-plane result is not comparable to Phase 0 transfer throughput except as an added command/startup cost; it does not measure HTTP, disk, CPU, RSS, or concurrency.

## Promotion limits

Phase 1 is not production-provider approval. Before any real task can use Blood, Phase 2 must add provider persistence identity, authorized output handling, deterministic transfer fixtures, bounded streaming, source validation, checkpoint crash ordering, integrity validation, and target-specific packaging/security review. Production HTTPS remains Rust-only.
