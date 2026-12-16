use super::{achievements, analysis, history, recent, report, today};
use crate::platform::title_aliases::{AliasMap, AliasProvider, LocalTitleAliases};
use crate::{platform::clock::unix_timestamp_millis_i64, Locale};
use sqlx::SqlitePool;
use std::sync::Arc;

pub struct ActivityQueries {
    pub(super) pool: SqlitePool,
    aliases: Arc<LocalTitleAliases>,
}

impl ActivityQueries {
    pub fn new(pool: SqlitePool) -> Self {
        Self {
            pool,
            aliases: Arc::default(),
        }
    }

    pub fn with_title_aliases(mut self, provider: AliasProvider) -> Self {
        self.aliases = Arc::new(LocalTitleAliases::new(provider));
        self
    }

    pub fn with_recording_aliases(mut self, signals: &super::desktop::RecordingSignals) -> Self {
        use super::desktop::TrackingHost;
        self.aliases = signals.titles().aliases.clone();
        self
    }

    pub(super) async fn local_title_names(&self, needed: bool) -> Arc<AliasMap> {
        if needed {
            self.checked_title_aliases().await.unwrap_or_default()
        } else {
            Arc::default()
        }
    }

    pub(super) async fn checked_title_aliases(&self) -> Result<Arc<AliasMap>, String> {
        self.aliases.read().await
    }

    pub(super) async fn title_rule_aliases(
        &self,
        edit: crate::domain::window_titles::TitleRuleEdit,
    ) -> Result<Arc<AliasMap>, String> {
        if matches!(edit, crate::domain::window_titles::TitleRuleEdit::Unblock) {
            Ok(Arc::default())
        } else {
            self.checked_title_aliases().await
        }
    }

    pub async fn load_today_summary(&self, locale: Locale) -> Result<crate::DaySummary, String> {
        self.load_day_summary_at(unix_timestamp_millis_i64(), locale)
            .await
    }

    pub async fn load_day_summary_at(
        &self,
        as_of_ms: i64,
        locale: Locale,
    ) -> Result<crate::DaySummary, String> {
        today::load_day_summary_at(self.pool.clone(), as_of_ms, locale).await
    }

    /// Today's summary under an explicit custom logical day boundary.
    pub async fn load_day_summary_with_boundary(
        &self,
        as_of_ms: i64,
        locale: Locale,
        boundary_minutes: u16,
    ) -> Result<crate::DaySummary, String> {
        today::load_day_summary_with_boundary(
            self.pool.clone(),
            as_of_ms,
            locale,
            Some(crate::domain::day_boundary::DayBoundary::from_minutes(
                boundary_minutes,
            )),
        )
        .await
    }

    pub async fn icons(&self, keys: Vec<String>) -> Result<Vec<(String, Vec<u8>)>, String> {
        today::icons(self.pool.clone(), keys).await
    }

    pub async fn classification_app_usage(
        &self,
        last_sample: Option<i64>,
    ) -> Result<
        std::collections::BTreeMap<String, patina_activity_model::ClassificationUsage>,
        String,
    > {
        super::classification_usage::load(&self.pool, unix_timestamp_millis_i64(), last_sample)
            .await
    }

    pub async fn classification_web_usage(
        &self,
        owners: std::collections::BTreeMap<String, String>,
    ) -> Result<
        std::collections::BTreeMap<String, patina_activity_model::ClassificationUsage>,
        String,
    > {
        super::classification_usage::load_web(&self.pool, unix_timestamp_millis_i64(), &owners)
            .await
    }

    pub async fn ritual_history(
        &self,
        limit: i64,
    ) -> Result<Vec<crate::domain::views::companion::RitualRecord>, String> {
        crate::data::repositories::companion::load_ritual_records(&self.pool, limit)
            .await
            .map_err(|error| format!("load ritual history: {error}"))
    }

    pub async fn companion_preferences(
        &self,
    ) -> Result<crate::domain::views::companion::CompanionPreferencesView, String> {
        crate::data::repositories::companion::load_companion_preferences_view(&self.pool)
            .await
            .map_err(|error| format!("load companion preferences: {error}"))
    }

    pub async fn save_companion_preferences(
        &self,
        value: crate::domain::views::companion::CompanionPreferencesView,
    ) -> Result<(), String> {
        crate::data::repositories::companion::save_companion_preferences_view(&self.pool, value)
            .await
    }

