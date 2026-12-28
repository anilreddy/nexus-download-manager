//! Deterministic, timezone-aware occurrence planning for Phase 4 schedules.
//!
//! This module is deliberately pure. It does not own a timer, perform I/O, or
//! execute download actions. The worker can persist the returned occurrence
//! and decide how to handle a missed run after restart.

use crate::{
    Phase4Error, QuietHours, Recurrence, Schedule, ScheduleAction, ScheduleTarget, Timestamp,
    Weekday,
};
use jiff::{
    Timestamp as JiffTimestamp, ToSpan, Zoned, civil::Weekday as JiffWeekday, tz::TimeZone,
};
use uuid::Uuid;

const MAX_DATE_STEPS: usize = 3_660;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ScheduledOccurrence {
    pub id: Uuid,
    pub target: ScheduleTarget,
    pub action: ScheduleAction,
    pub run_at: Timestamp,
    pub timezone: String,
    /// True when this occurrence is in the past at the planning instant.
    pub missed: bool,
}

impl ScheduledOccurrence {
    fn new(schedule: &Schedule, run_at: Timestamp, now: Timestamp) -> Self {
        Self {
            id: schedule.id,
            target: schedule.target,
            action: schedule.action,
            run_at,
            timezone: schedule.timezone.clone(),
            missed: run_at < now,
        }
    }
}

/// Return the first occurrence strictly after `after`, or `None` when a
/// one-time schedule has already passed or the schedule is disabled.
pub fn next_occurrence_after(
    schedule: &Schedule,
    after: Timestamp,
) -> Result<Option<Timestamp>, Phase4Error> {
    if !schedule.enabled {
        return Ok(None);
    }
    next_occurrence_from(schedule, after, false)
}

/// Return the earliest enabled occurrence that is due at `now`.
///
/// A recurring schedule resumes after `last_run_at`; a new schedule starts at
/// its initial `run_at`. Only one occurrence is returned, so a restart cannot
/// cause a catch-up storm of every missed daily or weekly run.
pub fn due_occurrence(
    schedule: &Schedule,
    now: Timestamp,
) -> Result<Option<ScheduledOccurrence>, Phase4Error> {
    if !schedule.enabled {
        return Ok(None);
    }
    let (after, inclusive) = match schedule.last_run_at {
        Some(last_run) => (last_run, false),
        None => (schedule.run_at, true),
    };
    let Some(run_at) = next_occurrence_from(schedule, after, inclusive)? else {
        return Ok(None);
    };
    if run_at > now {
        return Ok(None);
    }
    Ok(Some(ScheduledOccurrence::new(schedule, run_at, now)))
}

/// Return future occurrences in deterministic timestamp/ID order. Due and
/// missed occurrences are intentionally excluded; use [`due_occurrence`] for
/// restart recovery and this function for the upcoming-task display.
pub fn upcoming_occurrences(
    schedules: &[Schedule],
    now: Timestamp,
    limit: usize,
) -> Result<Vec<ScheduledOccurrence>, Phase4Error> {
    if limit == 0 {
        return Ok(Vec::new());
    }
    let mut result = Vec::new();
    for schedule in schedules {
        if let Some(run_at) = next_occurrence_after(schedule, now)? {
            result.push(ScheduledOccurrence::new(schedule, run_at, now));
        }
    }
    result.sort_by(|left, right| {
        left.run_at
            .cmp(&right.run_at)
            .then_with(|| left.id.cmp(&right.id))
    });
    result.truncate(limit);
    Ok(result)
}

/// Test quiet hours in the schedule's own timezone. Start and resume actions
/// are deferred to the end of quiet hours; pause actions still run on time so
/// a quiet period can reduce network activity immediately.
pub fn is_quiet(schedule: &Schedule, at: Timestamp) -> Result<bool, Phase4Error> {
    let Some(quiet) = schedule.quiet_hours else {
        return Ok(false);
    };
    let timezone = timezone(schedule)?;
    let zoned = timestamp_to_jiff(at)?.to_zoned(timezone);
    Ok(quiet.contains(local_minute(&zoned)))
}

