# BloodFlow Blood foundation (migration Phase 1)

This directory is the Blood-native foundation for BloodFlow Download Manager. It is a separate
workspace from the Rust workspace at the repository root: nothing here is compiled into the
shipping beta, and nothing under `crates/` has been removed, edited for Blood's benefit, or given
a new dependency.

Phase 1 answers one question honestly: **what can be built, and proven, in Blood today?** It
builds the parts that a download manager's foundation needs and that a compiler can settle —
models, identifiers, validation, the engine contract, the event bus, shutdown coordination, the
log sink, configuration and the application lifecycle — and it deliberately does **not** build the
parts that need production networking, persistence or a window, because the platform underneath
them has not been validated for production use yet.

## Packages

| Package | Responsibility | Capabilities | Depends on |
| --- | --- | --- | --- |
| `nexus.core` | identifiers, protocol/state enums, the download state model and progress measurement, structured errors, redaction, the create request and its validation, status/statistics snapshots, capabilities, configuration | none | — |
| `nexus.engine` | the `DownloadEngine` service contract, command answers, shutdown reports, and two providers: the deterministic `Memory` fixture and the `Absent` default | none | `nexus.core` |
| `nexus.runtime` | the event vocabulary, the bounded lossy event bus, shutdown coordination, the `std.Log` sink | `.Clock`, `.Stdio` | `nexus.core` |
| `nexus.http` | the HTTP(S) request contract, the download metadata model, the in-memory download collection, its deterministic queue ordering, its priority levels, its priority-ordered view, its cancellation transition, its failure context, its retry policy, its integrity metadata, its read-only snapshots, its domain events, its typed commands, their result contract and in-memory handlers for six of them, its central domain invariant check, their validation and the provider capability declaration (Phases 2.1 and 2.4–2.19: no transport) | none | `nexus.core` |
| `nexus.transport` | the HTTP transport contract: methods, headers, status codes, the request and response types, the transport answer, the `HttpTransport` service with its `Absent` default, its deterministic in-memory `Mock` for tests, the `ResponseCheck` compatibility rules, the `HttpFetch` engine run and the in-memory response-body chunk model with its `BodySink` contract (Phases 2.23–2.27: contract, fixture, response validation, orchestration and body chunks, no socket, no TLS, no client, no file) | none | `nexus.core`, `nexus.http` |
| `nexus.storage` | the download-storage contract: the destination target with its overwrite policy, the storage lifecycle and its reference transitions, the typed storage result and the `StorageSink` port with its `Absent` default, plus a deterministic in-memory backend with its `StorageControl` test API (Phases 2.28–2.29: contract and in-memory backend, no file, no directory, no platform code) | none | `nexus.core`, `nexus.http`, `nexus.transport` |
| `nexus.pipeline` | the simulated download pipeline: a validated record, one `HttpFetch` engine run over the injected `HttpTransport`, a response-body chunk sequence, and the injected `StorageSink`, joined in one deterministic order and answered with a typed `PipelineResult` (Phase 2.30: mock transport and in-memory storage only, no socket, no TLS, no file) | none | `nexus.core`, `nexus.http`, `nexus.transport`, `nexus.storage` |
| `nexus.session` | the application session, `NEXUS_*` environment configuration, shared exit codes and diagnostics, and the deterministic walkthrough | `.Clock`, `.Env`, `.Stdio` | `nexus.core`, `nexus.engine`, `nexus.runtime` |
| `nexus.app` | the foundation bootstrap program — a program root | `.Clock`, `.Env`, `.Stdio` | `nexus.core`, `nexus.session`, `nexus.runtime` |
| `nexus.conformance` | the deterministic end-to-end program over the fixture provider — the second program root | `.Clock`, `.Env`, `.Stdio` | `nexus.core`, `nexus.engine`, `nexus.runtime`, `nexus.session` |

