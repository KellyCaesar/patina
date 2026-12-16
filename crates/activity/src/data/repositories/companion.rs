use sqlx::{Pool, Sqlite};

#[derive(Clone, Debug, PartialEq, Eq, sqlx::FromRow)]
pub struct AchievementRow {
    pub id: String,
    pub progress: i64,
    pub unlocked_at_ms: Option<i64>,
}

/// Persist progress and set `unlocked_at_ms` only on the first unlock.
pub async fn save_achievement(
    pool: &Pool<Sqlite>,
    id: &str,
    progress: i64,
    now_ms: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO achievement_progress(id, progress, unlocked_at_ms) VALUES (?, ?, NULL)
         ON CONFLICT(id) DO UPDATE SET
           progress = MAX(achievement_progress.progress, excluded.progress),
           unlocked_at_ms = COALESCE(achievement_progress.unlocked_at_ms, NULL)",
    )
    .bind(id)
    .bind(progress.max(0))
    .execute(pool)
    .await?;
    let _ = now_ms;
    Ok(())
}

pub async fn unlock_achievement(
    pool: &Pool<Sqlite>,
    id: &str,
    progress: i64,
    now_ms: i64,
) -> Result<bool, sqlx::Error> {
    save_achievement(pool, id, progress, now_ms).await?;
    let changed = sqlx::query(
        "UPDATE achievement_progress SET progress = MAX(progress, ?),
           unlocked_at_ms = COALESCE(unlocked_at_ms, ?)
         WHERE id = ? AND unlocked_at_ms IS NULL",
    )
    .bind(progress.max(0))
    .bind(now_ms)
    .bind(id)
    .execute(pool)
    .await?
    .rows_affected();
    Ok(changed > 0)
}

pub async fn list_achievements(pool: &Pool<Sqlite>) -> Result<Vec<AchievementRow>, sqlx::Error> {
    sqlx::query_as("SELECT id, progress, unlocked_at_ms FROM achievement_progress ORDER BY id")
        .fetch_all(pool)
        .await
}

/// Record a ritual for a logical day. Returns `true` only the first time.
pub async fn record_ritual(
    pool: &Pool<Sqlite>,
    day_key: &str,
    kind: &str,
    now_ms: i64,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "INSERT OR IGNORE INTO ritual_history(day_key, kind, triggered_at_ms) VALUES (?, ?, ?)",
    )
    .bind(day_key)
    .bind(kind)
    .bind(now_ms)
    .execute(pool)
    .await?;
    Ok(result.rows_affected() > 0)
}

pub async fn record_wellness(
    pool: &Pool<Sqlite>,
    kind: &str,
    day_key: &str,
    now_ms: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query("INSERT INTO wellness_history(kind, fired_at_ms, day_key) VALUES (?, ?, ?)")
        .bind(kind)
        .bind(now_ms)
        .bind(day_key)
        .execute(pool)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::Executor;

    async fn pool() -> Pool<Sqlite> {
        let pool = Pool::<Sqlite>::connect("sqlite::memory:").await.unwrap();
        sqlx::raw_sql(patina_storage::schema::COMPANION_TABLES_SQL)
            .execute(&pool)
            .await
            .unwrap();
        pool
    }

    #[tokio::test]
    async fn achievement_progress_only_moves_forward_and_unlocks_once() {
        let pool = pool().await;
        save_achievement(&pool, "million_keys", 50, 100)
            .await
            .unwrap();
        save_achievement(&pool, "million_keys", 30, 200)
            .await
            .unwrap();
        let row = &list_achievements(&pool).await.unwrap()[0];
        assert_eq!(row.progress, 50);
        assert_eq!(row.unlocked_at_ms, None);
        assert!(unlock_achievement(&pool, "million_keys", 100, 300)
            .await
            .unwrap());
        assert!(!unlock_achievement(&pool, "million_keys", 120, 400)
            .await
            .unwrap());
        let row = &list_achievements(&pool).await.unwrap()[0];
        assert_eq!(row.progress, 120);
        assert_eq!(row.unlocked_at_ms, Some(300));
    }

    #[tokio::test]
    async fn rituals_fire_once_per_day_and_wellness_history_appends() {
        let pool = pool().await;
        assert!(record_ritual(&pool, "2026-12-16", "morning", 10)
            .await
            .unwrap());
        assert!(!record_ritual(&pool, "2026-12-16", "morning", 20)
            .await
            .unwrap());
        assert!(record_ritual(&pool, "2026-12-17", "morning", 30)
            .await
            .unwrap());
        record_wellness(&pool, "sedentary", "2026-12-16", 40)
            .await
            .unwrap();
        record_wellness(&pool, "eye_rest", "2026-12-16", 50)
            .await
            .unwrap();
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM wellness_history")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(count, 2);
        let rituals: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ritual_history")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(rituals, 2);
    }
}
