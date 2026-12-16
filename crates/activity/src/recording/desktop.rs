use super::{achievements, input_stats, ritual, wellness};
use crate::domain::settings::ExtensionSettings;
use crate::domain::tracking::{ActiveSessionSnapshot, TrackingStatusSnapshot};
use crate::domain::wellness::WellnessSettings;
use crate::{data, engine::tracking, platform};
use data::repositories::app_settings::{commit_app_setting_mutations, AppSettingMutation};
use futures_util::FutureExt;
use sqlx::SqlitePool;
use std::{
    path::Path,
    sync::{
        atomic::{AtomicBool, AtomicU16, Ordering},
        Arc,
    },
};
pub(super) use tracking::host::TrackingHost;
use tracking::{
    pause_state::TrackingPauseRuntimeState, ports::SharedTrackingDataStore,
    runtime_snapshot::TrackingRuntimeSnapshotState, title_state::TitleRecordingRuntimeState,
    watchdog::RuntimeHealthState,
};

type RecordingTask = tokio::task::JoinHandle<Result<(), String>>;

#[derive(Default)]
struct PowerEvents {
    tasks: tokio::task::JoinSet<Result<(), String>>,
    failure: Option<String>,
}

impl PowerEvents {
    fn record(&mut self, result: Result<Result<(), String>, tokio::task::JoinError>) {
        if let Err(error) = result
            .map_err(|error| error.to_string())
            .and_then(|outcome| outcome)
        {
            eprintln!("recording power event: {error}");
            self.failure.get_or_insert(error);
        }
    }
}

struct State {
    snapshot_changed: tokio::sync::watch::Sender<u64>,
    pause: TrackingPauseRuntimeState,
    titles: TitleRecordingRuntimeState,
    projection: TrackingRuntimeSnapshotState,
    extensions: tokio::sync::watch::Sender<ExtensionSettings>,
    pause_deadline: tokio::sync::watch::Sender<i64>,
    wellness: tokio::sync::watch::Sender<WellnessSettings>,
    day_start_minutes: AtomicU16,
    stopped: AtomicBool,
    changed: Box<dyn Fn() + Send + Sync>,
    power_tasks: std::sync::Mutex<Option<PowerEvents>>,
}

#[derive(Clone)]
pub struct RecordingSignals(Arc<State>);
impl RecordingSignals {
    pub fn new(changed: impl Fn() + Send + Sync + 'static) -> Self {
        Self(Arc::new(State {
            snapshot_changed: tokio::sync::watch::channel(0).0,
            pause: Default::default(),
            titles: Default::default(),
            projection: Default::default(),
            extensions: tokio::sync::watch::channel(ExtensionSettings::default()).0,
            pause_deadline: tokio::sync::watch::channel(0).0,
            wellness: tokio::sync::watch::channel(WellnessSettings::default()).0,
            day_start_minutes: AtomicU16::new(0),
            stopped: AtomicBool::new(false),
            changed: Box::new(changed),
            power_tasks: std::sync::Mutex::new(Some(PowerEvents::default())),
        }))
    }
    pub(super) fn notify(&self) {
        (self.0.changed)();
    }
    pub(super) fn snapshot_changes(&self) -> tokio::sync::watch::Receiver<u64> {
        self.0.snapshot_changed.subscribe()
    }
    /// Publish optional extension preferences to recording supervisors.
    pub fn set_extensions(&self, extensions: ExtensionSettings) {
        self.0.extensions.send_replace(extensions);
    }
    pub(crate) fn extensions(&self) -> ExtensionSettings {
        *self.0.extensions.borrow()
    }
    /// Publish the absolute timed-pause deadline in epoch milliseconds; 0 means none.
    pub fn set_pause_deadline(&self, deadline_ms: i64) {
        let deadline_ms = deadline_ms.max(0);
        self.0.pause_deadline.send_if_modified(|current| {
            let changed = *current != deadline_ms;
            *current = deadline_ms;
            changed
        });
    }
    pub(crate) fn subscribe_pause_deadline(&self) -> tokio::sync::watch::Receiver<i64> {
        self.0.pause_deadline.subscribe()
    }
    /// Publish wellness reminder switches and thresholds to the scheduler.
    pub fn set_wellness_settings(&self, settings: WellnessSettings) {
        self.0.wellness.send_if_modified(|current| {
            let changed = *current != settings;
            *current = settings;
            changed
        });
    }
    pub(crate) fn subscribe_wellness_settings(
        &self,
    ) -> tokio::sync::watch::Receiver<WellnessSettings> {
        self.0.wellness.subscribe()
    }
    pub fn set_day_start_minutes(&self, minutes: u16) {
        self.0.day_start_minutes.store(
            minutes.min(crate::domain::day_boundary::MAX_DAY_START_MINUTES),
            Ordering::Release,
        );
    }
    pub(crate) fn day_start_minutes(&self) -> u16 {
        self.0.day_start_minutes.load(Ordering::Acquire)
    }
    pub(crate) fn tracking_paused(&self) -> bool {
        self.0
            .pause
            .snapshot()
            .is_none_or(|snapshot| snapshot.tracking_paused)
    }
    pub(crate) fn input_session_exe(&self) -> Option<String> {
        self.0.projection.input_session_exe()
    }
    pub(crate) fn subscribe_extensions(&self) -> tokio::sync::watch::Receiver<ExtensionSettings> {
        self.0.extensions.subscribe()
    }
}
impl TrackingHost for RecordingSignals {
    fn pause(&self) -> &TrackingPauseRuntimeState {
        &self.0.pause
    }
    fn titles(&self) -> &TitleRecordingRuntimeState {
        &self.0.titles
    }
    fn projection(&self) -> &TrackingRuntimeSnapshotState {
        &self.0.projection
    }
    fn active_window_changed(&self, _: &platform::windows::foreground::WindowInfo) {
        self.0
            .snapshot_changed
            .send_modify(|revision| *revision = revision.wrapping_add(1));
        self.notify();
    }
    fn data_changed(&self, _: &str, _: u64) -> Result<(), String> {
        self.0
            .snapshot_changed
            .send_modify(|revision| *revision = revision.wrapping_add(1));
        self.notify();
        Ok(())
    }
}

