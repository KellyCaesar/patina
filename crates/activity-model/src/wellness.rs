//! Pure wellness reminder rules: sedentary, eye rest, late-night and quota alerts.
//!
//! Timers consume elapsed deltas supplied by the host clock. Reminders are
//! one-shot per condition and reset only after a qualifying break or day.

use serde::{Deserialize, Serialize};

pub const SEDENTARY_MINUTES: i64 = 50;
pub const SEDENTARY_AWAY_RESET_MINUTES: i64 = 5;
pub const EYE_REST_MINUTES: i64 = 20;
pub const EYE_REST_SECONDS: i64 = 20;
pub const NIGHT_MINUTE_OF_DAY: u32 = 30;
pub const QUOTA_WARNING_PERCENT: i64 = 80;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WellnessSettings {
    pub sedentary_enabled: bool,
    pub eye_rest_enabled: bool,
    pub late_night_enabled: bool,
    pub sedentary_minutes: i64,
    pub night_minute_of_day: u32,
}

impl Default for WellnessSettings {
    fn default() -> Self {
        Self {
            sedentary_enabled: false,
            eye_rest_enabled: false,
            late_night_enabled: false,
            sedentary_minutes: SEDENTARY_MINUTES,
            night_minute_of_day: NIGHT_MINUTE_OF_DAY,
        }
    }
}

impl WellnessSettings {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn is_valid(&self) -> bool {
        (15..=240).contains(&self.sedentary_minutes) && self.night_minute_of_day <= 1439
    }

    pub fn normalized(mut self) -> Self {
        self.sedentary_minutes = self.sedentary_minutes.clamp(15, 240);
        self.night_minute_of_day = self.night_minute_of_day.min(1439);
        self
    }
}

/// Kind of wellness reminder produced by the scheduler.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WellnessReminder {
    Sedentary,
    EyeRest,
    LateNight,
}

/// Tracks continuous active use and away breaks over host ticks.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct WellnessTracker {
    active_ms: i64,
    away_ms: i64,
    sedentary_sent: bool,
    eye_ms: i64,
    day_key: String,
    night_sent: bool,
    warned_quota: [bool; 2],
}

impl WellnessTracker {
    /// Advance by `delta_ms` of either active or away time.
    /// `day_key` and `minute_of_day` are local logical day values supplied by the caller.
    pub fn tick(
        &mut self,
        delta_ms: i64,
        active: bool,
        day_key: &str,
        minute_of_day: u32,
        settings: &WellnessSettings,
        out: &mut Vec<WellnessReminder>,
    ) {
        let delta_ms = delta_ms.max(0);
        if day_key != self.day_key {
            self.day_key = day_key.to_owned();
            self.night_sent = false;
        }
        let settings = settings.normalized();
        if active {
            self.away_ms = 0;
            self.active_ms = self.active_ms.saturating_add(delta_ms);
            self.eye_ms = self.eye_ms.saturating_add(delta_ms);
            if settings.sedentary_enabled
                && !self.sedentary_sent
                && self.active_ms >= settings.sedentary_minutes * 60_000
            {
                self.sedentary_sent = true;
                out.push(WellnessReminder::Sedentary);
            }
            if settings.eye_rest_enabled && self.eye_ms >= EYE_REST_MINUTES * 60_000 {
                self.eye_ms = 0;
                out.push(WellnessReminder::EyeRest);
            }
        } else {
            self.away_ms = self.away_ms.saturating_add(delta_ms);
            if self.away_ms >= SEDENTARY_AWAY_RESET_MINUTES * 60_000 {
                self.active_ms = 0;
                self.sedentary_sent = false;
                self.eye_ms = 0;
            }
        }
        if settings.late_night_enabled
            && !self.night_sent
            && is_after_night_threshold(minute_of_day, settings.night_minute_of_day)
        {
            self.night_sent = true;
            out.push(WellnessReminder::LateNight);
        }
    }

    /// Evaluate app usage quotas, returning 80% and 100% alerts once each.
    pub fn quota_alert(&mut self, used_ms: i64, limit_ms: i64) -> Option<QuotaAlert> {
        if limit_ms <= 0 {
            return None;
        }
        let used_ms = used_ms.max(0);
        if used_ms >= limit_ms && !self.warned_quota[1] {
            self.warned_quota[1] = true;
            self.warned_quota[0] = true;
            return Some(QuotaAlert::Reached);
        }
        if used_ms * 100 >= limit_ms * QUOTA_WARNING_PERCENT && !self.warned_quota[0] {
            self.warned_quota[0] = true;
            return Some(QuotaAlert::NearLimit);
        }
        None
    }

    pub fn reset_for_break(&mut self) {
        self.active_ms = 0;
        self.sedentary_sent = false;
        self.eye_ms = 0;
    }

