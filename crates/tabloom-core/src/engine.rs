use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tokio::sync::watch;
use tokio::task::JoinHandle;

use crate::cdp::CdpClient;
use crate::config::{EngineMode, JobProfile};
use crate::error::{Result, TabloomError};
use crate::logger::{LogBuffer, LogLevel};
use crate::proxy::ProxySelector;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkerStatus {
    Idle,
    Running,
    Paused,
    Completed,
    Stopped,
    Error,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkerSnapshot {
    pub worker_id: usize,
    pub status: WorkerStatus,
    pub url: String,
    pub cycle: u64,
    pub target_iterations: u64,
    pub last_status_code: Option<u16>,
    pub avg_latency_ms: f64,
    pub errors: u64,
    pub proxy_used: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EngineSnapshot {
    pub running: bool,
    pub paused: bool,
    pub engine_mode: EngineMode,
    pub total_workers: usize,
    pub active_workers: usize,
    pub completed_cycles: u64,
    pub total_errors: u64,
    pub workers: Vec<WorkerSnapshot>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ControlSignal {
    Run,
    Pause,
    Stop,
}

struct ActiveRun {
    control_tx: watch::Sender<ControlSignal>,
    handles: Vec<JoinHandle<()>>,
}

/// High-concurrency 3-tier Tabloom v2 orchestrator supporting 100x+ simultaneous workers.
pub struct TabloomEngine {
    logs: LogBuffer,
    workers: Arc<Mutex<Vec<WorkerSnapshot>>>,
    engine_mode: Arc<Mutex<EngineMode>>,
    paused: Arc<Mutex<bool>>,
    active_run: Mutex<Option<ActiveRun>>,
}

impl TabloomEngine {
    pub fn new(log_capacity: usize) -> Self {
        Self {
            logs: LogBuffer::new(log_capacity),
            workers: Arc::new(Mutex::new(Vec::new())),
            engine_mode: Arc::new(Mutex::new(EngineMode::HttpTurbo)),
            paused: Arc::new(Mutex::new(false)),
            active_run: Mutex::new(None),
        }
    }

    pub fn logs(&self) -> &LogBuffer {
        &self.logs
    }

    pub fn is_running(&self) -> bool {
        let guard = self
            .active_run
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        guard
            .as_ref()
            .is_some_and(|run| run.handles.iter().any(|h| !h.is_finished()))
    }

    pub fn start(&self, profile: JobProfile) -> Result<()> {
        profile.validate()?;
        let proxy_selector = ProxySelector::from_config(&profile.proxy_pool)?.map(Arc::new);

        let mut run_guard = self
            .active_run
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if run_guard
            .as_ref()
            .is_some_and(|r| r.handles.iter().any(|h| !h.is_finished()))
        {
            return Err(TabloomError::AlreadyRunning);
        }

        if matches!(
            profile.engine_mode,
            EngineMode::PooledCdp | EngineMode::DedicatedWindow
        ) && profile.cdp_endpoint.is_none()
        {
            return Err(TabloomError::InvalidConfig(
                "cdp_endpoint (ws://...) is required for CDP engine modes".to_string(),
            ));
        }

        *self
            .engine_mode
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = profile.engine_mode;
        *self.paused.lock().unwrap_or_else(PoisonError::into_inner) = false;

        let initial_workers: Vec<WorkerSnapshot> = (0..profile.concurrency)
            .map(|id| WorkerSnapshot {
                worker_id: id,
                status: WorkerStatus::Running,
                url: profile.url_for(id, 0).to_string(),
                cycle: 0,
                target_iterations: profile.iterations,
                last_status_code: None,
                avg_latency_ms: 0.0,
                errors: 0,
                proxy_used: None,
            })
            .collect();
        *self.workers.lock().unwrap_or_else(PoisonError::into_inner) = initial_workers;

        let (control_tx, control_rx) = watch::channel(ControlSignal::Run);
        let shared_profile = Arc::new(profile);
        let mut handles = Vec::with_capacity(shared_profile.concurrency);

        self.logs.push(
            LogLevel::Info,
            None,
            format!(
                "Launching {} workers in {:?} mode",
                shared_profile.concurrency, shared_profile.engine_mode
            ),
        );

        let shared_http_client =
            if shared_profile.engine_mode == EngineMode::HttpTurbo && proxy_selector.is_none() {
                Some(
                    reqwest::Client::builder()
                        .timeout(Duration::from_millis(shared_profile.timing.timeout_ms))
                        .pool_max_idle_per_host(shared_profile.concurrency.min(256))
                        .build()
                        .map_err(|e| TabloomError::Network(e.to_string()))?,
                )
            } else {
                None
            };

        for worker_id in 0..shared_profile.concurrency {
            let prof = Arc::clone(&shared_profile);
            let workers_ref = Arc::clone(&self.workers);
            let logs_ref = self.logs.clone();
            let proxy_sel = proxy_selector.clone();
            let mut rx = control_rx.clone();
            let base_client = shared_http_client.clone();

            let handle = tokio::spawn(async move {
                let mut cycle: u64 = 0;
                let mut total_latency_ms: f64 = 0.0;
                let mut successes: u64 = 0;

                loop {
                    // Check control signal (pause / stop)
                    let sig = *rx.borrow();
                    if sig == ControlSignal::Stop {
                        set_worker_status(&workers_ref, worker_id, WorkerStatus::Stopped);
                        break;
                    }
                    if sig == ControlSignal::Pause {
                        set_worker_status(&workers_ref, worker_id, WorkerStatus::Paused);
                        if rx.changed().await.is_err() {
                            break;
                        }
                        if *rx.borrow() == ControlSignal::Stop {
                            set_worker_status(&workers_ref, worker_id, WorkerStatus::Stopped);
                            break;
                        }
                        set_worker_status(&workers_ref, worker_id, WorkerStatus::Running);
                    }

                    let target_url = prof.url_for(worker_id, cycle).to_string();
                    let ua = prof.user_agent_for(worker_id).map(String::from);
                    let proxy_str = proxy_sel
                        .as_ref()
                        .map(|s| s.select(worker_id, cycle).to_string());

                    let started = Instant::now();
                    let step_result: Result<Option<u16>> = match prof.engine_mode {
                        EngineMode::HttpTurbo => {
                            execute_http_cycle(
                                base_client.as_ref(),
                                &target_url,
                                ua.as_deref(),
                                proxy_str.as_deref(),
                                prof.timing.timeout_ms,
                            )
                            .await
                        }
                        EngineMode::PooledCdp | EngineMode::DedicatedWindow => {
                            let ws_url = prof.cdp_endpoint.as_deref().unwrap_or_default();
                            let client = CdpClient::new(ws_url, prof.timing.timeout_ms);
                            client
                                .run_isolated_tab_cycle(
                                    &target_url,
                                    proxy_str.as_deref(),
                                    ua.as_deref(),
                                    &prof.resource_block,
                                    &prof.recipe,
                                )
                                .await
                                .map(|()| Some(200))
                        }
                    };
                    let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
                    cycle += 1;

                    match step_result {
                        Ok(code) => {
                            successes += 1;
                            total_latency_ms += elapsed_ms;
                            let avg = total_latency_ms / successes as f64;
                            let mut guard =
                                workers_ref.lock().unwrap_or_else(PoisonError::into_inner);
                            if let Some(w) = guard.get_mut(worker_id) {
                                w.url = target_url.clone();
                                w.cycle = cycle;
                                w.last_status_code = code;
                                w.avg_latency_ms = (avg * 100.0).round() / 100.0;
                                w.proxy_used = proxy_str;
                            }
                        }
                        Err(err) => {
                            logs_ref.push(
                                LogLevel::Error,
                                Some(worker_id),
                                format!("Cycle {cycle} failed on {target_url}: {err}"),
                            );
                            let mut guard =
                                workers_ref.lock().unwrap_or_else(PoisonError::into_inner);
                            if let Some(w) = guard.get_mut(worker_id) {
                                w.url = target_url.clone();
                                w.cycle = cycle;
                                w.errors += 1;
                                w.status = WorkerStatus::Error;
                                w.proxy_used = proxy_str;
                            }
                        }
                    }

                    if prof.iterations > 0 && cycle >= prof.iterations {
                        set_worker_status(&workers_ref, worker_id, WorkerStatus::Completed);
                        break;
                    }

                    let delay = prof.timing.effective_delay_ms(worker_id, cycle);
                    if delay > 0 {
                        tokio::select! {
                            _ = tokio::time::sleep(Duration::from_millis(delay)) => {}
                            _ = rx.changed() => {
                                if *rx.borrow() == ControlSignal::Stop {
                                    set_worker_status(&workers_ref, worker_id, WorkerStatus::Stopped);
                                    break;
                                }
                            }
                        }
                    }
                }
            });
            handles.push(handle);
        }

        *run_guard = Some(ActiveRun {
            control_tx,
            handles,
        });
        Ok(())
    }

    pub fn pause(&self) -> Result<()> {
        let guard = self
            .active_run
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let run = guard.as_ref().ok_or(TabloomError::NotRunning)?;
        let _ = run.control_tx.send(ControlSignal::Pause);
        *self.paused.lock().unwrap_or_else(PoisonError::into_inner) = true;
        self.logs.push(LogLevel::Info, None, "Engine paused");
        Ok(())
    }

    pub fn resume(&self) -> Result<()> {
        let guard = self
            .active_run
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let run = guard.as_ref().ok_or(TabloomError::NotRunning)?;
        let _ = run.control_tx.send(ControlSignal::Run);
        *self.paused.lock().unwrap_or_else(PoisonError::into_inner) = false;
        self.logs.push(LogLevel::Info, None, "Engine resumed");
        Ok(())
    }

    /// Immediate emergency stop: signals all workers and aborts remaining tasks cleanly.
    pub async fn stop(&self) -> Result<()> {
        let active = {
            let mut guard = self
                .active_run
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            guard.take()
        };
        let run = active.ok_or(TabloomError::NotRunning)?;
        let _ = run.control_tx.send(ControlSignal::Stop);
        *self.paused.lock().unwrap_or_else(PoisonError::into_inner) = false;
        for h in run.handles {
            h.abort();
            let _ = h.await;
        }
        {
            let mut wguard = self.workers.lock().unwrap_or_else(PoisonError::into_inner);
            for w in wguard.iter_mut() {
                if matches!(w.status, WorkerStatus::Running | WorkerStatus::Paused) {
                    w.status = WorkerStatus::Stopped;
                }
            }
        }
        self.logs
            .push(LogLevel::Warn, None, "Emergency stop executed");
        Ok(())
    }

    /// Wait for all finite-iteration workers to complete naturally.
    pub async fn wait_for_completion(&self) {
        let handles = {
            let mut guard = self
                .active_run
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            guard.take().map(|r| r.handles).unwrap_or_default()
        };
        for h in handles {
            let _ = h.await;
        }
    }

    pub fn snapshot(&self) -> EngineSnapshot {
        let workers = self
            .workers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let active_workers = workers
            .iter()
            .filter(|w| matches!(w.status, WorkerStatus::Running | WorkerStatus::Paused))
            .count();
        let completed_cycles = workers.iter().map(|w| w.cycle).sum();
        let total_errors = workers.iter().map(|w| w.errors).sum();
        EngineSnapshot {
            running: self.is_running(),
            paused: *self.paused.lock().unwrap_or_else(PoisonError::into_inner),
            engine_mode: *self
                .engine_mode
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
            total_workers: workers.len(),
            active_workers,
            completed_cycles,
            total_errors,
            workers,
        }
    }
}

fn set_worker_status(
    workers: &Arc<Mutex<Vec<WorkerSnapshot>>>,
    worker_id: usize,
    status: WorkerStatus,
) {
    let mut guard = workers.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(w) = guard.get_mut(worker_id) {
        w.status = status;
    }
}

async fn execute_http_cycle(
    shared_client: Option<&reqwest::Client>,
    url: &str,
    user_agent: Option<&str>,
    proxy: Option<&str>,
    timeout_ms: u64,
) -> Result<Option<u16>> {
    let owned_client;
    let client = if let Some(p) = proxy {
        let proxy_obj = reqwest::Proxy::all(p)
            .map_err(|e| TabloomError::InvalidProxy(p.to_string(), e.to_string()))?;
        owned_client = reqwest::Client::builder()
            .timeout(Duration::from_millis(timeout_ms))
            .proxy(proxy_obj)
            .build()
            .map_err(|e| TabloomError::Network(e.to_string()))?;
        &owned_client
    } else {
        match shared_client {
            Some(c) => c,
            None => {
                owned_client = reqwest::Client::builder()
                    .timeout(Duration::from_millis(timeout_ms))
                    .build()
                    .map_err(|e| TabloomError::Network(e.to_string()))?;
                &owned_client
            }
        }
    };

    let mut req = client.get(url);
    if let Some(ua) = user_agent {
        req = req.header(reqwest::header::USER_AGENT, ua);
    }
    let resp = req
        .send()
        .await
        .map_err(|e| TabloomError::Network(e.to_string()))?;
    Ok(Some(resp.status().as_u16()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_set_worker_status_out_of_bounds_is_noop() {
        let workers = Arc::new(Mutex::new(Vec::new()));
        set_worker_status(&workers, 99, WorkerStatus::Stopped);
        assert!(workers.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn test_execute_http_cycle_fallback_and_bad_proxy() {
        // Invalid proxy string triggers InvalidProxy error
        let err = execute_http_cycle(None, "http://127.0.0.1:1", None, Some("://bad-proxy"), 200)
            .await
            .unwrap_err();
        assert!(matches!(err, TabloomError::InvalidProxy(_, _)));

        // None shared_client + None proxy exercises fallback client builder
        let err2 = execute_http_cycle(None, "http://127.0.0.1:1", None, None, 200)
            .await
            .unwrap_err();
        assert!(matches!(err2, TabloomError::Network(_)));
    }
}
