//! Pure companion mode rules: original mascot states, time-of-day greeting
//! buckets and milestone day selection. Companion content is only selectable
//! while the opt-in companion mode is enabled.

use chrono::{Datelike, NaiveDate};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompanionState {
    Greeting,
    Reading,
    Thinking,
    Celebrating,
    Resting,
    GoodNight,
}

impl CompanionState {
    pub const ALL: [CompanionState; 6] = [
        CompanionState::Greeting,
        CompanionState::Reading,
        CompanionState::Thinking,
        CompanionState::Celebrating,
        CompanionState::Resting,
        CompanionState::GoodNight,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GreetingSlot {
    Dawn,
    Morning,
    Afternoon,
    Evening,
    LateNight,
}

/// Local hour 0–23 mapped to a greeting bucket.
pub fn greeting_slot(hour: u8) -> GreetingSlot {
    match hour {
        5..=8 => GreetingSlot::Dawn,
        9..=11 => GreetingSlot::Morning,
        12..=17 => GreetingSlot::Afternoon,
        18..=22 => GreetingSlot::Evening,
        _ => GreetingSlot::LateNight,
    }
}

/// Default state before an event requires another role.
pub fn default_state(slot: GreetingSlot, companion_enabled: bool) -> Option<CompanionState> {
    companion_enabled.then_some(match slot {
        GreetingSlot::Dawn | GreetingSlot::Morning => CompanionState::Greeting,
        GreetingSlot::Afternoon => CompanionState::Reading,
        GreetingSlot::Evening => CompanionState::Thinking,
        GreetingSlot::LateNight => CompanionState::GoodNight,
    })
}

/// Whole days between the first meeting date and `today` (never negative).
pub fn days_together(first_day: NaiveDate, today: NaiveDate) -> i64 {
    (today - first_day).num_days().max(0)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpecialDay {
    Birthday {
        month: u32,
        day: u32,
    },
    Festival {
        month: u32,
        day: u32,
        label: &'static str,
    },
    Anniversary(i64),
}

/// Fixed festival moments recognized by the companion decoration rules.
pub fn festival_on(date: NaiveDate) -> Option<&'static str> {
    match (date.month(), date.day()) {
        (1, 1) => Some("new-year"),
        (10, 24) => Some("programmers-day"),
        _ => None,
    }
}

/// Select the highest-priority special occasion for `date`.
pub fn special_day(
    date: NaiveDate,
    first_day: NaiveDate,
    birthday: Option<(u32, u32)>,
) -> Option<SpecialDay> {
    let days = days_together(first_day, date);
    if days > 0 && date.month() == first_day.month() && date.day() == first_day.day() {
        return Some(SpecialDay::Anniversary(days));
    }
    if let Some((month, day)) = birthday {
        if date.month() == month && date.day() == day {
            return Some(SpecialDay::Birthday { month, day });
        }
    }
    festival_on(date).map(|label| SpecialDay::Festival {
        month: date.month(),
        day: date.day(),
        label,
    })
}

/// Milestones celebrated once when reached: 100 and 365 days together.
pub fn milestone_days(days: i64) -> bool {
    matches!(days, 100 | 365)
}

/// Number of rotating daily copy entries referenced by stable keys.
pub const DAILY_MESSAGE_COUNT: usize = 12;

/// Stable key for the daily companion copy on `date`, rotating by calendar day.
/// The UI maps the returned key to localized text; the rotation is deterministic
/// so the same date always shows the same copy on every platform.
pub fn daily_message_key(date: NaiveDate) -> String {
    let ordinal = date
        .num_days_from_ce()
        .rem_euclid(DAILY_MESSAGE_COUNT as i32) as usize;
    format!("companion.daily.{:02}", ordinal + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(year: i32, month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(year, month, day).unwrap()
    }

    #[test]
    fn six_original_states_and_hour_buckets_are_complete() {
        assert_eq!(CompanionState::ALL.len(), 6);
        assert_eq!(greeting_slot(5), GreetingSlot::Dawn);
        assert_eq!(greeting_slot(11), GreetingSlot::Morning);
        assert_eq!(greeting_slot(12), GreetingSlot::Afternoon);
        assert_eq!(greeting_slot(22), GreetingSlot::Evening);
        assert_eq!(greeting_slot(23), GreetingSlot::LateNight);
        assert_eq!(greeting_slot(4), GreetingSlot::LateNight);
        assert_eq!(
            default_state(GreetingSlot::Morning, true),
            Some(CompanionState::Greeting)
        );
        assert_eq!(default_state(GreetingSlot::Morning, false), None);
    }

    #[test]
    fn days_together_round_trip_and_special_days_prioritize_anniversary() {
        let first = date(2025, 12, 15);
        assert_eq!(days_together(first, date(2026, 12, 15)), 365);
        assert_eq!(days_together(date(2026, 1, 2), date(2026, 1, 1)), 0);
        assert!(milestone_days(100) && milestone_days(365) && !milestone_days(101));
        assert_eq!(
            special_day(first, first, Some((12, 15))),
            Some(SpecialDay::Birthday { month: 12, day: 15 })
        );
        assert_eq!(
            special_day(date(2026, 12, 15), first, Some((12, 15))),
            Some(SpecialDay::Anniversary(365))
        );
        assert_eq!(festival_on(date(2026, 10, 24)), Some("programmers-day"));
        assert_eq!(festival_on(date(2026, 10, 25)), None);
        assert!(special_day(date(2026, 1, 1), first, None).is_some());
        assert!(special_day(date(2026, 3, 3), first, None).is_none());
    }
    #[test]
    fn daily_message_rotates_deterministically_by_calendar_day() {
        let first = date(2026, 12, 16);
        let again = date(2026, 12, 16);
        assert_eq!(daily_message_key(first), daily_message_key(again));
        let next = date(2026, 12, 17);
        assert_ne!(daily_message_key(first), daily_message_key(next));
        for day in 1..=366 {
            let value = daily_message_key(first.checked_add_days(chrono::Days::new(day)).unwrap());
            let suffix: usize = value
                .rsplit('.')
                .next()
                .and_then(|part| part.parse().ok())
                .unwrap();
            assert!((1..=DAILY_MESSAGE_COUNT).contains(&suffix));
        }
        let leap_cycle = date(2026, 12, 16)
            .checked_add_days(chrono::Days::new(DAILY_MESSAGE_COUNT as u64))
            .unwrap();
        assert_eq!(daily_message_key(first), daily_message_key(leap_cycle));
    }
}
