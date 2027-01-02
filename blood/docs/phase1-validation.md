# Phase 1 validation report

## 1. Toolchain

`blood/workspace.blood` pinned `toolchain: "0.0.28"` — the release Phase 1 was written and validated
against — and has since moved to `toolchain: "0.0.30"` (Phase 2.30's toolchain bump, recorded in
[`phase2-ci.md`](phase2-ci.md) §4a; the workspace passes `load`, `check`, `lint`, `test` and `build` on
`0.0.30` on all three runners). The release facts below are Phase 1's, read at the time of that phase from
`https://api.github.com/repos/anomalyco/blood/releases/latest` (published as release `503697782`):

| Release asset (by platform, exactly as published) | Bytes |
| --- | --- |
| linux-x86_64 | 149,681,457 |
| linux-arm64 | 147,749,385 |
| macos-arm64 | 144,471,951 |
| windows-x86_64 | 129,425,723 |
| `SHA256SUMS.txt` | 631 |
| signature manifest | 424,844 |
| `UPGRADE.md` | 8,097 |

Host requirements from the project README, as they apply to this work: Linux x86-64 needs glibc
2.27+, Clang 16+ and a Haswell/Zen-or-newer CPU (`BLOOD_CPU=generic` relaxes the CPU rule);
macOS needs 15+ on Apple Silicon; Windows 10/11 x86-64 is experimental.

`.github/workflows/blood-ci.yml` downloads `blood-<version>-linux-x86_64.tar.gz` and `SHA256SUMS.txt`
from the pinned release (`0.0.28` when this phase ran, `0.0.30` since Phase 2.30), verifies the archive
against the release's own manifest (`sha256sum -c --ignore-missing`), installs the binary, and exposes the
archive's bundled `std-store` through `BLOOD_STD_STORE`. A missing, unverifiable or unextractable
toolchain fails the job; nothing is `continue-on-error`.

## 2. What was executed, and where

The compiler was **not** available in the development container for this phase: that container
could reach `github.com`, `api.github.com` and git-over-HTTPS only, and every route to the release
asset failed (release download — TLS reset, zero bytes; the REST asset endpoint — same reset, the
bytes come from a CDN outside `api.github.com`; `blood-lang.org` — host unreachable). A self-hosted
build was rejected as infeasible, not merely inconvenient: Blood bootstraps from a prebuilt `blood`
seed, and the Linux build peaks near 8 GiB while that container has 3.9 GiB and no swap.

GitHub-hosted runners *can* reach the release, so verification is CI-driven. The workflow is the
record, and the run referenced in this document is the one this branch carries:

