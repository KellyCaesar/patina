use crate::domain::input_usage::{
    local_day_key, InputFlush, InputUsageRow, KeyUsageRow, ShortcutUsageRow,
};
use crate::domain::views::input_stats::{
    heatmap, InputCountsView, InputStatsSummary, ShortcutCount,
};
use sqlx::{Pool, Sqlite, Transaction};
use std::collections::BTreeMap;

/// Load the aggregate read model for `[start_ms, end_ms)`.
pub async fn load_summary(
    pool: &Pool<Sqlite>,
    start_ms: i64,
    end_ms: i64,
) -> Result<InputStatsSummary, sqlx::Error> {
    let mut summary = InputStatsSummary {
        start_ms,
        end_ms,
        ..InputStatsSummary::default()
    };
    if end_ms <= start_ms {
        return Ok(summary);
    }
    let (keys, left, right, middle, scroll, distance, first, last): (
        i64,
        i64,
        i64,
        i64,
        i64,
        i64,
        Option<i64>,
        Option<i64>,
    ) = sqlx::query_as(
        "SELECT COALESCE(SUM(keys),0), COALESCE(SUM(left_clicks),0),
                COALESCE(SUM(right_clicks),0), COALESCE(SUM(middle_clicks),0),
                COALESCE(SUM(scroll_ticks),0), COALESCE(SUM(mouse_distance_mm),0),
                MIN(minute_start_ms), MAX(minute_start_ms)
         FROM input_usage WHERE minute_start_ms >= ? AND minute_start_ms < ?",
    )
    .bind(start_ms)
    .bind(end_ms)
    .fetch_one(pool)
    .await?;
    summary.totals = InputCountsView {
        keys,
        left_clicks: left,
        right_clicks: right,
        middle_clicks: middle,
        scroll_ticks: scroll,
        mouse_distance_mm: distance,
    };
    summary.covered_from_ms = first;
    summary.covered_until_ms = last;

    let key_rows: Vec<(i64, i64, i64)> = sqlx::query_as(
        "SELECT hour_start_ms, virtual_key, count FROM key_usage
         WHERE hour_start_ms + 3600000 > ? AND hour_start_ms < ? ORDER BY hour_start_ms",
    )
    .bind(start_ms)
    .bind(end_ms)
    .fetch_all(pool)
    .await?;
    let mut by_key: BTreeMap<u8, i64> = BTreeMap::new();
    for (hour_start_ms, virtual_key, count) in key_rows {
        let Ok(vk) = u8::try_from(virtual_key) else {
            continue;
        };
        *by_key.entry(vk).or_default() += count;
        if let Some(timestamp) =
            chrono::TimeZone::timestamp_millis_opt(&chrono::Local, hour_start_ms).single()
        {
            use chrono::Timelike;
            summary.hourly_keys[timestamp.hour() as usize] += count;
        }
    }
    summary.keys = heatmap(by_key.into_iter().collect());

    let shortcut_rows: Vec<(String, i64)> = sqlx::query_as(
        "SELECT combo, SUM(count) FROM shortcut_usage
         WHERE day_key >= ? AND day_key <= ? GROUP BY combo",
    )
    .bind(local_day_key(start_ms))
    .bind(local_day_key(end_ms.saturating_sub(1).max(start_ms)))
    .fetch_all(pool)
    .await?;
    summary.shortcuts = shortcut_rows
        .into_iter()
        .map(|(combo, count)| ShortcutCount { combo, count })
        .collect();
    summary.shortcuts.sort_by(|left, right| {
        right
            .count
            .cmp(&left.count)
            .then_with(|| left.combo.cmp(&right.combo))
    });
    Ok(summary)
}

/// Persist one completed aggregation batch as additive upserts.
///
/// Rows are keyed by minute and executable, hour and key code, or logical day
/// and whitelisted combo. Retrying the same batch after a failed transaction
/// leaves totals unchanged because all statements share one transaction.
pub async fn persist_batch(pool: &Pool<Sqlite>, batch: &InputFlush) -> Result<(), sqlx::Error> {
    if batch.usage.is_empty() && batch.keys.is_empty() && batch.shortcuts.is_empty() {
        return Ok(());
    }
    let mut tx = pool.begin().await?;
    upsert_usage(&mut tx, &batch.usage).await?;
    upsert_keys(&mut tx, &batch.keys).await?;
    upsert_shortcuts(&mut tx, &batch.shortcuts).await?;
    tx.commit().await
}

