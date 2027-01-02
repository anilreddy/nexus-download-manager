# Phase 2.30 — the simulated download pipeline

Phase 2.30 is the first phase in which a byte moves — a byte of a *simulated* transfer. It joins nine
components the earlier phases built and adds no rule of its own: an HTTP download request, the transport
contract, the mock transport, the response rules, the engine run, the response-body chunk model, the
storage contract, the in-memory storage backend and the progress model.

Nothing here opens a socket, resolves a name, negotiates TLS, writes a file, creates a directory, reads a
clock or runs anything in the background. The transport is `HttpTransport.Mock`, the storage is
`StorageSink.Memory`, and the body is a `Vec<BodyChunk>` the test states. The package declares
`caps: []`, so the compiler is what guarantees the absence of a capability.

## 1. Files changed

| File | Change |
| --- | --- |
| `blood/bloodflow/pipeline/package.blood` | new package: `bloodflow.pipeline`, `caps: []`, `test_caps: []`, deps `bloodflow.core` + `bloodflow.http` + `bloodflow.transport` + `bloodflow.storage` |
| `blood/bloodflow/pipeline/src/flow.blood` | new: `PipelineOutcome`, `PipelineResult`, the private `PipelineRun` state, and `DownloadPipeline.run` |
| `blood/bloodflow/pipeline/src/faults.blood` | new: `WriteFault` and `FinalizeFault`, the two deterministic fault layers the in-memory backend cannot produce |
| `blood/bloodflow/pipeline/src/flow_tests.blood` | new: 23 tests |
| `blood/workspace.blood` | `bloodflow/pipeline` added as the tenth member, with its one-line responsibility |

No existing phase was edited. `bloodflow.http`, `bloodflow.transport`, `bloodflow.storage` and `bloodflow.engine` are
consumed exactly as they landed, and `blood/bloodflow/storage/src/{storage,memory}.blood` are byte-identical
to their Phase 2.28/2.29 state.

## 2. The pipeline API

```
pub fn DownloadPipeline.run(
    record: bloodflow.http.DownloadRecord,
    chunks: Vec<bloodflow.transport.BodyChunk>,
    policy: bloodflow.storage.OverwritePolicy,
    config: bloodflow.transport.FetchConfig,
) -> PipelineResult needs { bloodflow.transport.HttpTransport, bloodflow.storage.StorageSink }

@derive(std.Eq, Show)
pub struct PipelineResult {
    outcome: PipelineOutcome,
    code: str,
    message: str,
    id: bloodflow.core.TaskId,
    progress: bloodflow.core.Progress,
    chunks: u64,
    check: Option<bloodflow.transport.ResponseCheck> = .None,
    storage: Option<bloodflow.storage.StorageResult> = .None,
    error: Option<bloodflow.core.EngineError> = .None,
}

pub fn PipelineResult.completed(...) -> PipelineResult
pub fn PipelineResult.failed(...) -> PipelineResult
pub fn PipelineResult.rejected_response(...) -> PipelineResult   // the one quiet stop: no invented error
pub fn PipelineResult.issues(r) -> Vec<bloodflow.core.EngineError>
pub fn PipelineResult.is_coherent(r) -> bool
pub fn PipelineResult.validate(r) fails { bloodflow.core.EngineError }
```

`PipelineOutcome` is `Completed`, `EmptyBody`, `InvalidRequest`, `StorageOpenFailed`, `TransportFailed`,
`RejectedResponse`, `InvalidResponse`, `ChunkRejected`, `IncompleteBody`, `StorageWriteFailed` and
`StorageFinalizeFailed` — one category per case in the phase's failure list. A run returns failures as
data, so it never fails its caller.

Two seams are injectable and only two, which is the phase's own requirement: `HttpTransport` answers the
exchange, `StorageSink` takes the bytes. The body is not a third seam — no phase defines a body *source*
contract, and inventing one would be a new abstraction rather than an integration. The chunk sequence is
therefore an input the caller holds, which keeps the pipeline a pure function of its four arguments.

## 3. The execution flow

`DownloadPipeline.run` is one function with one order, and every step names the component that owns it:

| # | Step | Component | On refusal |
| --- | --- | --- | --- |
| 1 | validate the record | `bloodflow.http.DownloadMetadata.issues` | `InvalidRequest`; nothing opened, nothing submitted |
| 2 | resolve the file name | `DownloadMetadata.preferred_filename` | `InvalidRequest` ("the download states no file name to store") |
| 3 | describe the destination | `bloodflow.storage.StorageTarget.of` | — |
| 4 | open the destination | `StorageSink.open` → `StorageSession.open` | `StorageOpenFailed`; the transport is never asked |
| 5 | the exchange | `bloodflow.transport.HttpFetch.run` (one `GET`) | `InvalidRequest` / `TransportFailed` / `RejectedResponse` / `InvalidResponse` |
| 6 | the total | `ResponseCheck.expected_bytes` | — |
| 7 | each chunk, in order | `BodyStream.accept` | `ChunkRejected` |
| 8 | write that chunk | `StorageSink.write` | `StorageWriteFailed` |
| 9 | verify the total | `BodyStream.complete` | `IncompleteBody` |
| 10 | finalize | `StorageSink.finalize` | `StorageFinalizeFailed` (or `EmptyBody`, see §6) |
| 11 | the answer | `PipelineResult` | — |

