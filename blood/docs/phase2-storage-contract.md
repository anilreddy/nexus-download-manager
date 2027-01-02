# Phase 2.28 — cross-platform download storage contract

Phase 2.28 declares where a finished download *would* be written, what a storage failure *means*, and
when each storage operation *is allowed* — and nothing else. There is no file, no directory, no temporary
file, no rename, no buffer and no platform code: the phase adds one contract package and its tests.

The point of a contract with no implementation is that the three platforms get one rulebook before any of
them gets code. A writer for Linux, macOS and Windows arrives in a later phase and has to satisfy this,
instead of each implementation inventing its own lifecycle and its own failure vocabulary.

## 1. Files changed

| File | Change |
| --- | --- |
| `blood/bloodflow/storage/package.blood` | **new member** `bloodflow.storage`, `caps: []`, `test_caps: []`, deps `bloodflow.core` + `bloodflow.http` + `bloodflow.transport` |
| `blood/bloodflow/storage/src/storage.blood` | new: `StorageTarget`, `OverwritePolicy`, `StorageState`, `StorageOutcome`, `StorageResult`, `StorageSession` with its reference transitions, `StorageSink` + `StorageSink.Absent` |
| `blood/bloodflow/storage/src/storage_tests.blood` | new: 24 tests |
| `blood/bloodflow/http/src/request.blood` | `Destination.issues` extracted from `HttpRequest.issues` so the destination rule has one home — **same rules, same messages, same order; no behaviour change** |
| `blood/workspace.blood` | ninth member registered, member list documented |

No workflow was added or edited. The transport contract, the chunk model, the engine, the domain and every
earlier suite keep their behaviour — the one domain change is a pure extraction, and its tests still pass
unchanged.

## 2. Storage interface and lifecycle types

```blood
@derive(std.Eq, Show)
pub struct StorageTarget {
    pub destination: bloodflow.http.Destination,   // Phase 2.4's type, unchanged
    pub filename: str,                         // the plain name, resolved by Phase 2.4
    pub policy: OverwritePolicy,               // Refuse | Replace
}

@derive(std.Eq, Copy, Show)
pub enum StorageState { NotOpened, Opened, Writing, Finalized, Aborted, Failed }

pub service StorageSink default StorageSink.Absent {
    fn open(session: StorageSession) -> StorageResult
    fn write(session: StorageSession, chunk: bloodflow.transport.BodyChunk) -> StorageResult
    fn finalize(session: StorageSession) -> StorageResult
    fn abort(session: StorageSession) -> StorageResult
}
```

`StorageResult` is Phase 2.16's shape again: `outcome` and the `code` it reports, a `message` that is the
error's message, the session **after** the attempt — unchanged whenever the attempt was refused — and the
`error` exactly when something was refused. `StorageResult.issues`/`validate` hold it to that pairing, and
one rule is specific to this phase: a succeeded result may never carry a `Failed` session.

| Category | Meaning |
| --- | --- |
| `succeeded` | the operation was performed |
| `invalid_destination` | the destination cannot be stored at |
| `permission_denied` | the platform refused permission |
| `insufficient_space` | there is no room for the bytes |
| `write_failed` | writing the bytes failed |
| `finalize_failed` | finishing the file failed |
| `refused` | nothing was attempted: the lifecycle forbids it, or this build has no storage |

Seven categories where the requirement named six: the extra `refused` is what the *contract itself*
answers when an operation is not allowed, so a lifecycle refusal can never be dressed up as a provider
failure. Which refusal it was is the carried error's own code — `invalid_state` for the session,
`provider_unavailable` for a build with no storage, `invalid_argument` for a chunk the byte model refuses.

## 3. Lifecycle rules (the reference transitions)

```
NotOpened --open--> Opened --write--> Writing --finalize--> Finalized
     |                |                 |
     +----------------+-----------------+--abort--> Aborted
     any state ----- fail(error) ------> Failed
```

| Operation | Allowed from | Refused from | Refusal |
| --- | --- | --- | --- |
| `open` | `NotOpened` | everything else | `refused`, `invalid_state` |
| `write` | `Opened`, `Writing` | `NotOpened`, `Finalized`, `Aborted`, `Failed` | `refused`, `invalid_state` |
| `finalize` | `Writing` (and `Finalized`, idempotently) | `NotOpened`, `Opened`, `Aborted`, `Failed` | `refused`, `invalid_state` |
| `abort` | `NotOpened`, `Opened`, `Writing` (and `Aborted`, idempotently) | `Finalized`, `Failed` | `refused`, `invalid_state` |