Ten packages, and two of them are program roots: a workspace lets only a member with no
incoming `deps` edge wire host layers, so the bootstrap and the conformance program are separate
packages over the shared `nexus.session` library. `nexus.http`, `nexus.transport`, `nexus.storage` and `nexus.pipeline`
have no incoming edge either, but none of them declares a capability or an `entry`: they are contracts,
not programs. `blood/docs/phase1-storage-compatibility.md` and
`blood/docs/phase1-desktop-ui-feasibility.md` explain why `platform`, `ui`, `integration` and
`benchmarks` are not members yet, and what a future database layer must satisfy: Phase 1 cannot populate
them without dead code, and an empty package is a promise the repository cannot keep. Each one lands in
the phase that gives it a validated host capability.

## Commands

```sh
blood check          # type-check every member
blood lint           # lint every member
blood test           # run every *_tests.blood suite
blood run nexus.app.main          # foundation bootstrap: config → log sink → start → stop
blood run nexus.conformance.main  # the same lifecycle over the deterministic fixture
blood build nexus.app.main        # link the bootstrap program
```

`nexus.app.main` reports `provider=none`: Phase 1 ships no transfer provider, and saying so is
part of the deliverable. `nexus.conformance` runs the whole provider path — create,
start, progress, complete, shutdown — against `DownloadEngine.Memory`, which transfers nothing but
obeys every contract rule. Neither program touches the network, the filesystem beyond standard
error, or a database.

## Status

| Question | Answer |
| --- | --- |
| Does the code exist and is it complete? | Yes — ten members, two program roots, 44 test suites (one per file that declares tests) |
| Was it compiled and tested? | **Yes, on GitHub-hosted `ubuntu-latest`, `windows-latest` and `macos-latest` runners.** `load`, `check`, `lint`, `test` (582 tests; 23 of them the simulated download pipeline from Phase 2.30, 18 the in-memory storage backend from Phase 2.29, 24 the download-storage contract from Phase 2.28, 20 the response-body chunk model from Phase 2.27, 15 the engine run from Phase 2.26, 18 response validation from Phase 2.25, 14 the mock transport from Phase 2.24, 28 the transport contract from Phase 2.23, 14 end-to-end integration scenarios from Phase 2.22, 31 from Phase 2.21, 23 from Phase 2.19, 16 from Phase 2.18, 23 from Phase 2.17, 11 from Phase 2.16, 15 from Phase 2.15, 12 from Phase 2.14, 12 from Phase 2.13, 14 from Phase 2.12, 15 from Phase 2.11, 14 from Phase 2.10, 12 from Phase 2.9, 11 from Phase 2.8, 11 from Phase 2.7, 13 from Phase 2.6, 12 from Phase 2.5, 13 from Phase 2.4, 11 from Phase 2.3, 13 from Phase 2.2 and 25 from Phase 2.1), both programs twice byte-identically, and `build` all pass. The development container itself could not download the toolchain; `blood/docs/phase1-validation.md` records that, the three blocked paths and every step of the recorded run |
| Was the syntax checked against the real compiler's sources? | Yes — every construct was read from the `v0.0.28` tag, and `blood/docs/phase1-validation.md` lists what is settled by that reading and what still needs a compiler |
| Does it run in CI? | Yes — on **Linux, Windows and macOS**. `.github/workflows/blood-ci.yml` is one matrix workflow: each runner installs the pinned toolchain (**Blood `0.0.30`** since Phase 2.30; `0.0.28` before it), verifies it against the release's `SHA256SUMS.txt`, and runs `load`/`check`/`lint`/`test`/`run`/`build`; it fails loudly when the toolchain is missing instead of skipping, and a failing command annotates the head and tail of its own log. [`phase2-ci.md`](phase2-ci.md) §4a records the 0.0.30 bump and its green run on all three runners |
| Does it change the product? | No. Rust remains the only provider, the database is untouched, and no Rust dependency was added |

