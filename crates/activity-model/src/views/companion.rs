//! Read models for companion and wellness surfaces.

use crate::companion::{
    days_together, default_state, greeting_slot, milestone_days, special_day, GreetingSlot,
    SpecialDay,
};
use chrono::{Datelike, NaiveDate};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CompanionPreferencesView {
    pub greetings_enabled: bool,
    pub rituals_enabled: bool,
    pub reduced_motion: bool,
    pub birthday_month: Option<u8>,
    pub birthday_day: Option<u8>,
}

impl Default for CompanionPreferencesView {
    fn default() -> Self {
        Self {
            greetings_enabled: true,
            rituals_enabled: true,
            reduced_motion: false,
            birthday_month: None,
            birthday_day: None,
        }
    }
}

/// Persisted progress for one achievement definition.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AchievementProgressView {
    pub id: String,
    pub progress: i64,
    pub target: i64,
    pub unlocked_at_ms: Option<i64>,
}

/// One recorded ritual trigger shown in companion history.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RitualRecord {
    pub day_key: String,
    pub kind: String,
    pub triggered_at_ms: i64,
}

/// One recorded wellness reminder shown in reminder history.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WellnessRecord {
    pub kind: String,
    pub fired_at_ms: i64,
    pub day_key: String,
}

/// Stable key for a companion state, used by localized UI copy.
pub fn state_key(state: crate::companion::CompanionState) -> &'static str {
    use crate::companion::CompanionState;
    match state {
        CompanionState::Greeting => "greeting",
        CompanionState::Reading => "reading",
        CompanionState::Thinking => "thinking",
        CompanionState::Celebrating => "celebrating",
        CompanionState::Resting => "resting",
        CompanionState::GoodNight => "good-night",
    }
}

/// Stable key for a greeting time bucket.
pub fn slot_key(slot: GreetingSlot) -> &'static str {
    match slot {
        GreetingSlot::Dawn => "dawn",
        GreetingSlot::Morning => "morning",
        GreetingSlot::Afternoon => "afternoon",
        GreetingSlot::Evening => "evening",
        GreetingSlot::LateNight => "late-night",
    }
}

/// Stable key for the highest-priority special occasion on a date.
pub fn special_day_key(special: SpecialDay) -> String {
    match special {
        SpecialDay::Anniversary(days) => format!("anniversary:{days}"),
        SpecialDay::Birthday { month, day } => format!("birthday:{month:02}-{day:02}"),
        SpecialDay::Festival { label, .. } => format!("festival:{label}"),
    }
}

/// Today's companion status, computed entirely from local date and hour.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CompanionStatusView {
    pub enabled: bool,
    /// One of the six state keys, or `None` when companion mode is off.
    pub state: Option<String>,
    pub slot: Option<String>,
    pub days_together: i64,
    /// Highest-priority special occasion key, if any.
    pub special: Option<String>,
    /// Whether today reaches the 100 or 365 day milestone.
    pub milestone: bool,
}

/// Build the companion status for `date` and local `hour` (0–23).
pub fn companion_status(
    date: NaiveDate,
    hour: u8,
    first_day: NaiveDate,
    companion_enabled: bool,
    preferences: &CompanionPreferencesView,
) -> CompanionStatusView {
    let slot = greeting_slot(hour);
    let days = days_together(first_day, date);
    let special = special_day(
        date,
        first_day,
        preferences
            .birthday_month
            .zip(preferences.birthday_day)
            .map(|(month, day)| (u32::from(month), u32::from(day))),
    );
    if !companion_enabled {
        return CompanionStatusView::default();
    }
    let state = if special.is_some() || milestone_days(days) {
        Some(crate::companion::CompanionState::Celebrating)
    } else {
        default_state(slot, true)
    };
    CompanionStatusView {
        enabled: true,
        state: state.map(state_key).map(str::to_owned),
        slot: preferences
            .greetings_enabled
            .then(|| slot_key(slot).to_owned()),
        days_together: days,
        special: special.map(special_day_key),
        milestone: milestone_days(days),
    }
}

/// Format a local date as the stored logical key.
pub fn logical_date_key(date: NaiveDate) -> String {
    format!("{:04}-{:02}-{:02}", date.year(), date.month(), date.day())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::views::companion::companion_status;

    fn date(year: i32, month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(year, month, day).unwrap()
    }

    #[test]
    fn companion_status_is_empty_when_disabled() {
        let status = companion_status(
            date(2026, 12, 16),
            9,
            date(2025, 12, 16),
            false,
            &CompanionPreferencesView::default(),
        );
        assert_eq!(status, CompanionStatusView::default());
    }

    #[test]
    fn companion_status_maps_slot_state_and_celebration_priority() {
        let first = date(2025, 12, 16);
        let prefs = CompanionPreferencesView::default();
        let status = companion_status(date(2026, 12, 16), 9, first, true, &prefs);
        assert!(status.enabled);
        assert_eq!(status.state.as_deref(), Some("celebrating"));
        assert_eq!(status.special.as_deref(), Some("anniversary:365"));
        assert!(status.milestone);
        assert_eq!(status.days_together, 365);
        assert_eq!(status.slot.as_deref(), Some("morning"));

        let normal = companion_status(date(2026, 12, 20), 14, first, true, &prefs);
        assert_eq!(normal.state.as_deref(), Some("reading"));
        assert_eq!(normal.special, None);
        assert!(!normal.milestone);
        assert_eq!(normal.slot.as_deref(), Some("afternoon"));

        let quiet = CompanionPreferencesView {
            greetings_enabled: false,
            ..Default::default()
        };
        let quiet_status = companion_status(date(2026, 12, 20), 14, first, true, &quiet);
        assert_eq!(quiet_status.slot, None);
        assert_eq!(quiet_status.state.as_deref(), Some("reading"));

        let birthday = CompanionPreferencesView {
            birthday_month: Some(3),
            birthday_day: Some(8),
            ..Default::default()
        };
        let status = companion_status(date(2026, 3, 8), 23, first, true, &birthday);
        assert_eq!(status.state.as_deref(), Some("celebrating"));
        assert_eq!(status.special.as_deref(), Some("birthday:03-08"));
    }

    #[test]
    fn companion_status_formats_logical_date_key() {
        assert_eq!(logical_date_key(date(2026, 1, 5)), "2026-01-05");
    }
}