- a refused attempt returns the session **it was given**: no state, name or target moves;
- `Finalized`, `Aborted` and `Failed` are terminal, and `write` accepts nothing in any of them;
- finalizing twice answers **exactly** what the first call answered (one test asserts the whole result is
  equal), and aborting twice does the same;
- `finalize` from `Opened` is refused because a destination that accepted no bytes has nothing to finish;
- `abort` after `finalize` is refused because a finished download is not abandoned;
- `StorageSession.fail(outcome, error)` is the only way into `Failed`, it carries the provider's error
  unchanged, and it refuses a `Succeeded` outcome with `invalid_argument` — a failure path that can report
  success is how a caller ends up believing a file exists.

## 4. Destination validation rules

`StorageTarget.issues`, in stable order:

1. `bloodflow.http.Destination.issues` — the request contract's own rule: an empty directory, then a stated
   request file name that is not a plain name. Phase 2.28 extracted that function so storage *calls* the
   rule instead of copying it; the messages are unchanged and `HttpRequest.issues` now delegates to it.
2. the target's own `filename` must be a plain file name — `bloodflow.core.is_safe_filename`, the workspace's
   single cross-platform rule;
3. when the request fixed a name, the target may not use a different one.

Nothing about a path is parsed, split, joined, expanded or normalised, and nothing is rewritten: a
directory comes back byte for byte, and a refused name stays exactly as the caller wrote it.

## 5. Cross-platform design decisions

