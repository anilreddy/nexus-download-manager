# Phase 2.29 — in-memory download storage implementation

Phase 2.28 declared the storage contract and deliberately implemented nothing. This phase adds the first
implementation of it: `StorageSink.Memory`, which keeps the bytes the contract accepted, in the order they
arrived, and hands them back to a test through a sealed control service.

It is memory, not a filesystem. The bytes live in a `std.bytes.Bytes` inside the layer, belong to one
`provide` scope, and are gone when the scope ends. No file, directory, temporary file, rename, buffer or
descriptor is created, opened or read; the member still declares `caps: []`, so the compiler enforces it.

## 1. Files changed

| File | Change |
| --- | --- |
| `blood/bloodflow/storage/src/memory.blood` | new: `StorageSink.Memory` (the backend) and `StorageControl` (its read-only test API), plus the private store they share |
| `blood/bloodflow/storage/src/memory_tests.blood` | new: 18 tests |
| `blood/bloodflow/storage/package.blood` | documentation only: the backend named in the module list |

The contract, the byte-chunk model, the engine, the domain and every earlier suite are untouched, and no
workflow was added or edited.

## 2. The in-memory storage API

```blood
pub layer StorageSink.Memory(): StorageSink, StorageControl {
    fn open(session: StorageSession) -> StorageResult
    fn write(session: StorageSession, chunk: bloodflow.transport.BodyChunk) -> StorageResult
    fn finalize(session: StorageSession) -> StorageResult
    fn abort(session: StorageSession) -> StorageResult
    // --- StorageControl ---
    fn content() -> Option<std::bytes.Bytes>   // finalized content, copied out
    fn received_bytes() -> u64                 // the buffer's own length
    fn chunk_count() -> u64                    // chunks accepted
    fn state() -> StorageState                 // the store's own lifecycle record
    fn filename() -> Option<str>               // the destination it was opened for
    fn reset()                                 // forget everything in the scope
}
```

`StorageSink` is unchanged and `StorageSink.Absent` is still the default layer, so a build that provides
nothing keeps refusing every operation that would need a file. `StorageControl` is the same sealed-test
shape as `MockControl` and `BodyControl`: the port under test answers like a port, and a second service
reports what it holds.

A test drives it exactly as an engine would:

```blood
provide { StorageSink.Memory } {
    let opened = StorageSink.open(StorageSession.initial(target))
    let written = StorageSink.write(opened.session, chunk)      // thread the session
    let finished = StorageSink.finalize(written.session)
    let .Some(content) = StorageControl.content() else { assert false }
    // content.view_of() is exactly the bytes the chunks carried, in order
}
```

## 3. Lifecycle behaviour

**No lifecycle rule is re-implemented.** Every operation calls the Phase 2.28 reference transition first
and answers with *its* result verbatim; the layer only adds where the bytes went when the contract said the
operation succeeded. So the states, the messages and the error codes are the contract's:

| Session state | `open` | `write` | `finalize` | `abort` |
| --- | --- | --- | --- | --- |
| `NotOpened` | accepted → `Opened` | `refused` / `invalid_state` | `refused` / `invalid_state` | accepted → `Aborted` |
| `Opened` | `refused` / `invalid_state` | accepted → `Writing` | `refused` / `invalid_state` (no bytes yet) | accepted → `Aborted` |
| `Writing` | `refused` / `invalid_state` | accepted → `Writing` | accepted → `Finalized` | accepted → `Aborted` |
| `Finalized` | `refused` / `invalid_state` | `refused` / `invalid_state` | accepted (identical answer) | `refused` / `invalid_state` |
| `Aborted` | `refused` / `invalid_state` | `refused` / `invalid_state` | `refused` / `invalid_state` | accepted (identical answer) |
| `Failed` | `refused` / `invalid_state` | `refused` / `invalid_state` | `refused` / `invalid_state` | `refused` / `invalid_state` |

What the backend adds is a store-level record of the same lifecycle, visible through
`StorageControl.state()`: `Opened` after an open, `Writing` after the first accepted chunk, `Finalized`
after a finalization, `Aborted` after an abort. A write the contract refuses never reaches the store, so a
refused chunk leaves both the bytes and the store's state exactly as they were.

## 4. Byte-accounting behaviour

- one buffer, one count: `received_bytes` is `data.len()`, the buffer's own length, so a count that
  disagreed with the stored content cannot exist;
- `chunk_count` counts *accepted* chunks — a refused chunk is never counted and never appended;
- chunks are appended in arrival order, so the stored content is the concatenation of the accepted chunks
  in sequence, and nothing is dropped, reordered or rewritten;
- finalized content is **copied out** (`content()`), so a test's copy stays valid after the scope ends and
  the store's own buffer is never handed away;
