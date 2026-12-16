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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CompanionPreferences {
    pub greetings_enabled: bool,
    pub rituals_enabled: bool,
    pub reduced_motion: bool,
    pub birthday_month: Option<u8>,
    pub birthday_day: Option<u8>,
}

impl Default for CompanionPreferences {
    fn default() -> Self {
        Self {
            greetings_enabled: true,
            rituals_enabled: true,
            reduced_motion: false,
            birthday_month: None,
            birthday_day: None,
        }
    }
}

/// Latest ritual triggers as protocol-facing records.
pub async fn load_ritual_records(
    pool: &Pool<Sqlite>,
    limit: i64,
) -> Result<Vec<crate::domain::views::companion::RitualRecord>, sqlx::Error> {
    Ok(list_ritual_history(pool, limit)
        .await?
        .into_iter()
        .map(|row| crate::domain::views::companion::RitualRecord {
            day_key: row.day_key,
            kind: row.kind,
            triggered_at_ms: row.triggered_at_ms,
        })
        .collect())
}

/// Companion preferences as protocol-facing view records.
pub async fn load_companion_preferences_view(
    pool: &Pool<Sqlite>,
) -> Result<crate::domain::views::companion::CompanionPreferencesView, sqlx::Error> {
    let value = load_companion_preferences(pool).await?;
    Ok(crate::domain::views::companion::CompanionPreferencesView {
        greetings_enabled: value.greetings_enabled,
        rituals_enabled: value.rituals_enabled,
        reduced_motion: value.reduced_motion,
        birthday_month: value.birthday_month,
        birthday_day: value.birthday_day,
    })
}

/// Validate and persist protocol-facing companion preferences.
pub async fn save_companion_preferences_view(
    pool: &Pool<Sqlite>,
    value: crate::domain::views::companion::CompanionPreferencesView,
) -> Result<(), String> {
    save_companion_preferences(
        pool,
        CompanionPreferences {
            greetings_enabled: value.greetings_enabled,
            rituals_enabled: value.rituals_enabled,
            reduced_motion: value.reduced_motion,
            birthday_month: value.birthday_month,
            birthday_day: value.birthday_day,
        },
    )
    .await
}

pub async fn load_companion_preferences(
    pool: &Pool<Sqlite>,
) -> Result<CompanionPreferences, sqlx::Error> {
    let row: Option<(i64, i64, i64, Option<i64>, Option<i64>)> = sqlx::query_as(
        "SELECT greetings_enabled, rituals_enabled, reduced_motion, birthday_month, birthday_day
         FROM companion_preferences WHERE id = 1",
    )
    .fetch_optional(pool)
    .await?;
    Ok(row.map_or_else(
        CompanionPreferences::default,
        |(greetings, rituals, motion, month, day)| CompanionPreferences {
            greetings_enabled: greetings != 0,
            rituals_enabled: rituals != 0,
            reduced_motion: motion != 0,
            birthday_month: month.and_then(|value| u8::try_from(value).ok()),
            birthday_day: day.and_then(|value| u8::try_from(value).ok()),
        },
    ))
}

pub async fn save_companion_preferences(
    pool: &Pool<Sqlite>,
    preferences: CompanionPreferences,
) -> Result<(), String> {
    if let (Some(month), Some(day)) = (preferences.birthday_month, preferences.birthday_day) {
        if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
            return Err("invalid birthday date".into());
        }
    }
    sqlx::query(
        "INSERT INTO companion_preferences(
           id, greetings_enabled, rituals_enabled, reduced_motion, birthday_month, birthday_day
         ) VALUES (1, ?, ?, ?, ?, ?)
         ON CONFLICT(id) DO UPDATE SET
           greetings_enabled = excluded.greetings_enabled,
           rituals_enabled = excluded.rituals_enabled,
           reduced_motion = excluded.reduced_motion,
           birthday_month = excluded.birthday_month,
           birthday_day = excluded.birthday_day",
    )
    .bind(i64::from(preferences.greetings_enabled))
    .bind(i64::from(preferences.rituals_enabled))
    .bind(i64::from(preferences.reduced_motion))
    .bind(preferences.birthday_month.map(i64::from))
    .bind(preferences.birthday_day.map(i64::from))
    .execute(pool)
    .await
    .map_err(|error| error.to_string())?;
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq, sqlx::FromRow)]
pub struct WellnessHistoryRow {
    pub kind: String,
    pub fired_at_ms: i64,
    pub day_key: String,
}

/// Latest wellness reminders first, bounded to `limit` rows.
pub async fn list_wellness_history(
    pool: &Pool<Sqlite>,
    limit: i64,
) -> Result<Vec<WellnessHistoryRow>, sqlx::Error> {
    sqlx::query_as(
        "SELECT kind, fired_at_ms, day_key FROM wellness_history
         ORDER BY fired_at_ms DESC, id DESC LIMIT ?",
    )
    .bind(limit.clamp(1, 200))
    .fetch_all(pool)
    .await
}

