//! Timed pause scheduling rules.
//!
//! A bounded pause stores an absolute deadline (Unix milliseconds). Tracking
//! resumes automatically once the clock reaches that deadline; manual resume
//! clears it early.

use crate::day_boundary::DayBoundary;
use chrono::{Local, TimeZone, Timelike};
use serde::{Deserialize, Serialize};

pub const THIRTY_MINUTES_MS: i64 = 30 * 60_000;
pub const ONE_HOUR_MS: i64 = 60 * 60_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PauseDuration {
    ThirtyMinutes,
    OneHour,
    UntilTomorrow,
}

/// Absolute deadline for a pause started at `now_ms`.
///
/// "Until tomorrow" means the start of the next logical day under `boundary`
/// in local time. Invalid local timestamps fall back to a fixed 24-hour window.
pub fn pause_deadline_ms(now_ms: i64, duration: PauseDuration, boundary: DayBoundary) -> i64 {
    match duration {
        PauseDuration::ThirtyMinutes => now_ms.saturating_add(THIRTY_MINUTES_MS),
        PauseDuration::OneHour => now_ms.saturating_add(ONE_HOUR_MS),
        PauseDuration::UntilTomorrow => {
            let local = match Local.timestamp_millis_opt(now_ms).single() {
                Some(value) => value,
                None => return now_ms.saturating_add(86_400_000),
            };
            let time = local.time();
            let today = local.date_naive();
            let next_day = boundary
                .logical_day(today, time)
                .checked_add_signed(chrono::Duration::days(1))
                .unwrap_or(today);
            let deadline_time = chrono::NaiveTime::from_hms_opt(
                u32::from(boundary.hour()),
                u32::from(boundary.minute()),
                0,
            )
            .expect("valid day boundary");
            Local
                .from_local_datetime(&next_day.and_time(deadline_time))
                .earliest()
                .map_or(now_ms.saturating_add(86_400_000), |value| {
                    value.timestamp_millis()
                })
        }
    }
}

/// Whether tracking should resume at `now_ms` given an optional pause deadline.
pub fn pause_expired(deadline_ms: Option<i64>, now_ms: i64) -> bool {
    deadline_ms.is_some_and(|deadline| now_ms >= deadline)
}

/// Remaining pause duration, never negative.
pub fn remaining_pause_ms(deadline_ms: Option<i64>, now_ms: i64) -> i64 {
    deadline_ms.map_or(0, |deadline| deadline.saturating_sub(now_ms).max(0))
}

/// Local clock hour/minute helper used for display and tests.
pub fn local_minutes_of_day(now_ms: i64) -> Option<u32> {
    Local
        .timestamp_millis_opt(now_ms)
        .single()
        .map(|value| value.hour() * 60 + value.minute())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_durations_add_exact_windows() {
        let now = 1_800_000_000_000;
        assert_eq!(
            pause_deadline_ms(now, PauseDuration::ThirtyMinutes, DayBoundary::default()),
            now + 1_800_000
        );
        assert_eq!(
            pause_deadline_ms(now, PauseDuration::OneHour, DayBoundary::default()),
            now + 3_600_000
        );
        assert_eq!(
            pause_deadline_ms(i64::MAX, PauseDuration::OneHour, DayBoundary::default()),
            i64::MAX
        );
    }

    #[test]
    fn until_tomorrow_uses_the_next_boundary_and_is_in_the_future() {
        let now = Local
            .with_ymd_and_hms(2026, 12, 15, 23, 30, 0)
            .single()
            .unwrap()
            .timestamp_millis();
        let deadline = pause_deadline_ms(now, PauseDuration::UntilTomorrow, DayBoundary::default());
        assert!(deadline > now);
        let local = Local.timestamp_millis_opt(deadline).single().unwrap();
        assert_eq!((local.hour(), local.minute()), (0, 0));
        assert_eq!(
            local.date_naive(),
            chrono::NaiveDate::from_ymd_opt(2026, 12, 16).unwrap()
        );

        let boundary = DayBoundary::from_hhmm(4, 0);
        let early = Local
            .with_ymd_and_hms(2026, 12, 16, 3, 0, 0)
            .single()
            .unwrap()
            .timestamp_millis();
        let deadline = pause_deadline_ms(early, PauseDuration::UntilTomorrow, boundary);
        let local = Local.timestamp_millis_opt(deadline).single().unwrap();
        assert_eq!((local.hour(), local.minute()), (4, 0));
        assert_eq!(
            local.date_naive(),
            chrono::NaiveDate::from_ymd_opt(2026, 12, 16).unwrap()
        );
    }

    #[test]
    fn expiry_and_remaining_follow_the_deadline() {
        assert!(!pause_expired(None, 100));
        assert!(!pause_expired(Some(200), 100));
        assert!(pause_expired(Some(100), 100));
        assert_eq!(remaining_pause_ms(Some(250), 100), 150);
        assert_eq!(remaining_pause_ms(Some(50), 100), 0);
        assert_eq!(remaining_pause_ms(None, 100), 0);
        assert!(local_minutes_of_day(1_800_000_000_000).is_some());
    }
}
