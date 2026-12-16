#![allow(dead_code)] // used by tests until the recording host wires the scheduler

//! Wellness reminder scheduler bridging pure timers, notification gating and
//! history persistence.

use crate::domain::notice_gate::{GateOutcome, NoticeGate, NoticeKind, UserPresence};
use crate::domain::wellness::{WellnessReminder, WellnessSettings, WellnessTracker};
use sqlx::{Pool, Sqlite};

/// A reminder that passed the notice gate and should be shown or recorded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WellnessDelivery {
    pub reminder: WellnessReminder,
    pub deferred: bool,
}

/// Stable key stored in `wellness_history.kind`.
pub fn reminder_key(reminder: WellnessReminder) -> &'static str {
    match reminder {
        WellnessReminder::Sedentary => "sedentary",
        WellnessReminder::EyeRest => "eye_rest",
        WellnessReminder::LateNight => "late_night",
    }
}

fn notice_kind(reminder: WellnessReminder) -> NoticeKind {
    match reminder {
        WellnessReminder::Sedentary => NoticeKind::Sedentary,
        WellnessReminder::EyeRest => NoticeKind::EyeRest,
        WellnessReminder::LateNight => NoticeKind::LateNight,
    }
}

fn reminder_from_notice(kind: NoticeKind) -> Option<WellnessReminder> {
    match kind {
        NoticeKind::Sedentary => Some(WellnessReminder::Sedentary),
        NoticeKind::EyeRest => Some(WellnessReminder::EyeRest),
        NoticeKind::LateNight => Some(WellnessReminder::LateNight),
        NoticeKind::QuotaNearLimit | NoticeKind::QuotaReached => None,
    }
}

/// Stateful wellness scheduler owned by the recording host.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WellnessRuntime {
    tracker: WellnessTracker,
    gate: NoticeGate,
    settings: WellnessSettings,
}

impl WellnessRuntime {
    pub fn new(settings: WellnessSettings) -> Self {
        Self {
            tracker: WellnessTracker::default(),
            gate: NoticeGate::new(),
            settings: settings.normalized(),
        }
    }

    pub fn settings(&self) -> WellnessSettings {
        self.settings
    }

    pub fn update_settings(&mut self, settings: WellnessSettings) {
        self.settings = settings.normalized();
    }

    pub fn snooze(&mut self, now_ms: i64, minutes: i64) -> i64 {
        self.gate.snooze(now_ms, minutes)
    }

    pub fn clear_snooze(&mut self) {
        self.gate.clear_snooze();
    }

    pub fn pending(&self) -> Option<NoticeKind> {
        self.gate.pending()
    }

    /// Advance timers by `delta_ms` and return reminders delivered this tick.
    /// Suppressed reminders are collapsed; expired ones are never replayed.
    pub fn tick(
        &mut self,
        now_ms: i64,
        delta_ms: i64,
        active: bool,
        day_key: &str,
        minute_of_day: u32,
        presence: UserPresence,
    ) -> Vec<WellnessDelivery> {
        let mut raw = Vec::new();
        self.tracker.tick(
            delta_ms,
            active,
            day_key,
            minute_of_day,
            &self.settings,
            &mut raw,
        );
        let mut delivered = Vec::new();
        for reminder in raw {
            match self.gate.offer(now_ms, presence, notice_kind(reminder)) {
                GateOutcome::Send => delivered.push(WellnessDelivery {
                    reminder,
                    deferred: false,
                }),
                GateOutcome::Deferred | GateOutcome::Dropped => {}
            }
        }
        if let Some(kind) = self.gate.poll(now_ms, presence) {
            if let Some(reminder) = reminder_from_notice(kind) {
                if !delivered.iter().any(|entry| entry.reminder == reminder) {
                    delivered.push(WellnessDelivery {
                        reminder,
                        deferred: true,
                    });
                }
            }
        }
        delivered
    }
}

/// Append delivered reminders to `wellness_history`.
pub async fn persist_deliveries(
    pool: &Pool<Sqlite>,
    day_key: &str,
    now_ms: i64,
    deliveries: &[WellnessDelivery],
) -> Result<(), sqlx::Error> {
    for delivery in deliveries {
        crate::data::repositories::companion::record_wellness(
            pool,
            reminder_key(delivery.reminder),
            day_key,
            now_ms,
        )
        .await?;
    }
    Ok(())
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
    fn wellness_runtime_defers_reminders_during_fullscreen_and_delivers_fresh_on_return() {
        let mut runtime = WellnessRuntime::new(settings(true, false, false));
        let mut delivered = Vec::new();
        for minute in 0..50 {
            delivered.extend(runtime.tick(
                1_000 + minute * 60_000,
                60_000,
                true,
                "2026-12-16",
                600,
                UserPresence::FullScreen,
            ));
        }
        assert!(delivered.is_empty());
        assert_eq!(runtime.pending(), Some(NoticeKind::Sedentary));
        let returned = runtime.tick(
            1_000 + 49 * 60_000 + 30_000,
            30_000,
            true,
            "2026-12-16",
            600,
            UserPresence::AcceptsNotifications,
        );
        assert_eq!(
            returned,
            vec![WellnessDelivery {
                reminder: WellnessReminder::Sedentary,
                deferred: true,
            }]
        );
    }

    #[test]
    fn wellness_runtime_drops_stale_pending_reminder_after_long_suppression() {
        let mut runtime = WellnessRuntime::new(settings(true, false, false));
        for minute in 0..50 {
            let _ = runtime.tick(
                1_000 + minute * 60_000,
                60_000,
                true,
                "2026-12-16",
                600,
                UserPresence::Presentation,
            );
        }
        let delivered = runtime.tick(
            5_000_000,
            1_000,
            true,
            "2026-12-16",
            600,
            UserPresence::AcceptsNotifications,
        );
        assert!(delivered.is_empty());
        assert_eq!(runtime.pending(), None);
    }

    #[test]
    fn wellness_runtime_snooze_defers_without_losing_settings() {
        let mut runtime = WellnessRuntime::new(settings(true, false, false));
        let until = runtime.snooze(0, 15);
        assert_eq!(until, 900_000);
        runtime.update_settings(settings(false, true, false));
        assert!(runtime.settings().eye_rest_enabled);
        assert!(!runtime.settings().sedentary_enabled);
        runtime.clear_snooze();
    }

    #[tokio::test]
    async fn delivered_reminders_are_persisted_with_stable_keys() {
        let pool = Pool::<Sqlite>::connect("sqlite::memory:").await.unwrap();
        sqlx::raw_sql(patina_storage::schema::COMPANION_TABLES_SQL)
            .execute(&pool)
            .await
            .unwrap();
        persist_deliveries(
            &pool,
            "2026-12-16",
            123,
            &[
                WellnessDelivery {
                    reminder: WellnessReminder::Sedentary,
                    deferred: false,
                },
                WellnessDelivery {
                    reminder: WellnessReminder::EyeRest,
                    deferred: true,
                },
            ],
        )
        .await
        .unwrap();
        let kinds: Vec<String> =
            sqlx::query_scalar("SELECT kind FROM wellness_history ORDER BY id")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(kinds, ["sedentary", "eye_rest"]);
    }
}