pub use patina_activity_model::views::tracking::CurrentActivity;

fn recording_activity(
    status: &TrackingStatusSnapshot,
    anonymous: bool,
    session: Option<ActiveSessionSnapshot>,
) -> CurrentActivity {
    if !status.is_tracking_active {
        return CurrentActivity::Inactive;
    }
    let app_name = if anonymous {
        None
    } else if let Some(session) = session {
        Some(if session.app_name.is_empty() {
            session.exe_name
        } else {
            session.app_name
        })
    } else {
        return CurrentActivity::Waiting;
    };
    CurrentActivity::Recording {
        app_name,
        sustained: status.sustained_participation_active,
    }
}

#[derive(Clone)]
pub struct RecordingControl {
    host: RecordingSignals,
    runtime: tokio::runtime::Handle,
    pool: SqlitePool,
    data: SharedTrackingDataStore,
    health: Arc<RuntimeHealthState>,
}

pub struct Recorder<'runtime> {
    runtime: &'runtime tokio::runtime::Runtime,
    control: RecordingControl,
    tasks: std::cell::Cell<Vec<RecordingTask>>,
    input_stats: std::cell::Cell<Option<input_stats::InputStatsTask>>,
}

pub async fn open_database(path: &Path) -> Result<SqlitePool, String> {
    patina_storage::sqlite_pool::storage_upgrade::open_profile_database(path).await
}

impl<'runtime> Recorder<'runtime> {
    pub fn start(
        runtime: &'runtime tokio::runtime::Runtime,
        pool: SqlitePool,
        host: RecordingSignals,
    ) -> Result<Self, String> {
        let data = runtime.block_on(async {
            let fixed = pool.clone();
            let data = data::tracking_runtime::shared_from_provider(
                Arc::new(move || {
                    let pool = fixed.clone();
                    Box::pin(async move { Ok(pool) })
                }),
                Arc::new(|_| {}),
            )
            .await
            .map_err(|e| e.to_string())?;
            tracking::startup::initialize_tracker(&host, data.as_ref())
                .await
                .map_err(|e| e.to_string())?;
            Ok::<_, String>(data)
        })?;
        platform::windows::audio::start_signal_source(runtime.handle(), host.pause().subscribe());
        platform::windows::media::start_signal_source(runtime.handle(), host.pause().subscribe());
        let health = Arc::new(RuntimeHealthState::default());
        let control = RecordingControl {
            runtime: runtime.handle().clone(),
            pool: pool.clone(),
            host: host.clone(),
            health: health.clone(),
            data: data.clone(),
        };
        let tasks = vec![
            runtime.spawn(observe_recorder_task(
                "tracking",
                host.clone(),
                tracking::runtime::run(host.clone(), health.clone(), data.clone()),
            )),
            runtime.spawn(observe_recorder_task(
                "watchdog",
                host.clone(),
                tracking::watchdog::watch(host.clone(), health.clone(), data.clone()),
            )),
            runtime.spawn(observe_recorder_task(
                "pause_deadline",
                host.clone(),
                watch_pause_deadline(control.clone()),
            )),
            runtime.spawn(observe_recorder_task(
                "achievements",
                host.clone(),
                refresh_achievements_periodically(pool.clone()),
            )),
            runtime.spawn(observe_recorder_task(
                "wellness",
                host.clone(),
                wellness::run(pool.clone(), host.clone()),
            )),
            runtime.spawn(observe_recorder_task(
                "rituals",
                host.clone(),
                ritual::run(pool.clone(), host.clone()),
            )),
        ];
        let input_stats =
            input_stats::start(runtime, pool, host.clone(), host.subscribe_extensions());
        Ok(Self {
            runtime,
            control,
            tasks: std::cell::Cell::new(tasks),
            input_stats: std::cell::Cell::new(Some(input_stats)),
        })
    }
    pub fn control(&self) -> RecordingControl {
        self.control.clone()
    }
}