/// Evaluate pure achievement rules against local history facts, persist progress
/// and return newly unlocked achievement ids.
pub async fn evaluate_achievements(
    pool: &Pool<Sqlite>,
    facts: &crate::domain::achievements::AchievementFacts,
    now_ms: i64,
) -> Result<Vec<&'static str>, sqlx::Error> {
    let mut newly_unlocked = Vec::new();
    for def in crate::domain::achievements::ACHIEVEMENTS {
        let current = crate::domain::achievements::progress(&def, facts);
        let unlocked_now = current >= def.target;
        if unlocked_now {
            if unlock_achievement(pool, def.id, current, now_ms).await? {
                newly_unlocked.push(def.id);
            }
        } else {
            save_achievement(pool, def.id, current, now_ms).await?;
        }
    }
    Ok(newly_unlocked)
}

#[derive(Clone, Debug, PartialEq, Eq, sqlx::FromRow)]
pub struct RitualHistoryRow {
    pub day_key: String,
    pub kind: String,
    pub triggered_at_ms: i64,
}

/// Latest ritual triggers first, bounded to `limit` rows.
pub async fn list_ritual_history(
    pool: &Pool<Sqlite>,
    limit: i64,
) -> Result<Vec<RitualHistoryRow>, sqlx::Error> {
    sqlx::query_as(
        "SELECT day_key, kind, triggered_at_ms FROM ritual_history
         ORDER BY triggered_at_ms DESC, day_key DESC, kind LIMIT ?",
    )
    .bind(limit.clamp(1, 200))
    .fetch_all(pool)
    .await
}

/// Achievements are cumulative and intentionally survive time-based cleanup.
pub async fn load_achievement_progress(
    pool: &Pool<Sqlite>,
) -> Result<Vec<crate::domain::views::companion::AchievementProgressView>, sqlx::Error> {
    let stored = list_achievements(pool).await?;
    let mut out = Vec::new();
    for def in crate::domain::achievements::ACHIEVEMENTS {
        let row = stored.iter().find(|row| row.id == def.id);
        out.push(crate::domain::views::companion::AchievementProgressView {
            id: def.id.to_string(),
            progress: row.map_or(0, |row| row.progress.min(def.target)),
            target: def.target,
            unlocked_at_ms: row.and_then(|row| row.unlocked_at_ms),
        });
    }
    Ok(out)
}

pub async fn load_wellness_records(
    pool: &Pool<Sqlite>,
    limit: i64,
) -> Result<Vec<crate::domain::views::companion::WellnessRecord>, sqlx::Error> {
    Ok(list_wellness_history(pool, limit)
        .await?
        .into_iter()
        .map(|row| crate::domain::views::companion::WellnessRecord {
            kind: row.kind,
            fired_at_ms: row.fired_at_ms,
            day_key: row.day_key,
        })
        .collect())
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
        let recent_rituals = list_ritual_history(&pool, 10).await.unwrap();
        assert_eq!(recent_rituals.len(), 2);
        assert_eq!(recent_rituals[0].day_key, "2026-12-17");
        let recent = list_wellness_history(&pool, 1).await.unwrap();
        assert_eq!(recent.len(), 1);
        assert_eq!(recent[0].kind, "eye_rest");
        assert_eq!(recent[0].fired_at_ms, 50);
        assert_eq!(list_wellness_history(&pool, 0).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn companion_preferences_round_trip_and_validate_birthday() {
        let pool = pool().await;
        assert_eq!(
            load_companion_preferences(&pool).await.unwrap(),
            CompanionPreferences::default()
        );
        let saved = CompanionPreferences {
            greetings_enabled: false,
            rituals_enabled: true,
            reduced_motion: true,
            birthday_month: Some(12),
            birthday_day: Some(31),
        };
        save_companion_preferences(&pool, saved).await.unwrap();
        assert_eq!(load_companion_preferences(&pool).await.unwrap(), saved);
        let achievements = load_achievement_progress(&pool).await.unwrap();
        assert_eq!(
            achievements.len(),
            crate::domain::achievements::ACHIEVEMENTS.len()
        );
        assert!(achievements.iter().all(|row| row.progress <= row.target));
        let facts = crate::domain::achievements::AchievementFacts {
            total_keys: 1_000_000,
            ..Default::default()
        };
        let first = evaluate_achievements(&pool, &facts, 10_000).await.unwrap();
        assert!(first.contains(&"million_keys"));
        assert!(first.contains(&"first_signal"));
        let second = evaluate_achievements(&pool, &facts, 20_000).await.unwrap();
        assert!(second.is_empty(), "unlock happens once");
        let invalid = CompanionPreferences {
            birthday_month: Some(13),
            birthday_day: Some(1),
            ..saved
        };
        assert!(save_companion_preferences(&pool, invalid).await.is_err());
        let view = crate::domain::views::companion::CompanionPreferencesView {
            greetings_enabled: false,
            reduced_motion: true,
            birthday_month: Some(6),
            birthday_day: Some(18),
            ..Default::default()
        };
        save_companion_preferences_view(&pool, view).await.unwrap();
        assert_eq!(load_companion_preferences_view(&pool).await.unwrap(), view);
        let invalid_view = crate::domain::views::companion::CompanionPreferencesView {
            birthday_month: Some(0),
            birthday_day: Some(10),
            ..view
        };
        assert!(save_companion_preferences_view(&pool, invalid_view)
            .await
            .is_err());
    }
}
