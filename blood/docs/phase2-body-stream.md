# Phase 2.27 — HTTP response body streaming model

Phase 2.27 models the *body* of a response: the bytes of a download as a sequence of chunks, the
accounting that goes with receiving them, and a storage-neutral contract for what happens to them.

It is a model, not a transfer. No socket is opened, no file is written, no buffer is persisted and no
worker runs: chunks are handed in by a caller, counted in `bloodflow.core.Progress`, and optionally kept in
an in-memory sink so a test can prove the bytes survived. The whole phase is one module and one test
file.

## 1. Files changed

| File | Change |
| --- | --- |
| `blood/bloodflow/transport/src/body.blood` | new: `BodyChunk`, `BodyStream`, `ChunkOutcome`, `ChunkResult`, `BodySink` (+ `Absent` and `Memory`), `BodyControl`, `MAX_CHUNK_BYTES` |
| `blood/bloodflow/transport/src/body_tests.blood` | new: 20 tests |
| `blood/bloodflow/transport/package.blood` | documentation only: the body model and its two layers named in the module list |

The transport contract, the mock, the response validation, the engine run, the domain and every earlier
suite are untouched, and no workflow was added or edited.

## 2. Byte representation

`std.bytes.Bytes` — the standard library's owned, growable byte buffer (`buf<u8>` plus a length, zero-RC,
freed on drop). It is the only owned byte buffer Blood 0.0.28 offers without a capability, and the one
that hands bytes on without a copy: `Bytes.view_of()` for a `[u8]` view, `Bytes.push_bytes()`,
`Bytes.into_vec()`, `Bytes.from_vec()`. A chunk stores no length of its own — `BodyChunk.length` reads
the buffer, so a chunk whose stated length disagrees with its data cannot be constructed.

The rest of the verified byte surface: `b"…"` literals are `[u8; N]` and auto-borrow to `[u8]`
parameters, `Vec<u8>` is a growable vector with the same framing helpers, `std.bytes.Reader` is a
zero-allocation cursor over an existing `[u8]`. There is **no** language-level stream, channel, iterator
or async abstraction for chunked I/O in 0.0.28 — sockets, TLS and reactors exist only in packages that
declare capabilities this workspace does not carry. So a "stream" here is a value that is fed, which is
the smallest verified contract the requirement allows, and it is documented as such.

## 3. Chunk-processing contract

```blood
@derive(std.Eq, std.Ord, Copy, Show)
pub struct BodyStream {
    pub next_sequence: u64,
    pub progress: bloodflow.core.Progress,   // Phase 2.3: received + expected
    pub completed: bool,
}

pub fn BodyStream.accept(s: BodyStream, chunk: BodyChunk) -> ChunkResult
pub fn BodyStream.complete(s: BodyStream) -> ChunkResult
```

| Situation | Answer |
| --- | --- |
| the chunk is well formed and in sequence, and fits the stated total | `.Accepted` — `received` grows by exactly the chunk's length, `next_sequence` by one |
| the chunk carries no bytes, or more than `MAX_CHUNK_BYTES` | `.Rejected`, `invalid_argument` |
| the body was already declared finished | `.Rejected`, `invalid_state` |
| the chunk's position was already received | `.Rejected`, `invalid_argument` — "already received; the next chunk is N" |
| the chunk skips past the next position | `.Rejected`, `invalid_argument` — "arrived out of order; the next chunk is N" |
| the chunk would take `received` past the stated total | `.Rejected`, `invalid_argument` — "would reach 12 of 8 bytes" |
| completing a body short of its stated total | `.Rejected`, `invalid_state` — "the body is incomplete; 3 of 8 bytes received" |
| completing a finished body again | `.Completed`, the same answer as the first call |
| completing a body with no stated total | `.Completed` — nothing measured the size, so nothing contradicts it |

Three properties make this a model rather than a counter:

- **refusal moves nothing** — the answer carries the body it produced, and on a refusal that body is the
  one that was offered (`assert result.stream == start`), so no chunk is ever half-counted;
- **completion is explicit** — reaching the stated total leaves `completed` false; only `complete()`
  sets it, so "every byte arrived" and "the transfer is finished" stay different facts;
- **one count only** — `received` *is* `progress.received`, so the permille, the completeness test and
  the record's own progress (Phase 2.3) are the same number, never a second tally that could drift.

`ChunkResult` follows Phase 2.16 and 2.26: `outcome` and its `code`, a `message`, the `sequence` the
answer is about, the resulting `stream`, and the `error` exactly when the attempt was refused.
`ChunkResult.issues`/`validate` hold it to that pairing (code names the outcome, a refusal carries the
error whose message it reports, an accepted chunk never claims a finished body, a completed answer
carries a completed stream).

## 4. Consumer contract

```blood
pub service BodySink default BodySink.Absent {
    fn accept(stream: BodyStream, chunk: BodyChunk) -> ChunkResult
    fn finish(stream: BodyStream) -> ChunkResult
}
```

