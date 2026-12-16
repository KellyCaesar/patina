//! Recorder supervision task driving companion morning and evening rituals.

use super::desktop::RecordingSignals;
use super::wellness::host_is_active;
use crate::data::repositories::companion::{load_companion_preferences, record_ritual};
use crate::domain::day_boundary::DayBoundary;
use crate::domain::input_usage::local_day_key_at;
use crate::domain::pause_schedule::local_minutes_of_day;
use crate::domain::ritual::RitualState;
use sqlx::{Pool, Sqlite};
use std::time::Duration;

/// Evaluate ritual timing every 30 seconds and persist each trigger once per day.
pub(crate) async fn run(pool: Pool<Sqlite>, host: RecordingSignals) -> Result<(), String> {
    let mut state = RitualState::new();
    let mut interval = tokio::time::interval(Duration::from_secs(30));
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut last = crate::platform::clock::unix_timestamp_millis_i64();
    loop {
        interval.tick().await;
        let now = crate::platform::clock::unix_timestamp_millis_i64();
        let delta = now.saturating_sub(last).clamp(0, 60_000);
        last = now;
        let companion_enabled = host.extensions().companion_mode;
        let rituals_enabled = load_companion_preferences(&pool)
            .await
            .map(|preferences| preferences.rituals_enabled)
            .unwrap_or(true);
        let boundary = DayBoundary::from_minutes(host.day_start_minutes());
        let day_key = local_day_key_at(now, boundary);
        let minute = local_minutes_of_day(now).unwrap_or(0);
        let mut triggered = Vec::new();
        state.tick(
            now,
            delta,
            &day_key,
            minute,
            host_is_active(&host),
            companion_enabled,
            rituals_enabled,
            &mut triggered,
        );
        for kind in triggered {
            if let Err(error) = record_ritual(&pool, &day_key, kind.key(), now).await {
                eprintln!("persist ritual {}: {error}", kind.key());
            }
        }
    }
}