## Documents

- [`phase1-validation.md`](phase1-validation.md) — toolchain, what was verified, what was not, and
  how to reproduce each check.
- [`phase1-runtime-assessment.md`](phase1-runtime-assessment.md) — async, structured concurrency,
  task lifecycle, cancellation, ownership, thread safety, event delivery and shutdown, with the
  limits Phase 1 actually has.
- [`phase1-cross-platform.md`](phase1-cross-platform.md) — verified, experimental, unsupported and
  workaround status per host, with no unvalidated support claim.
- [`phase1-storage-compatibility.md`](phase1-storage-compatibility.md) — the SQLite schema and the
  no-destructive-migration rule.
- [`phase1-desktop-ui-feasibility.md`](phase1-desktop-ui-feasibility.md) — whether a native BloodFlow
  window can be Blood, what blocks it, and why GPUI stays for now.
- [`rust-migration-register.md`](rust-migration-register.md) — the per-component register:
  current implementation, intended Blood replacement, required capabilities, dependencies,
  acceptance criteria, status and retirement conditions.
- [`phase2-plan.md`](phase2-plan.md) — the production Blood HTTP/HTTPS engine.
- [`phase2-http-foundation.md`](phase2-http-foundation.md) — Phase 2.1: the request contract and
  the provider declaration, with no transport.
- [`phase2-download-state.md`](phase2-download-state.md) — Phase 2.2: the download lifecycle, its
  eleven transitions and the refusals, with no execution.
- [`phase2-progress-model.md`](phase2-progress-model.md) — Phase 2.3: the progress measurement, its
  exact integer permille and the rules it refuses, with no I/O and no timing.
- [`phase2-metadata-model.md`](phase2-metadata-model.md) — Phase 2.4: the download metadata, its
  borrowed request rules and the name precedence, with no network, file or clock.
- [`phase2-collection-model.md`](phase2-collection-model.md) — Phase 2.5: the in-memory download
  collection, its value semantics and its refusals, with no scheduling, execution or persistence.
- [`phase2-queue-ordering.md`](phase2-queue-ordering.md) — Phase 2.6: zero-based queue positions,
  append and move, and the invariants they keep, with no scheduler and no priority.
- [`phase2-priority-model.md`](phase2-priority-model.md) — Phase 2.7: three priority levels, the
  default, and the fields an update must not disturb, with no sorting and no scheduling.
- [`phase2-priority-ordering.md`](phase2-priority-ordering.md) — Phase 2.8: the explicit
  `High`/`Normal`/`Low` view, why it is stable by construction, and what it leaves untouched.
- [`phase2-cancellation-model.md`](phase2-cancellation-model.md) — Phase 2.9: cancellation as a
  state transition, the terminal refusals, and the deterministic answer to cancelling twice.
- [`phase2-failure-model.md`](phase2-failure-model.md) — Phase 2.10: the seven failure categories,
  their stable codes, and the rule that a failed record is the only record with a reason.
- [`phase2-retry-policy.md`](phase2-retry-policy.md) — Phase 2.11: the attempt budget, the nine
  decision reason codes, and the fact that a decision executes nothing.
- [`phase2-integrity-model.md`](phase2-integrity-model.md) — Phase 2.12: expected and calculated
  checksums as opaque text, the statuses they imply, and the rule that a status may not be claimed.
- [`phase2-snapshot.md`](phase2-snapshot.md) — Phase 2.13: the frozen view, why an invalid record
  gets none, and exactly what value semantics do and do not promise.
- [`phase2-event-model.md`](phase2-event-model.md) — Phase 2.14: the seven event variants, the rules
  they borrow rather than restate, and the fact that nothing publishes them.
- [`phase2-command-model.md`](phase2-command-model.md) — Phase 2.15: the eight commands, the rules
  they borrow, and the fact that validation executes nothing.
