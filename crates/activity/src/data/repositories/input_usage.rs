use crate::domain::input_usage::{InputFlush, InputUsageRow, KeyUsageRow, ShortcutUsageRow};
use sqlx::{Pool, Sqlite, Transaction};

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
}