fn next_occurrence_from(
    schedule: &Schedule,
    after: Timestamp,
    inclusive: bool,
) -> Result<Option<Timestamp>, Phase4Error> {
    schedule.validate()?;
    let timezone = timezone(schedule)?;
    if matches!(schedule.recurrence, Recurrence::Once) {
        let candidate = timestamp_to_jiff(schedule.run_at)?.to_zoned(timezone.clone());
        let candidate = defer_quiet(schedule, candidate, &timezone)?;
        let candidate = Timestamp::from_unix_millis(candidate.timestamp().as_millisecond());
        let matches = if inclusive {
            candidate >= after
        } else {
            candidate > after
        };
        return Ok(matches.then_some(candidate));
    }

    let anchor = timestamp_to_jiff(schedule.run_at)?.to_zoned(timezone.clone());
    let after_zoned = timestamp_to_jiff(after)?.to_zoned(timezone.clone());
    let mut date = if after < schedule.run_at {
        anchor.date()
    } else {
        after_zoned.date()
    };
    let time = anchor.time();

    for _ in 0..MAX_DATE_STEPS {
        let matches_recurrence = match schedule.recurrence {
            Recurrence::Once => false,
            Recurrence::Daily => true,
            Recurrence::Weekly { weekday } => date.weekday() == jiff_weekday(weekday),
        };
        if matches_recurrence {
            let candidate = date
                .at(
                    time.hour(),
                    time.minute(),
                    time.second(),
                    time.subsec_nanosecond(),
                )
                .to_zoned(timezone.clone())?;
            let candidate = defer_quiet(schedule, candidate, &timezone)?;
            let candidate = Timestamp::from_unix_millis(candidate.timestamp().as_millisecond());
            let after_matches = if inclusive {
                candidate >= after
            } else {
                candidate > after
            };
            if candidate >= schedule.run_at && after_matches {
                return Ok(Some(candidate));
            }
        }
        date = date
            .checked_add(1.days())
            .map_err(|_| Phase4Error::ScheduleCalculationFailed)?;
    }
    Err(Phase4Error::ScheduleCalculationFailed)
}

fn defer_quiet(
    schedule: &Schedule,
    mut candidate: Zoned,
    timezone: &TimeZone,
) -> Result<Zoned, Phase4Error> {
    if schedule.action == ScheduleAction::Pause {
        return Ok(candidate);
    }
    let Some(quiet) = schedule.quiet_hours else {
        return Ok(candidate);
    };
    // Normally one deferral is enough. The bound also protects against a
    // pathological timezone transition that repeatedly moves a local time.
    for _ in 0..4 {
        let Some(end) = quiet_end(&candidate, quiet, timezone)? else {
            return Ok(candidate);
        };
        candidate = end;
    }
    Err(Phase4Error::ScheduleCalculationFailed)
}

fn quiet_end(
    candidate: &Zoned,
    quiet: QuietHours,
    timezone: &TimeZone,
) -> Result<Option<Zoned>, Phase4Error> {
    let minute = local_minute(candidate);
    if !quiet.contains(minute) {
        return Ok(None);
    }
    let date = candidate.date();
    let crosses_midnight = quiet.start_minute > quiet.end_minute;
    let end_date = if crosses_midnight && minute >= quiet.start_minute {
        date.checked_add(1.days())
            .map_err(|_| Phase4Error::ScheduleCalculationFailed)?
    } else {
        date
    };
    let hour =
        i8::try_from(quiet.end_minute / 60).map_err(|_| Phase4Error::ScheduleCalculationFailed)?;
    let minute =
        i8::try_from(quiet.end_minute % 60).map_err(|_| Phase4Error::ScheduleCalculationFailed)?;
    Ok(Some(
        end_date.at(hour, minute, 0, 0).to_zoned(timezone.clone())?,
    ))
}

fn local_minute(zoned: &Zoned) -> u16 {
    let time = zoned.time();
    (i32::from(time.hour()) * 60 + i32::from(time.minute())) as u16
}

fn timezone(schedule: &Schedule) -> Result<TimeZone, Phase4Error> {
    TimeZone::get(schedule.timezone.as_str())
        .map_err(|_| Phase4Error::InvalidTimezone(schedule.timezone.clone()))
}

fn timestamp_to_jiff(timestamp: Timestamp) -> Result<JiffTimestamp, Phase4Error> {
    JiffTimestamp::from_nanosecond(i128::from(timestamp.as_unix_millis()) * 1_000_000)
        .map_err(|_| Phase4Error::ScheduleOutOfRange)
}

