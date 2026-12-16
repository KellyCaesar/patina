#[tokio::test]
async fn extension_preferences_default_off_and_round_trip_through_storage(
) -> Result<(), super::Error> {
    use patina_activity::{ExtensionSettings, Locale, Preferences};

    let root = tempfile::tempdir()?;
    let path = root.path().join("extensions.db");
    let pool = patina_activity::open_database(&path).await?;
    let service = Preferences::new(pool.clone(), Locale::EnUs);
    let original = service.preferences().await?;
    assert_eq!(original.extensions, ExtensionSettings::default());

    let mut draft = original.clone();
    draft.extensions = ExtensionSettings {
        input_tracking: true,
        input_key_details: true,
        input_shortcuts: false,
        companion_mode: true,
    };
    service
        .save_preferences(original.clone(), draft.clone())
        .await?;
    assert_eq!(service.preferences().await?.extensions, draft.extensions);
    pool.close().await;

    let reopened = patina_activity::open_database(&path).await?;
    let service = Preferences::new(reopened.clone(), Locale::EnUs);
    let restored = service.preferences().await?;
    assert_eq!(restored.extensions, draft.extensions);
    assert!(restored.extensions.key_details_enabled());
    assert!(!restored.extensions.shortcut_details_enabled());

    let mut stored_keys: Vec<String> =
        sqlx::query_scalar("SELECT key FROM settings WHERE key LIKE 'input_%' OR key = 'companion_mode_enabled' ORDER BY key")
            .fetch_all(&reopened)
            .await?;
    stored_keys.sort();
    // Unchanged switches keep their default-off representation and are omitted.
    assert_eq!(
        stored_keys,
        [
            "companion_mode_enabled",
            "input_key_details_enabled",
            "input_tracking_enabled"
        ]
    );

    let mut conflict_draft = restored.clone();
    conflict_draft.extensions.companion_mode = false;
    sqlx::query("UPDATE settings SET value='0' WHERE key='companion_mode_enabled'")
        .execute(&reopened)
        .await?;
    let error = service
        .save_preferences(restored, conflict_draft)
        .await
        .unwrap_err();
    assert!(matches!(error, patina_activity::ActivityError::Conflict(_)));
    Ok(())
}

#[test]
fn legacy_preferences_without_extensions_still_deserialize() {
    use patina_activity_model::{AppPreferences, ExtensionSettings};

    let payload = serde_json::json!({
        "web":{"enabled":false,"port":12345,"token":""},
        "remote":{"enabled":false,"url":"","token":"","machine_id":""},
        "desktop":{"show_tray_icon":true,"close_behavior":"tray",
            "launch_at_login":false,"start_minimized":true},
        "gap":180,"idle":900,"minimum":300,"refresh":2,"paused":false,
        "titles":true,"locale":"EnUs","theme":"Dark","schemes":["light","dark"]
    });
    let preferences: AppPreferences = serde_json::from_value(payload).unwrap();
    assert_eq!(preferences.extensions, ExtensionSettings::default());
}

#[tokio::test]
async fn timed_pause_deadline_round_trips_and_clears_when_resumed() -> Result<(), super::Error> {
    use patina_activity::{Locale, Preferences};

    let root = tempfile::tempdir()?;
    let path = root.path().join("timed-pause.db");
    let pool = patina_activity::open_database(&path).await?;
    let service = Preferences::new(pool.clone(), Locale::EnUs);
    let original = service.preferences().await?;
    assert_eq!(original.pause_until_ms, 0);

    let mut paused = original.clone();
    paused.paused = true;
    paused.pause_until_ms = 1_900_000_000_000;
    service.save_preferences(original, paused.clone()).await?;
    assert_eq!(
        service.preferences().await?.pause_until_ms,
        1_900_000_000_000
    );

    let mut resumed = paused.clone();
    resumed.paused = false;
    // A stale deadline is ignored once tracking is resumed manually.
    service.save_preferences(paused, resumed).await?;
    let restored = service.preferences().await?;
    assert!(!restored.paused);
    assert_eq!(restored.pause_until_ms, 0);
    let stored: Option<String> =
        sqlx::query_scalar("SELECT value FROM settings WHERE key='tracking_pause_until_ms'")
            .fetch_optional(&pool)
            .await?;
    assert_eq!(stored.as_deref(), Some("0"));
    pool.close().await;
    Ok(())
}