Blood 0.0.28 has no trait objects; a `service` is the language's polymorphism, and it is the mechanism
`DownloadEngine` and `HttpTransport` already use. The contract names no path, no file, no socket and no
buffer, so a sink may count, checksum, hold or discard-to-nowhere — and it cannot invent a second byte
count, because the answer it returns is the model's own.

- `BodySink.Absent` (the default layer) refuses with `provider_unavailable`, but keeps the contract's
  ordering: a defective chunk or an unfinished body is reported as such *before* the absent sink is
  mentioned, exactly as `HttpTransport.Absent` reports a malformed request before its own absence.
- `BodySink.Memory` is a deterministic in-memory sink for tests: it holds the bytes of the chunks the
  model accepted and nothing else, and `BodyControl` (the shape `MockControl` has beside the mock)
  reports `received_bytes`, `chunk_count`, `byte_at`, and `reset`. Each `provide { BodySink.Memory }`
  scope owns its own store, so nothing is global and nothing outlives the block.

## 5. Tests (20 new, 1 suite)

| Test | Requirement |
| --- | --- |
| a chunk carries its bytes, its position and no separate length | valid chunk |
| an empty chunk is refused and moves nothing | empty chunk |
| a chunk larger than the model allows is refused | invalid chunk |
| chunks are accepted in the order they arrive | sequential acceptance |
| the received count is the sum of the accepted chunks | multiple chunks, correct total |
| progress counting follows the accepted chunks | progress updates (25 % → 50 % → 100 %) |
| a duplicate chunk is refused and the body does not move | duplicate rejection |
| a chunk that skips a position is refused | out-of-order rejection |
| a chunk after completion is refused | rejection after completion |
| reaching the expected length is not completion | expected length reached |
| a chunk that would exceed the expected length is refused | expected length exceeded |
| a body that expects nothing takes no chunk, and completes as it is | zero-length edge |
| completing an incomplete body is refused | incomplete completion |
| a body with no stated length completes without one | unknown length |
| completing twice answers the same thing | repeated completion |
| the same chunks produce the same answers twice | determinism |
| two bodies do not share accounting | independent instances |
| the absent sink refuses a usable chunk without moving the body | consumer contract, default layer |
| the memory sink holds exactly the chunks the body accepted | consumer contract, stored bytes |
| a chunk result that contradicts itself is refused | result discipline |

## 6. Results

| Platform | Result |
| --- | --- |
| ubuntu-latest | `ok picked=517 executed=517 passed=517 failed=0 skipped=0 refused=0` |
| windows-latest | `ok picked=517 executed=517 passed=517 failed=0 skipped=0 refused=0` |
| macos-latest | `ok picked=517 executed=517 passed=517 failed=0 skipped=0 refused=0` |

Workspace load, `blood check`, `blood lint`, the focused body suite, the full unit and integration
suite, application bootstrap, deterministic conformance and the build all pass on all three runners;
`blood lint` reports no warnings. Ledger: 497 tests / 40 suites → **517 tests / 41 suites**.

One red run on the branch was a real compiler finding, not a fixture slip: the first version moved a
read parameter into the result (`message: message`) and returned a borrowed `EngineError` from a test
helper. The fixes are the ones the compiler named — `.clone()` the message, `.clone()` the refusal — and
no rule, assertion or check was weakened.

Compiler: Blood **0.0.28** (`#de7e0ab5` linux, `#43475fb3` macOS, `#905363dd` windows), pinned by
`blood/workspace.blood`.

## 7. Known limitations

- **No transfer.** Nothing here requests, receives or stores a body on its own: chunks are supplied by a
  caller, and the only sink that stores anything keeps it in memory for the length of a `provide` block.
- **No real streaming.** Blood 0.0.28 has no stream, channel or async type in its standard library, so a
  body is a value that is fed rather than a source that is polled. There is no backpressure, no
  concurrency, no scheduling and no cancellation — the model is exactly as concurrent as one function
  call.
- **Chunks are bounded, not bounded-memory.** `MAX_CHUNK_BYTES` bounds one chunk; nothing bounds how many
  bytes a `BodySink.Memory` scope may hold, because a bound there would be a buffering policy this phase
  does not own.
- **`4xx`/`5xx` bodies are not distinguished.** A chunk sequence is the same model whatever the status
  was; which responses may carry a body at all is Phase 2.23's status rule and Phase 2.25's acceptance
  policy, not this phase's.
- **The engine does not drive it.** `HttpFetch` still stops at a validation answer: it never asks for a
  body, never builds a stream and never calls a sink, because that would mean a transport returning
  bytes. `bloodflow.engine`, `bloodflow.session`, the two program roots and conformance are unchanged.
- **Nothing is persisted.** No checkpoint, no partial file, no resume offset: a stream lives in memory
  and is handed back as a value.

## 8. Scope confirmation

**This phase processes response-body chunks in memory only. It does not perform real networking, socket
reads or filesystem writes.** No TCP, TLS, DNS, HTTP client, socket read, file creation, file write,
filesystem access, disk buffering, automatic backpressure, concurrent streaming, resume, range request,
retry execution, persistent storage, UI integration or external dependency was added. The member still
declares `caps: []` and `test_caps: []`.
