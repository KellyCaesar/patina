//! Read models for companion and wellness surfaces.

use serde::{Deserialize, Serialize};

/// One recorded wellness reminder shown in reminder history.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WellnessRecord {
    pub kind: String,
    pub fired_at_ms: i64,
    pub day_key: String,
}
