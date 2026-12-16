//! Read models for companion and wellness surfaces.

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
