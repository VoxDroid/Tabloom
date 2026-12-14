use std::collections::HashMap;
use std::error::Error as StdError;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use reqwest::header::{HeaderMap, HeaderValue, ACCEPT, ACCEPT_LANGUAGE};
use serde::{Deserialize, Serialize};
use tokio::sync::{watch, Mutex as AsyncMutex, Semaphore};
use tokio::task::JoinHandle;

use crate::cdp::CdpClient;
use crate::config::{EngineMode, JobProfile};
use crate::error::{Result, TabloomError};
use crate::logger::{LogBuffer, LogLevel};
use crate::proxy::ProxySelector;

const DEFAULT_USER_AGENT: &str = "Mozilla/5.0 (Linux; Android 14; Mobile) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Mobile Safari/537.36 Tabloom/2.0";

#[cfg(target_os = "android")]
const MAX_IN_FLIGHT_SOCKETS: usize = 48;
#[cfg(not(target_os = "android"))]
const MAX_IN_FLIGHT_SOCKETS: usize = 192;

#[cfg(target_os = "android")]
const MAX_IDLE_PER_HOST: usize = 16;
#[cfg(not(target_os = "android"))]
const MAX_IDLE_PER_HOST: usize = 64;

const DNS_CACHE_TTL_SECS: u64 = 120;
const HTTP_MAX_RETRIES: u32 = 4;
const RETRY_BACKOFF_MS: [u64; 4] = [80, 200, 500, 1_000];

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

/// Singleflight TTL DNS cache backed by OS `lookup_host` (Android `dnsproxyd`-safe).
/// Eliminates concurrent `getaddrinfo` bursts and prefers IPv4 first on dual-stack mobile links.
type DnsCacheMap = HashMap<String, (Instant, Vec<SocketAddr>)>;

struct CachedDnsResolver {
    cache: Arc<Mutex<DnsCacheMap>>,
    in_flight: Arc<AsyncMutex<()>>,
    ttl: Duration,
}

impl CachedDnsResolver {
    fn new(ttl: Duration) -> Self {
        Self {
            cache: Arc::new(Mutex::new(HashMap::new())),
            in_flight: Arc::new(AsyncMutex::new(())),
            ttl,
        }
    }

    fn lookup_fresh(
        cache: &Mutex<DnsCacheMap>,
        host: &str,
        ttl: Duration,
    ) -> Option<Vec<SocketAddr>> {
        let guard = cache.lock().unwrap_or_else(PoisonError::into_inner);
        guard.get(host).and_then(|(ts, addrs)| {
            if ts.elapsed() < ttl {
                Some(addrs.clone())
            } else {
                None
            }
        })
    }
}

impl reqwest::dns::Resolve for CachedDnsResolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_string();
        if let Some(addrs) = Self::lookup_fresh(&self.cache, &host, self.ttl) {
            return Box::pin(async move {
                let iter: reqwest::dns::Addrs = Box::new(addrs.into_iter());
                Ok(iter)
            });
        }

        let cache = Arc::clone(&self.cache);
        let in_flight = Arc::clone(&self.in_flight);
        let ttl = self.ttl;
        Box::pin(async move {
            let _guard = in_flight.lock().await;
            if let Some(addrs) = Self::lookup_fresh(&cache, &host, ttl) {
                let iter: reqwest::dns::Addrs = Box::new(addrs.into_iter());
                return Ok(iter);
            }

            match tokio::net::lookup_host((host.as_str(), 0)).await {
                Ok(found) => {
                    let mut addrs: Vec<SocketAddr> = found.collect();
                    addrs.sort_by_key(|a| a.is_ipv6());
                    cache
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .insert(host.clone(), (Instant::now(), addrs.clone()));
                    let iter: reqwest::dns::Addrs = Box::new(addrs.into_iter());
                    Ok(iter)
                }
                Err(err) => {
                    let stale = {
                        let guard = cache.lock().unwrap_or_else(PoisonError::into_inner);
                        guard.get(&host).map(|(_, addrs)| addrs.clone())
                    };
                    if let Some(addrs) = stale {
                        let iter: reqwest::dns::Addrs = Box::new(addrs.into_iter());
                        Ok(iter)
                    } else {
                        Err(Box::new(err) as Box<dyn StdError + Send + Sync>)
                    }
                }
            }
        })
    }
}

