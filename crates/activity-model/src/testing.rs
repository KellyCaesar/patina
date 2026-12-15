//! Deterministic time and synthetic activity fixtures for optional extension tests.
//!
//! The helpers stay free of SQLite and platform APIs so report, achievement and
//! input aggregation tests can share one clock model and one session layout.

use chrono::{TimeZone, Utc};

/// Adjustable wall-clock timestamp, expressed in Unix milliseconds like stored facts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SimulatedClock {
    now_ms: i64,
}

impl SimulatedClock {
    pub const fn new(now_ms: i64) -> Self {
        Self { now_ms }
    }

    /// A UTC instant. Panics on invalid calendar input, which is a test authoring error.
    pub fn at_utc(year: i32, month: u32, day: u32, hour: u32, minute: u32, second: u32) -> Self {
        let instant = Utc
            .with_ymd_and_hms(year, month, day, hour, minute, second)
            .single()
            .expect("valid UTC test instant");
        Self::new(instant.timestamp_millis())
    }

    pub const fn now_ms(&self) -> i64 {
        self.now_ms
    }

    pub const fn now_secs(&self) -> i64 {
        self.now_ms.div_euclid(1000)
    }

    pub fn advance_ms(&mut self, delta_ms: i64) {
        self.now_ms += delta_ms;
    }

    pub fn advance_secs(&mut self, delta_secs: i64) {
        self.advance_ms(delta_secs * 1000);
    }

    pub fn set_ms(&mut self, timestamp_ms: i64) {
        self.now_ms = timestamp_ms;
    }
}

/// One synthetic foreground session used to seed history-facing tests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyntheticSession {
    pub exe_name: String,
    pub app_name: String,
    pub start_ms: i64,
    pub end_ms: i64,
}

impl SyntheticSession {
    pub fn duration_ms(&self) -> i64 {
        (self.end_ms - self.start_ms).max(0)
    }
}

/// Builder for ordered, non-overlapping synthetic sessions relative to a base instant.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyntheticActivity {
    base_ms: i64,
    sessions: Vec<SyntheticSession>,
}

impl SyntheticActivity {
    pub fn new(base_ms: i64) -> Self {
        Self {
            base_ms,
            sessions: Vec::new(),
        }
    }

    pub fn from_clock(clock: SimulatedClock) -> Self {
        Self::new(clock.now_ms())
    }

    /// Append a session starting `offset_secs` after the base instant.
    pub fn session(
        &mut self,
        exe_name: &str,
        app_name: &str,
        offset_secs: i64,
        duration_secs: i64,
    ) -> &mut Self {
        assert!(
            duration_secs > 0,
            "synthetic sessions need a positive duration"
        );
        let start_ms = self.base_ms + offset_secs * 1000;
        self.sessions.push(SyntheticSession {
            exe_name: exe_name.to_owned(),
            app_name: app_name.to_owned(),
            start_ms,
            end_ms: start_ms + duration_secs * 1000,
        });
        self
    }

    pub fn sessions(&self) -> &[SyntheticSession] {
        &self.sessions
    }

    pub fn total_secs(&self) -> i64 {
        self.sessions.iter().map(|s| s.duration_ms()).sum::<i64>() / 1000
    }

    pub fn total_secs_for(&self, exe_name: &str) -> i64 {
        self.sessions
            .iter()
            .filter(|s| s.exe_name == exe_name)
            .map(|s| s.duration_ms())
            .sum::<i64>()
            / 1000
    }

    /// End of the latest session in milliseconds, or the base instant when empty.
    pub fn latest_end_ms(&self) -> i64 {
        self.sessions
            .iter()
            .map(|s| s.end_ms)
            .max()
            .unwrap_or(self.base_ms)
    }
}

#[cfg(test)]
mod tests {
    use super::{SimulatedClock, SyntheticActivity};

    #[test]
    fn simulated_clock_advances_in_milliseconds_and_seconds() {
        let mut clock = SimulatedClock::at_utc(2026, 12, 15, 8, 0, 0);
        assert_eq!(clock.now_secs(), 1_797_321_600);
        clock.advance_secs(90);
        clock.advance_ms(250);
        assert_eq!(clock.now_secs(), 1_797_321_690);
        assert_eq!(clock.now_ms(), 1_797_321_690_250);
        clock.set_ms(0);
        assert_eq!((clock.now_ms(), clock.now_secs()), (0, 0));
    }

    #[test]
    fn synthetic_activity_keeps_offsets_and_totals_per_app() {
        let clock = SimulatedClock::at_utc(2026, 12, 15, 9, 0, 0);
        let mut activity = SyntheticActivity::from_clock(clock);
        activity
            .session("writer.exe", "Writer", 0, 1_800)
            .session("studio.exe", "Studio", 1_800, 3_600)
            .session("writer.exe", "Writer", 5_400, 600);
        assert_eq!(activity.sessions().len(), 3);
        assert_eq!(activity.total_secs(), 6_000);
        assert_eq!(activity.total_secs_for("writer.exe"), 2_400);
        assert_eq!(activity.total_secs_for("studio.exe"), 3_600);
        assert_eq!(activity.latest_end_ms(), clock.now_ms() + 6_000_000);
        assert_eq!(SyntheticActivity::new(500).latest_end_ms(), 500);
    }
}
