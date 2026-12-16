use chrono::{NaiveDate, TimeZone};
use patina_activity::{ActivityQueries, Locale};

fn date(year: i32, month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(year, month, day).unwrap()
}

async fn queries() -> Result<(tempfile::TempDir, sqlx::SqlitePool, ActivityQueries), super::Error> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("reports.db");
    let pool = patina_activity::open_database(&path).await?;
    let queries = ActivityQueries::new(pool.clone());
    Ok((root, pool, queries))
}

#[tokio::test]
async fn empty_weekly_report_keeps_period_shape_and_zero_totals() -> Result<(), super::Error> {
    use patina_activity_model::report::{ReportKind, ReportPeriod};

    let (_root, pool, queries) = queries().await?;
    let period = ReportPeriod::Week(date(2026, 12, 7));
    let report = queries.report(period, Locale::EnUs).await?;
    assert_eq!(report.kind, ReportKind::Weekly);
    assert_eq!(report.period, period);
    assert_eq!(report.day_count, 7);
    assert_eq!(report.daily.len(), 7);
    assert!(report.daily.iter().all(|day| day.total_ms == 0));
    assert!(report.top_apps.is_empty());
    assert_eq!(report.busiest_day, None);
    assert_eq!(report.total_ms, 0);
    assert_eq!(report.conversions.book_pages, 0);
    assert_eq!(report.input.totals.keys, 0);
    assert_eq!(report.input.covered_from_ms, None);
    let ids: Vec<_> = report.highlights.iter().map(|h| h.id.as_str()).collect();
    assert_eq!(
        ids,
        ["total_time", "keys", "mouse_distance_mm", "book_pages"]
    );
    pool.close().await;
    Ok(())
}

#[tokio::test]
async fn weekly_report_across_new_year_keeps_seven_monotonic_days() -> Result<(), super::Error> {
    use patina_activity_model::report::ReportPeriod;

    let (_root, pool, queries) = queries().await?;
    let period = ReportPeriod::Week(date(2026, 12, 28));
    assert_eq!(period.bounds(), (date(2026, 12, 28), date(2027, 1, 3)));
    let report = queries.report(period, Locale::EnUs).await?;
    assert_eq!(report.day_count, 7);
    assert_eq!(report.daily.len(), 7);
    assert!(report
        .daily
        .windows(2)
        .all(|pair| pair[0].start_ms < pair[1].start_ms));
    let first = chrono::Local
        .timestamp_millis_opt(report.daily[0].start_ms)
        .single()
        .unwrap()
        .date_naive();
    let last = chrono::Local
        .timestamp_millis_opt(report.daily[6].start_ms)
        .single()
        .unwrap()
        .date_naive();
    assert_eq!(first, date(2026, 12, 28));
    assert_eq!(last, date(2027, 1, 3));
    pool.close().await;
    Ok(())
}

#[tokio::test]
async fn report_without_sessions_marks_input_coverage_and_conversions() -> Result<(), super::Error>
{
    use patina_activity_model::report::ReportPeriod;

    let (_root, pool, queries) = queries().await?;
    let monday = date(2026, 12, 7);
    let start_ms = chrono::Local
        .from_local_datetime(&monday.and_hms_opt(0, 0, 0).unwrap())
        .earliest()
        .unwrap()
        .timestamp_millis();
    sqlx::query(
        "INSERT INTO input_usage(minute_start_ms,exe_name,keys,left_clicks,mouse_distance_mm)
         VALUES(?1,'editor.exe',1500,4,40000)",
    )
    .bind(start_ms + 120_000)
    .execute(&pool)
    .await?;
    let report = queries
        .report(ReportPeriod::Week(monday), Locale::EnUs)
        .await?;
    assert_eq!(report.total_ms, 0);
    assert!(report.top_apps.is_empty());
    assert_eq!(report.input.totals.keys, 1500);
    let minute_start = (start_ms + 120_000) / 60_000 * 60_000;
    assert_eq!(report.input.covered_from_ms, Some(minute_start));
    assert_eq!(report.input.covered_until_ms, report.input.covered_from_ms);
    assert_eq!(report.conversions.book_pages, 3);
    assert_eq!(report.conversions.track_laps_x1000, 100);
    pool.close().await;
    Ok(())
}

#[tokio::test]
async fn today_summary_with_custom_boundary_keeps_early_morning_in_previous_day(
) -> Result<(), super::Error> {
    use chrono::Timelike;

    let (_root, pool, queries) = queries().await?;
    let boundary_minutes = 4 * 60;
    let early = chrono::Local
        .with_ymd_and_hms(2026, 12, 16, 2, 30, 0)
        .single()
        .unwrap();
    assert_eq!(early.hour(), 2);
    let start = early.timestamp_millis();
    sqlx::query(
        "INSERT INTO sessions(app_name,exe_name,window_title,start_time,end_time,duration)
         VALUES('Editor','editor.exe','',?1,?2,600000)",
    )
    .bind(start)
    .bind(start + 600_000)
    .execute(&pool)
    .await?;
    let as_of = chrono::Local
        .with_ymd_and_hms(2026, 12, 16, 3, 0, 0)
        .single()
        .unwrap()
        .timestamp_millis();
    let default_summary = queries.load_day_summary_at(as_of, Locale::EnUs).await?;
    let custom_summary = queries
        .load_day_summary_with_boundary(as_of, Locale::EnUs, boundary_minutes)
        .await?;
    assert!(default_summary
        .apps
        .iter()
        .any(|app| app.key == "editor.exe"));
    assert!(custom_summary
        .apps
        .iter()
        .any(|app| app.key == "editor.exe"));
    // Boundaries end at local 00:00 and 04:00 respectively.
    let default_end = chrono::Local
        .timestamp_millis_opt(default_summary.day_end_ms)
        .single()
        .unwrap();
    let custom_end = chrono::Local
        .timestamp_millis_opt(custom_summary.day_end_ms)
        .single()
        .unwrap();
    assert_eq!((default_end.hour(), default_end.minute()), (0, 0));
    assert_eq!((custom_end.hour(), custom_end.minute()), (4, 0));
    pool.close().await;
    Ok(())
}

#[tokio::test]
async fn today_input_summary_respects_boundary_and_current_time() -> Result<(), super::Error> {
    let (_root, pool, queries) = queries().await?;
    let row_time = chrono::Local
        .with_ymd_and_hms(2026, 12, 16, 2, 0, 0)
        .single()
        .unwrap()
        .timestamp_millis();
    sqlx::query(
        "INSERT INTO input_usage(minute_start_ms,exe_name,keys) VALUES(?1,'editor.exe',42)",
    )
    .bind(row_time)
    .execute(&pool)
    .await?;
    let as_of = chrono::Local
        .with_ymd_and_hms(2026, 12, 16, 5, 0, 0)
        .single()
        .unwrap()
        .timestamp_millis();
    let default_day = queries.today_input_summary(as_of, 0).await?;
    assert_eq!(default_day.totals.keys, 42);
    let custom_day = queries.today_input_summary(as_of, 4 * 60).await?;
    assert_eq!(custom_day.totals.keys, 0);
    pool.close().await;
    Ok(())
}
