//! Report read model shared by weekly, monthly and annual views.
//!
//! Totals, rankings and highlights are derived from the same aggregate series
//! and input summary that the data pages use, so page, report and PNG export
//! stay numerically consistent.

use super::input_stats::InputStatsSummary;
use crate::report::{
    keys_as_book_pages, mouse_track_laps, scroll_floors, ReportKind, ReportPeriod,
};
use serde::{Deserialize, Serialize};

/// One calendar day of the report period with its active duration.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReportDay {
    /// Start of the calendar day in epoch milliseconds.
    pub start_ms: i64,
    pub total_ms: i64,
}

/// One ranked application line in a report.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReportApp {
    pub key: String,
    pub name: String,
    pub color: u32,
    pub total_ms: i64,
    /// Share of the report's active time, scaled to 0–1000 for stable output.
    pub share_permille: u16,
}

/// Life-like conversions shown alongside report totals.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReportConversions {
    pub book_pages: i64,
    pub track_laps_x1000: i64,
    pub scroll_floors_x1000: i64,
}

/// Compact fact block used by report cards and the annual highlight page.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReportHighlight {
    pub id: String,
    /// Duration or count depending on the highlight kind.
    pub value: i64,
    /// Ranked subject (app name, day start in ms as string) when applicable.
    pub subject: Option<String>,
}

/// Aggregated report for one period.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportView {
    pub kind: ReportKind,
    pub period: ReportPeriod,
    /// Inclusive calendar bounds converted to epoch milliseconds.
    pub start_ms: i64,
    pub end_ms: i64,
    pub total_ms: i64,
    pub daily: Vec<ReportDay>,
    /// Ranked applications, highest total first, capped to ten entries.
    pub top_apps: Vec<ReportApp>,
    pub busiest_day: Option<ReportDay>,
    pub input: InputStatsSummary,
    pub conversions: ReportConversions,
    pub highlights: Vec<ReportHighlight>,
    /// Number of calendar days in the period (7, 28–31 or 365–366).
    pub day_count: usize,
}

/// Rounded ratio of `part` to `total` expressed in per-mille.
pub fn share_permille(part: i64, total: i64) -> u16 {
    if part <= 0 || total <= 0 {
        return 0;
    }
    let scaled = (part as i128 * 1000 + total as i128 / 2) / total as i128;
    scaled.clamp(0, 1000) as u16
}

/// Pick the day with the largest active duration, preferring the earliest on ties.
pub fn busiest_day(daily: &[ReportDay]) -> Option<ReportDay> {
    daily
        .iter()
        .copied()
        .filter(|day| day.total_ms > 0)
        .fold(None, |best, day| match best {
            Some(current) if current.total_ms >= day.total_ms => Some(current),
            _ => Some(day),
        })
}

/// Convert input totals into life-like equivalents.
pub fn conversions(input: &InputStatsSummary) -> ReportConversions {
    ReportConversions {
        book_pages: keys_as_book_pages(input.totals.keys),
        track_laps_x1000: (mouse_track_laps(input.totals.mouse_distance_mm) * 1000.0).round()
            as i64,
        scroll_floors_x1000: (scroll_floors(input.totals.scroll_ticks) * 1000.0).round() as i64,
    }
}

/// Stable order of highlight facts for a report.
pub fn build_highlights(
    total_ms: i64,
    busiest: Option<ReportDay>,
    top_app: Option<&ReportApp>,
    input: &InputStatsSummary,
) -> Vec<ReportHighlight> {
    let mut highlights = vec![ReportHighlight {
        id: "total_time".into(),
        value: total_ms,
        subject: None,
    }];
    if let Some(day) = busiest {
        highlights.push(ReportHighlight {
            id: "busiest_day".into(),
            value: day.total_ms,
            subject: Some(day.start_ms.to_string()),
        });
    }
    if let Some(app) = top_app {
        highlights.push(ReportHighlight {
            id: "top_app".into(),
            value: app.total_ms,
            subject: Some(app.name.clone()),
        });
    }
    highlights.push(ReportHighlight {
        id: "keys".into(),
        value: input.totals.keys,
        subject: None,
    });
    highlights.push(ReportHighlight {
        id: "mouse_distance_mm".into(),
        value: input.totals.mouse_distance_mm,
        subject: None,
    });
    highlights.push(ReportHighlight {
        id: "book_pages".into(),
        value: keys_as_book_pages(input.totals.keys),
        subject: None,
    });
    highlights
}

/// Assemble the report view from already aggregated pieces.
#[allow(clippy::too_many_arguments)]
pub fn assemble_report(
    kind: ReportKind,
    period: ReportPeriod,
    start_ms: i64,
    end_ms: i64,
    daily: Vec<ReportDay>,
    apps: Vec<(String, String, u32, i64)>,
    input: InputStatsSummary,
) -> ReportView {
    let total_ms: i64 = daily.iter().map(|day| day.total_ms).sum();
    let mut ranked = apps;
    ranked.retain(|(_, _, _, total)| *total > 0);
    ranked.sort_by(|left, right| right.3.cmp(&left.3).then_with(|| left.0.cmp(&right.0)));
    ranked.truncate(10);
    let top_apps: Vec<ReportApp> = ranked
        .into_iter()
        .map(|(key, name, color, total)| ReportApp {
            key,
            name,
            color,
            total_ms: total,
            share_permille: share_permille(total, total_ms),
        })
        .collect();
    let busiest = busiest_day(&daily);
    let highlights = build_highlights(total_ms, busiest, top_apps.first(), &input);
    let conversions = conversions(&input);
    let day_count = daily.len();
    ReportView {
        kind,
        period,
        start_ms,
        end_ms,
        total_ms,
        daily,
        top_apps,
        busiest_day: busiest,
        input,
        conversions,
        highlights,
        day_count,
    }
}