- [`phase2-command-result.md`](phase2-command-result.md) — Phase 2.16: the seven outcomes, their
  codes, and the two agreements a result must keep.
- [`phase2-invariants.md`](phase2-invariants.md) — Phase 2.17: the one domain check, the rule it
  owns, the rules it borrows, and the invariants the model cannot yet state.
- [`phase2-handler.md`](phase2-handler.md) — Phase 2.18: the three handled commands, the order of
  validation and application, and why a refusal has nothing to roll back.
- [`phase2-lifecycle.md`](phase2-lifecycle.md) — Phase 2.19: pause, resume and cancel as state
  changes, the transitions the table allows, and the fact that no transfer is touched.
- [`phase2-ci.md`](phase2-ci.md) — Phase 2.20: the three-runner matrix, the platform-specific
  choices, and the difference between compiler compatibility and desktop support.
- [`phase2-queue-retry.md`](phase2-queue-retry.md) — Phase 2.21: queue moves as reordering only, and
  retry requests as counted acknowledgements that change no state, because `failed` is terminal.
- [`phase2-integration.md`](phase2-integration.md) — Phase 2.22: fourteen end-to-end domain scenarios,
  the groups they are organised into, and the scenarios the domain cannot support yet.
- [`phase2-transport.md`](phase2-transport.md) — Phase 2.23: the transport contract — its types, the
  one operation, the borrowed URI rule, the validation table, and the capabilities no build has.
- [`phase2-mock-transport.md`](phase2-mock-transport.md) — Phase 2.24: the deterministic in-memory
  transport — its API, the request match key, the answer order, isolation, and its limits.
- [`phase2-response-validation.md`](phase2-response-validation.md) — Phase 2.25: response validation —
  the status policy, the content-length compatibility rules, the filename boundary, and the bridge to
  progress and metadata.
- [`phase2-fetch.md`](phase2-fetch.md) — Phase 2.26: the engine run — its flow, its configuration, its
  five outcomes, transport injection, error propagation and the limits of an "accepted" answer.
- [`phase2-body-stream.md`](phase2-body-stream.md) — Phase 2.27: the response body as a chunk sequence —
  the byte representation, the ordering and length rules, explicit completion, and the two sinks.
- [`phase2-storage-contract.md`](phase2-storage-contract.md) — Phase 2.28: the download-storage contract —
  the destination and its validation, the lifecycle and its reference transitions, the failure
  vocabulary, the cross-platform rules, and the port a future writer fills.
- [`phase2-memory-storage.md`](phase2-memory-storage.md) — Phase 2.29: the in-memory backend — its test
  API, the lifecycle it inherits unchanged, byte accounting, overwrite policy, and what memory cannot be.
- [`phase2-pipeline.md`](phase2-pipeline.md) — Phase 2.30: the simulated download pipeline — its flow, its
  eleven categories, the failure handling, the finalize/abort guarantees, its 23 tests and its limits.
- [`blood-capability-audit.md`](blood-capability-audit.md) — Phase 2.31: what Blood 0.0.30 can actually
  do — ten proofs of sockets, DNS, chunked reads, files, paths, threads and deadlines, green on all three
  platforms; the HTTP/TLS capability that stays partial, the blockers for real HTTPS, and the sequence
  the next phase may build on.
- [`phase2-tcp-networking.md`](phase2-tcp-networking.md) — Phase 2.32: the first real networking — a
  linear TCP connection, its validated destination, its failure vocabulary and its 23 tests, green on
  Linux, Windows and macOS, with no HTTP, no TLS and no simulated socket.
- [`phase2-tls-foundation.md`](phase2-tls-foundation.md) — Phase 2.33: TLS and HTTPS measured, five
  probes on three runners, and the finding that 0.0.30 cannot supply a TLS implementation this project
  may safely integrate — the dependency model admits only workspace members, the pure-Blood stack
  carries 21 known certificate-path false accepts, and the AWS-LC backend needs unsandboxed native code
  and third-party prebuilt binaries; no TLS shipped, no placeholder, and the next step named.
