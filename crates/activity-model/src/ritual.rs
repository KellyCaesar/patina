//! Pure ritual timing rules for companion mode.
//!
//! The morning ritual fires once on a logical day when activity begins in the
//! morning window. The evening ritual fires once after a sustained away period
//! in the evening following earlier activity. Both require companion mode and
//! rituals to be enabled, and never repeat within the same logical day.

pub const MORNING_START_MINUTE: u32 = 5 * 60;
pub const MORNING_END_MINUTE: u32 = 18 * 60;
pub const EVENING_START_MINUTE: u32 = 18 * 60;
pub const EVENING_AWAY_MS: i64 = 30 * 60_000;

use crate::report::{ReportKind, ReportPeriod};
use chrono::NaiveDate;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RitualKind {
    Morning,
    Evening,
}

impl RitualKind {
    /// Stable key stored in `ritual_history.kind`.
    pub fn key(self) -> &'static str {
        match self {
            Self::Morning => "morning",
            Self::Evening => "evening",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RitualState {
    day_key: String,
    morning_done: bool,
    evening_done: bool,
    had_activity: bool,
    away_ms: i64,
}

impl RitualState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Advance with the host clock. `minute_of_day` and `day_key` use the
    /// configured logical day; `active` means the user is actively tracking.
    pub fn tick(
        &mut self,
        now_ms: i64,
        delta_ms: i64,
        day_key: &str,
        minute_of_day: u32,
        active: bool,
        companion_enabled: bool,
        rituals_enabled: bool,
        out: &mut Vec<RitualKind>,
    ) {
        let _ = now_ms;
        let delta_ms = delta_ms.max(0);
        if self.day_key != day_key {
            self.day_key = day_key.to_owned();
            self.morning_done = false;
            self.evening_done = false;
            self.had_activity = false;
            self.away_ms = 0;
        }
        let enabled = companion_enabled && rituals_enabled;
        if active {
            self.had_activity = true;
            self.away_ms = 0;
            if enabled
                && !self.morning_done
                && (MORNING_START_MINUTE..MORNING_END_MINUTE).contains(&minute_of_day)
            {
                self.morning_done = true;
                out.push(RitualKind::Morning);
            }
            return;
        }
        if !enabled || !self.had_activity || self.evening_done {
            return;
        }
        if minute_of_day < EVENING_START_MINUTE {
            return;
        }
        self.away_ms = self.away_ms.saturating_add(delta_ms);
        if self.away_ms >= EVENING_AWAY_MS {
            self.evening_done = true;
            out.push(RitualKind::Evening);
        }
    }

    pub fn morning_fired(&self) -> bool {
        self.morning_done
    }

    pub fn evening_fired(&self) -> bool {
        self.evening_done
    }
}

/// Week start of the weekly report that should be reminded on `date`.
/// Reminds once per report week: after `last_reminded_week_start` matches the
/// returned value, the same report is not announced again.
pub fn weekly_report_reminder(
    date: NaiveDate,
    last_reminded_week_start: Option<NaiveDate>,
) -> Option<NaiveDate> {
    let period = ReportPeriod::latest_available(ReportKind::Weekly, date);
    let (week_start, _) = period.bounds();
    (last_reminded_week_start != Some(week_start)).then_some(week_start)
}

/// Stable celebration key for milestone days together, if today is one.
pub fn milestone_celebration(days_together: i64) -> Option<&'static str> {
    match days_together {
        100 => Some("milestone:100"),
        365 => Some("milestone:365"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tick(
        state: &mut RitualState,
        delta_ms: i64,
        day_key: &str,
        minute: u32,
        active: bool,
        out: &mut Vec<RitualKind>,
    ) {
        state.tick(0, delta_ms, day_key, minute, active, true, true, out);
    }

    #[test]
    fn morning_ritual_fires_once_on_first_morning_activity() {
        let mut state = RitualState::new();
        let mut out = Vec::new();
        tick(&mut state, 60_000, "2026-12-16", 300, false, &mut out);
        assert!(out.is_empty());
        tick(&mut state, 60_000, "2026-12-16", 305, true, &mut out);
        assert_eq!(out, vec![RitualKind::Morning]);
        out.clear();
        tick(&mut state, 60_000, "2026-12-16", 360, true, &mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn morning_ritual_skips_when_activity_starts_in_the_evening() {
        let mut state = RitualState::new();
        let mut out = Vec::new();
        tick(&mut state, 60_000, "2026-12-16", 20 * 60, true, &mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn evening_ritual_requires_activity_then_half_an_hour_away_after_six() {
        let mut state = RitualState::new();
        let mut out = Vec::new();
        // Away all day without prior activity: nothing fires.
        tick(
            &mut state,
            60 * 60_000,
            "2026-12-16",
            19 * 60,
            false,
            &mut out,
        );
        assert!(out.is_empty());
        // Active in the evening resets the away timer.
        tick(&mut state, 60_000, "2026-12-16", 19 * 60, true, &mut out);
        for _ in 0..29 {
            tick(&mut state, 60_000, "2026-12-16", 19 * 60, false, &mut out);
        }
        assert!(out.is_empty());
        tick(&mut state, 60_000, "2026-12-16", 19 * 60, false, &mut out);
        assert_eq!(out, vec![RitualKind::Evening]);
        out.clear();
        tick(
            &mut state,
            60 * 60_000,
            "2026-12-16",
            21 * 60,
            false,
            &mut out,
        );
        assert!(out.is_empty(), "evening ritual fires once per logical day");
    }

    #[test]
    fn away_time_before_evening_does_not_count_toward_evening_ritual() {
        let mut state = RitualState::new();
        let mut out = Vec::new();
        tick(&mut state, 60_000, "2026-12-16", 15 * 60, true, &mut out);
        out.clear();
        tick(
            &mut state,
            60 * 60_000,
            "2026-12-16",
            17 * 60,
            false,
            &mut out,
        );
        assert!(out.is_empty());
        tick(
            &mut state,
            30 * 60_000,
            "2026-12-16",
            18 * 60,
            false,
            &mut out,
        );
        assert_eq!(out, vec![RitualKind::Evening]);
    }

    #[test]
    fn new_logical_day_resets_ritual_state() {
        let mut state = RitualState::new();
        let mut out = Vec::new();
        tick(&mut state, 60_000, "2026-12-16", 6 * 60, true, &mut out);
        assert_eq!(out, vec![RitualKind::Morning]);
        out.clear();
        tick(&mut state, 60_000, "2026-12-17", 6 * 60, true, &mut out);
        assert_eq!(out, vec![RitualKind::Morning]);
        assert!(!state.evening_fired());
    }

    #[test]
    fn disabled_companion_or_rituals_suppresses_both_kinds() {
        let mut state = RitualState::new();
        let mut out = Vec::new();
        state.tick(0, 60_000, "2026-12-16", 6 * 60, true, false, true, &mut out);
        state.tick(0, 60_000, "2026-12-16", 6 * 60, true, true, false, &mut out);
        for _ in 0..31 {
            state.tick(
                0,
                60_000,
                "2026-12-16",
                19 * 60,
                false,
                true,
                false,
                &mut out,
            );
        }
        assert!(out.is_empty());
    }

    #[test]
    fn ritual_kind_keys_are_stable() {
        assert_eq!(RitualKind::Morning.key(), "morning");
        assert_eq!(RitualKind::Evening.key(), "evening");
    }
    #[test]
    fn weekly_report_reminds_once_per_report_week() {
        let tuesday = NaiveDate::from_ymd_opt(2026, 12, 15).unwrap();
        assert_eq!(
            weekly_report_reminder(tuesday, None),
            Some(NaiveDate::from_ymd_opt(2026, 12, 7).unwrap())
        );
        assert_eq!(
            weekly_report_reminder(tuesday, Some(NaiveDate::from_ymd_opt(2026, 12, 7).unwrap())),
            None
        );
        let next_monday = NaiveDate::from_ymd_opt(2026, 12, 21).unwrap();
        assert_eq!(
            weekly_report_reminder(
                next_monday,
                Some(NaiveDate::from_ymd_opt(2026, 12, 7).unwrap())
            ),
            Some(NaiveDate::from_ymd_opt(2026, 12, 14).unwrap())
        );
    }

    #[test]
    fn milestone_celebration_only_matches_known_days() {
        assert_eq!(milestone_celebration(100), Some("milestone:100"));
        assert_eq!(milestone_celebration(365), Some("milestone:365"));
        assert_eq!(milestone_celebration(101), None);
        assert_eq!(milestone_celebration(0), None);
    }
}
