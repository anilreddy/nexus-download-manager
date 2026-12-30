# Migration risk register

Likelihood and impact are qualitative Phase 0 assessments, not calculated probabilities. Rust remains the default mitigation for every Blood-specific risk.

| ID | Risk | Likelihood | Impact | Mitigation / gate | Stop or escalation trigger |
|---|---|---:|---:|---|---|
| R1 | Blood's pre-alpha ownership checker accepts unsafe programs | High (officially documented gaps) | Critical: memory corruption/data loss | Limit Phase 1 to disposable fixtures; sanitizer/fuzz/model tests; never make Blood the sole user-data path | Reproducible unsafe behavior in valid prototype code or inability to contain a provider fault |
| R2 | Blood TLS/crypto is used despite being officially unaudited and prohibited for production | High if migration scope is not constrained | Critical: credential/data compromise | Keep reqwest/rustls as production HTTPS; advertise `production_tls = false`; local plaintext fixtures only | Any proposal to enable Blood HTTPS before official guidance and an independent security review change |
| R3 | Toolchain cannot be installed, pinned or reproduced | Medium | High: unbuildable contributor/CI path | Verify official checksums; pin exact compiler; isolated non-blocking CI before source is added | Binary cannot be checksum-verified or two clean runners produce incompatible output |
| R4 | Windows/macOS target asymmetry breaks packaging | High | High: one supported desktop platform loses downloads | Keep Blood out of release packages; prove shared-library loading per target; make a specific macOS Intel/arm64 decision | Any installer/release change is required before the fixture shows value |
| R5 | A premature ABI freezes unstable language/runtime details | Medium | High: compatibility and crash burden | Start with a pure-function version/capability ABI; opaque handles and fixed-width values only; version contract independently | URLs, paths, callbacks, database handles or long-lived workers enter the first ABI |
| R6 | Duplicate writers result from automatic Rust fallback after a Blood task starts | Medium | Critical: corrupt output | Select provider before create; no mid-task fallback; quarantine failed provider; require no-writer shutdown proof | Host cannot prove the experimental provider stopped writing |
| R7 | Split persistence between Blood and Rust creates inconsistent SQLite/file state | High if Blood writes the DB | Critical: unrecoverable tasks or schema drift | SQLite remains Rust-owned; no durable Blood recovery until a host persistence port and crash tests exist | Prototype needs direct SQLite access to make progress |
| R8 | Event loss is mistaken for state loss or completion | Existing behavior makes this plausible | Medium | Revisioned authoritative polling; events are hints; gap detection refreshes snapshots | A command or completion depends solely on one event delivery |
| R9 | Pause/cancel acknowledgement precedes durable checkpoint/worker stop | Medium | High: corrupt resume or writes after UI acknowledgement | Contract distinguishes accepted/transitional/durable outcomes; deterministic interruption tests | Provider cannot bound pause or prove all writers stopped at acknowledgement |
| R10 | Performance comparisons are misleading | High with loopback/single samples | Medium: poor architecture decision | Same runner/build/fixture, raw samples, CPU/RSS/I/O/integrity, warm-up and repeated medians | Claims use debug-vs-release, different hardware, cached vs uncached data, or one sample |
| R11 | Segmented transfer improves throughput while exceeding memory/disk/network limits | Medium | High for constrained systems | Aggregate per-task limits, worker ceilings, 1 GiB bounded-RSS fixture and device counters | Per-segment limits multiply the configured task allowance |
| R12 | Untrusted resume envelope or cross-language lengths cause memory/path violations | Medium | Critical | Bound all messages, validate versions/ranges/enums, app-authorized destinations only, corrupt corpus tests | Unknown versions are accepted or arithmetic/path validation cannot fail closed |
| R13 | Blood package/capability declarations are treated as a security sandbox | Medium | High | Grant least capability but retain OS/process trust boundaries; no secrets in prototype | Prototype requires broad process/network/env capabilities without a reviewed need |
| R14 | Source/API churn creates a permanent maintenance fork | High before Blood 1.0 | Medium/High | Pin releases; isolate code; avoid copying standard packages; small compatibility surface | Upgrade requires widespread app/DB/release changes |
| R15 | Rust behavior regresses while adding abstraction | Medium | High: current users lose working downloads | Adapter first, common conformance suite, exact current CI matrix, default provider unchanged | Existing Rust lifecycle, files, schema or release artifact changes without parity evidence |
| R16 | Current HTTP task handles remain after persistent task deletion | Existing implementation gap | Medium: stale operations/memory retention | Track separately in Rust lifecycle work; ensure future contract has explicit task disposal/removal | Deleted task can still run/write or ID reuse conflicts with retained handle |
| R17 | Current torrent seeding settings imply enforcement that does not exist | Existing implementation gap | Medium: user expectation/resource control | Keep torrent Rust-only; clarify/implement policy before any provider migration | Migration scope assumes seeding ratio/time statistics are reliable |
| R18 | Recovery/UI wording is interpreted as automatic resume | Existing configuration ambiguity | Medium | Keep interrupted tasks paused; document that `resume_on_startup` currently gates a warning, not transfer restart | New provider starts recovered work without queue/user authorization |
| R19 | Diagnostics expose URLs, paths, tokens or native provider details | Medium at a new ABI | High | Reuse redaction policy; stable sanitized errors; bounded diagnostics; no raw auth/header fields | Provider messages bypass redaction or include unrestricted local paths |
| R20 | Blood traps leak resources or leave runtime state unsafe | Medium; official FFI docs note trap caveats | High | Convert to `provider_fault`, quarantine instance, avoid repeated in-process recovery assumptions | Trap tests show live writers, unreclaimed large allocations, or inconsistent subsequent calls |

## Current non-Blood gaps to avoid conflating with migration

These issues were observed in the Rust product and should be scheduled independently unless a contract adapter directly touches them:

- `resume_on_startup` does not auto-resume work and the HTTP config field is unused by the engine.
- HTTP task handles have no observed removal path after persistent deletion.
- Torrent seeding ratio/duration and seeding-time reporting are not implemented.
- Some engine/event/shutdown errors are logged or flattened instead of returned as structured user-visible outcomes.
- Browser extension requests do not forward captured request headers, so authenticated/cookie download interception is incomplete.
- Existing benchmark coverage does not measure CPU, peak RSS, independent disk throughput, true large files, or controlled BitTorrent performance.

Fixing these may improve the Rust baseline, but none is evidence that Blood should replace Rust.

## Risk review cadence

Review this register at each gate and whenever the pinned Blood release changes. A lower likelihood does not remove a mitigation until executable cross-platform evidence exists. A new official Blood security warning immediately blocks promotion even if throughput or conformance results are positive.