- [`phase2-http-streaming.md`](phase2-http-streaming.md) — Phase 2.34: a real HTTP/1.1 response over
  real sockets — the head parser and its refusal table, the four framings, a bounded nine-phase body
  machine for fixed-length, chunked and close-delimited bodies, the `BodySink` consumer interface, the
  fourteen structured errors, 39 tests (16 over loopback TCP) green on Linux, Windows and macOS, and an
  explicit list of what this is not: no TLS, no HTTP/2, no keep-alive, no deadlines, no files.
- [`phase2-filesystem-storage.md`](phase2-filesystem-storage.md) — Phase 2.35: real files on real
  filesystems — the path rule that keeps a remote name a leaf, the sibling staging file published by
  one rename, the six-state lifecycle, twenty structured failures mapped onto the storage contract's
  own outcomes, the file as the counter of record, and 52 tests (48 of them against the host's
  filesystem) green on Linux, Windows and macOS, plus an explicit list of what is still unsupported:
  no resume, no ranges, no free-space precheck, no directory sync, no cross-process lock.
- [`phase2-http-download.md`](phase2-http-download.md) — Phase 2.36: the first real end-to-end
  download — a URL and a destination in, a validated and published file out, through a real TCP
  connection, the 2.34 response stream and the 2.35 disk backend; the twelve-step pipeline, the status
  and redirect rules, progress counted in stored bytes, fourteen outcomes, twenty-six tests (fourteen
  of them against a loopback server) green on Linux, Windows and macOS, and an explicit list of what it
  does not prove: no TLS, no redirect following, no resume, no ranges, no remote host measured.
- [`phase2-range-resume.md`](phase2-range-resume.md) — Phase 2.38: HTTP range requests and interrupted
  download recovery — `Accept-Ranges`, `Range: bytes=`, `Content-Range` parsed and validated against
  the offset that was asked for, `If-Range` guarded by a strong entity tag or a modification date, a
  strict recovery record written beside the partial file, and the eight-step decision that either
  continues at the right offset or refuses with a reason; a real loopback interruption, a real `206`
  continuation, byte-for-byte verification of the published file, and the list of what it still does
  not prove: no concurrent or segmented download, no checksum that was not computed, no retry.
- [`blood-beta-readiness.md`](blood-beta-readiness.md) — Phase 2.40: the beta assessment — the
  implementation audit of Phases 2.1–2.39, the seventeen lifecycle steps with the evidence behind
  each, the functional matrix (including the cases that are refused by design), the reliability and
  security audit, the honest absence of performance numbers, the three-platform validation, and the
  decision: **not ready**, with the seven things beta requires.
- [`blood-supported-features.md`](blood-supported-features.md) — what works, what is partial, what is
  unsupported, in the present tense rather than phase by phase.
- [`blood-known-limitations.md`](blood-known-limitations.md) — the limitations grouped by their
  reason: the 0.0.30 ecosystem, the deliberate scope of the download member, the unwired queue, the
  refusals, the platform differences and the limits of this phase's evidence.
- [`phase2-desktop-ui.md`](phase2-desktop-ui.md) — Phase 2.41: the desktop UI foundation, and the
  window that is not there — the capability audit asked of the pinned toolchain in CI (a `ui` package
  exists, `[ffi]`, and this workspace cannot adopt it), the four options weighed, the design system and
  interface state model built instead (`nexus.ui`, 79 tests, no capability, no renderer), and the
  honest absence of screenshots.
- [`phase2-desktop-integration.md`](phase2-desktop-integration.md) — Phase 2.42: the application layer
  without the window — the queue over the real engine, settings persisted and validated, shortcuts,
  interactions and notice policy, the https-at-the-door defect the tests found, and the parts no
  renderer exists to exercise.