    pub fn active_ms(&self) -> i64 {
        self.active_ms
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuotaAlert {
    NearLimit,
    Reached,
}

/// Late-night window starts at the configured local minute and runs to 06:00
/// or the configured start, whichever comes first on the same morning.
pub fn is_after_night_threshold(minute_of_day: u32, threshold: u32) -> bool {
    if threshold <= 360 {
        minute_of_day >= threshold && minute_of_day < 360
    } else {
        minute_of_day >= threshold || minute_of_day < 360
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(sedentary: bool, eye: bool, night: bool) -> WellnessSettings {
        WellnessSettings {
            sedentary_enabled: sedentary,
            eye_rest_enabled: eye,
            late_night_enabled: night,
            ..Default::default()
        }
    }

    #[test]
    fn sedentary_fires_once_after_fifty_minutes_and_resets_after_five_minutes_away() {
        let s = settings(true, false, false);
        let mut tracker = WellnessTracker::default();
        let mut out = Vec::new();
        for _ in 0..49 {
            tracker.tick(60_000, true, "2026-12-15", 600, &s, &mut out);
        }
        assert!(out.is_empty());
        tracker.tick(60_000, true, "2026-12-15", 600, &s, &mut out);
        assert_eq!(out, vec![WellnessReminder::Sedentary]);
        out.clear();
        tracker.tick(10 * 60_000, true, "2026-12-15", 700, &s, &mut out);
        assert!(out.is_empty(), "does not repeat until a break");
        tracker.tick(4 * 60_000, false, "2026-12-15", 750, &s, &mut out);
        assert!(tracker.active_ms() > 0);
        tracker.tick(60_000, false, "2026-12-15", 760, &s, &mut out);
        assert_eq!(tracker.active_ms(), 0);
        tracker.tick(50 * 60_000, true, "2026-12-15", 800, &s, &mut out);
        assert_eq!(out, vec![WellnessReminder::Sedentary]);
    }

    #[test]
    fn eye_rest_fires_every_twenty_minutes_of_active_use_and_pauses_while_away() {
        let s = settings(false, true, false);
        let mut tracker = WellnessTracker::default();
        let mut out = Vec::new();
        tracker.tick(19 * 60_000, true, "2026-12-15", 600, &s, &mut out);
        assert!(out.is_empty());
        tracker.tick(60_000, false, "2026-12-15", 620, &s, &mut out);
        tracker.tick(60_000, true, "2026-12-15", 621, &s, &mut out);
        assert_eq!(out, vec![WellnessReminder::EyeRest]);
        out.clear();
        tracker.tick(20 * 60_000, true, "2026-12-15", 640, &s, &mut out);
        assert_eq!(out, vec![WellnessReminder::EyeRest]);
    }

    #[test]
    fn late_night_reminder_fires_once_per_day_after_threshold() {
        let s = settings(false, false, true);
        let mut tracker = WellnessTracker::default();
        let mut out = Vec::new();
        tracker.tick(60_000, true, "2026-12-16", 29, &s, &mut out);
        assert!(out.is_empty());
        tracker.tick(60_000, true, "2026-12-16", 30, &s, &mut out);
        assert_eq!(out, vec![WellnessReminder::LateNight]);
        out.clear();
        tracker.tick(60_000, true, "2026-12-16", 60, &s, &mut out);
        assert!(out.is_empty());
        tracker.tick(60_000, true, "2026-12-17", 30, &s, &mut out);
        assert_eq!(out, vec![WellnessReminder::LateNight]);
        assert!(!is_after_night_threshold(360, 30));
        assert!(!is_after_night_threshold(1439, 30));
        assert!(is_after_night_threshold(30, 30));
        assert!(!is_after_night_threshold(20, 30));
        assert!(is_after_night_threshold(20, 400));
        assert!(is_after_night_threshold(1200, 400));
    }

    #[test]
    fn quota_alerts_fire_once_at_eighty_percent_and_one_hundred_percent() {
        let mut tracker = WellnessTracker::default();
        assert_eq!(tracker.quota_alert(799, 1_000), None);
        assert_eq!(tracker.quota_alert(800, 1_000), Some(QuotaAlert::NearLimit));
        assert_eq!(tracker.quota_alert(900, 1_000), None);
        assert_eq!(tracker.quota_alert(1_000, 1_000), Some(QuotaAlert::Reached));
        assert_eq!(tracker.quota_alert(1_200, 1_000), None);
        assert_eq!(tracker.quota_alert(500, 0), None);
    }

    #[test]
    fn settings_clamp_unbounded_values() {
        let normalized = WellnessSettings {
            sedentary_minutes: 1,
            night_minute_of_day: 5000,
            ..Default::default()
        }
        .normalized();
        assert_eq!(normalized.sedentary_minutes, 15);
        assert_eq!(normalized.night_minute_of_day, 1439);
        assert_eq!(WellnessSettings::default().sedentary_minutes, 50);
    }
}