- an aborted destination keeps its bytes (`received_bytes` still reports them — nothing is silently
  discarded) but exposes no content: `content()` answers `.None`, because a partial download is not
  content. The same is true of a destination still being written, and of a failed one.

## 5. Overwrite-policy behaviour

The policy is Phase 2.28's, and this is the first place it does anything:

| Store state | Target asked for | Answer |
| --- | --- | --- |
| empty | any destination | opened |
| finalized the **same** destination, policy `Refuse` | that destination | `invalid_destination` with `conflict`: "the destination already holds download-3.bin; this target refuses to replace it" |
| finalized the **same** destination, policy `Replace` | that destination | opened, and the earlier bytes are dropped on purpose |
| holding a **different** destination | another destination | `invalid_destination` with `conflict`: "this store already holds download-3.bin; one scope stores one destination" |

The refusal is `invalid_destination` because that is what Phase 2.28's category means — the destination
cannot be stored at — and the carried `conflict` code is the engine vocabulary's "it is already there". A
refused replacement leaves the finalized content readable, so a caller never loses bytes to a check.

One store models one destination per `provide` scope, which is also how isolation works: two scopes never
see each other's bytes, and each starts empty.

## 6. Tests (18 new, 1 suite)

| Test | Requirement |
| --- | --- |
| the memory sink opens a usable destination and names it | opening valid destinations |
| the memory sink refuses a destination the contract refuses | rejecting invalid destinations |
| one chunk is kept with its exact bytes | writing one chunk |
| several chunks are kept in the order they arrived | multiple chunks, preserved order |
| the byte count is the sum of the accepted chunks | accurate byte accounting |
| finalizing makes the content readable | finalizing, reading finalized content |
| a write after finalization is refused and changes nothing | write after finalization |
| aborting makes the content unreadable and keeps the bytes honest | aborting storage |
| a write after an abort is refused | write after abort |
| finalizing twice answers the same thing and keeps the content | repeated finalization |
| two scopes do not share content | independent instances |
| a refused replacement keeps the finalized content | overwrite policy (`Refuse`) |
| a replacement drops the earlier content on purpose | overwrite policy (`Replace`) |
| one scope stores one destination | isolation of the store itself |
| storage errors are stable in the memory sink | stable error results |
| the same operations produce the same content twice | deterministic repeated operations |
| a failed destination never reports finalized content | failed storage never completes |
| reset forgets everything in the scope | the control API's reset |

## 7. Results

| Platform | Result |
| --- | --- |
| ubuntu-latest | `ok picked=559 executed=559 passed=559 failed=0 skipped=0 refused=0` |
| windows-latest | `ok picked=559 executed=559 passed=559 failed=0 skipped=0 refused=0` |
| macos-latest | `ok picked=559 executed=559 passed=559 failed=0 skipped=0 refused=0` |

Workspace load, `blood check`, `blood lint`, the focused memory suite, the full unit and integration suite,
application bootstrap, deterministic conformance and the build all pass on all three runners; `blood lint`
reports no warnings. Ledger: 541 tests / 42 suites → **559 tests / 43 suites**.

Two red runs on the branch, both authoring defects in the new files, each fixed at the root: a standard
library path typed with `::` instead of `.` (Blood spells paths with dots), and one 103-column test line,
which now asserts the two halves of the message instead of one long literal. No rule, assertion or check
was weakened.

Compiler: Blood **0.0.28** (`#de7e0ab5` linux, `#43475fb3` macOS, `#905363dd` windows), pinned by
`blood/workspace.blood`.

## 8. Known limitations

- **Memory only, and not durable.** The bytes are in this process in this `provide` scope; nothing is
  written anywhere, nothing survives the block, and nothing here claims durability or crash safety.
- **One destination per scope.** A store holds one destination at a time, so isolation is achieved by
  scoping, not by keying many destinations in one store.
- **No failure of its own.** A memory buffer cannot fail, so `StorageSink.Memory` never reports
  `permission_denied`, `insufficient_space`, `write_failed` or `finalize_failed`; those categories stay
  reachable only through the contract's `StorageSession.fail`, which a real backend will use.
- **No byte limits.** Nothing bounds how many bytes a scope may hold — a bound would be buffering policy
  this phase does not own.
- **Not wired to the engine.** `HttpFetch` still stops at a validation answer, so no download record drives
  a session: the backend is exercised by tests and ready for the phase that connects the three layers.
- **`content()` copies.** Retrieving finalized content copies the buffer, which is right for a test API and
  wrong for a streaming writer; a real backend will hand bytes to a file instead.

## 9. Scope confirmation

**This implementation stores content in memory only and does not create, read or write real files.** No
file creation, file reading, file writing, directory creation, temporary file, filesystem access, atomic
rename, disk buffering, native platform storage, persistent storage, database integration, background
worker, networking, actual HTTP download or external dependency was added. The member still declares
`caps: []` and `test_caps: []`, so the compiler itself refuses a filesystem call.