- **One name rule, not three.** `is_safe_filename` is the strictest of the three platforms: separators
  (`/`, `\`), the drive/stream colon, the reserved characters `* ? " < > |`, control bytes, a leading or
  trailing space or dot, `.` and `..`, names over the byte cap, and the reserved device names (`CON`,
  `AUX`, `COM1`, `LPT1`, …) are all refused. A name accepted here is therefore accepted on Linux, macOS
  and Windows alike, and a name one platform would reinterpret is refused everywhere.
- **The directory is opaque text.** No separator is chosen, no trailing separator is added or removed, no
  case folding, no home expansion, no `~`, no drive-letter assumption. `C:\Users\ana\Downloads` and
  `/var/tmp/nexus` are both valid and both come back unchanged.
- **No platform behaviour is asserted.** Case sensitivity, symlinks, hard links, permissions, ACLs,
  locked files, path-length limits and free space cannot be known without a filesystem, so the contract
  states them as categories a provider may report (`permission_denied`, `insufficient_space`,
  `write_failed`, `finalize_failed`) and never as rules it evaluates itself.
- **No platform code in the domain.** `bloodflow.storage` declares `caps: []`, so it *cannot* touch a file
  even if a later edit tried to; the implementation lands behind `StorageSink`, outside this package.
- **No temporary-file strategy.** The domain has none, so the contract does not invent `.part`/`.tmp`
  naming or an atomic-rename step. A target names exactly one file; how a writer makes that atomic is a
  later phase's decision, to be stated there rather than assumed here.

## 6. Blood filesystem capabilities verified

Blood 0.0.28's standard library has a real filesystem surface and it is **not used** in this phase:
`std.Fs.read_text`, `std.Fs.read_into`, `std.Fs.read_all_bytes`, `Stdio.write_out`/`write_err_bytes` for
raw descriptors, and `std.os.Libc`/`std.os.filter` behind the `ffi` capability. Writes are descriptor-level
(`Stdio.write_out`), and a package needs the capability in `package.blood` to reach any of it. What the
workspace actually verified here: `std.bytes.Bytes` for chunk bytes (Phase 2.27), `bloodflow.core.is_safe_filename`
for names, and `bloodflow.http.Destination.issues` for destinations. `bloodflow.storage` declares no capability, so
the compiler — not a code review — is what guarantees this phase creates nothing.

## 7. Tests (24 new, 1 suite)

| Test | Requirement |
| --- | --- |
| a target carries the destination, the name and the policy it was built with | valid destination, overwrite policy |
| a destination with no directory is refused by the request contract's own rule | invalid destination, reuse proven by message |
| a file name that is not a plain name is refused, and never rewritten | invalid filename, no silent repair |
| a target may not rename what the request fixed | destination/name agreement |
| a target resolves its file name through Phase 2.4's precedence | request name, then suggestion, then refusal |
| the overwrite policy is stated, never inferred | `refuse` / `replace` |
| a session starts with nothing opened | initial lifecycle |
| open accepts a usable destination and claims no file | valid open |
| open refuses an unusable destination and opens nothing | invalid open by destination |
| open is declared once | invalid open transition (opened, then finalized) |
| a chunk is accepted only after the destination is opened | write before open |
| the first chunk moves the destination to writing | valid write transition |
| a chunk the byte model refuses is a write failure | write failure via Phase 2.27 |
| finalize finishes a writing destination | valid finalization |
| finalize is refused before a chunk and before an open | invalid finalization |
| finalizing twice answers the same thing | repeated finalization |
| abort stops the destination accepting chunks | abort behaviour, write after abort |
| abort repeats cleanly and is refused after finalization | abort edge cases |
| a failed destination cannot report a finished download | failed storage, no successful finalization |
| a failure path cannot report success | stable `invalid_argument` refusal |
| storage errors are stable | determinism plus the full code vocabulary |
| destination validation is the same on every platform | Windows/macOS/Linux names, no path rewriting |
| the absent sink refuses what would need a file, and abandons without one | the port, contract ordering |
| a storage result that contradicts itself is refused | result discipline |

## 8. Results

| Platform | Result |
| --- | --- |
| ubuntu-latest | `ok picked=541 executed=541 passed=541 failed=0 skipped=0 refused=0` |
| windows-latest | `ok picked=541 executed=541 passed=541 failed=0 skipped=0 refused=0` |
| macos-latest | `ok picked=541 executed=541 passed=541 failed=0 skipped=0 refused=0` |

Workspace load, `blood check`, `blood lint`, the focused storage suite, the full unit and integration
suite, application bootstrap, deterministic conformance and the build all pass on all three runners;
`blood lint` reports no warnings. Ledger: 517 tests / 41 suites → **541 tests / 42 suites**.

Three red runs on the branch, all authoring defects in the new files and each fixed at the root:

1. `#[derive(...)]` instead of `@derive(...)` — Blood attributes are `@`-prefixed;
2. a read `message` parameter moved into the result — fixed with `.clone()`, as the compiler instructed;
3. two wrong test expectations: a second chunk's message names *its own* length (4, not the running total),
   and a write before an open is the *contract's* refusal (`invalid_state`), not the absent provider's —
   the test now asserts both, in that order, which is what the contract documents.

No rule, assertion or check was weakened; the third item made the absent-sink test stricter.

Compiler: Blood **0.0.28** (`#de7e0ab5` linux, `#43475fb3` macOS, `#905363dd` windows), pinned by
`blood/workspace.blood`.

## 9. Known limitations

- **No storage.** `StorageSink` has exactly one layer, `Absent`, and it refuses every operation that would
  need a file. No file, directory, temporary file, rename, buffer or descriptor exists in this phase.
- **No persistence of anything else either.** No checkpoint, no database, no resume offset: the database
  layer remains Phase 1's deferred item with its own compatibility plan.
- **No byte accounting in the session.** Progress stays Phase 2.3's (`bloodflow.core.Progress`) and the body
  stays Phase 2.27's (`BodyStream`); the storage session deliberately keeps no third counter, so a later
  phase reconciles the body's accounting with the file's, not with a number of its own.
- **A zero-byte file cannot be finalized.** `finalize` requires `Writing`, so an empty download would need
  a rule this phase does not have. It is stated as a refusal (`the destination has accepted no bytes`)
  rather than guessed at; a later phase that supports empty files must change that rule deliberately.
- **No conflict detection.** An existing file cannot be observed without a filesystem, so `Refuse` versus
  `Replace` is a *statement of intent* a provider must honour; the contract does not read the directory.
- **Nothing drives it.** `HttpFetch` (2.26) still stops at a validation answer, and the engine, session,
  both program roots and conformance are unchanged: no download record is stored anywhere.
- **`bloodflow.storage` depends on `bloodflow.transport`** for one type — the byte chunk. It names no service, no
  provider and no engine from that package, so storage is independent of the HTTP transport as an
  operation; the dependency exists because Phase 2.27 owns the workspace's byte-chunk representation and a
  second one would be exactly the duplicated abstraction this phase is meant to avoid.

## 10. Scope confirmation

**This phase defines a storage contract only. No actual files, directories or downloaded content are
created or written.** No file creation, file writing, file reading, directory creation, temporary-file
creation, atomic rename, disk buffering, filesystem access, permission inspection, disk-space inspection,
native Windows/macOS/Linux filesystem implementation, download persistence or external storage library was
added. The member declares `caps: []` and `test_caps: []`, so the compiler itself refuses a file call.
