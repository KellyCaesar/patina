//! Collect local-history facts and persist incremental achievement progress.

use crate::domain::achievements::AchievementFacts;
use chrono::{Datelike, Local, NaiveDate, TimeZone, Timelike};
use sqlx::{Pool, Sqlite};
use std::collections::BTreeSet;

/// Gather facts required by the static achievement rules from existing history.
pub async fn collect_facts(pool: &Pool<Sqlite>, now_ms: i64) -> Result<AchievementFacts, String> {
    let (total_keys, total_clicks, mouse_mm): (i64, i64, i64) = sqlx::query_as(
        "SELECT COALESCE(SUM(keys), 0),
                COALESCE(SUM(left_clicks + right_clicks + middle_clicks), 0),
                COALESCE(SUM(mouse_distance_mm), 0)
         FROM input_usage",
    )
    .fetch_one(pool)
    .await
    .map_err(|error| format!("load input totals: {error}"))?;

    let day_strings: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT date(start_time / 1000, 'unixepoch', 'localtime')
         FROM sessions WHERE start_time > 0 ORDER BY 1",
    )
    .fetch_all(pool)
    .await
    .map_err(|error| format!("load active days: {error}"))?;
    let days: Vec<NaiveDate> = day_strings
        .iter()
        .filter_map(|value| NaiveDate::parse_from_str(value, "%Y-%m-%d").ok())
        .collect();
    let longest_streak = longest_streak(&days);
    let today = Local
        .timestamp_millis_opt(now_ms)
        .single()
        .map(|local| local.date_naive())
        .ok_or_else(|| "invalid local timestamp".to_string())?;
    let days_together = days
        .first()
        .filter(|first| **first <= today)
        .map(|first| (today - *first).num_days().max(0))
        .unwrap_or(0);
    let mut used_month_day = BTreeSet::new();
    for day in &days {
        used_month_day.insert((day.month() as u8, day.day()));
    }

    let spans: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT start_time, COALESCE(end_time, start_time + COALESCE(duration, 0))
         FROM sessions WHERE start_time > 0",
    )
    .fetch_all(pool)
    .await
    .map_err(|error| format!("load session spans: {error}"))?;
    let mut used_hours = [false; 24];
    for (start, end) in spans {
        mark_local_hours(start, end, &mut used_hours);
    }

    let shortcuts = load_shortcuts(pool).await?;
    Ok(AchievementFacts {
        total_keys,
        total_clicks,
        mouse_mm,
        days_together,
        longest_streak,
        used_hours,
        used_month_day: used_month_day.into_iter().collect(),
        shortcuts,
    })
}

fn longest_streak(days: &[NaiveDate]) -> i64 {
    let mut best = 0i64;
    let mut current = 0i64;
    let mut previous: Option<NaiveDate> = None;
    for day in days {
        current = match previous {
            Some(prev) if (*day - prev).num_days() == 1 => current + 1,
            _ => 1,
        };
        previous = Some(*day);
        best = best.max(current);
    }
    best
}

fn mark_local_hours(start: i64, end: i64, used_hours: &mut [bool; 24]) {
    if end <= start {
        return;
    }
    let cap = start.saturating_add(86_400_000);
    let mut cursor = start;
    while cursor < end.min(cap) {
        let Some(local) = Local.timestamp_millis_opt(cursor).single() else {
            break;
        };
        let hour = local.hour() as usize;
        if let Some(slot) = used_hours.get_mut(hour) {
            *slot = true;
        }
        // Jump to the next local hour boundary, including sub-minute carry.
        let remaining_ms = i64::from(59 - local.minute()) * 60_000
            + i64::from(59 - local.second()) * 1_000
            + 1_000
            - i64::from(local.timestamp_subsec_millis());
        cursor = cursor.saturating_add(remaining_ms.max(1));
    }
}

async fn load_shortcuts(pool: &Pool<Sqlite>) -> Result<Vec<(&'static str, i64)>, String> {
    let rows: Vec<(String, i64)> =
        sqlx::query_as("SELECT combo, COALESCE(SUM(count), 0) FROM shortcut_usage GROUP BY combo")
            .fetch_all(pool)
            .await
            .map_err(|error| format!("load shortcut totals: {error}"))?;
    let mut shortcuts = Vec::new();
    for (combo, count) in rows {
        if let Some(def) = crate::domain::input_usage::SHORTCUTS
            .iter()
            .find(|entry| entry.name == combo)
        {
            shortcuts.push((def.name, count));
        }
    }
    Ok(shortcuts)
}

/// Collect facts, persist progress and return newly unlocked achievement ids.
pub async fn evaluate_and_persist(
    pool: &Pool<Sqlite>,
    now_ms: i64,
) -> Result<Vec<&'static str>, String> {
    let facts = collect_facts(pool, now_ms).await?;
    crate::data::repositories::companion::evaluate_achievements(pool, &facts, now_ms)
        .await
        .map_err(|error| format!("persist achievement progress: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Local, TimeZone};

    #[tokio::test]
    async fn facts_and_unlocks_come_from_existing_history() {
        let root = tempfile::tempdir().unwrap();
        let db = root.path().join("achievements.db");
        let pool = crate::open_database(&db).await.unwrap();
        let now = Local
            .with_ymd_and_hms(2026, 12, 16, 14, 0, 0)
            .single()
            .unwrap()
            .timestamp_millis();
        // Seven consecutive days ending yesterday give a streak and month/day facts.
        for offset in 1..=7 {
            let day = NaiveDate::from_ymd_opt(2026, 12, 16)
                .unwrap()
                .checked_sub_days(chrono::Days::new(offset))
                .unwrap();
            let start = Local
                .from_local_datetime(&day.and_hms_opt(3, 30, 0).unwrap())
                .earliest()
                .unwrap()
                .timestamp_millis();
            sqlx::query(
                "INSERT INTO sessions(app_name,exe_name,window_title,start_time,end_time,duration)
                 VALUES('Editor','editor.exe','',?1,?2,?3)",
            )
            .bind(start)
            .bind(start + 3_600_000)
            .bind(3_600_000_i64)
            .execute(&pool)
            .await
            .unwrap();
        }
        sqlx::query(
            "INSERT INTO input_usage(minute_start_ms,exe_name,keys,left_clicks,mouse_distance_mm)
             VALUES(0,'editor.exe',1200,12,50000)",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO shortcut_usage(day_key,combo,count) VALUES('2026-12-15','Ctrl+Z',3)",
        )
        .execute(&pool)
        .await
        .unwrap();

        let facts = collect_facts(&pool, now).await.unwrap();
        assert_eq!(facts.total_keys, 1200);
        assert_eq!(facts.total_clicks, 12);
        assert_eq!(facts.mouse_mm, 50_000);
        assert_eq!(facts.longest_streak, 7);
        assert_eq!(facts.days_together, 7);
        assert!(facts.used_hours[3]);
        assert!(facts.used_month_day.contains(&(12, 15)));
        assert_eq!(facts.shortcuts, vec![("Ctrl+Z", 3)]);

        let unlocked = evaluate_and_persist(&pool, now).await.unwrap();
        for expected in ["first_signal", "seven_day_streak", "night_owl"] {
            assert!(unlocked.contains(&expected), "{expected}");
        }
        assert!(evaluate_and_persist(&pool, now).await.unwrap().is_empty());
        pool.close().await;
    }
}
