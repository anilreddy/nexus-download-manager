# Phase 4 scheduling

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

## Current boundary

The runtime executor and pure planners are implemented. Schedule editing and
schedule status controls still need to be exposed in the native settings UI;
the persistence API alone is not a claim of completed hands-on UI acceptance.
Browser submissions, notification delivery and authenticated-download transfer
have separate integration boundaries documented in `browser-integration.md`.
