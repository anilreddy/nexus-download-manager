# Phase 1 validation report

## 1. Toolchain

`blood/workspace.blood` pins `toolchain: "0.0.28"`, the release the whole tree was written
against. The release facts below come from `https://api.github.com/repos/anomalyco/blood/releases/latest`
(published as release `503697782`):

| Release asset (by platform, exactly as published) | Bytes |
| --- | --- |
| linux-x86_64 | 149,681,457 |
| linux-arm64 | 147,749,385 |
| macos-arm64 | 144,471,951 |
| windows-x86_64 | 129,425,723 |
| `SHA256SUMS` | 631 |
| signature manifest | 424,844 |
| `UPGRADE.md` | 8,097 |

Host requirements from the project README, as they apply to this work: Linux x86-64 needs glibc
2.27+, Clang 16+ and a Haswell/Zen-or-newer CPU (`BLOOD_CPU=generic` relaxes the CPU rule);
macOS needs 15+ on Apple Silicon; Windows 10/11 x86-64 is experimental.

## 2. What was executed here, and what was not

**Not executed: the compiler.** The development container for this phase could reach
`github.com`, `api.github.com` and git-over-HTTPS only. Three separate attempts to obtain the
release failed in the same way:

1. The browser-style release download URL for the v0.0.28 linux-x86_64 asset — TLS reset
   (`SSL_ERROR_SYSCALL`), zero bytes received.
2. The REST asset endpoint on `api.github.com` with `Accept: application/octet-stream` — same
   reset; asset bytes are served from a CDN outside `api.github.com`.
3. `https://blood-lang.org/install.sh` — `HTTP 000`, host unreachable.

A self-hosted build was also rejected as infeasible, not merely inconvenient: Blood bootstraps
from a prebuilt `blood` seed, and the Linux build peaks near 8 GiB while this container has
3.9 GiB and no swap. No C/Rust bootstrap exists to fall back on. The binary is not published to
npm or PyPI either, so the allowed package registries do not help.

Consequently **no `blood check`, `blood lint`, `blood test`, `blood run` or `blood build` output
exists for this commit.** Every claim below is labelled for what it is. There is no Rust toolchain
in this container either, so the Rust workspace was also not executed; it is untouched, and the
existing `ci.yml` remains the verification path for it.

## 3. How the syntax was settled instead

The complete `v0.0.28` source tree was cloned (`git clone --depth 1 --branch v0.0.28
https://github.com/anomalyco/blood`) and used as the only authority for syntax and APIs. Every
construct in this workspace was matched against a real declaration or a real use site in that
tree. The ones that changed the design:

| Construct | Evidence used | Effect on this workspace |
| --- | --- | --- |
| `str` owns; only `view str` borrows | `docs/guide/ownership.md`, `docs/guide/language.md` | no struct that owns a `str` derives `Copy`; constructors copy borrowed input with `.clone()` |
| Storing a parameter needs ownership | `pkg/log/file.blood:968` (`pub layer File(move config: …)`), `std/vec.blood:246` (`push(mut v, move x)`) | `from_env(move base)`, `Bus.emit(mut bus, move event)`, `Session.publish(mut s, move event)`, `Session.note(…, move answer, …)` |
| `shared state` in a layer | `pkg/log/file.blood` (`let state: std.sync.Mutex<FileState>`), `std/sync/mutex.blood:611` (`Mutex.with(m: view Mutex<T>, body: (mut T) -> R)`) | the fixture keeps `std.sync.Mutex<MemoryState>` and every command runs through `std.sync.Mutex.with<…>` |
| `Vec` access | `std/vec.blood:465` (`get_view -> Option<view T>`), `:688` (`truncate`), `:455` (`get` *fails*, it does not return `Option`) | the bus reads the newest event through `get_view` inside a helper, so the loan ends before `truncate`/`push` write |
| `std.Log` shape | `std/log.blood:239` (service), `:41` (`Field` is `@derive(Copy)` with `view str` pairs), `:31` (`Field.key`), `:16` (`Level.as_str`), `:255` (`Null` layer body) | the sink implements `enabled/emit/begin_span/end_span` and reports spans as `None` |
| `Field.Str` takes a borrowed view | `std/log_tests.blood:131` (`.Str("host", host)` with an owned local) | log fields are bound to locals first (`log_settlement`) |
| `std.text` mutation | `std/text.blood:71` (`push(mut s, x: str)`), `:38` (`with_capacity`), `:79` (`push_byte` requires `b < 128`) | the record builder uses `with_capacity` + `push`; the sanitizer replaces control bytes with `" "` |
| Environment layers | `std/sys/env.blood:500` (`Env.Fixed(move map)`), `:293` (`EnvMap.set` consumes and returns), `:511` (`Env.Empty`) | configuration tests provide `Env.Empty` / `Env.Fixed` with one override each |
| Stdio layers | `std/sys/host.blood:169` (`Stdio.eprintln`), `:369` (`SystemStdio`), `Stdio.Capture` + `stderr_text()` as used in `std/sys_host_tests.blood:986` | the sink writes through `Stdio.eprintln`; the sink tests read a captured stream |
| Clock layers | `std/sys_time_tests.blood:4` (`provide { std.sys.Clock.Live }`), `std/time_tests.blood:78` (`Clock.Fixed`) | `main` provides `Clock.Live`; conformance and every test provide `Clock.Fixed`, so records stamp `ts=0` |
| Enum/struct derivation and `Show` | `std/bytes.blood:22` (`@derive(std.Eq, std.Show, Copy)`), `std/uuid.blood:187` (`impl std.Show for std.Uuid`) | `TaskId`/`RequestId` implement `Show` as their canonical text; everything else derives `std.Show` |
| Service defaults | `std/log.blood:239` (`default std.Log.Null`), `std/sys/host.blood:169` (`default std.sys.SystemStdio`) | `DownloadEngine` defaults to `DownloadEngine.Absent`, so a program without an engine compiles and refuses work instead of pretending |

