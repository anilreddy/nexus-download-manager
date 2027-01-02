# Phase 1 cross-platform report

Nothing in this table is a marketing claim. A host is **verified** only when a run of this tree on
that host has been recorded. One host is: **`ubuntu-24.04` x86-64**, through
`.github/workflows/blood-ci.yml`, which the validation report describes step by step. The
development container could not obtain the compiler at all, so everything else below describes what
the code depends on and what the Blood project itself states, not what has been observed.

## 1. Status per host

| Host | Status | Basis |
| --- | --- | --- |
| Linux x86-64 (glibc 2.27+) | **verified on `ubuntu-24.04`** | `load`, `check`, `lint`, `test` (101 tests), both programs run twice byte-identically, and `build` all pass on a GitHub-hosted runner (`phase1-validation.md` §2). Needs Clang 16+ at build time and a Haswell/Zen-or-newer CPU unless `BLOOD_CPU=generic` is set |
| Linux arm64 | **experimental — unverified** | a release exists; no run recorded |
| macOS 15+ (Apple Silicon) | **experimental — unverified** | the only macOS target Blood publishes; Intel macOS is not a Blood target, which matters because the Rust CI matrix still includes `macos-15-intel` |
| Windows 10/11 x86-64 | **experimental, and explicitly so in Blood's own README — unverified** | Blood calls Windows support experimental; Phase 1 adds nothing Windows-specific, but it also cannot claim Windows support |
| WebAssembly | **unsupported** | no release, no host services NEXUS needs |

## 2. What Phase 1 actually depends on

Phase 1 is deliberately the smallest possible host surface:

| Dependency | Used by | Portability consequence |
| --- | --- | --- |
| `std.sys.Clock` | log stamps, id stamps, shutdown deadlines | injectable (`Fixed`), so behaviour does not depend on host timing |
| `std.sys.Env` | `BLOODFLOW_*` configuration | variable names are ASCII and case-sensitive on Linux; Windows environment lookup is case-insensitive, which affects a *future* config file, not the current keys |
| `std.sys.Stdio` | diagnostics and the log sink | no terminal query, no TTY detection, no colour; a redirected stderr behaves identically |
| `std.sync.Mutex` | the fixture's task table | no threads are started in Phase 1, so this is contention-free by construction |
| `str` (UTF-8) rounding and `u64` arithmetic | identifiers, offsets, deadlines | no `usize`, no platform-sized integer anywhere in the models |

It uses **no** filesystem, no socket, no process, no signal handling, no thread, no dynamic
library and no FFI. That is why `bloodflow.core` and `bloodflow.engine` declare no capabilities at all.

## 3. Platform-specific rules already encoded

The models contain the cross-platform decisions that are cheap now and expensive later:

- **File-name safety** (`bloodflow.core.is_safe_filename`) rejects `/`, `\`, `:`, `*`, `?`, `"`, `<`,
  `>`, `|`, control bytes, leading/trailing space or dot, `.`/`..`, and the Windows device names
  (`CON`, `PRN`, `AUX`, `NUL`, `COM1`–`COM4`, `LPT1`–`LPT3`) including with an extension. A name
  that is valid here cannot become a different path on another platform.
- **Path-length limits are not encoded yet.** `MAX_FILENAME_BYTES` is 255; the Windows extended
  path limit and macOS's normalisation of `é` are open items for the storage/platform phase.
- **Identifiers are canonical lowercase text** (`8-4-4-4-12`), so a task identifier crosses a
  process, a database row and a log line identically on every platform.

## 4. Workarounds and known gaps

| Gap | Workaround | Owner |
| --- | --- | --- |
| Blood publishes no Intel-macOS build | keep GPUI/Rust for the desktop product; Blood runs on Apple Silicon only | `phase1-desktop-ui-feasibility.md` |
| Windows is experimental in Blood | do not claim Windows support until a runner passes `blood test` on `windows-latest` | CI (not added) |
| Older CPUs fault without `BLOOD_CPU=generic` | set it in CI when targeting pre-Haswell hardware | CI workflow |
| No file-system or socket capability is exercised in Phase 1 | nothing to work around yet — Phase 2 must prove both on every host | Phase 2 |
| `std.sys.Env` case sensitivity differs on Windows | current keys are ASCII and distinct; a future case-insensitive config source must normalise | Phase 2/3 |

## 5. What would move a host to "verified"

A recorded green run of, on that host: `blood check`, `blood lint`, `blood test`,
`blood run bloodflow.conformance.main` (byte-identical stderr across two runs), `blood build bloodflow.app.main`.
`.github/workflows/blood-ci.yml` runs exactly that on `ubuntu-24.04`, and it passes there. macOS
and Windows jobs are deliberately **not** added in this phase: an allow-failure job that nobody
reads is worse than an honest "unverified", and Blood's own project status does not support the
claim yet.
