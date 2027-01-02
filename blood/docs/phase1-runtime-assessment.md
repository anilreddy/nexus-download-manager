# Phase 1 runtime and concurrency assessment

The question this report answers: **what concurrency can NEXUS actually rely on in Blood today,
and what does Phase 1 implement rather than defer?**

Everything below is about the Blood runtime as documented and implemented in the v0.0.28 source
tree. Where a claim is about behaviour that only a running program can confirm, it says so.

## 1. What the language provides

| Facility | Where | What it gives NEXUS |
| --- | --- | --- |
| Structured concurrency | `std.tasks.Tasks` — `scope(max_concurrency:)`, `fork` → linear `Task`, `join`/`join_ok`/`cancel`, `all`, `race`, `with_timeout`, `par_map`, `par_for` | a scope cannot be left with a live child, so shutdown does not need a "wait for orphans" protocol |
| Deterministic scheduling | `Tasks = std.tasks.Deterministic` with `SimClock` under `--engine vm` | the download scheduler becomes testable without sleeps or flakes |
| Cancellation | `CancelSource` / `CancelToken`, plus `Task.cancel` | cooperative cancellation is the language's model; a worker polls a token instead of being killed |
| Shared state | `std.sync.Mutex`, `Atomic`, `Shared`, `Channel`, `WaitFlag` | one owner of the task table, with a documented lock ordering |
| Ownership | affine values, `linear` values released exactly once, `defer`/`errdefer` in reverse on every structured exit | a task handle, a file descriptor or a log span cannot be silently duplicated or leaked on an error path |
| Time | `std.sys.Clock` (`Live` / `Fixed` / `Test`) | deadlines and stamps are injectable, so shutdown and logging are deterministic under test |
| Logging across tasks | `std.Log` is `shareable`, spans are `Pinned` | a `fork`ed worker can log without a captured logger |

## 2. What Phase 1 implements

Phase 1 runs **one cooperative lifecycle in one task**. That is a deliberate choice, not a
limitation of the language: with no transfer provider there is no work to put on a second worker,
and a scheduler with nothing to schedule would be dead code.

Implemented and tested:

- **A bounded, lossy event bus.** `bloodflow.runtime.Bus` holds at most `capacity` events. A progress
  hint from the same task supersedes the newest one (counted as `coalesced`); when the queue is
  full the *newest* event is discarded and counted as `dropped` (asserted in
  `bus_tests.blood`). Nothing else is silent: `Emit` reports `Queued` / `Coalesced` / `Dropped` /
  `Ignored`.
- **Event delivery is advisory by contract.** `bloodflow.core.TaskSnapshot` is the only authoritative
  state; a consumer that missed an event re-reads `status`. This is what makes a lossy bus safe
  and is stated in the contract, the bus, and the event module.
- **Ordered shutdown with a saturating deadline.** `ShutdownCoordinator` moves
  `Running → Requested → Draining → Stopped`, each step idempotent and reporting whether it
  changed anything; the deadline is `min(now + budget, u64.MAX)` so a huge budget cannot trap
  (`shutdown_tests.blood`).
- **Shutdown ordering at the session level.** `Session.stop_with_engine` stops accepting work,
  settles the provider, publishes `ApplicationShutdown`, *then* closes the bus, so nothing can be
  published after the last drain.
- **Single-owner state under a lock.** The fixture keeps its task table in
  `std.sync.Mutex<MemoryState>` and reaches it only through `Mutex.with`, which borrows the state
  in place. A command never copies the table and never holds the lock across a call that could
  re-enter it.
- **Deterministic identifiers.** `bloodflow.core.IdSource` mints v7-shaped identifiers from a counter
  and a caller-supplied millisecond, so a test needs neither `std.sys.Random` nor a clock.

## 3. What Phase 1 deliberately does not implement

| Not implemented | Why | Where it belongs |
| --- | --- | --- |
| A worker pool over `std.tasks.Tasks` | nothing to run; workers would exist only to be tested | Phase 2, next to the HTTP engine |
| Multi-connection segmented transfer | that is the engine, not the foundation | Phase 2 |
| Cross-task event delivery (`Channel`/`Shared` bus) | one lifecycle, one consumer | Phase 2, when the engine answers from a worker |
| Deadline-driven cancellation of in-flight work | needs a live transfer to cancel | Phase 2 |
| Blocking I/O anywhere | forbidden: Phase 1 must never present blocking work as asynchronous | never |
| Durable recovery of the event bus | the bus is a hint channel, not storage | not planned |

**No asynchronous behaviour is simulated.** There is no `sleep` in an "async" path, no fake
progress and no fabricated rate: `bloodflow.engine.Memory` states in its own documentation that it
transfers nothing, and its `Statistics` reports only byte counts and live worker counts, never a
rate or an ETA it cannot measure.

## 4. Concurrency limits that Phase 2 must respect

1. **`Mutex.with` holds a lock for the duration of the body.** A body must not call back into the
   same mutex, must not await a transfer, and must not write to the log sink if the sink can call
   back into the provider. The fixture follows this rule by keeping every body allocation-free and
   free of logging.
2. **A `Task` is linear.** It must be joined or cancelled on every path; `defer`/`errdefer` are the
   tools, and a shutdown path that drops a `Task` is a compile error, not a leak.
3. **Cancellation is cooperative.** A worker that never polls its `CancelToken` cannot be stopped;
   the engine contract's `pause(deadline_ms)` exists so the provider states how long it needs
   before a checkpoint is durable rather than pretending a cancellation is instantaneous.
4. **The bus is not a queue of record.** Anything that must survive a process restart goes to
   `status` (later: storage), never to the event stream.
5. **`std.Log` is a shared service.** The sink is `Stderr` and takes no lock; if Phase 2 adds a
   file sink, record ordering must stay per-task FIFO or a shutdown message can overtake a
   progress record.

## 5. Why the shutdown design is already correct for workers

The session publishes the shutdown event *before* closing the bus, and the provider is asked to
settle *before* either. When Phase 2 adds workers, the same order holds with one addition:
`Task.cancel` (or the scope's own exit) must run between "stop accepting" and "settle", which is
where `ShutdownCoordinator.begin_drain()` already sits. No call site changes; only the provider's
`shutdown` body gains the scope join.