## 4. What still needs a compiler

These are the constructs a reading of the source cannot fully settle. Each is isolated to a few
lines, and each is listed so the first CI run (or the first local run) is a check against this
list rather than a surprise:

1. Whether a `.clone()` view-to-owner conversion is accepted for every `str` parameter that is
   stored (`EngineError.new`, `Event.labelled`, `CreateRequest` storage in the fixture).
2. Whether a struct update (`..base`) is accepted after another field of `base` was moved out
   separately (`Config { application: …, ..base }` in `config_tests.blood`).
3. Whether `Option<u64>`/`Option<EngineError>` can never be assumed `Copy` — the workspace avoids
   the assumption, but `Capabilities` therefore does not derive `Copy`.
4. Whether `std.sync.Mutex.with` infers `E = NoError` when the body cannot fail, as
   `pkg/log/file.blood` implies, in a `fails { EngineError }` caller.
5. Whether a layer may hold a `std.sync.Mutex<T>` across calls and mutate it only through
   `Mutex.with` (the fixture does; `pkg/log` holds one the same way).
6. Whether `provide { Layer(value) }` is accepted with a configuration value in a test scope.
7. Whether `fail` is accepted as a diverging expression inside a `let … else { … }` block.
8. Whether an array literal of `std.log.Field` variants infers the element type from the callee.
9. The exact `test_caps` a package must declare for a capability its *library* code needs but only
   a test instantiates (`nexus.runtime` needs `.Stdio` for its sink; it declares it in `caps` and
   in `test_caps`).
10. Whether a non-`entry` function can wire host layers. It cannot: `blood check` refuses
    `provide { std.sys.SystemStdio, ... }` outside a package's `main` or a test root, so the
    walkthrough lives in `nexus.session.run_conformance` and the program that runs it is
    `nexus.conformance.main`.
11. Which member a program may live in. Only a *program root* — a member with no incoming `deps`
    edge — may wire host layers, and a package owns one `entry`, so two programs need two root
    members and a shared library beneath them. That is why `nexus.session` exists and why
    `nexus.app` must not be depended on.

## 5. Reproducing verification

```sh
# on a runner with the pinned toolchain (see .github/workflows/blood-ci.yml)
cd blood
blood check
blood lint
blood test
blood run nexus.app                    # expect: provider=none, then a clean stop, exit 0
blood run nexus.conformance            # expect: 4 steps applied, 6 events, exit 0
blood build
```

The conformance program is deterministic by construction: the clock is `Clock.Fixed` (so every
`at=<ms>` is `0`), identifiers come from a counter, and the provider is the in-memory fixture.
Two runs must produce byte-identical standard error. That is the check
`nexus/app/src/conformance_tests.blood` asserts, and it is the reason the expected record shapes
are written into the test rather than compared by eye.

## 6. Honest status summary

| Deliverable | Status |
| --- | --- |
| Workspace and package structure | written, unverified by a compiler |
| Compiler/build integration | workflow written; **not executed here** |
| Entry point and lifecycle | written, designed deterministic; unverified |
| Core architecture and engine abstraction | written; contract reviewed against `docs/blood-migration/engine-contract.md` |
| Configuration | written, 16 tests (9 defaults/validation, 7 environment) |
| Structured logging | written with redaction and single-line guarantees, 8 tests |
| Structured errors | written, 6 tests |
| Event architecture | written, 8 bus tests and 8 session tests |
| `DownloadEngine` contract + models | written, 15 conformance tests |
| Runtime/concurrency assessment | written (`phase1-runtime-assessment.md`) |
| Storage compatibility | written (`phase1-storage-compatibility.md`), no database touched |
| Desktop UI feasibility | written (`phase1-desktop-ui-feasibility.md`) |
| Rust migration register | written (`rust-migration-register.md`) |
| Deterministic tests | 13 suites, 101 tests, no network, no clock, no randomness |
| Cross-platform report | written (`phase1-cross-platform.md`), nothing claimed as verified |
| CI | written; blood-only, separate from the Rust workflows |
| Phase 2 plan | written (`phase2-plan.md`) |
