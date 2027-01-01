# Phase 2.20 — the Blood pipeline on Linux, Windows and macOS

Phase 2.20 turns `.github/workflows/blood-ci.yml` into one matrix workflow that validates the Blood
workspace on three hosted runners. It changes CI and documentation only: no Blood source, no Rust file,
no feature.

**What this proves, and what it does not.** It proves that the Blood **compiler and the workspace's
tests** behave identically on `ubuntu-latest`, `windows-latest` and `macos-latest` — same toolchain, same
commands, same verdicts. It does **not** prove that a NEXUS desktop application runs on Windows or macOS:
there is no GUI, no packaging, no installer, no signing and no platform download engine, and this phase
adds none of them.

## 1. The matrix

| Runner | Platform | Release asset | Archive |
| --- | --- | --- | --- |
| `ubuntu-latest` | `linux` | `blood-0.0.30-linux-x86_64.tar.gz` | tar |
| `windows-latest` | `windows` | `blood-0.0.30-windows-x86_64.zip` | zip |
| `macos-latest` | `macos` | `blood-0.0.30-macos-arm64.tar.gz` | tar |

`fail-fast: false`, so one platform's failure never cancels another's run, and each job is named
`Blood foundation · <os>` so a red run names the platform in the checks list before any log is opened.

The toolchain is the same pinned version on every runner — `BLOOD_VERSION: "0.0.30"`, the version
`blood/workspace.blood` declares — and every runner verifies its archive against the release's own
`SHA256SUMS.txt` before the compiler is used.

## 2. What each platform runs

Every job, without exception:

1. checks out the repository;
2. installs and **verifies** the pinned compiler (`tar` + `sha256sum`/`shasum` on Linux and macOS, zip +
   `Get-FileHash` on Windows), and exports `BLOOD_STD_STORE` and the binary directory for later steps;
3. confirms the compiler (`command -v blood`, `blood --version`) and fails if it is not on `PATH`;
4. `blood load .`
5. `blood check`
6. `blood lint`
7. `blood test`
8. `blood run nexus.app.main`, then asserts `provider=none` and `nexus: stopped` in its output;
9. `blood run nexus.conformance.main` twice, `diff`ed for byte-identical output, then asserts the event
   counters and the completed fixture download;
10. `blood build nexus.app.main`.

A failing command is captured, annotated with its own diagnostics and tail, and counted; the job fails at
the end with the number of failed checks. Nothing is skipped, softened or made conditional per platform.

Each job also publishes three notice annotations — the compiler version it installed, the test verdict
line and the build's last lines — so a green run says *what* it ran, per platform, in a place that is
readable through the API even when the raw job log cannot be fetched. A red run annotates the failing
command's diagnostics, its tail, and (on the first failure) the CLI's own help output.

## 3. Platform-specific choices

| Concern | Decision |
| --- | --- |
| shell | `bash` everywhere for the checks — Git Bash ships on hosted Windows runners, so one script proves the same thing everywhere instead of three scripts that could drift. PowerShell (`pwsh`) is used only where Windows needs it: download, hash and `Expand-Archive`. |
| checksum tools | macOS has no `sha256sum`; the step uses `sha256sum` when present, `shasum -a 256` otherwise, and **fails** when neither exists rather than skipping verification. |
| paths | all workspace paths are relative (`blood`), so no separator handling is needed; `$RUNNER_TEMP` and `$HOME` are used for scratch space. |
| line endings | the repository is checked out by `actions/checkout` unchanged; the workspace's own sources are UTF-8 with LF, and the conformance comparison is of *program output* on the same platform, so a CRLF working tree cannot make a test pass that should fail. |
| caching | none. The compiler archive is the only large input and a stale cache entry could flatter a platform into passing with a toolchain the release manifest does not describe. |
| timeouts | 60 minutes per job: three 130–150 MB downloads are slower than the Linux-only pipeline was, and a hung download should fail rather than linger. |

## 4. Repository compatibility review

The `blood/` tree was checked for the failure modes a second and third operating system introduces:

| Check | Finding |
| --- | --- |
| hardcoded Linux paths | none in code. `"/tmp/nexus"` appears only as a *value* in test fixtures for `Destination.directory` — a string the request contract validates as text; nothing resolves or creates it. |
| Unix-only commands | none in Blood. The workspace declares no `.Fs`, `.Process` or `.Os` capability; `nexus.http`, `nexus.core` and `nexus.engine` hold no capability at all. |
| executable assumptions | none; no program shells out, and every entry point is a Blood program root. |
| case-sensitive file names | no two members differ only by case, and the workspace declares all seven members explicitly. |
| filesystem operations | none. The packages that hold `.Clock`, `.Env` and `.Stdio` use them for time, environment and console only. |
| environment variables | `NEXUS_*` are read through the `.Env` capability with documented defaults; CI sets none, so every platform takes the same defaults. |
| platform-dependent output | the conformance program prints counters and states, not paths, timings or locale-formatted numbers, so its output is comparable across runners. |

No repository code needed changing to make the matrix run.

## 5. Results

Run [`52911949653`](https://github.com/anilreddy/nexus-download-manager/actions/runs/52911949653) — the
matrix on the commit this phase merged — is green in all three jobs:

| Platform | Job | Verdict |
| --- | --- | --- |
| ubuntu-latest | [`163811263330`](https://github.com/anilreddy/nexus-download-manager/actions/runs/52911949653/job/163811263330) | success |
| windows-latest | [`163811263323`](https://github.com/anilreddy/nexus-download-manager/actions/runs/52911949653/job/163811263323) | success |
| macos-latest | [`163811262911`](https://github.com/anilreddy/nexus-download-manager/actions/runs/52911949653/job/163811262911) | success |

What the three jobs reported, read from their own annotations rather than from a local machine:

| Platform | Compiler | Standard library | Tests | Build artifact |
| --- | --- | --- | --- | --- |
| ubuntu-latest | `blood 0.0.28 (#de7e0ab5)` | store vintage `#b6a0044a` | `picked=377 executed=377 passed=377 failed=0` | `app` |
| windows-latest | `blood 0.0.28 (#905363dd)` | store vintage `#b6a0044a` | `picked=377 executed=377 passed=377 failed=0` | `app.exe` |
| macos-latest | `blood 0.0.28 (#43475fb3)` | store vintage `#b6a0044a` | `picked=377 executed=377 passed=377 failed=0` | `app` |

The three build stamps differ (`#de7e0ab5`, `#905363dd`, `#43475fb3`) because they are per-build
identifiers of the same `0.0.28` release compiled for three targets; the *store vintage* is identical
everywhere, which is what makes the precompiled standard library interchangeable across platforms.

The table above is the Phase 2.20 run, on the toolchain that phase pinned. The pin moved to `0.0.30`
in Phase 2.30 — see §4a.

## 4a. The 0.0.30 toolchain bump (Phase 2.30)

After Phase 2.30 landed, the pinned compiler moved from `0.0.28` to `0.0.30` in one change: the
`toolchain` field of `blood/workspace.blood`, and `BLOOD_VERSION` plus the three asset names in the
workflow. Nothing else in the workflow changed — same three runners, same commands, same annotations,
same checksum verification, and no `continue-on-error` anywhere.

| Fact | Value |
| --- | --- |
| Release | `v0.0.30`, published 2027-01-01, target `c28f09053cb2fdabfd3bd6ee6aa8222ad3614309` |
| Assets used | `blood-0.0.30-{linux-x86_64,macos-arm64}.tar.gz`, `blood-0.0.30-windows-x86_64.zip` (same names and shapes as 0.0.28; `SHA256SUMS.txt` is verified per runner as before) |
| `api-diff` | 0 removed, 0 changed, 0 added — no `std/` or `pkg/` signature change between 0.0.29 and 0.0.30 |
| Toolchain floor | `OLDEST_CHECKOUT_PIN` is `0.0.30`, which the bumped workspace pin satisfies |

What the release asked to watch for, and why it did not touch this workspace:

- **Ownership.** 0.0.30 rejects rebinding a lent local while an inline slot borrow derived from it is
  live, and rejects returning or storing a `view` formed from a lent local (`view_escapes`). The
  workspace already takes ownership where it keeps a value — Phase 2.30's `PipelineRun.begin` and
  `carried_failure` were written that way after the 0.0.28 run refused the borrowed forms — so no source
  changed.
- **`@sealed` and `impl` visibility (0.0.29).** The workspace declares no `@sealed` item and no `pub
  impl`, and no `layer` operation carries a visibility modifier, so the stricter rules are satisfied as
  written.
- **New lints (0.0.29).** `multi_namespace_file`, `mixed_namespace_dir` and `omitted_default_field` pass
  unchanged: every source file declares one namespace, every directory holds one namespace, and every
  struct literal that has a defaulted field states it.
- **AArch64 Clang floor (0.0.30).** Non-Windows AArch64 targets now need upstream Clang 18+ or Apple
  Clang 17+. `macos-latest` satisfies it; Linux runs x86_64, which keeps the Clang 16+ floor.

The bump's own run: [`53078928333`](https://github.com/anilreddy/nexus-download-manager/actions/runs/53078928333),
green on all three jobs, with each job reporting its own compiler banner and test verdict:

| Platform | Compiler | Standard library | Tests |
| --- | --- | --- | --- |
| ubuntu-latest | `blood 0.0.30 (#b47e811c)` | store vintage `#0a10e4f8` | `picked=582 executed=582 passed=582 failed=0 skipped=0 refused=0` |
| windows-latest | `blood 0.0.30 (#29ac5249)` | store vintage `#0a10e4f8` | `picked=582 executed=582 passed=582 failed=0 skipped=0 refused=0` |
| macos-latest | `blood 0.0.30 (#76630ce8)` | store vintage `#0a10e4f8` | `picked=582 executed=582 passed=582 failed=0 skipped=0 refused=0` |

`load`, `check`, `lint`, `test`, the bootstrap (`provider=none`, `nexus: stopped`), the two
byte-identical conformance runs and `build nexus.app.main` all passed on every runner, exactly as the
matrix did on 0.0.28. No source file, no test and no other workflow changed to obtain it.

## 5a. Platform-specific issues found and fixed

None were platform defects. The work the matrix forced was entirely in the workflow:

- **One pipeline, not three.** The checks run under `bash` on every runner (Git Bash on Windows), so the
  same script produces the same verdicts; PowerShell is confined to the three operations Windows needs it
  for (download, `Get-FileHash`, `Expand-Archive`).
- **Hash tool variance.** macOS has no `sha256sum`; the installer falls back to `shasum -a 256` and fails
  outright if neither exists, so verification cannot be silently skipped on any runner.
- **Executable resolution.** The Unix archives place `blood` inside the unpacked tree and the Windows zip
  places `blood.exe` there; both are located by search rather than by an assumed path, made executable
  where that applies, and exported through `GITHUB_PATH`/`$env:GITHUB_PATH` instead of a hardcoded
  directory. The standard library is located the same way and exported as `BLOOD_STD_STORE`.
- **Path separators.** Every workspace path in the workflow is relative (`blood`), and scratch space comes
  from `$RUNNER_TEMP`/`$HOME`, so no path is assembled by hand for any platform.
- **Build output naming.** The build step's own verdict shows `app` on Linux and macOS and `app.exe` on
  Windows — the matrix checks the toolchain's output naming on each platform instead of assuming it.
- **macOS arch.** `macos-latest` is arm64 and the release publishes `macos-arm64`; no Intel runner is
  used, because no `macos-x86_64` asset exists for `0.0.28`.

No Blood source file and no Rust file changed in this phase: the workspace touches no filesystem,
process or platform capability, so there was nothing platform-specific to repair.

## 6. Remaining limitations

- **Compiler and runtime.** Blood reports itself pre-alpha; the three platforms are validated for *this
  workspace's* commands (`load`, `check`, `lint`, `test`, `run`, `build`) and nothing wider. A compiler
  or runtime limitation found on Windows or macOS is documented here rather than worked around, because
  a workaround would weaken the validation this phase exists to provide.
- **Architecture.** `macos-latest` is arm64, which the release publishes as `macos-arm64`; no Intel macOS
  runner is in the matrix. Windows is x86_64 only, matching the published asset.
- **Not desktop support.** Passing on three runners says nothing about packaging, installers, signing,
  notarization, GUI toolkits, or a platform-specific transfer engine. Those remain out of scope, as does
  the Rust implementation, which this workflow never touches.
- **Platform-specific behaviour is not exercised.** The workspace performs no filesystem or network I/O,
  so Windows path semantics, macOS sandboxing and NTFS/macOS file-name rules are untested — there is
  nothing yet for them to affect.