impl RecordingControl {
    pub async fn edit_title_rule(
        &self,
        queries: &super::queries::ActivityQueries,
        app: &str,
        title: &str,
        edit: crate::domain::window_titles::TitleRuleEdit,
    ) -> Result<(), String> {
        let aliases = queries.title_rule_aliases(edit).await?;
        let _guard = self.host.projection().transition.lock().await;
        let pending_names = self.data.pending_session_names();
        super::titles::rules::edit(queries, app, title, edit, &aliases, &pending_names).await?;
        self.host.titles().invalidate_app_overrides();
        self.host.projection().note_tracking_policy_change();
        self.host.notify();
        Ok(())
    }
    pub fn last_successful_sample_ms(&self) -> Option<i64> {
        self.health.snapshot().last_successful_sample_ms
    }
    pub fn paused(&self) -> bool {
        self.host
            .pause()
            .snapshot()
            .is_none_or(|s| s.tracking_paused)
    }

    pub fn current_activity(&self) -> CurrentActivity {
        if self.host.0.stopped.load(Ordering::Acquire) {
            return CurrentActivity::Unavailable;
        }
        if self.paused() {
            return CurrentActivity::Paused;
        }
        let Some(snapshot) = self.host.projection().snapshot() else {
            return CurrentActivity::Waiting;
        };
        if snapshot.probe_status != tracking::runtime_snapshot::TrackingRuntimeProbeStatus::Ok {
            return CurrentActivity::Unavailable;
        }
        recording_activity(
            &snapshot.status,
            snapshot.anonymous,
            snapshot.active_session,
        )
    }

    pub fn set_paused(
        &self,
        paused: bool,
    ) -> impl std::future::Future<Output = Result<(), String>> + 'static {
        let host = self.host.clone();
        let pool = self.pool.clone();
        let write = self.runtime.spawn(async move {
            let _guard = host.projection().transition.lock().await;
            if host
                .0
                .power_tasks
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .is_none()
            {
                return Err("recorder has stopped".into());
            }
            commit_app_setting_mutations(
                &pool,
                &[AppSettingMutation {
                    key: "tracking_paused".into(),
                    value: if paused { "1" } else { "0" }.into(),
                }],
            )
            .await
            .map_err(|e| e.to_string())?;
            host.pause()
                .set_after_write(paused, platform::clock::unix_timestamp_millis_i64());
            host.titles().clear_browser_title();
            host.titles().clear_anonymous_web();
            host.projection().note_tracking_policy_change();
            host.notify();
            Ok(())
        });
        async move { write.await.map_err(|e| e.to_string())? }
    }

    /// Pause for a bounded duration or resume immediately; `None` clears the pause.
    pub fn set_timed_pause(
        &self,
        duration: Option<crate::domain::pause_schedule::PauseDuration>,
    ) -> impl std::future::Future<Output = Result<(), String>> + 'static {
        let host = self.host.clone();
        let pool = self.pool.clone();
        let write = self.runtime.spawn(async move {
            let _guard = host.projection().transition.lock().await;
            if host
                .0
                .power_tasks
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .is_none()
            {
                return Err("recorder has stopped".into());
            }
            let now = platform::clock::unix_timestamp_millis_i64();
            let deadline = duration.map(|duration| {
                crate::domain::pause_schedule::pause_deadline_ms(
                    now,
                    duration,
                    crate::domain::day_boundary::DayBoundary::from_minutes(
                        host.day_start_minutes(),
                    ),
                )
            });
            let paused = deadline.is_some();
            commit_app_setting_mutations(
                &pool,
                &[
                    AppSettingMutation {
                        key: "tracking_paused".into(),
                        value: if paused { "1" } else { "0" }.into(),
                    },
                    AppSettingMutation {
                        key: "tracking_pause_until_ms".into(),
                        value: deadline.unwrap_or(0).to_string(),
                    },
                ],
            )
            .await
            .map_err(|e| e.to_string())?;
            host.pause().set_after_write(paused, now);
            host.set_pause_deadline(deadline.unwrap_or(0));
            host.titles().clear_browser_title();
            host.titles().clear_anonymous_web();
            host.projection().note_tracking_policy_change();
            host.notify();
            Ok(())
        });
        async move { write.await.map_err(|e| e.to_string())? }
    }

    pub fn power(&self, event: &str) {
        let mut pending = self
            .host
            .0
            .power_tasks
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let Some(tasks) = pending.as_mut() else {
            return;
        };
        self.host
            .projection()
            .note_power_event(event, platform::clock::unix_timestamp_millis_i64());
        let host = self.host.clone();
        let data = self.data.clone();
        while let Some(result) = tasks.tasks.try_join_next() {
            tasks.record(result);
        }
        tasks.tasks.spawn_on(async move {
            tracking::runtime::handle_power_lifecycle_event(host, data.as_ref()).await
        }, &self.runtime);
    }
}

