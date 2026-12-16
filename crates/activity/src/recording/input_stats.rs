use super::desktop::RecordingSignals;
use crate::data::repositories::input_usage::persist_batch;
use crate::domain::input_usage::{effective_flags, local_day_key_at, InputFlush};
use crate::domain::settings::ExtensionSettings;
use crate::platform::windows::input_raw::{InputSampler, InputSink, InputTarget};
use sqlx::SqlitePool;
use std::sync::Arc;
use tokio::sync::{mpsc, oneshot, watch};

struct HostInputSink {
    host: RecordingSignals,
    sender: mpsc::UnboundedSender<InputFlush>,
}

impl InputSink for HostInputSink {
    fn target(&self, now_ms: i64) -> Option<InputTarget> {
        let extensions = self.host.extensions();
        if !extensions.input_tracking {
            return None;
        }
        let paused = self.host.tracking_paused();
        let flags = effective_flags(&extensions, paused, false, false);
        if !flags.totals {
            return None;
        }
        let exe_name = self.host.input_session_exe()?;
        Some(InputTarget {
            exe_name,
            day_key: local_day_key_at(
                now_ms,
                crate::domain::day_boundary::DayBoundary::from_minutes(
                    self.host.day_start_minutes(),
                ),
            ),
            flags,
        })
    }

    fn deliver(&self, batch: InputFlush) {
        if self.sender.send(batch).is_err() {
            eprintln!("input statistics: persistence queue closed; batch dropped");
        }
    }
}

pub(super) struct InputStatsTask {
    shutdown: Option<oneshot::Sender<()>>,
    handle: tokio::task::JoinHandle<Result<(), String>>,
}

impl InputStatsTask {
    pub(super) fn shutdown(mut self, runtime: &tokio::runtime::Runtime) -> Result<(), String> {
        if let Some(shutdown) = self.shutdown.take() {
            let _ = shutdown.send(());
        }
        runtime
            .block_on(self.handle)
            .map_err(|error| format!("input statistics task: {error}"))?
    }
}

pub(super) fn start(
    runtime: &tokio::runtime::Runtime,
    pool: SqlitePool,
    host: RecordingSignals,
    extensions: watch::Receiver<ExtensionSettings>,
) -> InputStatsTask {
    let (shutdown_tx, shutdown_rx) = oneshot::channel();
    let handle = runtime.spawn(run_supervisor(pool, host, extensions, shutdown_rx));
    InputStatsTask {
        shutdown: Some(shutdown_tx),
        handle,
    }
}

async fn run_supervisor(
    pool: SqlitePool,
    host: RecordingSignals,
    mut extensions: watch::Receiver<ExtensionSettings>,
    mut shutdown: oneshot::Receiver<()>,
) -> Result<(), String> {
    let (sender, mut receiver) = mpsc::unbounded_channel::<InputFlush>();
    let mut sampler: Option<InputSampler> = None;
    let mut start_failed = false;

    loop {
        let enabled = extensions.borrow().input_tracking;
        if enabled && sampler.is_none() && !start_failed {
            let sink = Arc::new(HostInputSink {
                host: host.clone(),
                sender: sender.clone(),
            });
            match InputSampler::start(sink) {
                Ok(running) => sampler = Some(running),
                Err(error) => {
                    eprintln!("input statistics sampler unavailable: {error}");
                    start_failed = true;
                }
            }
        } else if !enabled {
            drop(sampler.take());
            start_failed = false;
        }

        tokio::select! {
            _ = &mut shutdown => {
                drop(sampler.take());
                drain_batches(&pool, &mut receiver).await;
                return Ok(());
            }
            changed = extensions.changed() => {
                if changed.is_err() {
                    break;
                }
            }
            batch = receiver.recv() => {
                if let Some(batch) = batch {
                    if let Err(error) = persist_batch(&pool, &batch).await {
                        eprintln!("persist input statistics batch: {error}");
                    }
                } else {
                    break;
                }
            }
        }
    }
    drop(sampler.take());
    drain_batches(&pool, &mut receiver).await;
    Ok(())
}

async fn drain_batches(pool: &SqlitePool, receiver: &mut mpsc::UnboundedReceiver<InputFlush>) {
    while let Ok(batch) = receiver.try_recv() {
        if let Err(error) = persist_batch(pool, &batch).await {
            eprintln!("persist input statistics batch: {error}");
        }
    }
}
