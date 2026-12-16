//! Observe whether Windows is presenting full-screen content or busy.

use patina_activity_model::notice_gate::UserPresence;
use windows::Win32::UI::Shell::{
    SHQueryUserNotificationState, QUERY_USER_NOTIFICATION_STATE, QUNS_ACCEPTS_NOTIFICATIONS,
    QUNS_APP, QUNS_BUSY, QUNS_NOT_PRESENT, QUNS_PRESENTATION_MODE, QUNS_QUIET_TIME,
    QUNS_RUNNING_D3D_FULL_SCREEN,
};

/// Map the shell notification state to the platform-neutral presence enum.
pub fn map_notification_state(state: QUERY_USER_NOTIFICATION_STATE) -> UserPresence {
    match state {
        QUNS_ACCEPTS_NOTIFICATIONS | QUNS_APP => UserPresence::AcceptsNotifications,
        QUNS_BUSY => UserPresence::Busy,
        QUNS_RUNNING_D3D_FULL_SCREEN => UserPresence::FullScreen,
        QUNS_PRESENTATION_MODE => UserPresence::Presentation,
        QUNS_QUIET_TIME => UserPresence::QuietTime,
        QUNS_NOT_PRESENT => UserPresence::NotPresent,
        _ => UserPresence::Unknown,
    }
}

/// Current user presence. Shell query failures are treated as unknown so
/// reminders are not suppressed by a transient error.
pub fn current_presence() -> UserPresence {
    match unsafe { SHQueryUserNotificationState() } {
        Ok(state) => map_notification_state(state),
        Err(_) => UserPresence::Unknown,
    }
}

/// Whether the user is in a state that should defer unrelated reminders.
pub fn notifications_suppressed() -> bool {
    current_presence().suppresses_notifications()
}
