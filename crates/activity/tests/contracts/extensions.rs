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