/// Paired HTTP clients: a pooled HTTP/2+HTTP/1.1 primary client and a fresh-socket HTTP/1.1
/// fallback client used automatically on retries when H2 streams or NAT sockets break.
struct HttpClientPair {
    primary: reqwest::Client,
    fallback_http1: reqwest::Client,
}

/// Reusable pooled HTTP clients (direct + pre-built per-proxy pairs) sharing a cached DNS resolver.
struct HttpClientPool {
    direct: HttpClientPair,
    proxies: HashMap<String, HttpClientPair>,
}

impl HttpClientPool {
    fn new(timeout_ms: u64, concurrency: usize, proxy_urls: &[String]) -> Self {
        let resolver = Arc::new(CachedDnsResolver::new(Duration::from_secs(
            DNS_CACHE_TTL_SECS,
        )));
        let pool_max = concurrency.clamp(1, MAX_IDLE_PER_HOST);
        let direct = build_client_pair(timeout_ms, pool_max, None, &resolver);
        let mut proxies = HashMap::new();
        for p in proxy_urls {
            proxies.entry(p.clone()).or_insert_with(|| {
                let per_proxy_pool =
                    (pool_max / proxy_urls.len().max(1)).clamp(4, MAX_IDLE_PER_HOST);
                build_client_pair(timeout_ms, per_proxy_pool, Some(p.as_str()), &resolver)
            });
        }
        Self { direct, proxies }
    }

    fn pair_for(&self, proxy: Option<&str>) -> &HttpClientPair {
        match proxy {
            Some(p) => self
                .proxies
                .get(p)
                .expect("proxy client was pre-built during engine start"),
            None => &self.direct,
        }
    }
}