The pipeline never calls the transport itself: `HttpFetch.run` is the single submit path, so the request
rules, the response rules and the status classification are the ones Phase 2.25–2.26 already own. The
request rules therefore run twice — once at step 2 to prove that an unusable record is refused *before* a
destination is opened, and once inside the engine run, which owns them. Both calls are the same function,
so the second verdict is identical by construction; no rule is restated anywhere.

Byte accounting is `bloodflow.core.Progress` via `bloodflow.transport.BodyStream`, so there is no second counter:
`progress.received` is what the body model counted, `progress.expected` is `ResponseCheck.expected_bytes`,
and `chunks` counts only chunks the destination accepted. Chunk *k* is written only after the model
accepted it, so storage never sees a byte the model did not count.

## 4. Failure handling

| Case | Category | Carried error | Storage afterwards |
| --- | --- | --- | --- |
| invalid request | `InvalidRequest` | the request rule's own first issue | never opened (`NotOpened`) |
| storage open failure | `StorageOpenFailed` | the sink's `conflict` / `invalid_argument` | not opened; the earlier destination is untouched |
| transport failure | `TransportFailed` | the transport's error unchanged (`network`, `tls`, `provider_fault`, …) | aborted |
| HTTP client error | `RejectedResponse` | none — the check's `ClientError` is the answer | aborted |
| HTTP server error | `RejectedResponse` | none — the check's `ServerError` is the answer | aborted |
| invalid response metadata | `InvalidResponse` | `ResponseCheck`'s own refusal (e.g. `source_changed`) | aborted |
| invalid chunk ordering | `ChunkRejected` | `invalid_argument` from `BodyStream.accept` | aborted |
| content length exceeded | `ChunkRejected` | `invalid_argument` ("would reach N of M bytes") | aborted |
| incomplete response body | `IncompleteBody` | `invalid_state` ("the body is incomplete") | aborted |
| storage write failure | `StorageWriteFailed` | the sink's `.WriteFailed` error | the session is `Failed` |
| storage finalization failure | `StorageFinalizeFailed` | the sink's `.FinalizeFailed` error | the session is `Failed` |

A rejected response is the one stop the engine classifies *without* an error: Phase 2.26 decided that
which code a `404` or a `503` records is product policy a later phase owns, and this phase does not own
it. The pipeline therefore reports the status and the category in the check and invents no error — the
same discipline, applied to a new answer shape.

No path reports success after a failure: `Completed` is constructible only from a succeeded, finalized
storage answer, and `PipelineResult.issues` refuses a hand-built `Completed` without one.

## 5. Storage finalization and abort guarantees

- Storage is finalized only after `BodyStream.complete` accepted the body, so "finalized" means "the whole
  body arrived", never "the transfer stopped".
- Every stop after the destination was opened calls `StorageSink.abort` first. A stopped run therefore
  leaves `NotOpened`, `Aborted` or `Failed` — never `Writing` and never `Finalized` — so a failed run
  cannot be finalized later by another call.
- `StorageControl.content()` returns `.None` for `Opened`, `Writing`, `Aborted` and `Failed`, so partially
  completed bytes are never exposed as finalized content; the tests assert exactly that after a transport
  failure, a rejected response, an invalid response, a short body and a chunk refusal.
- The abort's own answer is not reinterpreted: it cannot change why the run stopped, and a `Failed`
  session refuses to abort, which is the contract's own rule.
- No download record, collection, snapshot or queue is touched anywhere in the pipeline: a run reads its
  record and returns a value, so a failed run cannot leave an unrelated record half-updated.

## 6. The empty body

