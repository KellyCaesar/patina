//! Pure gating for notifications that should not interrupt full-screen use.
//!
//! During full-screen games, presentations and user snoozes, at most one
//! pending reminder per gate is retained. When suppression ends, a pending
//! reminder is delivered only if it is still fresh, so a long quiet period
//! never replays a batch of expired alerts.

/// Windows user notification state mapped to a platform-neutral enum.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UserPresence {
    #[default]
    AcceptsNotifications,
    Busy,
    FullScreen,
    Presentation,
    QuietTime,
    NotPresent,
    Unknown,
}

impl UserPresence {
    /// Whether the presence represents full-screen or presentation playback,
    /// during which session timing should continue uninterrupted.
    pub fn keeps_continuous_timing(self) -> bool {
        matches!(self, Self::FullScreen | Self::Presentation)
    }

    /// Whether unrelated reminders should be deferred in this state.
    pub fn suppresses_notifications(self) -> bool {
        matches!(
            self,
            Self::Busy | Self::FullScreen | Self::Presentation | Self::NotPresent
        )
    }
}

/// Category of reminder evaluated by the gate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoticeKind {
    Sedentary,
    EyeRest,
    LateNight,
    QuotaNearLimit,
    QuotaReached,
}

/// Outcome of offering a reminder to the gate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GateOutcome {
    /// Deliver immediately.
    Send,
    /// Held while suppressed; only the latest pending reminder is kept.
    Deferred,
    /// Suppressed for so long that the reminder is stale; discarded.
    Dropped,
}

/// Maximum age of a deferred reminder that may still be delivered once
/// suppression ends. Older reminders are dropped instead of replayed.
pub const DEFERRED_MAX_AGE_MS: i64 = 60_000;
/// Default snooze duration offered by the reminder UI.
pub const DEFAULT_SNOOZE_MINUTES: i64 = 15;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PendingNotice {
    kind: NoticeKind,
    since_ms: i64,
}

/// Stateful gate combining full-screen suppression and temporary snooze.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct NoticeGate {
    pending: Option<PendingNotice>,
    snoozed_until_ms: Option<i64>,
}

impl NoticeGate {
    pub fn new() -> Self {
        Self::default()
    }

    /// Snooze all reminders for `minutes` from `now_ms`. Returns the new
    /// exclusive deadline.
    pub fn snooze(&mut self, now_ms: i64, minutes: i64) -> i64 {
        let minutes = minutes.clamp(1, 240);
        let until = now_ms.saturating_add(minutes * 60_000);
        self.snoozed_until_ms = Some(until);
        until
    }

    pub fn clear_snooze(&mut self) {
        self.snoozed_until_ms = None;
    }

    pub fn snoozed_until_ms(&self) -> Option<i64> {
        self.snoozed_until_ms
    }

    pub fn pending(&self) -> Option<NoticeKind> {
        self.pending.map(|pending| pending.kind)
    }

    /// Whether delivery is currently blocked by full-screen use or snooze.
    /// Expired snoozes are cleared as a side effect.
    pub fn is_suppressed(&mut self, now_ms: i64, presence: UserPresence) -> bool {
        if let Some(until) = self.snoozed_until_ms {
            if now_ms >= until {
                self.snoozed_until_ms = None;
            }
        }
        self.snoozed_until_ms.is_some() || presence.suppresses_notifications()
    }

    /// Offer a reminder. Suppressed reminders are collapsed to the newest one.
    pub fn offer(&mut self, now_ms: i64, presence: UserPresence, kind: NoticeKind) -> GateOutcome {
        if !self.is_suppressed(now_ms, presence) {
            // A reminder that can be delivered now makes any older deferred one obsolete.
            self.pending = None;
            return GateOutcome::Send;
        }
        // Collapse: keep a single newest reminder, never a queue.
        self.pending = Some(PendingNotice {
            kind,
            since_ms: now_ms,
        });
        GateOutcome::Deferred
    }

