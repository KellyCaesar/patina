//! Input statistics read model returned to desktop views.
//!
//! Every field is derived from aggregate counts; no per-event data exists.

use serde::{Deserialize, Serialize};

/// Mouse and keyboard totals for a queried interval.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct InputCountsView {
    pub keys: i64,
    pub left_clicks: i64,
    pub right_clicks: i64,
    pub middle_clicks: i64,
    pub scroll_ticks: i64,
    pub mouse_distance_mm: i64,
}

/// One key on the keyboard heatmap. `level` is 0 for no presses and 1–4 for
/// increasing intensity relative to the most pressed key in the summary.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyHeat {
    pub virtual_key: u8,
    pub count: i64,
    pub level: u8,
}

/// One whitelisted shortcut row.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShortcutCount {
    pub combo: String,
    pub count: i64,
}

/// Aggregated input statistics for `[start_ms, end_ms)`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct InputStatsSummary {
    pub start_ms: i64,
    pub end_ms: i64,
    pub totals: InputCountsView,
    /// Keys pressed in the interval, descending by count then key code.
    pub keys: Vec<KeyHeat>,
    /// Whitelisted shortcuts, descending by count then name.
    pub shortcuts: Vec<ShortcutCount>,
    /// Key counts distributed across local clock hours 0–23.
    pub hourly_keys: [i64; 24],
    /// Oldest and newest minute bucket actually present in the interval.
    pub covered_from_ms: Option<i64>,
    pub covered_until_ms: Option<i64>,
}

/// Map a key count to heatmap intensity 0–4.
pub fn heat_level(count: i64, max: i64) -> u8 {
    if count <= 0 || max <= 0 {
        return 0;
    }
    let ratio = count as f64 / max as f64;
    if ratio <= 0.25 {
        1
    } else if ratio <= 0.5 {
        2
    } else if ratio <= 0.75 {
        3
    } else {
        4
    }
}

/// Build descending heatmap entries from `(virtual_key, count)` pairs.
pub fn heatmap(mut counts: Vec<(u8, i64)>) -> Vec<KeyHeat> {
    counts.retain(|(_, count)| *count > 0);
    counts.sort_by(|left, right| right.1.cmp(&left.1).then(left.0.cmp(&right.0)));
    let max = counts.first().map_or(0, |entry| entry.1);
    counts
        .into_iter()
        .map(|(virtual_key, count)| KeyHeat {
            virtual_key,
            count,
            level: heat_level(count, max),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{heat_level, heatmap};

    #[test]
    fn heat_levels_follow_relative_thresholds() {
        assert_eq!(heat_level(0, 100), 0);
        assert_eq!(heat_level(5, 0), 0);
        assert_eq!(heat_level(10, 100), 1);
        assert_eq!(heat_level(25, 100), 1);
        assert_eq!(heat_level(26, 100), 2);
        assert_eq!(heat_level(50, 100), 2);
        assert_eq!(heat_level(75, 100), 3);
        assert_eq!(heat_level(80, 100), 4);
    }

    #[test]
    fn heatmap_sorts_by_count_then_key_and_drops_zeros() {
        let map = heatmap(vec![(0x42, 5), (0x41, 10), (0x43, 5), (0x44, 0)]);
        assert_eq!(
            map.iter()
                .map(|entry| (entry.virtual_key, entry.count, entry.level))
                .collect::<Vec<_>>(),
            vec![(0x41, 10, 4), (0x42, 5, 2), (0x43, 5, 2)]
        );
        assert!(heatmap(vec![]).is_empty());
    }
}