A `200` response with `Content-Length: 0` and no chunks is a complete body of zero bytes. Phase 2.28's
contract cannot finalize a destination that accepted no bytes (`Opened → finalize` is refused: "the
destination has accepted no bytes; finalize follows a write"), and Phase 2.27 refuses a zero-length chunk,
so there is no write with which to reach `Writing`.

The pipeline states that honestly as its own category, `EmptyBody`: the contract's finalize refusal is the
carried error, the destination is aborted, the progress is `0 of 0` and `content()` stays `.None`. It is a
category of its own rather than a `StorageFinalizeFailed` so that a caller can tell "the source sent an
empty body" from "storage went wrong". No empty buffer is ever presented as a finished download.

## 7. Tests (23 new, 1 suite)

| Test | Requirement it proves |
| --- | --- |
| a successful HTTPS run stores the body and finalizes the destination | successful HTTPS download; correct final byte count; correct stored content |
| a successful plain-HTTP run submits one GET and stores the body | successful HTTP download; the protocol reaches the transport |
| several chunks are stored in the order the body supplied them | multiple response chunks; preserved order |
| the final byte count is the body model's own measurement | correct final byte count |
| a finished run reports a full transfer in permille | correct progress |
| the stored content is exactly the bytes the chunks carried | correct stored content |
| an empty response body is reported as an unstorable transfer | empty response body |
| an unknown content length completes without inventing a total | unknown content length |
| a response that states a different length is refused before the body | mismatched content length |
| a client error response is rejected and invents no error code | HTTP client error |
| a server error response is rejected with the server category | HTTP server error |
| a transport failure stops the run and abandons the destination | transport failure; aborted storage after failure |
| an invalid record is refused before a destination is opened | invalid request |
| a destination that holds another download stops the second run | storage open failure |
| refusing to replace keeps the finished content readable | overwrite policy (`Refuse`) |
| replacing an existing destination stores the second body | overwrite policy (`Replace`) |
| a storage write failure stops the run and counts no chunk | storage write failure |
| a storage finalization failure leaves the destination unfinalized | storage finalization failure |
| a short body is reported as incomplete and never finalized | incomplete response |
| a chunk beyond the stated length is refused | content length exceeded |
| a chunk that skips a position is refused | invalid chunk ordering |
| two scopes store independently and answer the same way | repeated identical executions; independent executions |
| repeating a failing run produces the same answer twice | deterministic error results |

`WriteFault` and `FinalizeFault` exist because the in-memory backend answers honestly and therefore
succeeds whenever the contract allows: a refused chunk and a refused finalization cannot be produced with
it. Both fault layers ask the contract first and deviate only at the one operation they are named for,
reporting through `StorageSession.fail` — the path Phase 2.28 gives a provider for exactly this purpose.
They hold no capability, no byte and no global.

## 8. Results

Three platforms, one matrix workflow, 582 tests each (559 before this phase, 23 new):

| Platform | Result |
| --- | --- |
| ubuntu-latest | `ok listed=0 picked=582 executed=582 passed=582 failed=0 skipped=0 refused=0` |
| windows-latest | `ok listed=0 picked=582 executed=582 passed=582 failed=0 skipped=0 refused=0` |
| macos-latest | `ok listed=0 picked=582 executed=582 passed=582 failed=0 skipped=0 refused=0` |

- Run [`52955521680`](https://github.com/anilreddy/BloodFlow/actions/runs/52955521680) —
  first attempt, red: two `[access]` refusals (`moved_read_param` on `PipelineRun.begin`,
  `view_escapes` on `carried_failure`), fixed by taking ownership where the pipeline keeps a value.
- Run [`52956093489`](https://github.com/anilreddy/BloodFlow/actions/runs/52956093489) —
  green ×3, 582/582 on each platform.

Compiler: Blood **0.0.28** (`#de7e0ab5` linux, `#43475fb3` macOS, `#905363dd` windows), pinning
`toolchain: "0.0.28"` in `blood/workspace.blood`.

## 9. Known limitations

- **The bytes are memory-only.** `StorageSink.Memory` keeps them in one `provide` scope; nothing is
  durable, and the pipeline never claims otherwise.
- **No real networking or file I/O.** There is no socket, TLS, DNS, redirect, range, resume,
  authentication, cookie, proxy or connection pool, and no file, directory, rename or persistent storage.
  The transport is the mock and the storage is memory; that is the whole of this phase.
- **The body is an input, not a stream.** No phase defines a body source contract, so the chunk sequence
  is supplied by the caller. A later phase that owns a real transport will need one.
- **One destination per scope.** A second destination in the same store is a `conflict`, so an
  end-to-end run of two downloads needs two `provide` scopes.
- **An empty body cannot complete.** It is reported as `EmptyBody` because Phase 2.28 cannot finalize a
  destination with no bytes; a later phase may add a zero-byte finalization rule to the contract.
- **A storage failure leaves the model's count ahead of the bytes kept.** Accounting is the arrival count
  (Phase 2.27's rule), so a chunk the destination refused is counted as received and not as stored; the
  run never reports `Completed`, and `chunks` counts only accepted writes.
- **Cancellation, concurrency, retries and scheduling are absent.** The pipeline is one synchronous run
  over one body; everything the application does around a download is a later phase's work.

## 10. Scope confirmation

The simulated HTTP pipeline works end to end with a mock transport and in-memory storage only. No real
networking, no TLS, no DNS, no filesystem writing, no directory creation and no persistent download has
been introduced. No workflow was changed, no CI check was weakened or skipped, no Rust file was touched,
and no Phase 2.31 work is included.
