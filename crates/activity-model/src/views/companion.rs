//! Read models for companion and wellness surfaces.

use serde::{Deserialize, Serialize};

/// Persisted progress for one achievement definition.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AchievementProgressView {
    pub id: String,
    pub progress: i64,
    pub target: i64,
    pub unlocked_at_ms: Option<i64>,
}

/// One recorded wellness reminder shown in reminder history.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WellnessRecord {
    pub kind: String,
    pub fired_at_ms: i64,
    pub day_key: String,
}
