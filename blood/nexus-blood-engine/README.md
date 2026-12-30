# NEXUS Blood engine foundation

This is the isolated, experimental Phase 1 Blood runtime. It is not a downloader and is never built or started by the default NEXUS build.

## Verified toolchain contract

- Blood compiler: `0.0.28`, pinned in `package.blood`
- Official release commit: `c3b7430d145ebedb7248e0b92a86780d14c8c211`
- Host capability ceiling: standard input/output only (`.Stdio`)
- No filesystem, network, environment, process, clock, random, scheduler, dependency, TLS, FFI, database, or secret access

Install Blood from the official checksum-verified release or the official pinned setup action. Then run:

```sh
./scripts/check.sh
```

The script runs `blood check`, `blood lint`, `blood test`, and a release build. Generated files stay under ignored `build/`.

## Process protocol

The executable is a persistent child process supervised by Rust. It reads bounded newline-delimited JSON from stdin and writes exactly one JSON object per stdout line. Diagnostics use stderr and never include command bodies, paths, URLs, or credentials.

Implemented runtime-control commands:

- `initialize`
- `probe`
- `get_status`
- `get_statistics` (control-plane counters only)
- `cancel` (cancels the foundation runtime)
- `shutdown`

`create_download`, `start`, `pause`, and `resume` fail with `unsupported_capability`. This is intentional: Phase 1 does not pretend that a download implementation exists. Phase 2 must add real HTTP behavior before those operations can succeed.

Every command carries contract major version `0`, a canonical lowercase UUID request ID, configuration version `1`, and a bounded log level. Responses and advisory events identify the provider, carry a monotonic revision, and use stable error codes. The app treats events as hints and responses/status as authoritative.

## Lifecycle

Meaningfully exercised states are:

```text
uninitialized -> initializing -> ready
uninitialized -> initializing -> failed
ready -> cancelling -> cancelled
(any live state) -> shutting_down
```

The complete Phase 0 state vocabulary remains reserved for real download work. Invalid transitions fail closed.

## Development layout

- `src/protocol.blood` — bounded wire types and UUID/version checks
- `src/engine.blood` — pure lifecycle state machine
- `src/main.blood` — stdio process and diagnostics
- `tests/engine_tests.blood` — lifecycle, errors, wire and captured-I/O tests
- `benchmarks/` — host-boundary overhead methodology

## Security and scope

This package has no production TLS responsibility, never opens NEXUS SQLite, never chooses output paths, and cannot affect Rust HTTP or BitTorrent downloads. A malformed or incompatible process is rejected by the Rust supervisor. The child is killed on supervisor drop and on shutdown timeout.