- [`phase2-loopback-verification.md`](phase2-loopback-verification.md) — Phase 2.42b/d: the queue proven
  end to end over a real socket and a real file — thirteen loopback tests through `add`/`start`/
  `complete`/`start_resumed`/`cancel`, the three defects they found (concurrency not enforced, a staging
  name that deleted nothing, a resumable engine the queue never called), and the five things they cannot
  prove (mid-transfer cancel, live progress, two simultaneous transfers, TLS, a twice-interrupted row).
- [`phase2-desktop-window-architecture.md`](phase2-desktop-window-architecture.md) — Phase 2.42c: the
  minimum architecture for a native window, event loop and renderer on the three platforms, written
  against the capabilities Blood `0.0.30` was verified to have — and an explicit statement that none of
  it is implemented.
- [`phase2-native-desktop-foundation.md`](phase2-native-desktop-foundation.md) — Phase 2.45: the
  native desktop foundation — the window as a seven-stage state machine, the frame pump with its event
  and in-flight budgets, input intents with the focus gate, logical-to-physical display scaling and a
  draw list bounded by the window rather than the work; 47 tests and a program root (`nexus.windowhost`)
  executed on all three runners with its trace asserted; the per-platform adapter contract specified
  and **not** written, and the sentence this phase may not say: that a window was opened.

- [`phase2-rendering-foundation.md`](phase2-rendering-foundation.md) — Phase 2.46: the renderer — the
  capability answer (the standard library has no drawing surface, no image codec and no font), the paint
  list and its five commands, the four glass layers with their alpha and fallback order, the eleven
  components of the window, a CPU reference backend that evaluates a paint list into pixels with integer
  source-over and 4×4 coverage, a PNG encoder written against `std.bytes`, and `nexus.plates`, which
  renders the design's own screens into seven deterministic frames published from CI — with the three
  things the backend does not do stated on every frame it writes: no blur, no shadow, no glyphs.
- [`bloodflow-release-plan.md`](bloodflow-release-plan.md) — Phase 2.45: the first official release —
  the semver line BloodFlow starts on and why it is not NEXUS's `0.6.0`, the platform artifact matrix,
  the eight gates with their states (a native window and TLS are closed, the packaging pipeline does
  not exist), and the release procedure that refuses to create a release until a job has closed a gate.
- [`phase2-branding-bloodflow.md`](phase2-branding-bloodflow.md) — Phase 2.44: the branding migration
  — NEXUS Download Manager becomes BloodFlow Download Manager, powered by Blood: the identity module
  and its five tests, the mark and the seven-entry icon regenerated from geometry with no image
  library, the Blood palette ported to the Rust interface and the one contrast assertion that changed
  shape (accent is a fill, its label keeps 4.5:1), the identifiers the rename refuses to touch, the
  package-naming decision and the three-step recipe for it, and every remaining `NEXUS` in the tree.
- [`phase2-theme-blood-palette.md`](phase2-theme-blood-palette.md) — Phase 2.43: the Blood palette —
  the language's red as the one accent, the four brief tokens that were refined because they measured
  below 4.5:1, the contrast floors CI now enforces in integers, the two named motions, and
  [`bloodflow-theme-preview.html`](bloodflow-theme-preview.html), a colour sheet generated from the source and
  labelled as not a screenshot.

## Invariants this phase keeps

1. **No Rust was removed** and no Rust dependency was added.
2. **No database change.** Phase 1 opens no database and contains no migration.
3. **Events are advisory.** A snapshot is the only authoritative task state; the bus may coalesce
   or drop, and it counts what it drops.
4. **No simulated async.** There is no blocking call dressed up as a task, no fake progress and no
   fabricated statistics; `nexus.engine.Memory` is labelled a fixture in its own documentation.
5. **No invented platform support.** A host is listed as experimental until a run on that host is
   recorded. Today exactly one is verified: `ubuntu-24.04`.