    /// Re-evaluate achievement rules against local history and persist progress.
    pub async fn refresh_achievements(&self, now_ms: i64) -> Result<Vec<&'static str>, String> {
        achievements::evaluate_and_persist(&self.pool, now_ms).await
    }

    /// Evaluate achievement rules against local history before returning progress,
    /// so existing history silently backfills provable unlocks.
    pub async fn achievements(
        &self,
    ) -> Result<Vec<crate::domain::views::companion::AchievementProgressView>, String> {
        achievements::evaluate_and_persist(
            &self.pool,
            crate::platform::clock::unix_timestamp_millis_i64(),
        )
        .await?;
        crate::data::repositories::companion::load_achievement_progress(&self.pool)
            .await
            .map_err(|error| format!("load achievements: {error}"))
    }

    pub async fn wellness_history(
        &self,
        limit: i64,
    ) -> Result<Vec<crate::domain::views::companion::WellnessRecord>, String> {
        crate::data::repositories::companion::load_wellness_records(&self.pool, limit)
            .await
            .map_err(|error| format!("load wellness history: {error}"))
    }

    /// Companion status for the current local date and hour.
    pub async fn companion_status(
        &self,
        now_ms: i64,
    ) -> Result<crate::domain::views::companion::CompanionStatusView, String> {
        use chrono::{Local, TimeZone, Timelike};
        let preferences =
            crate::data::repositories::companion::load_companion_preferences_view(&self.pool)
                .await
                .map_err(|error| format!("load companion preferences: {error}"))?;
        let enabled = sqlx::query_scalar::<_, String>("SELECT value FROM settings WHERE key = ?")
            .bind(crate::domain::settings::COMPANION_MODE_ENABLED_KEY)
            .fetch_optional(&self.pool)
            .await
            .map_err(|error| format!("load companion mode: {error}"))?
            .is_some_and(|raw| crate::domain::settings::parse_boolean_setting(&raw, false));
        let earliest: Option<i64> = sqlx::query_scalar("SELECT MIN(start_time) FROM sessions")
            .fetch_one(&self.pool)
            .await
            .map_err(|error| format!("load first activity: {error}"))?;
        let local = Local
            .timestamp_millis_opt(now_ms)
            .single()
            .ok_or_else(|| "invalid local timestamp".to_string())?;
        let today = local.date_naive();
        let first_day = earliest
            .and_then(|timestamp| Local.timestamp_millis_opt(timestamp).single())
            .map(|value| value.date_naive())
            .filter(|first| *first <= today)
            .unwrap_or(today);
        Ok(crate::domain::views::companion::companion_status(
            today,
            local.hour() as u8,
            first_day,
            enabled,
            &preferences,
        ))
    }

    /// Input totals for the current logical day up to `now_ms`.
    pub async fn today_input_summary(
        &self,
        now_ms: i64,
        boundary_minutes: u16,
    ) -> Result<crate::domain::views::input_stats::InputStatsSummary, String> {
        let boundary = crate::domain::day_boundary::DayBoundary::from_minutes(boundary_minutes);
        let (start_ms, day_end_ms) =
            crate::domain::day_boundary::logical_day_bounds_ms(now_ms, boundary)?;
        let end_ms = day_end_ms.min(now_ms.max(start_ms));
        crate::data::repositories::input_usage::load_summary(&self.pool, start_ms, end_ms)
            .await
            .map_err(|error| format!("load today input statistics: {error}"))
    }

    pub async fn input_stats(
        &self,
        start_ms: i64,
        end_ms: i64,
    ) -> Result<crate::domain::views::input_stats::InputStatsSummary, String> {
        crate::data::repositories::input_usage::load_summary(&self.pool, start_ms, end_ms)
            .await
            .map_err(|error| format!("load input statistics: {error}"))
    }

    pub async fn report(
        &self,
        period: crate::domain::report::ReportPeriod,
        locale: Locale,
    ) -> Result<crate::domain::views::report::ReportView, String> {
        report::load(self, period, locale).await
    }

    pub async fn trends(
        &self,
        range: impl Into<patina_activity_model::DataRange>,
        kind: crate::SeriesKind,
        locale: Locale,
    ) -> Result<crate::Trends, String> {
        analysis::load(self.pool.clone(), range.into(), kind, locale).await
    }

    pub async fn title_usage(
        &self,
        range: impl Into<patina_activity_model::DataRange>,
        locale: Locale,
        last: Option<i64>,
    ) -> Result<crate::domain::window_titles::TitleReport, String> {
        super::titles::load(self, range.into(), locale, last).await
    }

    pub async fn title_intervals(
        &self,
        range: impl Into<patina_activity_model::DataRange>,
        app: &str,
        title: &str,
        locale: Locale,
        last: Option<i64>,
    ) -> Result<Vec<crate::domain::window_titles::TitleInterval>, String> {
        super::titles::intervals(self, range.into(), app, title, locale, last).await
    }

    pub async fn blocked_titles(
        &self,
        locale: Locale,
    ) -> Result<Vec<crate::domain::window_titles::BlockedTitle>, String> {
        super::titles::rules::list(self, locale).await
    }

    pub async fn edit_title_rule(
        &self,
        app: &str,
        title: &str,
        edit: crate::domain::window_titles::TitleRuleEdit,
    ) -> Result<(), String> {
        let aliases = self.title_rule_aliases(edit).await?;
        super::titles::rules::edit(self, app, title, edit, &aliases, &Default::default()).await
    }

    pub async fn history_source(
        &self,
        day: i64,
        app: Option<String>,
        titles: bool,
        web: bool,
        locale: Locale,
        last_successful_sample_ms: Option<i64>,
    ) -> Result<crate::HistoryDay, String> {
        history::load(
            self,
            day,
            app,
            titles,
            last_successful_sample_ms,
            locale,
            web,
        )
        .await
    }

    pub async fn recent(
        &self,
        locale: Locale,
        last_successful_sample_ms: Option<i64>,
    ) -> Result<crate::Recent, String> {
        recent::load(
            self.pool.clone(),
            unix_timestamp_millis_i64(),
            last_successful_sample_ms,
            locale,
        )
        .await
    }
}