fn jiff_weekday(weekday: Weekday) -> JiffWeekday {
    match weekday {
        Weekday::Monday => JiffWeekday::Monday,
        Weekday::Tuesday => JiffWeekday::Tuesday,
        Weekday::Wednesday => JiffWeekday::Wednesday,
        Weekday::Thursday => JiffWeekday::Thursday,
        Weekday::Friday => JiffWeekday::Friday,
        Weekday::Saturday => JiffWeekday::Saturday,
        Weekday::Sunday => JiffWeekday::Sunday,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn instant(value: &str) -> Timestamp {
        let parsed = value.parse::<JiffTimestamp>().unwrap();
        Timestamp::from_unix_millis(parsed.as_millisecond())
    }

    fn schedule(run_at: &str, timezone: &str) -> Schedule {
        Schedule::new(
            ScheduleTarget::Queue(Uuid::nil()),
            ScheduleAction::Start,
            instant(run_at),
            timezone,
        )
        .unwrap()
    }

    #[test]
    fn one_time_occurrences_distinguish_upcoming_and_missed() {
        let schedule = schedule("2024-01-01T09:00:00Z", "UTC");
        let run_at = instant("2024-01-01T09:00:00Z");
        assert_eq!(
            next_occurrence_after(&schedule, instant("2024-01-01T08:00:00Z")).unwrap(),
            Some(run_at)
        );
        assert_eq!(next_occurrence_after(&schedule, run_at).unwrap(), None);
        let due = due_occurrence(&schedule, instant("2024-01-01T10:00:00Z"))
            .unwrap()
            .unwrap();
        assert!(due.missed);
        assert_eq!(due.run_at, run_at);
    }

    #[test]
    fn daily_recurrence_uses_local_time_across_dst() {
        let mut schedule = schedule("2024-03-09T09:00:00-05:00", "America/New_York");
        schedule.recurrence = Recurrence::Daily;
        let next = next_occurrence_after(&schedule, instant("2024-03-09T10:00:00-05:00"))
            .unwrap()
            .unwrap();
        assert_eq!(next, instant("2024-03-10T09:00:00-04:00"));
    }

    #[test]
    fn weekly_recurrence_honours_the_requested_weekday() {
        let mut schedule = schedule("2024-01-01T09:00:00Z", "UTC");
        schedule.recurrence = Recurrence::Weekly {
            weekday: Weekday::Friday,
        };
        let next = next_occurrence_after(&schedule, instant("2024-01-01T10:00:00Z"))
            .unwrap()
            .unwrap();
        assert_eq!(next, instant("2024-01-05T09:00:00Z"));
    }

    #[test]
    fn quiet_hours_defer_start_but_not_pause() {
        let mut schedule = schedule("2024-01-01T23:00:00Z", "UTC");
        schedule.quiet_hours = Some(QuietHours {
            start_minute: 22 * 60,
            end_minute: 6 * 60,
        });
        let next = next_occurrence_after(&schedule, instant("2024-01-01T22:30:00Z"))
            .unwrap()
            .unwrap();
        assert_eq!(next, instant("2024-01-02T06:00:00Z"));
        schedule.action = ScheduleAction::Pause;
        let next = next_occurrence_after(&schedule, instant("2024-01-01T22:30:00Z"))
            .unwrap()
            .unwrap();
        assert_eq!(next, instant("2024-01-01T23:00:00Z"));
    }

    #[test]
    fn upcoming_is_sorted_limited_and_invalid_timezones_are_errors() {
        let mut later = schedule("2024-01-02T09:00:00Z", "UTC");
        later.id = Uuid::from_u128(2);
        let mut earlier = schedule("2024-01-01T09:00:00Z", "UTC");
        earlier.id = Uuid::from_u128(1);
        let upcoming =
            upcoming_occurrences(&[later, earlier], instant("2023-12-31T09:00:00Z"), 1).unwrap();
        assert_eq!(upcoming.len(), 1);
        assert_eq!(upcoming[0].id, Uuid::from_u128(1));

        let mut invalid = schedule("2024-01-01T09:00:00Z", "Not/AZone");
        invalid.recurrence = Recurrence::Daily;
        assert!(matches!(
            next_occurrence_after(&invalid, instant("2023-12-31T09:00:00Z")),
            Err(Phase4Error::InvalidTimezone(_))
        ));
    }
}