| Step | Command | Result |
| --- | --- | --- |
| Toolchain | download, SHA-256 verify, unpack, `blood --version` | the pinned 0.0.28 banner (this phase's run) |
| Load | `blood load .` | workspace and standard library loaded |
| Type-check | `blood check` | no refusals |
| Lint | `blood lint` | no errors (advice only) |
| Tests | `blood test` | 101 tests executed, none failed |
| Bootstrap | `blood run bloodflow.app.main` | `provider=none`, `bloodflow: stopped`, exit 0 |
| Conformance | `blood run bloodflow.conformance.main`, twice, `diff -u` | byte-identical runs, 4 steps applied, 6 events, exit 0 |
| Build | `blood build bloodflow.app.main` | linked |
| Rust workspace | `ci.yml` (unchanged) | not touched by this work |

The Blood job runs as its own workflow, separate from the Rust matrix, and it is not gated on
anything in `crates/`. A failing Blood command is reported as an annotation carrying the head and
tail of its own log, so a red job explains itself instead of only exiting non-zero.

The Rust workspace has no toolchain in the development container either; `ci.yml` remains its
verification path and was not modified.

## 3. How the syntax was settled before the first run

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
| Clock layers | `std/sys_time_tests.blood:4` (`provide { std.sys.Clock.Live }`), `std/time_tests.blood:78` (`Clock.Fixed`) | `bloodflow.app.main` provides `Clock.Live`; the conformance program and every test provide `Clock.Fixed`, so records stamp `ts=0` |
| Enum/struct derivation and `Show` | `std/bytes.blood:22` (`@derive(std.Eq, std.Show, Copy)`), `std/uuid.blood:187` (`impl std.Show for std.Uuid`) | `TaskId`/`RequestId` implement `Show` as their canonical text; everything else derives `std.Show` |
| Service defaults | `std/log.blood:239` (`default std.Log.Null`), `std/sys/host.blood:169` (`default std.sys.SystemStdio`) | `DownloadEngine` defaults to `DownloadEngine.Absent`, so a program without an engine compiles and refuses work instead of pretending |

## 4. What the first real run refused, and what the rule turned out to be

Reading the source settled the shape of the code; it could not settle the checker's rules. The
first run that reached `blood check` refused 26 definitions. Each refusal named a rule the phase
documents had not written down, and each is now a rule this workspace follows deliberately:

| Rule | What it refuses | What this workspace does |
| --- | --- | --- |
| field interpolation | `"$head $e.label"` interpolates `$e` and then a literal `.label` | write `"$head ${e.label}"` |
| no `to_owned` on `str` | `.to_owned()` converts a *view*; `str` is already owned | duplicate an owned value with `.clone()` |
| layer step | a layer body may only bind a parameter, a closed value, or one direct `fn` call without explicit type arguments | the log level and the fixture's mutex construction moved into helper `fn`s |
| entry authority | only a program root's `main` or a test root may wire host layers (`SystemStdio`, `Clock.Live`, …) | the walkthrough is a library function; each program's `main` wires its hosts |
| one `entry` per package | a package owns a single entry, and a program root is a member with no incoming `deps` edge | `bloodflow.session` is the shared library; `bloodflow.app` and `bloodflow.conformance` are two root packages that depend on it and on nothing that depends on them |
| needs vs. provision | a definition may not declare a need *and* satisfy it itself | `run_foundation` opens the sink and calls a second definition that declares `std.Log` |
| call-site markers | `mut`/`move` are repeated at the call (`run_steps(mut session)`), and a declared `fails` needs `?` at the call it propagates | written at every call site |
| read parameters | a struct update (`Config { downloads, ..base }`) moves out of a read parameter, and one base cannot feed two updates | duplicate the section (`.clone()`) or build a second base |
| manifest grants | a grant must sit inside the package's own cap ceiling **and** cover every capability the dependency declares | `bloodflow.conformance` lists `.Env` only because `bloodflow.app` reads it; the program itself does not |
| entry selector | `blood run <selector>` matches declarations, so a package name also matches every function in it | `blood run bloodflow.app.main`, `blood run bloodflow.conformance.main` |
| lifecycle order | the provider is initialized while the session is still `Starting`, so `engine_initialized` is published before `application_started` | the session, its tests and the conformance walkthrough all follow that order |
| test failure | inside a `test` block a `?` needs no `fails` row: it fails the test with that error | tests propagate with `?` and let the runner report the error |

Questions from the reading-only phase that the run answered *as written*: `.clone()` on a stored
`str` parameter; `..base` after a fresh base; `Mutex.with` inside a `fails` caller; a layer holding
a `std.sync.Mutex<T>`; `provide { Layer(value) }` in a test scope; `fail` inside a `let … else`
block; array-literal element inference for `std.log.Field`; and `test_caps` for a capability only a
test instantiates. None is settled *in general* — only for the code as it stands.

## 5. Reproducing verification

```sh
# on a runner with the pinned toolchain (see .github/workflows/blood-ci.yml)
cd blood
blood load .                      # load the workspace and the release's std-store
blood check
blood lint
blood test
blood run bloodflow.app.main          # expect: provider=none, then a clean stop, exit 0
blood run bloodflow.conformance.main  # expect: 4 steps applied, 6 events, exit 0
blood build bloodflow.app.main
```

The conformance program is deterministic by construction: the clock is `Clock.Fixed` (so every
`at=<ms>` is `0`), the stamp handed to the session is `0` rather than a clock read, identifiers
come from a counter, and the provider is the in-memory fixture. Two runs must produce
byte-identical standard error, which is what the workflow's second run and `diff -u` check. The
same code path also runs as `blood test` through `bloodflow/session/src/walkthrough_tests.blood`, so the
suites and the program cannot drift apart.

`blood lint` reports advice, not errors: `unmarked_copy` on `Capabilities`, `IdSource` and
`ShutdownCoordinator`, and one `conditional_assert` that has since been rewritten. Advice does not
fail the job; `IdSource` deliberately stays move-only, because a copied counter would hand out
duplicate identifiers.

## 6. Honest status summary

| Deliverable | Status |
| --- | --- |
| Workspace and package structure | **verified** — six members, two program roots, `blood check` clean |
| Compiler/build integration | **verified** — pinned 0.0.28, checksum-verified, `blood build bloodflow.app.main` links |
| Entry point and lifecycle | **verified** — `provider=none`, clean stop, exit 0 |
| Core architecture and engine abstraction | **verified** — contract compiled and exercised by 15 conformance tests |
| Configuration | written, 16 tests (9 defaults/validation, 7 environment), all passing |
| Structured logging | written with redaction and single-line guarantees, 8 tests, all passing |
| Structured errors | written, 6 tests, all passing |
| Event architecture | written, 8 bus tests and 8 session tests, all passing |
| `DownloadEngine` contract + models | written, 15 conformance tests, all passing |
| Runtime/concurrency assessment | written (`phase1-runtime-assessment.md`) |
| Storage compatibility | written (`phase1-storage-compatibility.md`), no database touched |
| Desktop UI feasibility | written (`phase1-desktop-ui-feasibility.md`) |
| Rust migration register | written (`rust-migration-register.md`) |
| Deterministic tests | 13 suites, 101 tests, no network, no clock, no randomness — **verified** |
| Cross-platform report | written (`phase1-cross-platform.md`); only `ubuntu-24.04` is verified |
| CI | **verified** — blood-only workflow, separate from the Rust workflows, green |
| Phase 2 plan | written (`phase2-plan.md`) |

Nothing here claims macOS or Windows support: only `ubuntu-24.04` has run these checks, and one
green host is one green host.
