use super::{analysis, queries::ActivityQueries};
use crate::data::repositories::input_usage;
use crate::domain::report::ReportPeriod;
use crate::domain::views::analysis::{DataRange, DayPeriod, SeriesKind};
use crate::domain::views::input_stats::InputStatsSummary;
use crate::domain::views::report::{assemble_report, ReportDay, ReportView};
use crate::platform::clock::{local_day_range_at, unix_timestamp_millis_i64};
use chrono::{Days, NaiveDate, TimeZone};
use std::collections::BTreeMap;

/// Local wall-clock bounds of one calendar date, honouring offset changes.
fn local_day_bounds(date: NaiveDate) -> Result<(i64, i64), String> {
    let noon = date
        .and_hms_opt(12, 0, 0)
        .ok_or_else(|| "invalid report date".to_string())?;
    let timestamp = chrono::Local
        .from_local_datetime(&noon)
        .earliest()
        .ok_or_else(|| "local report date unavailable".to_string())?
        .timestamp_millis();
    local_day_range_at(timestamp)
}

/// Build a report for `period` from the same daily series used by data pages.
pub(super) async fn load(
    queries: &ActivityQueries,
    period: ReportPeriod,
    locale: crate::Locale,
) -> Result<ReportView, String> {
    let (first, last) = period.bounds();
    let (start_ms, _) = local_day_bounds(first)?;
    let (_, last_end_ms) = local_day_bounds(last)?;
    let now = unix_timestamp_millis_i64();
    let end_ms = last_end_ms.min(now);

    // One entry per calendar day of the period, zero-filled for future or empty days.
    let mut day_starts = Vec::new();
    let mut date = first;
    while date <= last {
        let (day_start, _) = local_day_bounds(date)?;
        day_starts.push(day_start);
        date = date
            .checked_add_days(Days::new(1))
            .ok_or_else(|| "report date overflow".to_string())?;
    }

    let trends = if start_ms >= now {
        // Entire period is in the future: keep the day shape with zero totals.
        crate::domain::views::analysis::Trends {
            earliest: None,
            days: Vec::new(),
            series: Vec::new(),
        }
    } else {
        let range = DataRange {
            dates: Some((start_ms, last_end_ms)),
            period: DayPeriod::All,
        };
        analysis::load(queries.pool.clone(), range, SeriesKind::App, locale).await?
    };

    let mut totals_by_start = BTreeMap::<i64, i64>::new();
    let mut apps = Vec::with_capacity(trends.series.len());
    for series in &trends.series {
        let mut total = 0;
        for (index, duration) in &series.daily {
            let Some(day_start) = trends.days.get(*index) else {
                continue;
            };
            *totals_by_start.entry(*day_start).or_default() += *duration;
            total += *duration;
        }
        apps.push((series.key.clone(), series.name.clone(), series.color, total));
    }
    let daily: Vec<ReportDay> = day_starts
        .into_iter()
        .map(|start_ms| ReportDay {
            start_ms,
            total_ms: totals_by_start.get(&start_ms).copied().unwrap_or(0),
        })
        .collect();

    let input: InputStatsSummary =
        input_usage::load_summary(&queries.pool, start_ms, end_ms.max(start_ms))
            .await
            .map_err(|error| format!("load report input statistics: {error}"))?;

    Ok(assemble_report(
        period.kind(),
        period,
        start_ms,
        end_ms,
        daily,
        apps,
        input,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Locale;

    fn date(year: i32, month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(year, month, day).unwrap()
    }

    #[tokio::test]
    async fn weekly_report_aggregates_sessions_inputs_and_bounds() {
        let root = tempfile::tempdir().unwrap();
        let db = root.path().join("report.db");
        let pool = crate::open_database(&db).await.unwrap();
        let monday = date(2026, 12, 7);
        let (monday_start, _) = local_day_bounds(monday).unwrap();
        let (tuesday_start, _) = local_day_bounds(date(2026, 12, 8)).unwrap();
        for (exe, name, start, duration) in [
            (
                "editor.exe",
                "Editor",
                monday_start + 3_600_000,
                600_000_i64,
            ),
            (
                "browser.exe",
                "Browser",
                tuesday_start + 7_200_000,
                1_200_000,
            ),
        ] {
            sqlx::query(
                "INSERT INTO sessions(app_name,exe_name,window_title,start_time,end_time,duration)
                 VALUES(?1,?2,'',?3,?3+?4,?4)",
            )
            .bind(name)
            .bind(exe)
            .bind(start)
            .bind(duration)
            .execute(&pool)
            .await
            .unwrap();
        }
        sqlx::query(
            "INSERT INTO input_usage(minute_start_ms,exe_name,keys) VALUES(?1,'editor.exe',1200)",
        )
        .bind(monday_start + 60_000)
        .execute(&pool)
        .await
        .unwrap();
        let queries = ActivityQueries::new(pool.clone());
        let report = load(&queries, ReportPeriod::Week(monday), Locale::EnUs)
            .await
            .unwrap();
        assert_eq!(report.day_count, 7);
        assert_eq!(report.daily.len(), 7);
        assert_eq!(report.total_ms, 1_800_000);
        assert_eq!(report.top_apps.len(), 2);
        assert_eq!(report.top_apps[0].key, "browser.exe");
        assert_eq!(report.top_apps[0].share_permille, 667);
        assert_eq!(
            report.busiest_day.map(|day| (day.start_ms, day.total_ms)),
            Some((tuesday_start, 1_200_000))
        );
        assert_eq!(report.input.totals.keys, 1200);
        assert_eq!(report.conversions.book_pages, 2);
        pool.close().await;
    }
}