#[tokio::test]
async fn wellness_preferences_round_trip_and_reject_out_of_range() -> Result<(), super::Error> {
    use patina_activity::{Locale, Preferences};
    use patina_activity_model::wellness::WellnessSettings;

    let root = tempfile::tempdir()?;
    let path = root.path().join("wellness.db");
    let pool = patina_activity::open_database(&path).await?;
    let service = Preferences::new(pool.clone(), Locale::EnUs);
    let original = service.preferences().await?;
    assert_eq!(original.wellness, WellnessSettings::default());
    assert!(!original.wellness.sedentary_enabled);

    let mut draft = original.clone();
    draft.wellness = WellnessSettings {
        sedentary_enabled: true,
        eye_rest_enabled: true,
        late_night_enabled: false,
        sedentary_minutes: 60,
        night_minute_of_day: 90,
    };
    service
        .save_preferences(original.clone(), draft.clone())
        .await?;
    assert_eq!(service.preferences().await?.wellness, draft.wellness);

    let mut invalid = draft.clone();
    invalid.wellness.sedentary_minutes = 5;
    let error = service
        .save_preferences(draft.clone(), invalid)
        .await
        .unwrap_err();
    assert!(
        matches!(error, patina_activity::ActivityError::Rejected(_))
            || error.to_string().contains("invalid")
    );
    pool.close().await;

    let reopened = patina_activity::open_database(&path).await?;
    let restored = Preferences::new(reopened.clone(), Locale::EnUs)
        .preferences()
        .await?;
    assert_eq!(restored.wellness, draft.wellness);
    reopened.close().await;
    Ok(())
}

#[tokio::test]
async fn achievements_query_backfills_provable_unlocks_from_existing_history(
) -> Result<(), super::Error> {
    use patina_activity::ActivityQueries;

    let root = tempfile::tempdir()?;
    let path = root.path().join("achievement-backfill.db");
    let pool = patina_activity::open_database(&path).await?;
    let now = chrono::Local::now().timestamp_millis();
    sqlx::query(
        "INSERT INTO sessions(app_name,exe_name,window_title,start_time,end_time,duration)
         VALUES('Editor','editor.exe','',?1,?2,60000)",
    )
    .bind(now - 120_000)
    .bind(now - 60_000)
    .execute(&pool)
    .await?;
    sqlx::query(
        "INSERT INTO input_usage(minute_start_ms,exe_name,keys) VALUES(?1,'editor.exe',1400)",
    )
    .bind((now - 120_000) / 60_000 * 60_000)
    .execute(&pool)
    .await?;

    let queries = ActivityQueries::new(pool.clone());
    let first = queries.achievements().await?;
    let first_signal = first.iter().find(|row| row.id == "first_signal").unwrap();
    assert!(first_signal.unlocked_at_ms.is_some());
    assert_eq!(first_signal.progress, first_signal.target);
    // Repeated queries do not move the unlock timestamp.
    let second = queries.achievements().await?;
    let again = second.iter().find(|row| row.id == "first_signal").unwrap();
    assert_eq!(again.unlocked_at_ms, first_signal.unlocked_at_ms);
    pool.close().await;
    Ok(())
}

#[tokio::test]
async fn companion_status_query_respects_mode_and_earliest_activity() -> Result<(), super::Error> {
    use patina_activity::ActivityQueries;

    let root = tempfile::tempdir()?;
    let path = root.path().join("companion-status.db");
    let pool = patina_activity::open_database(&path).await?;
    let queries = ActivityQueries::new(pool.clone());
    let now = chrono::Local::now().timestamp_millis();
    let off = queries.companion_status(now).await?;
    assert!(!off.enabled);
    assert_eq!(off.state, None);

    sqlx::query("INSERT OR REPLACE INTO settings(key,value) VALUES('companion_mode_enabled','1')")
        .execute(&pool)
        .await?;
    let first = now - 3 * 86_400_000;
    sqlx::query(
        "INSERT INTO sessions(app_name,exe_name,window_title,start_time,end_time,duration)
         VALUES('Editor','editor.exe','',?1,?2,60000)",
    )
    .bind(first)
    .bind(first + 60_000)
    .execute(&pool)
    .await?;
    let on = queries.companion_status(now).await?;
    assert!(on.enabled);
    assert!(on.state.is_some());
    assert!(on.slot.is_some());
    assert_eq!(on.days_together, 3);
    pool.close().await;
    Ok(())
}

#[tokio::test]
async fn day_start_minutes_round_trips_through_storage() -> Result<(), super::Error> {
    use patina_activity::{Locale, Preferences};

    let root = tempfile::tempdir()?;
    let path = root.path().join("day-boundary.db");
    let pool = patina_activity::open_database(&path).await?;
    let service = Preferences::new(pool.clone(), Locale::EnUs);
    let original = service.preferences().await?;
    assert_eq!(original.day_start_minutes, 0);
    let mut custom = original.clone();
    custom.day_start_minutes = 240;
    service.save_preferences(original, custom).await?;
    assert_eq!(service.preferences().await?.day_start_minutes, 240);
    pool.close().await;
    let reopened = patina_activity::open_database(&path).await?;
    assert_eq!(
        Preferences::new(reopened.clone(), Locale::EnUs)
            .preferences()
            .await?
            .day_start_minutes,
        240
    );
    reopened.close().await;
    Ok(())
}