/// Privacy choices applied before showing or exporting a report.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReportPrivacy {
    /// Hide application names and rankings from the shared preview.
    pub hide_apps: bool,
    /// Hide keyboard and mouse figures and their life-like conversions.
    pub hide_input: bool,
}

/// Produce a share-safe copy of `report` according to `privacy`.
/// Totals and dates remain intact so the summary stays meaningful.
pub fn apply_privacy(mut report: ReportView, privacy: ReportPrivacy) -> ReportView {
    if privacy.hide_apps {
        report.top_apps.clear();
        report
            .highlights
            .retain(|highlight| highlight.id != "top_app");
    }
    if privacy.hide_input {
        report.input.shortcuts.clear();
        report.input.totals = super::input_stats::InputCountsView::default();
        report.input.hourly_keys = [0; 24];
        report.conversions = ReportConversions::default();
        let hidden = ["keys", "mouse_distance_mm", "book_pages"];
        report
            .highlights
            .retain(|highlight| !hidden.contains(&highlight.id.as_str()));
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::report::ReportPeriod;

    fn day(start_ms: i64, total_ms: i64) -> ReportDay {
        ReportDay { start_ms, total_ms }
    }

    #[test]
    fn share_rounds_to_per_mille_without_overflow() {
        assert_eq!(share_permille(1, 3), 333);
        assert_eq!(share_permille(2, 3), 667);
        assert_eq!(share_permille(1, 0), 0);
        assert_eq!(share_permille(i64::MAX, i64::MAX), 1000);
    }

    #[test]
    fn busiest_day_prefers_earliest_on_ties() {
        let days = vec![day(1, 20), day(2, 30), day(3, 30)];
        assert_eq!(busiest_day(&days), Some(day(2, 30)));
        assert_eq!(busiest_day(&[]), None);
        assert_eq!(busiest_day(&[day(1, 0)]), None);
    }

    #[test]
    fn assemble_ranks_apps_and_builds_highlights() {
        let input = InputStatsSummary {
            totals: super::super::input_stats::InputCountsView {
                keys: 1200,
                mouse_distance_mm: 800_000,
                scroll_ticks: 150,
                ..Default::default()
            },
            ..Default::default()
        };
        let report = assemble_report(
            ReportKind::Weekly,
            ReportPeriod::Week(chrono::NaiveDate::from_ymd_opt(2026, 12, 7).unwrap()),
            0,
            1000,
            vec![day(0, 100), day(1, 300), day(2, 600)],
            vec![
                ("editor.exe".into(), "Editor".into(), 1, 400),
                ("browser.exe".into(), "Browser".into(), 2, 600),
                ("empty.exe".into(), "Empty".into(), 3, 0),
            ],
            input,
        );
        assert_eq!(report.total_ms, 1000);
        assert_eq!(report.top_apps.len(), 2);
        assert_eq!(report.top_apps[0].key, "browser.exe");
        assert_eq!(report.top_apps[0].share_permille, 600);
        assert_eq!(report.busiest_day, Some(day(2, 600)));
        assert_eq!(report.conversions.book_pages, 2);
        assert_eq!(report.conversions.track_laps_x1000, 2000);
        assert_eq!(report.conversions.scroll_floors_x1000, 2000);
        let ids: Vec<_> = report.highlights.iter().map(|h| h.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "total_time",
                "busiest_day",
                "top_app",
                "keys",
                "mouse_distance_mm",
                "book_pages"
            ]
        );
    }
    #[test]
    fn privacy_hides_apps_or_input_without_changing_totals() {
        let input = InputStatsSummary {
            totals: super::super::input_stats::InputCountsView {
                keys: 1000,
                mouse_distance_mm: 400_000,
                ..Default::default()
            },
            hourly_keys: [3; 24],
            ..Default::default()
        };
        let base = assemble_report(
            ReportKind::Monthly,
            ReportPeriod::Month(2026, 12),
            0,
            1,
            vec![day(0, 500)],
            vec![("editor.exe".into(), "Editor".into(), 1, 500)],
            input,
        );
        let apps_hidden = apply_privacy(
            base.clone(),
            ReportPrivacy {
                hide_apps: true,
                hide_input: false,
            },
        );
        assert!(apps_hidden.top_apps.is_empty());
        assert!(!apps_hidden.highlights.iter().any(|h| h.id == "top_app"));
        assert_eq!(apps_hidden.total_ms, 500);
        assert_eq!(apps_hidden.input.totals.keys, 1000);

        let input_hidden = apply_privacy(
            base,
            ReportPrivacy {
                hide_apps: false,
                hide_input: true,
            },
        );
        assert_eq!(input_hidden.top_apps.len(), 1);
        assert_eq!(input_hidden.input.totals.keys, 0);
        assert_eq!(input_hidden.input.hourly_keys, [0; 24]);
        assert_eq!(input_hidden.conversions.book_pages, 0);
        let ids: Vec<_> = input_hidden
            .highlights
            .iter()
            .map(|h| h.id.as_str())
            .collect();
        assert!(!ids.contains(&"keys"));
        assert!(ids.contains(&"total_time"));
    }
}