/// High-concurrency 3-tier Tabloom v2 orchestrator supporting 500x+ simultaneous workers.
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

        let http_pool = if shared_profile.engine_mode == EngineMode::HttpTurbo {
            let active_proxies: &[String] = if proxy_selector.is_some() {
                &shared_profile.proxy_pool.proxies
            } else {
                &[]
            };
            Some(Arc::new(HttpClientPool::new(
                shared_profile.timing.timeout_ms,
                shared_profile.concurrency,
                active_proxies,
            )))
        } else {
            None
        };

        let in_flight_gate = Arc::new(Semaphore::new(
            shared_profile.concurrency.clamp(1, MAX_IN_FLIGHT_SOCKETS),
        ));

        for worker_id in 0..shared_profile.concurrency {
            let prof = Arc::clone(&shared_profile);
            let workers_ref = Arc::clone(&self.workers);
            let logs_ref = self.logs.clone();
            let proxy_sel = proxy_selector.clone();
            let mut rx = control_rx.clone();
            let pool_ref = http_pool.clone();
            let gate = Arc::clone(&in_flight_gate);

            let handle = tokio::spawn(async move {
                // Gentle stagger at high concurrency avoids SYN/DNS thundering herd on launch.
                if prof.concurrency > 32 {
                    let stagger_ms = ((worker_id % 32) as u64) * 3;
                    if stagger_ms > 0
                        && !wait_or_stop(&mut rx, stagger_ms, &workers_ref, worker_id).await
                    {
                        return;
                    }
                }

                let mut cycle: u64 = 0;
                let mut total_latency_ms: f64 = 0.0;
                let mut successes: u64 = 0;

                loop {
                    if !check_control_signal(&mut rx, &workers_ref, worker_id).await {
                        break;
                    }

                    let target_url = prof.url_for(worker_id, cycle).to_string();
                    let ua = prof.user_agent_for(worker_id).map(String::from);
                    let proxy_str = proxy_sel
                        .as_ref()
                        .map(|s| s.select(worker_id, cycle).to_string());

                    let started = Instant::now();
                    let step_result: Result<Option<u16>> = match prof.engine_mode {
                        EngineMode::HttpTurbo => {
                            let pair = pool_ref
                                .as_ref()
                                .expect("http_pool is initialized for HttpTurbo")
                                .pair_for(proxy_str.as_deref());
                            execute_http_cycle(
                                pair,
                                &gate,
                                &mut rx,
                                worker_id,
                                &target_url,
                                ua.as_deref(),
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
                            record_worker_success(
                                &workers_ref,
                                worker_id,
                                &target_url,
                                cycle,
                                code,
                                avg,
                                proxy_str,
                            );
                        }
                        Err(err) => {
                            logs_ref.push(
                                LogLevel::Error,
                                Some(worker_id),
                                format!("Cycle {cycle} failed on {target_url}: {err}"),
                            );
                            record_worker_error(
                                &workers_ref,
                                worker_id,
                                &target_url,
                                cycle,
                                proxy_str,
                            );
                        }
                    }

                    if prof.iterations > 0 && cycle >= prof.iterations {
                        set_worker_status(&workers_ref, worker_id, WorkerStatus::Completed);
                        break;
                    }

                    let delay = prof.timing.effective_delay_ms(worker_id, cycle);
                    if delay > 0 && !wait_or_stop(&mut rx, delay, &workers_ref, worker_id).await {
                        break;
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
        tokio::time::sleep(Duration::from_millis(15)).await;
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

fn default_headers() -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(
        ACCEPT,
        HeaderValue::from_static("text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8"),
    );
    headers.insert(ACCEPT_LANGUAGE, HeaderValue::from_static("en-US,en;q=0.9"));
    headers
}

fn build_client_pair(
    timeout_ms: u64,
    pool_max: usize,
    proxy_url: Option<&str>,
    resolver: &Arc<CachedDnsResolver>,
) -> HttpClientPair {
    let primary = build_http_client(timeout_ms, pool_max, proxy_url, resolver, false);
    let fallback_http1 = build_http_client(timeout_ms, 0, proxy_url, resolver, true);
    HttpClientPair {
        primary,
        fallback_http1,
    }
}

fn build_http_client(
    timeout_ms: u64,
    pool_max: usize,
    proxy_url: Option<&str>,
    resolver: &Arc<CachedDnsResolver>,
    http1_only: bool,
) -> reqwest::Client {
    let connect_ms = timeout_ms.min(10_000);
    let mut builder = reqwest::Client::builder()
        .dns_resolver(Arc::clone(resolver))
        .connect_timeout(Duration::from_millis(connect_ms))
        .timeout(Duration::from_millis(timeout_ms))
        .pool_max_idle_per_host(pool_max)
        .pool_idle_timeout(Duration::from_secs(10))
        .tcp_keepalive(Duration::from_secs(15))
        .tcp_nodelay(true)
        .default_headers(default_headers())
        .user_agent(DEFAULT_USER_AGENT);
    if http1_only {
        builder = builder.http1_only();
    } else {
        builder = builder
            .http2_adaptive_window(true)
            .http2_keep_alive_interval(Some(Duration::from_secs(10)))
            .http2_keep_alive_timeout(Duration::from_secs(10))
            .http2_keep_alive_while_idle(true);
    }
    if let Some(p) = proxy_url {
        let proxy_obj = reqwest::Proxy::all(p)
            .expect("proxy URL was pre-validated by ProxySelector::from_config");
        builder = builder.proxy(proxy_obj);
    }
    builder
        .build()
        .expect("reqwest Client builder is infallible with valid timeout and proxy")
}

async fn check_control_signal(
    rx: &mut watch::Receiver<ControlSignal>,
    workers_ref: &Arc<Mutex<Vec<WorkerSnapshot>>>,
    worker_id: usize,
) -> bool {
    let sig = *rx.borrow();
    match sig {
        ControlSignal::Run => true,
        ControlSignal::Stop => {
            set_worker_status(workers_ref, worker_id, WorkerStatus::Stopped);
            false
        }
        ControlSignal::Pause => {
            set_worker_status(workers_ref, worker_id, WorkerStatus::Paused);
            if rx.changed().await.is_ok() && *rx.borrow() == ControlSignal::Run {
                set_worker_status(workers_ref, worker_id, WorkerStatus::Running);
                true
            } else {
                set_worker_status(workers_ref, worker_id, WorkerStatus::Stopped);
                false
            }
        }
    }
}

async fn wait_or_stop(
    rx: &mut watch::Receiver<ControlSignal>,
    delay_ms: u64,
    workers_ref: &Arc<Mutex<Vec<WorkerSnapshot>>>,
    worker_id: usize,
) -> bool {
    match tokio::time::timeout(Duration::from_millis(delay_ms), rx.changed()).await {
        Ok(Ok(())) if *rx.borrow() == ControlSignal::Stop => {
            set_worker_status(workers_ref, worker_id, WorkerStatus::Stopped);
            false
        }
        _ => true,
    }
}

fn record_worker_success(
    workers: &Arc<Mutex<Vec<WorkerSnapshot>>>,
    worker_id: usize,
    url: &str,
    cycle: u64,
    code: Option<u16>,
    avg_latency_ms: f64,
    proxy_used: Option<String>,
) {
    let mut guard = workers.lock().unwrap_or_else(PoisonError::into_inner);
    let w = &mut guard[worker_id];
    w.status = WorkerStatus::Running;
    w.url = url.to_string();
    w.cycle = cycle;
    w.last_status_code = code;
    w.avg_latency_ms = (avg_latency_ms * 100.0).round() / 100.0;
    w.proxy_used = proxy_used;
}

fn record_worker_error(
    workers: &Arc<Mutex<Vec<WorkerSnapshot>>>,
    worker_id: usize,
    url: &str,
    cycle: u64,
    proxy_used: Option<String>,
) {
    let mut guard = workers.lock().unwrap_or_else(PoisonError::into_inner);
    let w = &mut guard[worker_id];
    w.url = url.to_string();
    w.cycle = cycle;
    w.errors += 1;
    w.status = WorkerStatus::Error;
    w.proxy_used = proxy_used;
}

fn set_worker_status(
    workers: &Arc<Mutex<Vec<WorkerSnapshot>>>,
    worker_id: usize,
    status: WorkerStatus,
) {
    let mut guard = workers.lock().unwrap_or_else(PoisonError::into_inner);
    guard[worker_id].status = status;
}

fn format_error_chain(err: &reqwest::Error) -> String {
    let mut out = err.to_string();
    let mut current: Option<&(dyn StdError + 'static)> = err.source();
    while let Some(src) = current {
        out.push_str(": ");
        out.push_str(&src.to_string());
        current = src.source();
    }
    out
}

fn retry_backoff_ms(attempt: u32, worker_id: usize) -> u64 {
    let base = RETRY_BACKOFF_MS[(attempt as usize).min(RETRY_BACKOFF_MS.len() - 1)];
    let jitter = ((worker_id as u64).wrapping_mul(17)) % 40;
    base + jitter
}

async fn execute_http_cycle(
    pair: &HttpClientPair,
    gate: &Semaphore,
    rx: &mut watch::Receiver<ControlSignal>,
    worker_id: usize,
    url: &str,
    user_agent: Option<&str>,
) -> Result<Option<u16>> {
    let mut attempt: u32 = 0;
    loop {
        let send_res = {
            let _permit = gate
                .acquire()
                .await
                .expect("in-flight semaphore is never closed during active run");
            // Attempts 0..2 use pooled HTTP/2+HTTP/1.1; retries >= 2 fall back to a fresh HTTP/1.1 socket.
            let client = if attempt < 2 {
                &pair.primary
            } else {
                &pair.fallback_http1
            };
            let mut req = client.get(url);
            if let Some(ua) = user_agent {
                req = req.header(reqwest::header::USER_AGENT, ua);
            }
            req.send().await
        };

        match send_res {
            Ok(resp) => {
                let status = resp.status().as_u16();
                // Drain body so hyper can return the TCP/HTTP2 socket to the keep-alive pool.
                let _ = resp.bytes().await;
                return Ok(Some(status));
            }
            Err(err) => {
                if attempt < HTTP_MAX_RETRIES {
                    let backoff = retry_backoff_ms(attempt, worker_id);
                    attempt += 1;
                    match tokio::time::timeout(Duration::from_millis(backoff), rx.changed()).await {
                        Ok(Ok(())) if *rx.borrow() == ControlSignal::Stop => {
                            return Err(TabloomError::Network(format_error_chain(&err)));
                        }
                        _ => continue,
                    }
                }
                return Err(TabloomError::Network(format_error_chain(&err)));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::dns::{Name, Resolve};
    use std::str::FromStr;

    #[tokio::test]
    async fn test_control_signal_and_wait_helpers() {
        let workers = Arc::new(Mutex::new(vec![WorkerSnapshot {
            worker_id: 0,
            status: WorkerStatus::Running,
            url: "https://example.com".into(),
            cycle: 0,
            target_iterations: 0,
            last_status_code: None,
            avg_latency_ms: 0.0,
            errors: 0,
            proxy_used: None,
        }]));

        // Direct Stop signal
        let (tx, mut rx) = watch::channel(ControlSignal::Stop);
        assert!(!check_control_signal(&mut rx, &workers, 0).await);
        assert_eq!(workers.lock().unwrap()[0].status, WorkerStatus::Stopped);
        drop(tx);

        // Pause followed by dropped sender
        let (tx2, mut rx2) = watch::channel(ControlSignal::Pause);
        let drop_task = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(10)).await;
            drop(tx2);
        });
        assert!(!check_control_signal(&mut rx2, &workers, 0).await);
        drop_task.await.unwrap();

        // Pause followed by Resume (Run)
        let (tx_res, mut rx_res) = watch::channel(ControlSignal::Pause);
        let resume_task = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(10)).await;
            let _ = tx_res.send(ControlSignal::Run);
        });
        assert!(check_control_signal(&mut rx_res, &workers, 0).await);
        assert_eq!(workers.lock().unwrap()[0].status, WorkerStatus::Running);
        resume_task.await.unwrap();

        // wait_or_stop normal sleep completion
        let (_tx_norm, mut rx_norm) = watch::channel(ControlSignal::Run);
        assert!(wait_or_stop(&mut rx_norm, 5, &workers, 0).await);

        // wait_or_stop interrupted by Pause (continues loop)
        let (tx_p, mut rx_p) = watch::channel(ControlSignal::Run);
        let pause_task = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(10)).await;
            let _ = tx_p.send(ControlSignal::Pause);
        });
        assert!(wait_or_stop(&mut rx_p, 5_000, &workers, 0).await);
        pause_task.await.unwrap();

        // wait_or_stop interrupted by Stop
        let (tx3, mut rx3) = watch::channel(ControlSignal::Run);
        let stop_task = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(10)).await;
            let _ = tx3.send(ControlSignal::Stop);
        });
        assert!(!wait_or_stop(&mut rx3, 5_000, &workers, 0).await);
        assert_eq!(workers.lock().unwrap()[0].status, WorkerStatus::Stopped);
        stop_task.await.unwrap();
    }

    #[tokio::test]
    async fn test_cached_dns_resolver_singleflight_and_stale_fallback() {
        let resolver = Arc::new(CachedDnsResolver::new(Duration::from_secs(60)));

        // Deterministic double-checked cache hit after waiting on singleflight lock
        let lock_guard = resolver.in_flight.lock().await;
        let waiting_fut = resolver.resolve(Name::from_str("localhost").unwrap());
        let addr_seed: SocketAddr = "127.0.0.1:0".parse().unwrap();
        resolver
            .cache
            .lock()
            .unwrap()
            .insert("localhost".to_string(), (Instant::now(), vec![addr_seed]));
        drop(lock_guard);
        let addrs_wait: Vec<SocketAddr> = waiting_fut.await.unwrap().collect();
        assert_eq!(addrs_wait, vec![addr_seed]);

        // Clear cache and perform live cold-start OS lookup
        resolver.cache.lock().unwrap().clear();
        let addrs1: Vec<SocketAddr> = resolver
            .resolve(Name::from_str("localhost").unwrap())
            .await
            .unwrap()
            .collect();
        let addrs2 = addrs1.clone();
        assert!(!addrs1.is_empty());
        assert_eq!(addrs1, addrs2);

        // Fast-path fresh cache hit
        let addrs3: Vec<SocketAddr> = resolver
            .resolve(Name::from_str("localhost").unwrap())
            .await
            .unwrap()
            .collect();
        assert_eq!(addrs1, addrs3);

        // Unresolvable host with no cache returns Err
        let err = resolver
            .resolve(Name::from_str("nonexistent.invalid").unwrap())
            .await;
        assert!(err.is_err());

        // Expired cache entry falls back to stale IP when lookup fails
        let expired = Instant::now() - Duration::from_secs(120);
        let fallback_addr: SocketAddr = "127.0.0.1:0".parse().unwrap();
        resolver.cache.lock().unwrap().insert(
            "nonexistent.invalid".to_string(),
            (expired, vec![fallback_addr]),
        );
        let stale_addrs: Vec<SocketAddr> = resolver
            .resolve(Name::from_str("nonexistent.invalid").unwrap())
            .await
            .unwrap()
            .collect();
        assert_eq!(stale_addrs, vec![fallback_addr]);
    }

    #[tokio::test]
    async fn test_execute_http_cycle_network_error_fallback_and_stop() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let resolver = Arc::new(CachedDnsResolver::new(Duration::from_secs(60)));
        let gate = Semaphore::new(4);

        // Exhaust all retries against closed port
        let fail_pair = build_client_pair(150, 4, None, &resolver);
        let (_tx_fail, mut rx_fail) = watch::channel(ControlSignal::Run);
        let err = execute_http_cycle(
            &fail_pair,
            &gate,
            &mut rx_fail,
            1,
            "http://127.0.0.1:1",
            None,
        )
        .await
        .unwrap_err();
        assert!(err.to_string().contains("network error:"));
        assert!(err.to_string().contains(':'));

        // Emergency stop during retry backoff aborts immediately
        let (tx_stop, mut rx_stop) = watch::channel(ControlSignal::Run);
        let stopper = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(25)).await;
            let _ = tx_stop.send(ControlSignal::Stop);
        });
        let stop_err = execute_http_cycle(
            &fail_pair,
            &gate,
            &mut rx_stop,
            2,
            "http://127.0.0.1:1",
            None,
        )
        .await
        .unwrap_err();
        assert!(stop_err.to_string().contains("network error:"));
        stopper.await.unwrap();

        // Flaky server: drops first 2 connections (primary), succeeds on 3rd (fallback_http1).
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let attempts = Arc::new(AtomicUsize::new(0));
        let attempts_srv = Arc::clone(&attempts);
        let srv = tokio::spawn(async move {
            for _ in 0..3 {
                let (mut sock, _) = listener.accept().await.unwrap();
                let n = attempts_srv.fetch_add(1, Ordering::SeqCst);
                if n < 2 {
                    drop(sock);
                } else {
                    let mut buf = [0u8; 512];
                    let _ = sock.read(&mut buf).await;
                    let _ = sock
                        .write_all(
                            b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
                        )
                        .await;
                }
            }
        });

        let retry_pair = build_client_pair(2_000, 4, None, &resolver);
        let (_tx_ok, mut rx_ok) = watch::channel(ControlSignal::Run);
        let code = execute_http_cycle(
            &retry_pair,
            &gate,
            &mut rx_ok,
            0,
            &format!("http://{addr}/"),
            Some("TestUA/1"),
        )
        .await
        .unwrap();
        assert_eq!(code, Some(200));
        assert_eq!(attempts.load(Ordering::SeqCst), 3);
        srv.await.unwrap();
    }
}
