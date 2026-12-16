//! Pure report period rules and life-like conversions.
//!
//! Reports open on fixed schedules relative to an observed calendar date:
//! weekly reports every Monday for the previous week, monthly reports on the
//! first day of the month for the previous month, and annual reviews on
//! December 15 for the current year.

use chrono::{Datelike, Days, NaiveDate, Weekday};
use serde::{Deserialize, Serialize};

pub const ANNUAL_REVIEW_OPEN_MONTH: u32 = 12;
pub const ANNUAL_REVIEW_OPEN_DAY: u32 = 15;
pub const ANNUAL_CARD_COUNT: usize = 9;
/// Stable theme keys of the nine annual review cards, in display order.
pub const ANNUAL_CARD_IDS: [&str; ANNUAL_CARD_COUNT] = [
    "cover",
    "highlights",
    "usage-time",
    "top-apps",
    "busiest-day",
    "rhythm",
    "keyboard",
    "mouse",
    "summary",
];
pub const KEYS_PER_BOOK_PAGE: i64 = 500;
pub const TRACK_LAP_METRES: f64 = 400.0;
pub const SCROLL_METRES_PER_TICK: f64 = 0.04;
pub const FLOOR_METRES: f64 = 3.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReportKind {
    Weekly,
    Monthly,
    Annual,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReportPeriod {
    /// `start` is the Monday of the reported week.
    Week(NaiveDate),
    /// `year` and `month` (1–12) of the reported month.
    Month(i32, u32),
    /// Calendar year of the reported annual review.
    Year(i32),
}

fn add_days(date: NaiveDate, days: u64) -> NaiveDate {
    date.checked_add_days(Days::new(days))
        .expect("date overflow")
}

impl ReportPeriod {
    /// Monday of the week containing `date`.
    pub fn week_start(date: NaiveDate) -> NaiveDate {
        let offset = match date.weekday() {
            Weekday::Mon => 0,
            Weekday::Tue => 1,
            Weekday::Wed => 2,
            Weekday::Thu => 3,
            Weekday::Fri => 4,
            Weekday::Sat => 5,
            Weekday::Sun => 6,
        };
        date.checked_sub_days(Days::new(offset))
            .expect("week start overflow")
    }

    pub fn month_start(year: i32, month: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(year, month, 1).expect("valid month")
    }

    pub fn next_month(year: i32, month: u32) -> (i32, u32) {
        if month == 12 {
            (year + 1, 1)
        } else {
            (year, month + 1)
        }
    }

    pub fn previous_month(year: i32, month: u32) -> (i32, u32) {
        if month == 1 {
            (year - 1, 12)
        } else {
            (year, month - 1)
        }
    }

    /// Inclusive first and last calendar day of the report.
    pub fn bounds(self) -> (NaiveDate, NaiveDate) {
        match self {
            Self::Week(monday) => (monday, add_days(monday, 6)),
            Self::Month(year, month) => {
                let start = Self::month_start(year, month);
                let (next_year, next_month) = Self::next_month(year, month);
                let next_start = Self::month_start(next_year, next_month);
                (start, next_start.pred_opt().expect("month end"))
            }
            Self::Year(year) => (
                Self::month_start(year, 1),
                Self::month_start(year, 12).with_day(31).expect("valid day"),
            ),
        }
    }

    /// First date on which the report may be opened.
    pub fn available_from(self) -> NaiveDate {
        match self {
            Self::Week(monday) => add_days(monday, 7),
            Self::Month(year, month) => {
                let (next_year, next_month) = Self::next_month(year, month);
                Self::month_start(next_year, next_month)
            }
            Self::Year(year) => {
                NaiveDate::from_ymd_opt(year, ANNUAL_REVIEW_OPEN_MONTH, ANNUAL_REVIEW_OPEN_DAY)
                    .expect("valid annual opening date")
            }
        }
    }

    pub fn is_available(self, as_of: NaiveDate) -> bool {
        as_of >= self.available_from()
    }

    pub fn kind(self) -> ReportKind {
        match self {
            Self::Week(_) => ReportKind::Weekly,
            Self::Month(..) => ReportKind::Monthly,
            Self::Year(_) => ReportKind::Annual,
        }
    }

    /// Most recent report of `kind` that is open on `as_of`.
    pub fn latest_available(kind: ReportKind, as_of: NaiveDate) -> Self {
        match kind {
            ReportKind::Weekly => {
                let this_monday = Self::week_start(as_of);
                Self::Week(
                    this_monday
                        .checked_sub_days(Days::new(7))
                        .expect("previous week"),
                )
            }
            ReportKind::Monthly => {
                let (year, month) = Self::previous_month(as_of.year(), as_of.month());
                Self::Month(year, month)
            }
            ReportKind::Annual => {
                let open = NaiveDate::from_ymd_opt(
                    as_of.year(),
                    ANNUAL_REVIEW_OPEN_MONTH,
                    ANNUAL_REVIEW_OPEN_DAY,
                )
                .expect("valid annual opening date");
                if as_of >= open {
                    Self::Year(as_of.year())
                } else {
                    Self::Year(as_of.year() - 1)
                }
            }
        }
    }
}

/// Keys translated to pages of a short book, rounded down.
pub fn keys_as_book_pages(keys: i64) -> i64 {
    keys.max(0) / KEYS_PER_BOOK_PAGE
}

/// Mouse distance in whole standard running-track laps.
pub fn mouse_track_laps(distance_mm: i64) -> f64 {
    distance_mm.max(0) as f64 / 1000.0 / TRACK_LAP_METRES
}

/// Wheel ticks translated to storey equivalents of scrolling.
pub fn scroll_floors(ticks: i64) -> f64 {
    ticks.max(0) as f64 * SCROLL_METRES_PER_TICK / FLOOR_METRES
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(year: i32, month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(year, month, day).unwrap()
    }

    #[test]
    fn weekly_report_opens_on_the_following_monday() {
        let monday = date(2026, 12, 7);
        assert_eq!(ReportPeriod::week_start(date(2026, 12, 9)), monday);
        assert_eq!(ReportPeriod::week_start(date(2026, 12, 13)), monday);
        assert_eq!(
            ReportPeriod::week_start(date(2026, 12, 14)),
            date(2026, 12, 14)
        );
        let report = ReportPeriod::Week(monday);
        assert_eq!(report.bounds(), (monday, date(2026, 12, 13)));
        assert_eq!(report.available_from(), date(2026, 12, 14));
        assert!(!report.is_available(date(2026, 12, 13)));
        assert!(report.is_available(date(2026, 12, 14)));
        assert_eq!(
            ReportPeriod::latest_available(ReportKind::Weekly, date(2026, 12, 13)),
            ReportPeriod::Week(date(2026, 11, 30))
        );
        assert_eq!(
            ReportPeriod::latest_available(ReportKind::Weekly, date(2026, 12, 14)),
            ReportPeriod::Week(monday)
        );
    }

    #[test]
    fn monthly_report_opens_on_the_first_of_the_next_month() {
        let report = ReportPeriod::Month(2026, 12);
        assert_eq!(report.bounds(), (date(2026, 12, 1), date(2026, 12, 31)));
        assert_eq!(report.available_from(), date(2027, 1, 1));
        assert!(!report.is_available(date(2026, 12, 31)));
        assert!(report.is_available(date(2027, 1, 1)));
        assert_eq!(
            ReportPeriod::latest_available(ReportKind::Monthly, date(2026, 12, 15)),
            ReportPeriod::Month(2026, 11)
        );
        assert_eq!(
            ReportPeriod::latest_available(ReportKind::Monthly, date(2027, 1, 1)),
            ReportPeriod::Month(2026, 12)
        );
        let leap = ReportPeriod::Month(2028, 2);
        assert_eq!(leap.bounds(), (date(2028, 2, 1), date(2028, 2, 29)));
    }

    #[test]
    fn annual_review_opens_on_december_fifteenth() {
        let review = ReportPeriod::Year(2026);
        assert_eq!(review.bounds(), (date(2026, 1, 1), date(2026, 12, 31)));
        assert_eq!(review.available_from(), date(2026, 12, 15));
        assert!(!review.is_available(date(2026, 12, 14)));
        assert!(review.is_available(date(2026, 12, 15)));
        assert_eq!(
            ReportPeriod::latest_available(ReportKind::Annual, date(2026, 12, 14)),
            ReportPeriod::Year(2025)
        );
        assert_eq!(
            ReportPeriod::latest_available(ReportKind::Annual, date(2026, 12, 15)),
            ReportPeriod::Year(2026)
        );
        assert_eq!(ANNUAL_CARD_COUNT, 9);
        assert_eq!(ANNUAL_CARD_IDS.len(), ANNUAL_CARD_COUNT);
        assert!(ANNUAL_CARD_IDS.iter().all(|id| !id.is_empty()));
    }

    #[test]
    fn life_conversions_round_conservatively_and_ignore_negative_values() {
        assert_eq!(keys_as_book_pages(999), 1);
        assert_eq!(keys_as_book_pages(1_000), 2);
        assert_eq!(keys_as_book_pages(-5), 0);
        assert!((mouse_track_laps(400_000) - 1.0).abs() < 1e-9);
        assert!((mouse_track_laps(1_000) - 0.0025).abs() < 1e-9);
        assert_eq!(mouse_track_laps(-1), 0.0);
        assert!((scroll_floors(75) - 1.0).abs() < 1e-9);
        assert_eq!(scroll_floors(-2), 0.0);
    }
}