async fn refresh_achievements_periodically(pool: SqlitePool) -> Result<(), String> {
    let mut interval = tokio::time::interval(std::time::Duration::from_secs(3600));
    loop {
        interval.tick().await;
        let now = platform::clock::unix_timestamp_millis_i64();
        if let Err(error) = achievements::evaluate_and_persist(&pool, now).await {
            eprintln!("achievement evaluation: {error}");
        }
    }
}

async fn watch_pause_deadline(control: RecordingControl) -> Result<(), String> {
    let mut deadlines = control.host.subscribe_pause_deadline();
    loop {
        let deadline = *deadlines.borrow_and_update();
        if deadline <= 0 {
            if deadlines.changed().await.is_err() {
                return Ok(());
            }
            continue;
        }
        let now = platform::clock::unix_timestamp_millis_i64();
        if deadline <= now {
            resume_expired_pause(&control, deadline).await?;
            if *deadlines.borrow() == deadline {
                let _ = deadlines.changed().await;
            }
            continue;
        }
        let wait = std::time::Duration::from_millis((deadline - now) as u64);
        tokio::select! {
            changed = deadlines.changed() => {
                if changed.is_err() {
                    return Ok(());
                }
            }
            _ = tokio::time::sleep(wait) => {}
        }
    }
}

async fn resume_expired_pause(control: &RecordingControl, deadline: i64) -> Result<(), String> {
    let _guard = control.host.projection().transition.lock().await;
    if control
        .host
        .0
        .power_tasks
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .is_none()
    {
        return Err("recorder has stopped".into());
    }
    let (paused, stored): (Option<String>, Option<String>) = sqlx::query_as(
        "SELECT (SELECT value FROM settings WHERE key='tracking_paused'),
                (SELECT value FROM settings WHERE key='tracking_pause_until_ms')",
    )
    .fetch_one(&control.pool)
    .await
    .map_err(|e| e.to_string())?;
    let current = stored.and_then(|raw| raw.parse::<i64>().ok()).unwrap_or(0);
    if paused.as_deref() != Some("1") || current != deadline {
        control.host.set_pause_deadline(0);
        return Ok(());
    }
    commit_app_setting_mutations(
        &control.pool,
        &[
            AppSettingMutation {
                key: "tracking_paused".into(),
                value: "0".into(),
            },
            AppSettingMutation {
                key: "tracking_pause_until_ms".into(),
                value: "0".into(),
            },
        ],
    )
    .await
    .map_err(|e| e.to_string())?;
    let now = platform::clock::unix_timestamp_millis_i64();
    control.host.pause().set_after_write(false, now);
    control.host.set_pause_deadline(0);
    control.host.titles().clear_browser_title();
    control.host.titles().clear_anonymous_web();
    control.host.projection().note_tracking_policy_change();
    control.host.notify();
    Ok(())
}

async fn observe_recorder_task(
    name: &str,
    host: RecordingSignals,
    run: impl std::future::Future<Output = Result<(), String>>,
) -> Result<(), String> {
    let result = std::panic::AssertUnwindSafe(run)
        .catch_unwind()
        .await
        .unwrap_or_else(|_| Err(format!("{name} panicked; restart requires reconciliation")));
    if let Err(error) = &result {
        eprintln!("{name}: {error}");
    }
    host.0.stopped.store(true, Ordering::Release);
    host.notify();
    result
}