async fn upsert_usage(
    tx: &mut Transaction<'_, Sqlite>,
    rows: &[InputUsageRow],
) -> Result<(), sqlx::Error> {
    for row in rows {
        sqlx::query(
            "INSERT INTO input_usage(
                minute_start_ms, exe_name, keys, left_clicks, right_clicks,
                middle_clicks, scroll_ticks, mouse_distance_mm
             ) VALUES (?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(minute_start_ms, exe_name) DO UPDATE SET
                keys = input_usage.keys + excluded.keys,
                left_clicks = input_usage.left_clicks + excluded.left_clicks,
                right_clicks = input_usage.right_clicks + excluded.right_clicks,
                middle_clicks = input_usage.middle_clicks + excluded.middle_clicks,
                scroll_ticks = input_usage.scroll_ticks + excluded.scroll_ticks,
                mouse_distance_mm = input_usage.mouse_distance_mm + excluded.mouse_distance_mm",
        )
        .bind(row.minute_start_ms)
        .bind(&row.exe_name)
        .bind(row.counts.keys)
        .bind(row.counts.left_clicks)
        .bind(row.counts.right_clicks)
        .bind(row.counts.middle_clicks)
        .bind(row.counts.scroll_ticks)
        .bind(row.counts.mouse_distance_mm)
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}

async fn upsert_keys(
    tx: &mut Transaction<'_, Sqlite>,
    rows: &[KeyUsageRow],
) -> Result<(), sqlx::Error> {
    for row in rows {
        sqlx::query(
            "INSERT INTO key_usage(hour_start_ms, virtual_key, count) VALUES (?, ?, ?)
             ON CONFLICT(hour_start_ms, virtual_key) DO UPDATE SET
                count = key_usage.count + excluded.count",
        )
        .bind(row.hour_start_ms)
        .bind(i64::from(row.virtual_key))
        .bind(row.count)
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}

async fn upsert_shortcuts(
    tx: &mut Transaction<'_, Sqlite>,
    rows: &[ShortcutUsageRow],
) -> Result<(), sqlx::Error> {
    for row in rows {
        sqlx::query(
            "INSERT INTO shortcut_usage(day_key, combo, count) VALUES (?, ?, ?)
             ON CONFLICT(day_key, combo) DO UPDATE SET
                count = shortcut_usage.count + excluded.count",
        )
        .bind(&row.day_key)
        .bind(row.combo)
        .bind(row.count)
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::input_usage::InputCounts;

    async fn pool() -> Pool<Sqlite> {
        let pool = Pool::<Sqlite>::connect("sqlite::memory:").await.unwrap();
        sqlx::raw_sql(patina_storage::schema::INPUT_USAGE_SQL)
            .execute(&pool)
            .await
            .unwrap();
        pool
    }

    fn counts(keys: i64, left_clicks: i64) -> InputCounts {
        InputCounts {
            keys,
            left_clicks,
            ..InputCounts::default()
        }
    }

    #[tokio::test]
    async fn batches_accumulate_additively_without_duplicating_keys() {
        let pool = pool().await;
        let mut batch = InputFlush::default();
        batch.usage.push(InputUsageRow {
            minute_start_ms: 60_000,
            exe_name: "editor.exe".into(),
            counts: counts(2, 1),
        });
        batch.keys.push(KeyUsageRow {
            hour_start_ms: 0,
            virtual_key: b'A',
            count: 2,
        });
        batch.shortcuts.push(ShortcutUsageRow {
            day_key: "2026-12-15".into(),
            combo: "Ctrl+C",
            count: 1,
        });
        persist_batch(&pool, &batch).await.unwrap();

        let mut retry = InputFlush::default();
        retry.usage.push(InputUsageRow {
            minute_start_ms: 60_000,
            exe_name: "editor.exe".into(),
            counts: counts(3, 0),
        });
        retry.usage.push(InputUsageRow {
            minute_start_ms: 60_000,
            exe_name: "browser.exe".into(),
            counts: counts(1, 0),
        });
        retry.keys.push(KeyUsageRow {
            hour_start_ms: 0,
            virtual_key: b'A',
            count: 3,
        });
        retry.keys.push(KeyUsageRow {
            hour_start_ms: 0,
            virtual_key: b'B',
            count: 1,
        });
        retry.shortcuts.push(ShortcutUsageRow {
            day_key: "2026-12-15".into(),
            combo: "Ctrl+C",
            count: 2,
        });
        retry.shortcuts.push(ShortcutUsageRow {
            day_key: "2026-12-15".into(),
            combo: "Ctrl+V",
            count: 1,
        });
        persist_batch(&pool, &retry).await.unwrap();

        let editor: (i64, i64) = sqlx::query_as(
            "SELECT keys, left_clicks FROM input_usage
             WHERE minute_start_ms = 60000 AND exe_name = 'editor.exe'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(editor, (5, 1));

        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM input_usage")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(count, 2);

        let key_a: i64 = sqlx::query_scalar(
            "SELECT count FROM key_usage WHERE hour_start_ms = 0 AND virtual_key = ?",
        )
        .bind(i64::from(b'A'))
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(key_a, 5);

        let shortcuts: Vec<(String, i64)> = sqlx::query_as(
            "SELECT combo, count FROM shortcut_usage WHERE day_key = '2026-12-15' ORDER BY combo",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(
            shortcuts,
            vec![("Ctrl+C".to_string(), 3), ("Ctrl+V".to_string(), 1)]
        );
    }

    #[tokio::test]
    async fn empty_batches_leave_the_database_untouched() {
        let pool = pool().await;
        persist_batch(&pool, &InputFlush::default()).await.unwrap();
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM input_usage")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(count, 0);
    }

    #[tokio::test]
    async fn summary_aggregates_totals_keys_shortcuts_and_coverage() {
        let pool = pool().await;
        let base = 1_800_000_000_000i64 + 3_600_000; // one full hour boundary
        let mut first = InputFlush::default();
        first.usage.push(InputUsageRow {
            minute_start_ms: base,
            exe_name: "editor.exe".into(),
            counts: InputCounts {
                keys: 4,
                left_clicks: 3,
                right_clicks: 1,
                middle_clicks: 0,
                scroll_ticks: 2,
                mouse_distance_mm: 150,
            },
        });
        first.usage.push(InputUsageRow {
            minute_start_ms: base + 60_000,
            exe_name: "browser.exe".into(),
            counts: InputCounts {
                keys: 2,
                ..InputCounts::default()
            },
        });
        first.keys.push(KeyUsageRow {
            hour_start_ms: base,
            virtual_key: b'A',
            count: 5,
        });
        first.keys.push(KeyUsageRow {
            hour_start_ms: base,
            virtual_key: b'B',
            count: 1,
        });
        first.shortcuts.push(ShortcutUsageRow {
            day_key: local_day_key(base),
            combo: "Ctrl+C",
            count: 2,
        });
        first.shortcuts.push(ShortcutUsageRow {
            day_key: local_day_key(base),
            combo: "Ctrl+V",
            count: 5,
        });
        persist_batch(&pool, &first).await.unwrap();

        let summary = load_summary(&pool, base, base + 3_600_000).await.unwrap();
        assert_eq!(summary.totals.keys, 6);
        assert_eq!(summary.totals.left_clicks, 3);
        assert_eq!(summary.totals.mouse_distance_mm, 150);
        assert_eq!(summary.covered_from_ms, Some(base));
        assert_eq!(summary.covered_until_ms, Some(base + 60_000));
        assert_eq!(
            summary
                .keys
                .iter()
                .map(|key| (key.virtual_key, key.count, key.level))
                .collect::<Vec<_>>(),
            vec![(b'A', 5, 4), (b'B', 1, 1)]
        );
        assert_eq!(
            summary
                .shortcuts
                .iter()
                .map(|row| (row.combo.as_str(), row.count))
                .collect::<Vec<_>>(),
            vec![("Ctrl+V", 5), ("Ctrl+C", 2)]
        );
        let hour = {
            use chrono::{TimeZone, Timelike};
            chrono::Local
                .timestamp_millis_opt(base)
                .single()
                .unwrap()
                .hour() as usize
        };
        assert_eq!(summary.hourly_keys[hour], 6);
        assert_eq!(summary.hourly_keys.iter().sum::<i64>(), 6);

        // Empty or reversed windows return an empty summary without rows.
        let empty = load_summary(&pool, base + 10_000_000, base + 10_000_000)
            .await
            .unwrap();
        assert_eq!(empty.totals.keys, 0);
        assert!(empty.keys.is_empty());
    }
}
