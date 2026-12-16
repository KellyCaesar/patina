//! Configurable statistics day boundary.
//!
//! The default day starts at 00:00. A custom start (for example 04:00) assigns
//! local clock times before the boundary to the previous logical day.

use chrono::{Duration, NaiveDate, NaiveTime, Timelike};

pub const DEFAULT_DAY_START_MINUTES: u16 = 0;
pub const MAX_DAY_START_MINUTES: u16 = 1439;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DayBoundary {
    pub minutes: u16,
}

impl Default for DayBoundary {
    fn default() -> Self {
        Self::from_minutes(DEFAULT_DAY_START_MINUTES)
    }
}

impl DayBoundary {
    pub fn from_minutes(minutes: u16) -> Self {
        Self {
            minutes: minutes.min(MAX_DAY_START_MINUTES),
        }
    }

    pub fn from_hhmm(hour: u8, minute: u8) -> Self {
        Self::from_minutes(u16::from(hour.min(23)) * 60 + u16::from(minute.min(59)))
    }

    pub fn hour(self) -> u8 {
        (self.minutes / 60) as u8
    }

    pub fn minute(self) -> u8 {
        (self.minutes % 60) as u8
    }

    /// Parse `HH:MM`; out-of-range or malformed values fall back to 00:00.
    pub fn parse(raw: &str) -> Self {
        let Some((hour, minute)) = raw.trim().split_once(':') else {
            return Self::default();
        };
        match (hour.parse::<u8>(), minute.parse::<u8>()) {
            (Ok(hour), Ok(minute)) if hour < 24 && minute < 60 => Self::from_hhmm(hour, minute),
            _ => Self::default(),
        }
    }

    pub fn format(self) -> String {
        format!("{:02}:{:02}", self.hour(), self.minute())
    }

    /// Logical day for a local wall-clock timestamp.
    pub fn logical_day(self, local_date: NaiveDate, local_time: NaiveTime) -> NaiveDate {
        let minute_of_day = local_time.hour() * 60 + local_time.minute();
        if minute_of_day < u32::from(self.minutes) {
            local_date
                .checked_sub_signed(Duration::days(1))
                .unwrap_or(local_date)
        } else {
            local_date
        }
    }

    /// Local wall-clock interval `[start, end)` of a logical day, including
    /// days when the start crosses midnight.
    pub fn wall_clock_range(self, day: NaiveDate) -> (NaiveDate, NaiveTime, NaiveDate, NaiveTime) {
        let start_time =
            NaiveTime::from_hms_opt(u32::from(self.hour()), u32::from(self.minute()), 0)
                .expect("valid boundary time");
        let next = day.checked_add_signed(Duration::days(1)).unwrap_or(day);
        if self.minutes == 0 {
            (day, start_time, next, start_time)
        } else {
            (day, start_time, next, start_time)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(year: i32, month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(year, month, day).unwrap()
    }

    #[test]
    fn default_is_midnight_and_custom_parses_four_am() {
        let boundary = DayBoundary::default();
        assert_eq!(boundary.format(), "00:00");
        assert_eq!(DayBoundary::parse("04:00"), DayBoundary::from_minutes(240));
        assert_eq!(DayBoundary::parse("4:5"), DayBoundary::from_minutes(245));
        assert_eq!(DayBoundary::parse("24:00"), DayBoundary::default());
        assert_eq!(DayBoundary::parse("bad"), DayBoundary::default());
        assert_eq!(DayBoundary::from_minutes(2000).minutes, 1439);
        assert_eq!(DayBoundary::from_hhmm(30, 99).format(), "23:59");
    }

    #[test]
    fn evening_before_custom_boundary_belongs_to_the_previous_day() {
        let boundary = DayBoundary::from_hhmm(4, 0);
        let today = date(2026, 12, 16);
        assert_eq!(
            boundary.logical_day(today, NaiveTime::from_hms_opt(3, 59, 59).unwrap()),
            date(2026, 12, 15)
        );
        assert_eq!(
            boundary.logical_day(today, NaiveTime::from_hms_opt(4, 0, 0).unwrap()),
            today
        );
        assert_eq!(
            boundary.logical_day(today, NaiveTime::from_hms_opt(23, 30, 0).unwrap()),
            today
        );
        assert_eq!(
            DayBoundary::default().logical_day(today, NaiveTime::from_hms_opt(0, 0, 0).unwrap()),
            today
        );
    }

    #[test]
    fn wall_clock_range_starts_at_the_boundary_and_spans_one_day() {
        let boundary = DayBoundary::from_hhmm(4, 30);
        let day = date(2026, 12, 15);
        let (start_date, start_time, end_date, end_time) = boundary.wall_clock_range(day);
        assert_eq!(start_date, day);
        assert_eq!(start_time, NaiveTime::from_hms_opt(4, 30, 0).unwrap());
        assert_eq!(end_date, date(2026, 12, 16));
        assert_eq!(end_time, start_time);
    }
}