impl Recorder<'_> {
    pub fn shutdown(&self) -> Result<(), String> {
        let input_result = match self.input_stats.take() {
            Some(task) => task.shutdown(self.runtime),
            None => Ok(()),
        };
        let tasks = self.tasks.take();
        if tasks.is_empty() {
            return input_result;
        }
        let mut pending = self
            .control
            .host
            .0
            .power_tasks
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .take()
            .unwrap_or_default();
        let result = self.runtime.block_on(async {
            while let Some(result) = pending.tasks.join_next().await {
                pending.record(result);
            }
            let mut stopped = pending.failure.map_or(Ok(()), Err);
            let _guard = self.control.host.projection().transition.lock().await;
            for task in tasks {
                task.abort();
                match task.await {
                    Ok(outcome) => stopped = stopped.and(outcome),
                    Err(error) if !error.is_cancelled() => {
                        stopped = stopped.and(Err(error.to_string()))
                    }
                    Err(_) => {}
                }
            }
            self.control.host.pause().pause_until_verified();
            self.control.host.0.stopped.store(true, Ordering::Release);
            if let Some(t) = self.control.health.snapshot().last_successful_sample_ms {
                self.control
                    .data
                    .end_active_sessions(t)
                    .await
                    .map_err(|error| error.to_string())?;
            }
            stopped
        });
        platform::windows::native_probe::shutdown();
        input_result.and(result)
    }
}

impl Drop for Recorder<'_> {
    fn drop(&mut self) {
        if let Err(error) = self.shutdown() {
            eprintln!("stop recorder: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recording_activity_follows_participation_without_changing_sessions() {
        let session = ActiveSessionSnapshot {
            id: 1,
            app_name: "Douyin".into(),
            exe_name: "douyin.exe".into(),
            start_time: 1,
            continuity_group_start_time: 1,
            closed_duration_ms: 0,
        };
        let mut status = TrackingStatusSnapshot {
            is_tracking_active: true,
            sustained_participation_eligible: true,
            ..Default::default()
        };
        for active in [false, true, false] {
            status.sustained_participation_active = active;
            assert!(matches!(
                recording_activity(&status, false, Some(session.clone())),
                CurrentActivity::Recording { app_name: Some(name), sustained }
                    if name == "Douyin" && sustained == active
            ));
            assert!(matches!(
                recording_activity(&status, true, Some(session.clone())),
                CurrentActivity::Recording { app_name: None, sustained } if sustained == active
            ));
        }
        status.sustained_participation_active = true;
        assert!(matches!(
            recording_activity(&status, false, None),
            CurrentActivity::Waiting
        ));
        status.is_tracking_active = false;
        assert!(matches!(
            recording_activity(&status, false, Some(session)),
            CurrentActivity::Inactive
        ));
    }

    #[test]
    fn shutdown_seals_at_the_last_sample_and_rejects_later_pause_requests() {
        let root = tempfile::tempdir().unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let pool = runtime
            .block_on(open_database(&root.path().join("patina.db")))
            .unwrap();
        runtime
            .block_on(
                sqlx::query(
                    "INSERT OR REPLACE INTO settings(key,value) VALUES('tracking_paused','1')",
                )
                .execute(&pool),
            )
            .unwrap();
        let recorder =
            Recorder::start(&runtime, pool.clone(), RecordingSignals::new(|| {})).unwrap();
        let control = recorder.control();
        let start_ms = platform::clock::unix_timestamp_millis_i64() - 30_000;
        let last_sample_ms = start_ms + 4000;
        runtime.block_on(async {
            let _guard = control.host.projection().transition.lock().await;
            sqlx::query("INSERT INTO sessions(exe_name,app_name,start_time) VALUES('shutdown.exe','Shutdown',?)")
                .bind(start_ms).execute(&pool).await.unwrap();
            control.health.note_successful_sample(last_sample_ms);
        });
        recorder.shutdown().unwrap();
        recorder.shutdown().unwrap();
        control.power("resume");
        assert!(runtime.block_on(control.set_paused(false)).is_err());
        assert!(matches!(
            control.current_activity(),
            CurrentActivity::Unavailable
        ));
        let row: (i64, i64) = runtime
            .block_on(
                sqlx::query_as(
                    "SELECT end_time,duration FROM sessions WHERE exe_name='shutdown.exe'",
                )
                .fetch_one(&pool),
            )
            .unwrap();
        assert_eq!(row, (last_sample_ms, 4000));
        runtime.block_on(pool.close());
    }
}