    /// Poll once suppression may have ended. Fresh pending reminders are
    /// returned at most once; stale ones are discarded silently.
    pub fn poll(&mut self, now_ms: i64, presence: UserPresence) -> Option<NoticeKind> {
        if self.is_suppressed(now_ms, presence) {
            return None;
        }
        let pending = self.pending.take()?;
        let age = now_ms.saturating_sub(pending.since_ms);
        if age <= DEFERRED_MAX_AGE_MS {
            Some(pending.kind)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fullscreen_and_presentation_keep_continuous_timing() {
        assert!(UserPresence::FullScreen.keeps_continuous_timing());
        assert!(UserPresence::Presentation.keeps_continuous_timing());
        assert!(!UserPresence::Busy.keeps_continuous_timing());
        assert!(!UserPresence::AcceptsNotifications.keeps_continuous_timing());
    }

    #[test]
    fn fullscreen_and_presentation_suppress_but_quiet_time_does_not_add_rules() {
        assert!(UserPresence::FullScreen.suppresses_notifications());
        assert!(UserPresence::Presentation.suppresses_notifications());
        assert!(UserPresence::Busy.suppresses_notifications());
        assert!(UserPresence::NotPresent.suppresses_notifications());
        assert!(!UserPresence::AcceptsNotifications.suppresses_notifications());
        assert!(!UserPresence::QuietTime.suppresses_notifications());
        assert!(!UserPresence::Unknown.suppresses_notifications());
    }

    #[test]
    fn suppressed_reminders_collapse_and_deliver_fresh_once() {
        let mut gate = NoticeGate::new();
        assert_eq!(
            gate.offer(1_000, UserPresence::FullScreen, NoticeKind::Sedentary),
            GateOutcome::Deferred
        );
        assert_eq!(
            gate.offer(2_000, UserPresence::FullScreen, NoticeKind::EyeRest),
            GateOutcome::Deferred
        );
        assert_eq!(gate.pending(), Some(NoticeKind::EyeRest));
        assert_eq!(gate.poll(30_000, UserPresence::FullScreen), None);
        assert_eq!(
            gate.poll(31_000, UserPresence::AcceptsNotifications),
            Some(NoticeKind::EyeRest)
        );
        assert_eq!(gate.poll(31_001, UserPresence::AcceptsNotifications), None);
    }

    #[test]
    fn stale_deferred_reminders_are_dropped_without_replay() {
        let mut gate = NoticeGate::new();
        gate.offer(1_000, UserPresence::Presentation, NoticeKind::Sedentary);
        // Suppression lasted much longer than the freshness window.
        assert_eq!(
            gate.poll(
                1_000 + DEFERRED_MAX_AGE_MS + 1,
                UserPresence::AcceptsNotifications
            ),
            None
        );
        assert_eq!(gate.pending(), None);
    }

    #[test]
    fn immediate_delivery_clears_older_pending_reminder() {
        let mut gate = NoticeGate::new();
        gate.offer(1_000, UserPresence::FullScreen, NoticeKind::Sedentary);
        assert_eq!(
            gate.offer(
                2_000,
                UserPresence::AcceptsNotifications,
                NoticeKind::LateNight
            ),
            GateOutcome::Send
        );
        assert_eq!(gate.pending(), None);
    }

    #[test]
    fn snooze_blocks_until_deadline_then_expires() {
        let mut gate = NoticeGate::new();
        let until = gate.snooze(10_000, DEFAULT_SNOOZE_MINUTES);
        assert_eq!(until, 10_000 + 15 * 60_000);
        assert_eq!(
            gate.offer(
                20_000,
                UserPresence::AcceptsNotifications,
                NoticeKind::EyeRest
            ),
            GateOutcome::Deferred
        );
        assert_eq!(
            gate.poll(until - 1, UserPresence::AcceptsNotifications),
            None
        );
        assert_eq!(
            gate.poll(until + 1, UserPresence::AcceptsNotifications),
            None,
            "deferred reminder is stale after a 15 minute snooze"
        );
        assert_eq!(gate.snoozed_until_ms(), None);
    }

    #[test]
    fn snooze_clamps_duration() {
        let mut gate = NoticeGate::new();
        assert_eq!(gate.snooze(0, -5), 60_000);
        assert_eq!(gate.snooze(0, 10_000), 240 * 60_000);
        gate.clear_snooze();
        assert_eq!(gate.snoozed_until_ms(), None);
    }
}
