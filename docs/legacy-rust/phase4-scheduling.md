# Phase 4 scheduling

> **ARCHIVED — describes the retired Rust implementation.**
>
> Active development of BloodFlow is the Blood workspace in [`blood/`](../../blood/workspace.blood).
> This document is kept as a historical record: it is not maintained, and it describes no shipped
> feature. See [`LEGACY-RUST.md`](../../LEGACY-RUST.md) for what was archived and where it lives.

## Persistence and planning

Phase 4 schedules are stored in the additive `download_schedules` SQLite table.
The existing download-task table is not rewritten. A schedule can target one
task or a queue, and supports one-time, daily and weekly occurrences in its
configured timezone.

`nexus-core::phase4_schedule` is a pure planner. It does not own a timer or
perform I/O. It returns one due occurrence instead of a catch-up sequence,
calculates upcoming occurrences in timestamp/ID order, and applies quiet hours
to start/resume actions. Pause actions remain on time.

## Worker execution

The desktop worker loads saved schedules at startup and checks them on a
one-second timer with delayed missed-tick handling. After an action succeeds,
the worker persists the execution instant as `last_run_at`. This prevents a
restart or a delayed worker from replaying every missed recurrence.

Task start/resume uses the existing engine resume path. Pause applies to active
tasks. Queue start and queue resume use the pure queue planners, so global and
per-queue concurrency limits remain in force. Pausing a queue pauses its active
tasks and marks the queue paused; starting or resuming a queue makes it active
before selecting work.

The worker publishes schedule failures as a notice and logs them without
including download URLs or credentials. Engine events remain the source of
subsequent task-status updates.

## Queue bandwidth execution

Queue bandwidth allocations are applied at the engine boundary for both HTTP
and BitTorrent. The periodic planner reserves budget for active tasks before
allocating new starts, and reapplies shares when queue membership or limits
change. Manual, remote and scheduled resumes use the same queue-aware path so
a recovered task does not briefly resume with an unlimited queue limiter.
HTTP composes the queue limiter with its global and per-download limiters;
BitTorrent composes the queue share with its session-wide download cap. A
zero allocation is never interpreted as unlimited: work without a share is
left queued or paused instead.

Rates are derived from persisted queues, queue items, task priorities and
current lifecycle state rather than stored as a second source of truth. Startup
recovery pauses interrupted work; the next queue-aware resume reconstructs the
allocation before starting it. Real-swarm throughput and restart behavior still
require hands-on validation.

## Current boundary

The runtime executor, pure planners, persisted schedule controls and queue-rate
planners are implemented. Hands-on UI, HTTP throughput and real BitTorrent
acceptance are still required; the presence of controls is not a claim of
completed manual testing. Browser submissions and notification delivery have
separate integration boundaries documented in `browser-integration.md`.
Authenticated-download transfer remains outside the current browser flow.
