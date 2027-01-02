# Phase 2.3 — the deterministic download progress model

Phase 2.3 adds the measurement half of the HTTP download domain: how many bytes arrived, how many
were expected, and — when the total is known and consistent — an exact permille. **It measures
nothing.** No socket is read, no file is opened, no counter is sampled, no clock is consulted, no
event is emitted, and no speed or time estimate is computed. A caller hands the model two numbers
and gets a deterministic answer.

The phase plan it belongs to is [`phase2-plan.md`](phase2-plan.md); this document is the record of
what Phase 2.3 actually shipped.

## 1. What exists

| Concern | Where | Notes |
| --- | --- | --- |
| Measurement | `bloodflow.core.Progress` | `received: u64`, `expected: Option<u64>`, `Copy`, immutable |
| Initial value | `Progress.initial(expected)` | nothing received; the total as the caller knows it |
| Total known? | `Progress.is_total_known(p)` | false while the size is unknown — never a sentinel |
| Complete? | `Progress.is_complete(p)` | `received == expected`, including `0 == 0` |
| Reportable? | `Progress.can_report_progress(p)` | total known **and** `received <= expected` |
| Percentage | `Progress.permille(p)` | `Option<u64>` in `0..=1000`; `None` when none can be derived |
| Validation | `Progress.issues(p)`, `Progress.validate(p)` | the Phase 2.1 convention: report everything, fail with the first |
| Reused Phase 1 types | `bloodflow.core.EngineError`, `bloodflow.core.ErrorCode` | no second error model |

`bloodflow.core` still declares no capability and depends on nothing, so the model cannot reach a host
service by accident. Phase 2.1's request contract and Phase 2.2's state model are untouched.

## 2. Numeric representation and precision

The model is integer-only. There is no floating-point value anywhere, and no rounding step that a
platform could disagree about.

| Property | Decision |
| --- | --- |
| Representation | `u64` bytes received, `Option<u64>` bytes expected |
| Percentage unit | permille — tenths of a percent, `0..=1000`, matching Phase 1's `progress_permille` wording |
| Rounding | half up: `1` of `2` is `500`, `2` of `3` is `667`, `1` of `2_000` is `1`, `1` of `3_000` is `0` |
| Range | the whole `u64` range, exactly — the product is formed as a 128-bit intermediate with `std.u64.mul_wide` and divided with `std.u64.div_rem_wide` |
| Negative values | unrepresentable: `u64`'s lowest value is zero, so a negative count is a state the type cannot hold rather than a value that must be rejected |
| Overflow | impossible for consistent data: the high half of `received * 1000` is below `received`, which is at most the total |

The 128-bit step is not decoration. The Phase 1 helper guards its multiplication by refusing to
compute above `u64::MAX / 1000` and answering `1000` instead, which throws away a real answer for
any transfer above roughly 18 petabytes. `Progress` computes the true value at any size:
`9_223_372_036_854_775_807` of `std.u64.MAX` is `500` permille, and `std.u64.MAX` of `std.u64.MAX` is
`1000` — the same numbers the tests pin.

## 3. Rules and their behaviour

| Input | Behaviour |
| --- | --- |
| unknown total, `received = 0` | valid; `permille` is `None` — the percentage stays explicitly unknown |
| unknown total, `received > 0` | valid; `permille` is still `None` |
| known total, `received < expected` | valid; `permille` in `1..=999` |
| `received == expected > 0` | valid; `permille` is `1000` |
| `received == expected == 0` | valid; the zero-byte rule below applies |
| `received > expected` | **refused**: `invalid_argument`, not retryable, `permille` is `None` |
| `expected == 0`, `received > 0` | refused by the same rule |

**The zero-byte rule.** A stated total of zero means nothing can be received, so the measurement is
complete the moment it exists: `is_complete()` is true and `permille()` reports `1000` — complete,
not `0 / 0`. The division is never reached; the branch is explicit in the code and pinned by a test.
Phase 2.1's request contract already refuses a *request* that states an expected length of zero, so
this case describes a response the server measured at zero bytes, not a caller's guess.

**Refusals are not clamps.** An overshoot does not become `1000`, and an unknown total does not
become `0`. The model reports that it cannot answer, and `issues` says why, with the message
`received bytes must not exceed the expected total`.

## 4. Relationship to `TaskSnapshot.progress_permille`

Phase 1 shipped `TaskSnapshot.progress_permille`, and this phase does **not** change it: its
behaviour and its tests are part of the Phase 1 contract, and rewriting them is not a progress
model's business. The two deliberately differ on bad data:

| | `TaskSnapshot.progress_permille` | `Progress.permille` |
| --- | --- | --- |
| input | a snapshot the provider reported | a measurement a caller supplies |
| `received > total` | clamped to `1000` | `None`, and `issues` reports a failure |
| `total == 0` | `None` | `1000`, documented as complete |
| huge totals | guarded, may answer `1000` early | exact across the whole `u64` range |
| purpose | permissive reporting for a live task | the validating domain model |

Relating the two — a snapshot exposing a `Progress`, or a provider rejecting its own overshoot
before publishing — belongs to the phase that runs transfers. This phase states the seam instead of
guessing at it.

## 5. What this phase does not do

No HTTP request or networking, no TCP or TLS, no file reading or writing, no download execution, no
progress events or streaming, no concurrent workers, no UI, no speed or ETA calculation, no retry or
resume execution, no persistent storage, no torrent progress, no external dependency. There is no
timer in the model, so "how fast" is not a question it can be asked.

## 6. Tests

`bloodflow/core/src/progress_tests.blood`, 11 cases:

- **initial state** with a known total and with an unknown one, including that an unknown total is
  valid but unreportable;
- **partial progress** at several ratios, including `250/1000`, `1/8`, `3/8` and `999/1000`;
- **rounding** half up versus down (`1/3`, `2/3`, `1/2000`, `1/3000`);
- **completion** at `1000` permille, and the zero-byte rule with no division by zero;
- **overshoot** refused with the exact `invalid_argument` code, message and `describe()` text, and
  no clamped percentage;
- **zero total with received bytes**, refused by the same rule;
- **negative values** documented as unrepresentable, with zero asserted as the floor;
- **the full `u64` range**, including the case the Phase 1 guard cannot answer exactly;
- **repeated calculations** — the same measurement answers identically twice, and the same invalid
  measurement reports the same failure twice.

Workspace total: **150 tests** (139 before this phase).

## 7. Verification

The existing `.github/workflows/blood-ci.yml` was reused unchanged: workspace `load`, `check`,
`lint`, the whole test suite, both program entries twice for byte-identical determinism, and
`build`, on `ubuntu-24.04` with the pinned Blood `0.0.28` toolchain.

Phase 2.1's request contract and Phase 2.2's state model were confirmed present and green before
this phase began, and no other package was modified.
