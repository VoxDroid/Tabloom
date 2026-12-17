use std::collections::HashMap;
use std::error::Error as StdError;
use std::future::Future;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::Poll;
use std::time::{Duration, Instant};

use reqwest::header::{HeaderMap, HeaderValue, ACCEPT, ACCEPT_ENCODING, ACCEPT_LANGUAGE};
use serde::{Deserialize, Serialize};
use tokio::sync::{watch, Mutex as AsyncMutex, Notify, Semaphore};
use tokio::task::JoinHandle;
use tokio::time::{timeout_at, Instant as TokioInstant};

use crate::cdp::CdpClient;
use crate::config::{EngineMode, JobProfile};
use crate::error::{Result, TabloomError};
use crate::logger::{lock_unpoisoned, LogBuffer, LogLevel};
use crate::proxy::{redact_url_credentials, redact_urls_in_text, ProxySelector};

#[cfg(target_os = "android")]
const DEFAULT_USER_AGENT: &str = "Mozilla/5.0 (Linux; Android 14; Mobile) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Mobile Safari/537.36 Tabloom/2.0";
#[cfg(not(target_os = "android"))]
const DEFAULT_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36 Tabloom/2.0";

#[cfg(target_os = "android")]
const MAX_IN_FLIGHT_SOCKETS: usize = 32;
#[cfg(not(target_os = "android"))]
const MAX_IN_FLIGHT_SOCKETS: usize = 512;

#[cfg(target_os = "android")]
const MAX_IDLE_PER_HOST: usize = 32;
#[cfg(not(target_os = "android"))]
const MAX_IDLE_PER_HOST: usize = 128;

#[cfg(target_os = "android")]
const MAX_CLIENT_SHARDS: usize = 2;
#[cfg(not(target_os = "android"))]
const MAX_CLIENT_SHARDS: usize = 8;

const MIN_RETRY_BUDGET_MS: u64 = 500;

const DNS_CACHE_TTL_SECS: u64 = 120;
const DNS_STALE_GRACE_SECS: u64 = 10;
const MAX_DNS_CACHE_ENTRIES: usize = 1024;
#[cfg(target_os = "android")]
const HTTP_MAX_RETRIES: u32 = 2;
#[cfg(not(target_os = "android"))]
const HTTP_MAX_RETRIES: u32 = 4;
const RETRY_BACKOFF_MS: [u64; 4] = [80, 200, 500, 1_000];
#[cfg(target_os = "android")]
const MAX_BODY_DRAIN_BYTES: usize = 512 * 1024;
#[cfg(not(target_os = "android"))]
const MAX_BODY_DRAIN_BYTES: usize = 1024 * 1024;
const BODY_DRAIN_TIMEOUT_MS: u64 = 1_500;
const MAX_RETRY_AFTER_MS: u64 = 30_000;
const GRACEFUL_STOP_MS: u64 = 300;
const STOP_DRAIN_CAP_MS: u64 = 2_500;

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

#[derive(Clone, Copy, PartialEq, Eq)]
enum ControlSignal {
    Run,
    Pause,
    Stop,
}

#[cfg_attr(test, derive(Debug, PartialEq))]
enum CycleOutcome {
    Completed(Option<u16>, f64),
    Stopped,
}

struct ActiveRun {
    control_tx: watch::Sender<ControlSignal>,
    handles: Mutex<Vec<JoinHandle<()>>>,
    workers_ref: Arc<Mutex<Vec<WorkerSnapshot>>>,
    remaining_workers: Arc<AtomicUsize>,
    done_notify: Arc<Notify>,
    stopping: AtomicBool,
}

impl ActiveRun {
    fn is_active(&self) -> bool {
        self.remaining_workers.load(Ordering::Acquire) > 0
            || lock_unpoisoned(&self.handles)
                .iter()
                .any(|h| !h.is_finished())
    }
}

struct WorkerDoneGuard {
    remaining: Arc<AtomicUsize>,
    done_notify: Arc<Notify>,
}

impl Drop for WorkerDoneGuard {
    fn drop(&mut self) {
        if self.remaining.fetch_sub(1, Ordering::AcqRel) == 1 {
            self.done_notify.notify_waiters();
        }
    }
}

/// Singleflight TTL DNS cache backed by OS `lookup_host` (Android `dnsproxyd`-safe).
/// Eliminates concurrent `getaddrinfo` bursts and prefers IPv4 first on dual-stack mobile links.
type DnsCacheMap = HashMap<String, (Instant, Vec<SocketAddr>)>;

struct CachedDnsResolver {
    cache: Arc<Mutex<DnsCacheMap>>,
    host_locks: Arc<Mutex<HashMap<String, Arc<AsyncMutex<()>>>>>,
    ttl: Duration,
}

impl CachedDnsResolver {
    fn new(ttl: Duration) -> Self {
        Self {
            cache: Arc::new(Mutex::new(HashMap::new())),
            host_locks: Arc::new(Mutex::new(HashMap::new())),
            ttl,
        }
    }

    fn lock_for_host(&self, host: &str) -> Arc<AsyncMutex<()>> {
        let mut locks = lock_unpoisoned(&self.host_locks);
        if locks.len() > MAX_DNS_CACHE_ENTRIES {
            locks.retain(|_, v| Arc::strong_count(v) > 1);
        }
        Arc::clone(
            locks
                .entry(host.to_string())
                .or_insert_with(|| Arc::new(AsyncMutex::new(()))),
        )
    }

    fn lookup_fresh(
        cache: &Mutex<DnsCacheMap>,
        host: &str,
        ttl: Duration,
    ) -> Option<Vec<SocketAddr>> {
        let guard = lock_unpoisoned(cache);
        guard.get(host).and_then(|(ts, addrs)| {
            if ts.elapsed() < ttl {
                Some(addrs.clone())
            } else {
                None
            }
        })
    }

    fn insert_bounded(
        cache: &Mutex<DnsCacheMap>,
        host: String,
        ts: Instant,
        addrs: Vec<SocketAddr>,
        ttl: Duration,
    ) {
        let mut guard = lock_unpoisoned(cache);
        if guard.len() >= MAX_DNS_CACHE_ENTRIES && !guard.contains_key(&host) {
            guard.retain(|_, (entry_ts, _)| entry_ts.elapsed() < ttl);
            if guard.len() >= MAX_DNS_CACHE_ENTRIES {
                let oldest = guard
                    .iter()
                    .min_by_key(|(_, (entry_ts, _))| *entry_ts)
                    .map(|(k, _)| k.clone())
                    .unwrap_or_default();
                guard.remove(&oldest);
            }
        }
        guard.insert(host, (ts, addrs));
    }
}

fn collect_non_empty_addrs(
    host: &str,
    mut addrs: Vec<SocketAddr>,
) -> std::result::Result<Vec<SocketAddr>, Box<dyn StdError + Send + Sync>> {
    if addrs.is_empty() {
        return Err(Box::new(std::io::Error::new(
            std::io::ErrorKind::AddrNotAvailable,
            format!("DNS lookup returned no addresses for {host}"),
        )) as Box<dyn StdError + Send + Sync>);
    }
    addrs.sort_by_key(|a| a.is_ipv6());
    Ok(addrs)
}

impl reqwest::dns::Resolve for CachedDnsResolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_ascii_lowercase();
        if let Some(addrs) = Self::lookup_fresh(&self.cache, &host, self.ttl) {
            return Box::pin(async move {
                let iter: reqwest::dns::Addrs = Box::new(addrs.into_iter());
                Ok(iter)
            });
        }

        let cache = Arc::clone(&self.cache);
        let host_lock = self.lock_for_host(&host);
        let ttl = self.ttl;
        Box::pin(async move {
            let _guard = host_lock.lock().await;
            if let Some(addrs) = Self::lookup_fresh(&cache, &host, ttl) {
                let iter: reqwest::dns::Addrs = Box::new(addrs.into_iter());
                return Ok(iter);
            }

            let lookup_res = tokio::net::lookup_host((host.clone(), 0)).await;
            match lookup_res {
                Ok(found) => {
                    let addrs = collect_non_empty_addrs(&host, found.collect())?;
                    Self::insert_bounded(&cache, host, Instant::now(), addrs.clone(), ttl);
                    let iter: reqwest::dns::Addrs = Box::new(addrs.into_iter());
                    Ok(iter)
                }
                Err(err) => {
                    let stale = {
                        let guard = lock_unpoisoned(&cache);
                        guard.get(&host).map(|(_, addrs)| addrs.clone())
                    };
                    if let Some(addrs) = stale {
                        // Refresh stale entry with a short grace window to avoid thundering-herd retries.
                        let grace_ts = Instant::now()
                            .checked_sub(
                                ttl.saturating_sub(Duration::from_secs(DNS_STALE_GRACE_SECS)),
                            )
                            .unwrap_or_else(Instant::now);
                        Self::insert_bounded(&cache, host, grace_ts, addrs.clone(), ttl);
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

/// Paired HTTP clients: sharded pooled HTTP/2+HTTP/1.1 primary clients (preventing single-socket
/// H2 stream contention at 500x+) and a fresh-socket HTTP/1.1 fallback client used on retries.
struct HttpClientPair {
    primaries: Vec<reqwest::Client>,
    shard_warmed: Vec<AtomicBool>,
    shard_warmup_locks: Vec<AsyncMutex<()>>,
    fallback_http1: reqwest::Client,
}

impl HttpClientPair {
    fn primary_index_for(&self, worker_id: usize) -> usize {
        worker_id % self.primaries.len()
    }
}

type HttpPoolKey = (u64, usize, usize, Vec<String>);

/// Reusable pooled HTTP clients (direct or pre-built per-proxy pairs) sharing a cached DNS resolver.
struct HttpClientPool {
    direct: Option<HttpClientPair>,
    proxies: HashMap<String, HttpClientPair>,
}

impl HttpClientPool {
    fn empty() -> Self {
        Self {
            direct: None,
            proxies: HashMap::new(),
        }
    }

    fn new_with_resolver(
        timeout_ms: u64,
        concurrency: usize,
        proxy_urls: &[String],
        resolver: &Arc<CachedDnsResolver>,
    ) -> Result<Self> {
        let pool_max = concurrency.clamp(1, MAX_IDLE_PER_HOST);
        let shards = concurrency.clamp(1, MAX_CLIENT_SHARDS);
        let direct = if proxy_urls.is_empty() {
            let pair = build_client_pair(timeout_ms, pool_max, shards, None, resolver)?;
            Some(pair)
        } else {
            None
        };
        let mut proxies = HashMap::new();
        let proxy_count = proxy_urls.len().max(1);
        let per_proxy_pool = (pool_max / proxy_count).clamp(1, MAX_IDLE_PER_HOST);
        let per_proxy_shards = (shards / proxy_count).max(1);
        for p in proxy_urls {
            if !proxies.contains_key(p) {
                let pair = build_client_pair(
                    timeout_ms,
                    per_proxy_pool,
                    per_proxy_shards,
                    Some(p.as_str()),
                    resolver,
                )?;
                proxies.insert(p.clone(), pair);
            }
        }
        Ok(Self { direct, proxies })
    }

    fn pair_for(&self, proxy: Option<&str>) -> Result<&HttpClientPair> {
        match proxy {
            Some(p) => self.proxies.get(p).ok_or_else(|| {
                TabloomError::InvalidConfig(format!(
                    "missing HTTP client for proxy '{}'",
                    redact_url_credentials(p)
                ))
            }),
            None => self.direct.as_ref().ok_or_else(|| {
                TabloomError::InvalidConfig("direct HTTP client not initialized".to_string())
            }),
        }
    }
}

/// High-concurrency 3-tier Tabloom v2 orchestrator supporting 500x+ simultaneous workers.
pub struct TabloomEngine {
    logs: LogBuffer,
    workers: Arc<Mutex<Vec<WorkerSnapshot>>>,
    engine_mode: Arc<Mutex<EngineMode>>,
    paused: Arc<Mutex<bool>>,
    active_run: Mutex<Option<Arc<ActiveRun>>>,
    dns_resolver: Arc<CachedDnsResolver>,
    cached_http_pool: Mutex<Option<(HttpPoolKey, Arc<HttpClientPool>)>>,
}

struct StopCleanupGuard<'a> {
    engine: &'a TabloomEngine,
    run: Arc<ActiveRun>,
    completed: bool,
}

impl Drop for StopCleanupGuard<'_> {
    fn drop(&mut self) {
        if !self.completed {
            let handles = std::mem::take(&mut *lock_unpoisoned(&self.run.handles));
            *lock_unpoisoned(&self.engine.cached_http_pool) = None;
            for h in handles {
                h.abort();
            }
            self.engine.finalize_stopped_run(&self.run);
        }
    }
}

impl Drop for TabloomEngine {
    fn drop(&mut self) {
        if let Some(run) = lock_unpoisoned(&self.active_run).take() {
            run.stopping.store(true, Ordering::Release);
            let _ = run.control_tx.send(ControlSignal::Stop);
            let handles = std::mem::take(&mut *lock_unpoisoned(&run.handles));
            for h in handles {
                h.abort();
            }
        }
    }
}

impl TabloomEngine {
    pub fn new(log_capacity: usize) -> Self {
        Self {
            logs: LogBuffer::new(log_capacity),
            workers: Arc::new(Mutex::new(Vec::new())),
            engine_mode: Arc::new(Mutex::new(EngineMode::HttpTurbo)),
            paused: Arc::new(Mutex::new(false)),
            active_run: Mutex::new(None),
            dns_resolver: Arc::new(CachedDnsResolver::new(Duration::from_secs(
                DNS_CACHE_TTL_SECS,
            ))),
            cached_http_pool: Mutex::new(None),
        }
    }

    fn get_or_build_http_pool(
        &self,
        timeout_ms: u64,
        concurrency: usize,
        proxy_urls: &[String],
    ) -> Result<Arc<HttpClientPool>> {
        let key: HttpPoolKey = (
            timeout_ms,
            concurrency.clamp(1, MAX_IDLE_PER_HOST),
            concurrency.clamp(1, MAX_CLIENT_SHARDS),
            proxy_urls.to_vec(),
        );
        if let Some((cached_key, cached_pool)) = lock_unpoisoned(&self.cached_http_pool).as_ref() {
            if *cached_key == key {
                return Ok(Arc::clone(cached_pool));
            }
        }
        let dns = &self.dns_resolver;
        let pool = HttpClientPool::new_with_resolver(timeout_ms, concurrency, proxy_urls, dns)?;
        let fresh = Arc::new(pool);
        *lock_unpoisoned(&self.cached_http_pool) = Some((key, Arc::clone(&fresh)));
        Ok(fresh)
    }

    pub fn logs(&self) -> &LogBuffer {
        &self.logs
    }

    pub fn is_running(&self) -> bool {
        let guard = lock_unpoisoned(&self.active_run);
        guard.as_ref().is_some_and(|run| run.is_active())
    }

    pub fn start(&self, profile: JobProfile) -> Result<()> {
        profile.validate()?;
        let proxy_selector = ProxySelector::from_config(&profile.proxy_pool)?.map(Arc::new);

        if matches!(
            profile.engine_mode,
            EngineMode::PooledCdp | EngineMode::DedicatedWindow
        ) && profile.cdp_endpoint.is_none()
        {
            return Err(TabloomError::InvalidConfig(
                "cdp_endpoint (ws://...) is required for CDP engine modes".to_string(),
            ));
        }

        fn ensure_not_running(slot: &Option<Arc<ActiveRun>>) -> Result<()> {
            if slot
                .as_ref()
                .is_some_and(|r| r.is_active() || r.stopping.load(Ordering::Acquire))
            {
                return Err(TabloomError::AlreadyRunning);
            }
            Ok(())
        }
        ensure_not_running(&lock_unpoisoned(&self.active_run))?;

        let http_pool = if profile.engine_mode == EngineMode::HttpTurbo {
            let active_proxies = proxy_selector
                .as_deref()
                .map(ProxySelector::proxies)
                .unwrap_or(&[]);
            let (t_ms, conc) = (profile.timing.timeout_ms, profile.concurrency);
            self.get_or_build_http_pool(t_ms, conc, active_proxies)?
        } else {
            Arc::new(HttpClientPool::empty())
        };

        let mut run_guard = lock_unpoisoned(&self.active_run);
        ensure_not_running(&run_guard)?;

        *lock_unpoisoned(&self.engine_mode) = profile.engine_mode;
        *lock_unpoisoned(&self.paused) = false;

        let initial_workers: Vec<WorkerSnapshot> = (0..profile.concurrency)
            .map(|id| WorkerSnapshot {
                worker_id: id,
                status: WorkerStatus::Running,
                url: redact_url_credentials(profile.url_for(id, 0)),
                cycle: 0,
                target_iterations: profile.iterations,
                last_status_code: None,
                avg_latency_ms: 0.0,
                errors: 0,
                proxy_used: None,
            })
            .collect();
        let workers_ref = Arc::new(Mutex::new(initial_workers.clone()));
        *lock_unpoisoned(&self.workers) = initial_workers;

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

        let in_flight_gate = Arc::new(Semaphore::new(MAX_IN_FLIGHT_SOCKETS));

        let remaining_workers = Arc::new(AtomicUsize::new(shared_profile.concurrency));
        let done_notify = Arc::new(Notify::new());

        for worker_id in 0..shared_profile.concurrency {
            let prof = Arc::clone(&shared_profile);
            let run_workers = Arc::clone(&workers_ref);
            let logs_ref = self.logs.clone();
            let proxy_sel = proxy_selector.clone();
            let rx = control_rx.clone();
            let pool_ref = http_pool.clone();
            let gate = Arc::clone(&in_flight_gate);
            let done_guard = WorkerDoneGuard {
                remaining: Arc::clone(&remaining_workers),
                done_notify: Arc::clone(&done_notify),
            };

            let handle = tokio::spawn(async move {
                let _done_guard = done_guard;
                run_worker_loop(
                    worker_id,
                    prof,
                    run_workers,
                    logs_ref,
                    proxy_sel,
                    rx,
                    pool_ref,
                    gate,
                )
                .await;
            });
            handles.push(handle);
        }

        *run_guard = Some(Arc::new(ActiveRun {
            control_tx,
            handles: Mutex::new(handles),
            workers_ref,
            remaining_workers,
            done_notify,
            stopping: AtomicBool::new(false),
        }));
        Ok(())
    }

    pub fn pause(&self) -> Result<()> {
        let mut guard = lock_unpoisoned(&self.active_run);
        let run = guard.as_ref().ok_or(TabloomError::NotRunning)?;
        if run.stopping.load(Ordering::Acquire) {
            return Err(TabloomError::NotRunning);
        }
        if !run.is_active() {
            let workers_ref = Arc::clone(&run.workers_ref);
            *guard = None;
            *lock_unpoisoned(&self.paused) = false;
            drop(guard);
            self.sync_workers_snapshot(&workers_ref);
            return Err(TabloomError::NotRunning);
        }
        run.control_tx.send_if_modified(|sig| {
            if *sig == ControlSignal::Pause {
                false
            } else {
                *sig = ControlSignal::Pause;
                true
            }
        });
        *lock_unpoisoned(&self.paused) = true;
        self.logs.push(LogLevel::Info, None, "Engine paused");
        Ok(())
    }

    pub fn resume(&self) -> Result<()> {
        let mut guard = lock_unpoisoned(&self.active_run);
        let run = guard.as_ref().ok_or(TabloomError::NotRunning)?;
        if run.stopping.load(Ordering::Acquire) {
            return Err(TabloomError::NotRunning);
        }
        if !run.is_active() {
            let workers_ref = Arc::clone(&run.workers_ref);
            *guard = None;
            *lock_unpoisoned(&self.paused) = false;
            drop(guard);
            self.sync_workers_snapshot(&workers_ref);
            return Err(TabloomError::NotRunning);
        }
        run.control_tx.send_if_modified(|sig| {
            if *sig == ControlSignal::Run {
                false
            } else {
                *sig = ControlSignal::Run;
                true
            }
        });
        *lock_unpoisoned(&self.paused) = false;
        self.logs.push(LogLevel::Info, None, "Engine resumed");
        Ok(())
    }

    /// Immediate emergency stop: signals all workers and aborts remaining tasks cleanly.
    pub fn stop(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<()>> + Send + '_>> {
        Box::pin(self.stop_inner())
    }

    fn finalize_stopped_run(&self, run: &Arc<ActiveRun>) {
        {
            let mut wguard = lock_unpoisoned(&run.workers_ref);
            for w in wguard.iter_mut() {
                if matches!(
                    w.status,
                    WorkerStatus::Running | WorkerStatus::Paused | WorkerStatus::Error
                ) {
                    w.status = WorkerStatus::Stopped;
                }
            }
        }
        self.sync_workers_snapshot(&run.workers_ref);
        *lock_unpoisoned(&self.paused) = false;
        let mut guard = lock_unpoisoned(&self.active_run);
        let _ = guard.take_if(|cur| Arc::ptr_eq(cur, run));
    }

    async fn stop_inner(&self) -> Result<()> {
        let run = {
            let mut guard = lock_unpoisoned(&self.active_run);
            let Some(run) = guard.clone() else {
                return Err(TabloomError::NotRunning);
            };
            if run.stopping.load(Ordering::Acquire) {
                return Err(TabloomError::NotRunning);
            }
            if !run.is_active() {
                let workers_ref = Arc::clone(&run.workers_ref);
                *guard = None;
                *lock_unpoisoned(&self.paused) = false;
                drop(guard);
                self.sync_workers_snapshot(&workers_ref);
                return Err(TabloomError::NotRunning);
            }
            run.stopping.store(true, Ordering::Release);
            let _ = run.control_tx.send(ControlSignal::Stop);
            *lock_unpoisoned(&self.paused) = false;
            run
        };

        let mut cleanup_guard = StopCleanupGuard {
            engine: self,
            run: Arc::clone(&run),
            completed: false,
        };

        // Give already-in-flight requests a brief graceful window to finish cleanly so we
        // avoid an HTTP/2 RST_STREAM / TCP RST burst that triggers server throttling on restart.
        let mut graceful_timeout = false;
        let grace_deadline = TokioInstant::now() + Duration::from_millis(GRACEFUL_STOP_MS);
        loop {
            let mut notified = Box::pin(run.done_notify.notified());
            notified.as_mut().enable();
            if run.remaining_workers.load(Ordering::Acquire) == 0 {
                break;
            }
            if timeout_at(grace_deadline, notified).await.is_err() {
                graceful_timeout = true;
                break;
            }
        }

        let handles = std::mem::take(&mut *lock_unpoisoned(&run.handles));
        if graceful_timeout {
            // Let in-flight HTTP/2 requests finish cleanly in the background within STOP_DRAIN_CAP_MS
            // instead of aborting all streams at once (avoids RST_STREAM storms).
            // Evict cached_http_pool so rapid restarts do not share shard_warmup_locks with stragglers.
            *lock_unpoisoned(&self.cached_http_pool) = None;
            tokio::spawn(reap_straggler_handles(
                handles,
                Duration::from_millis(STOP_DRAIN_CAP_MS),
            ));
        } else {
            for h in handles {
                let _ = h.await;
            }
        }
        self.finalize_stopped_run(&run);
        cleanup_guard.completed = true;
        self.logs
            .push(LogLevel::Warn, None, "Emergency stop executed");
        Ok(())
    }

    /// Wait for all finite-iteration workers to complete naturally without dropping `control_tx`.
    pub fn wait_for_completion(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + '_>> {
        Box::pin(self.wait_for_completion_inner())
    }

    async fn wait_for_completion_inner(&self) {
        let run = {
            let guard = lock_unpoisoned(&self.active_run);
            guard.clone()
        };
        let Some(run) = run else {
            return;
        };
        let _keepalive = run.control_tx.clone();
        loop {
            let mut notified = Box::pin(run.done_notify.notified());
            notified.as_mut().enable();
            if run.remaining_workers.load(Ordering::Acquire) == 0 {
                break;
            }
            notified.await;
        }
        let handles = std::mem::take(&mut *lock_unpoisoned(&run.handles));
        for h in handles {
            let _ = h.await;
        }
        let mut guard = lock_unpoisoned(&self.active_run);
        if guard
            .as_ref()
            .is_some_and(|cur| Arc::ptr_eq(cur, &run) && !run.stopping.load(Ordering::Acquire))
        {
            self.sync_workers_snapshot(&run.workers_ref);
            *guard = None;
            *lock_unpoisoned(&self.paused) = false;
        }
    }

    fn sync_workers_snapshot(&self, run_workers: &Arc<Mutex<Vec<WorkerSnapshot>>>) {
        let snapshot = lock_unpoisoned(run_workers).clone();
        *lock_unpoisoned(&self.workers) = snapshot;
    }

    pub fn snapshot(&self) -> EngineSnapshot {
        let (running, paused, engine_mode, workers) = {
            let active_guard = lock_unpoisoned(&self.active_run);
            let running = active_guard.as_ref().is_some_and(|r| r.is_active());
            let paused = running && *lock_unpoisoned(&self.paused);
            let engine_mode = *lock_unpoisoned(&self.engine_mode);
            let workers = match active_guard.as_ref() {
                Some(r) => lock_unpoisoned(&r.workers_ref).clone(),
                None => lock_unpoisoned(&self.workers).clone(),
            };
            (running, paused, engine_mode, workers)
        };
        let active_workers = workers
            .iter()
            .filter(|w| {
                matches!(
                    w.status,
                    WorkerStatus::Running | WorkerStatus::Paused | WorkerStatus::Error
                )
            })
            .count();
        let completed_cycles = workers.iter().map(|w| w.cycle).sum();
        let total_errors = workers.iter().map(|w| w.errors).sum();
        EngineSnapshot {
            running,
            paused,
            engine_mode,
            total_workers: workers.len(),
            active_workers,
            completed_cycles,
            total_errors,
            workers,
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_worker_loop(
    worker_id: usize,
    prof: Arc<JobProfile>,
    workers_ref: Arc<Mutex<Vec<WorkerSnapshot>>>,
    logs_ref: LogBuffer,
    proxy_sel: Option<Arc<ProxySelector>>,
    mut rx: watch::Receiver<ControlSignal>,
    pool_ref: Arc<HttpClientPool>,
    gate: Arc<Semaphore>,
) {
    // Gentle stagger at high concurrency avoids SYN/DNS thundering herd on launch.
    if prof.concurrency > 32 {
        let stagger_ms = ((worker_id % 32) as u64) * 3;
        if stagger_ms > 0 && !wait_or_stop(&mut rx, stagger_ms, &workers_ref, worker_id).await {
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
        let safe_target_url = redact_url_credentials(&target_url);
        let ua = prof.user_agent_for(worker_id).map(String::from);
        let proxy_str = proxy_sel
            .as_ref()
            .map(|s| s.select(worker_id, cycle).to_string());
        let safe_proxy = proxy_str.as_deref().map(redact_url_credentials);

        let step_result: Result<CycleOutcome> = match prof.engine_mode {
            EngineMode::HttpTurbo => {
                let queue_slots = prof.concurrency.div_ceil(MAX_IN_FLIGHT_SOCKETS).max(1) as u64;
                let permit_timeout_ms = prof
                    .timing
                    .timeout_ms
                    .saturating_mul(queue_slots.saturating_mul(2))
                    .max(1);
                execute_http_turbo_step(
                    &pool_ref,
                    proxy_str.as_deref(),
                    &gate,
                    &mut rx,
                    worker_id,
                    cycle,
                    &target_url,
                    ua.as_deref(),
                    prof.timing.timeout_ms,
                    permit_timeout_ms,
                )
                .await
            }
            EngineMode::PooledCdp | EngineMode::DedicatedWindow => {
                let started = Instant::now();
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
                    .map(|()| {
                        CycleOutcome::Completed(Some(200), started.elapsed().as_secs_f64() * 1000.0)
                    })
            }
        };

        match step_result {
            Ok(CycleOutcome::Stopped) => {
                set_worker_status(&workers_ref, worker_id, WorkerStatus::Stopped);
                break;
            }
            Ok(CycleOutcome::Completed(code, elapsed_ms)) => {
                cycle += 1;
                successes += 1;
                total_latency_ms += elapsed_ms;
                let avg = total_latency_ms / successes as f64;
                record_worker_success(
                    &workers_ref,
                    worker_id,
                    &safe_target_url,
                    cycle,
                    code,
                    avg,
                    safe_proxy,
                );
            }
            Err(err) => {
                cycle += 1;
                logs_ref.push(
                    LogLevel::Error,
                    Some(worker_id),
                    format!("Cycle {cycle} failed on {safe_target_url}: {err}"),
                );
                record_worker_error(&workers_ref, worker_id, &safe_target_url, cycle, safe_proxy);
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
        if delay == 0 && prof.concurrency > MAX_IN_FLIGHT_SOCKETS {
            tokio::task::yield_now().await;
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
    // Request compressed responses on the wire while disabling client-side decompression so
    // HttpTurbo drains compact wire bytes without burning mobile CPU on discarded HTML bodies.
    headers.insert(ACCEPT_ENCODING, HeaderValue::from_static("gzip, br"));
    headers
}

fn build_client_pair(
    timeout_ms: u64,
    pool_max: usize,
    shards: usize,
    proxy_url: Option<&str>,
    resolver: &Arc<CachedDnsResolver>,
) -> Result<HttpClientPair> {
    let shard_count = shards.clamp(1, MAX_CLIENT_SHARDS);
    let per_shard_pool = pool_max.div_ceil(shard_count).max(1);
    let mut primaries = Vec::with_capacity(shard_count);
    for _ in 0..shard_count {
        primaries.push(build_http_client(
            timeout_ms,
            per_shard_pool,
            proxy_url,
            resolver,
            false,
        )?);
    }
    let shard_warmed = (0..shard_count).map(|_| AtomicBool::new(false)).collect();
    let shard_warmup_locks = (0..shard_count).map(|_| AsyncMutex::new(())).collect();
    let fallback_http1 = build_http_client(timeout_ms, 0, proxy_url, resolver, true)?;
    Ok(HttpClientPair {
        primaries,
        shard_warmed,
        shard_warmup_locks,
        fallback_http1,
    })
}

impl From<reqwest::Error> for TabloomError {
    fn from(err: reqwest::Error) -> Self {
        Self::Network(format_error_chain(&err))
    }
}

fn invalid_proxy_error(proxy_url: &str, err: &reqwest::Error) -> TabloomError {
    TabloomError::InvalidProxy(
        redact_url_credentials(proxy_url),
        redact_urls_in_text(&err.to_string()),
    )
}

fn build_http_client(
    timeout_ms: u64,
    pool_max: usize,
    proxy_url: Option<&str>,
    resolver: &Arc<CachedDnsResolver>,
    http1_only: bool,
) -> Result<reqwest::Client> {
    let connect_ms = timeout_ms.min(5_000);
    let mut builder = reqwest::Client::builder()
        .dns_resolver(Arc::clone(resolver))
        .connect_timeout(Duration::from_millis(connect_ms))
        .timeout(Duration::from_millis(timeout_ms))
        .pool_max_idle_per_host(pool_max)
        .pool_idle_timeout(Duration::from_secs(15))
        .tcp_keepalive(Duration::from_secs(10))
        .tcp_nodelay(true)
        .default_headers(default_headers())
        .user_agent(DEFAULT_USER_AGENT);
    if http1_only {
        builder = builder.http1_only();
    } else {
        builder = builder
            .http2_adaptive_window(true)
            .http2_keep_alive_interval(Some(Duration::from_secs(10)))
            .http2_keep_alive_timeout(Duration::from_secs(5))
            .http2_keep_alive_while_idle(true);
    }
    if let Some(p) = proxy_url {
        let proxy_obj = reqwest::Proxy::all(p).map_err(|e| invalid_proxy_error(p, &e))?;
        builder = builder.proxy(proxy_obj);
    } else {
        builder = builder.no_proxy();
    }
    Ok(builder.build()?)
}

async fn check_control_signal(
    rx: &mut watch::Receiver<ControlSignal>,
    workers_ref: &Arc<Mutex<Vec<WorkerSnapshot>>>,
    worker_id: usize,
) -> bool {
    loop {
        let sig = *rx.borrow_and_update();
        match sig {
            ControlSignal::Run => {
                return true;
            }
            ControlSignal::Stop => {
                set_worker_status(workers_ref, worker_id, WorkerStatus::Stopped);
                return false;
            }
            ControlSignal::Pause => {
                set_worker_status(workers_ref, worker_id, WorkerStatus::Paused);
                let next = rx
                    .changed()
                    .await
                    .map_or(ControlSignal::Stop, |()| *rx.borrow_and_update());
                if next == ControlSignal::Run {
                    set_worker_status(workers_ref, worker_id, WorkerStatus::Running);
                    return true;
                }
                if next == ControlSignal::Stop {
                    set_worker_status(workers_ref, worker_id, WorkerStatus::Stopped);
                    return false;
                }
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
    if !check_control_signal(rx, workers_ref, worker_id).await {
        return false;
    }
    let deadline = TokioInstant::now() + Duration::from_millis(delay_ms);
    loop {
        match timeout_at(deadline, rx.changed()).await {
            Ok(res) => match res.map(|()| *rx.borrow_and_update()) {
                Ok(ControlSignal::Run) => {}
                Ok(ControlSignal::Pause) => {
                    if !check_control_signal(rx, workers_ref, worker_id).await {
                        return false;
                    }
                }
                Ok(ControlSignal::Stop) | Err(_) => {
                    set_worker_status(workers_ref, worker_id, WorkerStatus::Stopped);
                    return false;
                }
            },
            Err(_) => return true,
        }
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
    let mut guard = lock_unpoisoned(workers);
    let w = &mut guard[worker_id];
    w.status = WorkerStatus::Running;
    if w.url != url {
        w.url.clear();
        w.url.push_str(url);
    }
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
    let mut guard = lock_unpoisoned(workers);
    let w = &mut guard[worker_id];
    if w.url != url {
        w.url.clear();
        w.url.push_str(url);
    }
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
    let mut guard = lock_unpoisoned(workers);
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
    redact_urls_in_text(&out)
}

fn maybe_unwarm_shard(
    pair: &HttpClientPair,
    primary_shard: Option<usize>,
    stopped: bool,
    err: &reqwest::Error,
) {
    if !stopped && err.is_connect() && is_retryable_error(err) {
        if let Some(shard_idx) = primary_shard {
            pair.shard_warmed[shard_idx].store(false, Ordering::Release);
        }
    }
}

fn retry_sleep_dur(
    retry_after_ms: Option<u64>,
    attempt: u32,
    worker_id: usize,
    cycle: u64,
    active_budget: Duration,
    min_budget: Duration,
) -> Option<Duration> {
    if attempt >= HTTP_MAX_RETRIES || active_budget <= min_budget {
        return None;
    }
    let max_sleep = active_budget
        .saturating_sub(min_budget)
        .min(Duration::from_millis(MAX_RETRY_AFTER_MS));
    let backoff = retry_after_ms.unwrap_or_else(|| retry_backoff_ms(attempt, worker_id, cycle));
    retry_after_ms
        .is_none_or(|ra| Duration::from_millis(ra) <= max_sleep)
        .then(|| Duration::from_millis(backoff).min(max_sleep))
}

fn is_permanent_error_text(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    if lower.contains("try again") || lower.contains("temporary failure") {
        return false;
    }
    lower.contains("invalid peer certificate")
        || lower.contains("unknownissuer")
        || lower.contains("certificateexpired")
        || lower.contains("notvalidforname")
        || lower.contains("invalidcertificate")
        || lower.contains("failed to lookup address information")
        || lower.contains("dns error")
        || lower.contains("addrnotavailable")
}

fn is_retryable_error(err: &reqwest::Error) -> bool {
    !is_permanent_error_text(&format_error_chain(err))
        && (err.is_connect() || err.is_timeout() || err.is_request() || err.is_body())
}

fn retry_backoff_ms(attempt: u32, worker_id: usize, cycle: u64) -> u64 {
    let base = RETRY_BACKOFF_MS[(attempt as usize).min(RETRY_BACKOFF_MS.len() - 1)];
    let mix = ((worker_id as u64).wrapping_mul(17)).wrapping_add(cycle.wrapping_mul(31));
    let jitter_span = (base / 4).max(1);
    base + (mix % jitter_span)
}

fn attempt_timeout(active_budget: Duration, attempt: u32) -> Duration {
    if attempt < 2 && active_budget >= Duration::from_millis(1_200) {
        let slice_ms = ((active_budget.as_millis() as u64) * 4 / 10).max(500);
        Duration::from_millis(slice_ms)
    } else if attempt < HTTP_MAX_RETRIES && active_budget >= Duration::from_millis(2_000) {
        let slice_ms = ((active_budget.as_millis() as u64) * 6 / 10).max(1_000);
        Duration::from_millis(slice_ms)
    } else {
        active_budget
    }
}

async fn acquire_permit_or_stop<'a>(
    gate: &'a Semaphore,
    rx: &mut watch::Receiver<ControlSignal>,
    deadline: TokioInstant,
) -> Result<Option<tokio::sync::SemaphorePermit<'a>>> {
    let mut acquire_fut = Box::pin(timeout_at(deadline, gate.acquire()));
    loop {
        if *rx.borrow_and_update() == ControlSignal::Stop {
            return Ok(None);
        }
        let step = {
            let mut changed_fut = Box::pin(rx.changed());
            std::future::poll_fn(|cx| {
                if let Poll::Ready(res) = acquire_fut.as_mut().poll(cx) {
                    return Poll::Ready(Ok(res));
                }
                if let Poll::Ready(res) = changed_fut.as_mut().poll(cx) {
                    return Poll::Ready(Err(res));
                }
                Poll::Pending
            })
            .await
        };
        match step {
            Ok(Ok(Ok(permit))) => return Ok(Some(permit)),
            Ok(Ok(Err(_))) => {
                return Err(TabloomError::Network(
                    "in-flight semaphore closed".to_string(),
                ))
            }
            Ok(Err(_)) => return Err(TabloomError::Network("cycle deadline exceeded".to_string())),
            Err(Ok(())) => continue,
            Err(Err(_)) => return Ok(None),
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn execute_http_turbo_step(
    pool_ref: &HttpClientPool,
    proxy: Option<&str>,
    gate: &Semaphore,
    rx: &mut watch::Receiver<ControlSignal>,
    worker_id: usize,
    cycle: u64,
    target_url: &str,
    user_agent: Option<&str>,
    timeout_ms: u64,
    permit_timeout_ms: u64,
) -> Result<CycleOutcome> {
    let pair = pool_ref.pair_for(proxy)?;
    execute_http_cycle(
        pair,
        gate,
        rx,
        worker_id,
        cycle,
        target_url,
        user_agent,
        timeout_ms,
        permit_timeout_ms,
    )
    .await
}

async fn reap_straggler_handles(handles: Vec<JoinHandle<()>>, cap: Duration) {
    let deadline = TokioInstant::now() + cap;
    for h in handles {
        if h.is_finished() {
            let _ = h.await;
            continue;
        }
        let mut h = h;
        let abort_handle = h.abort_handle();
        if timeout_at(deadline, &mut h).await.is_err() {
            abort_handle.abort();
            let _ = h.await;
        }
    }
}

async fn acquire_warmup_or_stop<'a>(
    lock: &'a AsyncMutex<()>,
    warmed: &AtomicBool,
    rx: &mut watch::Receiver<ControlSignal>,
    deadline: TokioInstant,
) -> Result<Option<Option<tokio::sync::MutexGuard<'a, ()>>>> {
    if warmed.load(Ordering::Acquire) {
        return Ok(Some(None));
    }
    let mut lock_fut = Box::pin(timeout_at(deadline, lock.lock()));
    loop {
        if *rx.borrow_and_update() == ControlSignal::Stop {
            return Ok(None);
        }
        let step = {
            let mut changed_fut = Box::pin(rx.changed());
            std::future::poll_fn(|cx| {
                if let Poll::Ready(res) = lock_fut.as_mut().poll(cx) {
                    return Poll::Ready(Ok(res));
                }
                if let Poll::Ready(res) = changed_fut.as_mut().poll(cx) {
                    return Poll::Ready(Err(res));
                }
                Poll::Pending
            })
            .await
        };
        match step {
            Ok(Ok(guard)) => {
                if warmed.load(Ordering::Acquire) {
                    return Ok(Some(None));
                }
                return Ok(Some(Some(guard)));
            }
            Ok(Err(_)) => return Err(TabloomError::Network("cycle deadline exceeded".to_string())),
            Err(Ok(())) => continue,
            Err(Err(_)) => return Ok(None),
        }
    }
}

enum SendWithGrace {
    Response(std::result::Result<reqwest::Response, reqwest::Error>, bool),
    StoppedOnTimeout,
}

async fn send_with_stop_grace(
    mut send_fut: std::pin::Pin<
        Box<dyn Future<Output = std::result::Result<reqwest::Response, reqwest::Error>> + Send>,
    >,
    rx: &mut watch::Receiver<ControlSignal>,
    stop_drain_cap: Duration,
) -> SendWithGrace {
    loop {
        if *rx.borrow_and_update() == ControlSignal::Stop {
            return match timeout_at(TokioInstant::now() + stop_drain_cap, send_fut).await {
                Ok(res) => SendWithGrace::Response(res, true),
                Err(_) => SendWithGrace::StoppedOnTimeout,
            };
        }
        let step = {
            let mut changed_fut = Box::pin(rx.changed());
            std::future::poll_fn(|cx| {
                if let Poll::Ready(res) = send_fut.as_mut().poll(cx) {
                    return Poll::Ready(Ok(res));
                }
                if let Poll::Ready(res) = changed_fut.as_mut().poll(cx) {
                    return Poll::Ready(Err(res));
                }
                Poll::Pending
            })
            .await
        };
        match step {
            Ok(res) => return SendWithGrace::Response(res, false),
            Err(Ok(())) => continue,
            Err(Err(_)) => return SendWithGrace::StoppedOnTimeout,
        }
    }
}

fn is_transient_status(status: u16) -> bool {
    matches!(status, 429 | 502 | 503 | 504)
}

fn parse_retry_after_ms(headers: &HeaderMap) -> Option<u64> {
    let raw = headers
        .get(reqwest::header::RETRY_AFTER)?
        .to_str()
        .ok()?
        .trim();
    let secs = raw.parse::<u64>().ok()?;
    Some(secs.saturating_mul(1_000))
}

async fn sleep_backoff_or_stop(
    rx: &mut watch::Receiver<ControlSignal>,
    sleep_dur: Duration,
) -> bool {
    let sleep_until = TokioInstant::now() + sleep_dur;
    loop {
        match timeout_at(sleep_until, rx.changed()).await {
            Ok(Ok(())) => {
                if *rx.borrow_and_update() == ControlSignal::Stop {
                    return true;
                }
            }
            Ok(Err(_)) => return true,
            Err(_) => return false,
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn execute_http_cycle(
    pair: &HttpClientPair,
    gate: &Semaphore,
    rx: &mut watch::Receiver<ControlSignal>,
    worker_id: usize,
    cycle: u64,
    url: &str,
    user_agent: Option<&str>,
    timeout_ms: u64,
    permit_timeout_ms: u64,
) -> Result<CycleOutcome> {
    let mut active_budget = Duration::from_millis(timeout_ms.max(1));
    let mut permit_budget = Duration::from_millis(permit_timeout_ms.max(1));
    let mut attempt: u32 = 0;

    loop {
        if *rx.borrow_and_update() == ControlSignal::Stop {
            return Ok(CycleOutcome::Stopped);
        }

        // Attempts 0..2 use sharded pooled HTTP/2+HTTP/1.1 clients; retries >= 2 fall back
        // to a fresh HTTP/1.1 socket.
        let primary_shard = if attempt < 2 {
            Some(pair.primary_index_for(worker_id.wrapping_add(attempt as usize)))
        } else {
            None
        };

        let permit_wait_started = Instant::now();
        let permit_deadline = TokioInstant::now() + permit_budget;
        let Some(_permit) = acquire_permit_or_stop(gate, rx, permit_deadline).await? else {
            return Ok(CycleOutcome::Stopped);
        };
        permit_budget = permit_budget.saturating_sub(permit_wait_started.elapsed());

        let warmup_started = Instant::now();
        let mut warmup_guard = if let Some(shard_idx) = primary_shard {
            let warmup_deadline = TokioInstant::now() + active_budget;
            let Some(guard) = acquire_warmup_or_stop(
                &pair.shard_warmup_locks[shard_idx],
                &pair.shard_warmed[shard_idx],
                rx,
                warmup_deadline,
            )
            .await?
            else {
                return Ok(CycleOutcome::Stopped);
            };
            guard
        } else {
            None
        };
        active_budget = active_budget.saturating_sub(warmup_started.elapsed());

        let req_started = Instant::now();
        let (attempt_res, stopped_during_send): (
            std::result::Result<(u16, Option<u64>), reqwest::Error>,
            bool,
        ) = {
            let client = match primary_shard {
                Some(shard_idx) => &pair.primaries[shard_idx],
                None => &pair.fallback_http1,
            };
            let req_timeout = attempt_timeout(active_budget.max(Duration::from_millis(1)), attempt);
            let mut req = client.get(url).timeout(req_timeout);
            if let Some(ua) = user_agent {
                req = req.header(reqwest::header::USER_AGENT, ua);
            }
            match send_with_stop_grace(
                Box::pin(req.send()),
                rx,
                Duration::from_millis(STOP_DRAIN_CAP_MS),
            )
            .await
            {
                SendWithGrace::StoppedOnTimeout => {
                    drop(warmup_guard);
                    drop(_permit);
                    return Ok(CycleOutcome::Stopped);
                }
                SendWithGrace::Response(Ok(mut resp), stopped) => {
                    if let Some(shard_idx) = primary_shard {
                        if let Some(guard) = warmup_guard.take() {
                            pair.shard_warmed[shard_idx].store(true, Ordering::Release);
                            drop(guard);
                        }
                    }
                    let status = resp.status().as_u16();
                    let retry_after_ms = parse_retry_after_ms(resp.headers());
                    if stopped
                        || is_transient_status(status)
                        || *rx.borrow_and_update() == ControlSignal::Stop
                    {
                        (Ok((status, retry_after_ms)), stopped)
                    } else {
                        let mut drained: usize = 0;
                        let mut body_err: Option<reqwest::Error> = None;
                        let drain_deadline = TokioInstant::now()
                            + Duration::from_millis(BODY_DRAIN_TIMEOUT_MS).min(req_timeout);
                        loop {
                            match timeout_at(drain_deadline, resp.chunk()).await {
                                Ok(Ok(Some(chunk))) => {
                                    drained = drained.saturating_add(chunk.len());
                                    if drained >= MAX_BODY_DRAIN_BYTES {
                                        break;
                                    }
                                }
                                Ok(Ok(None)) | Err(_) => break,
                                Ok(Err(e)) => {
                                    if !e.is_timeout() {
                                        body_err = Some(e);
                                    }
                                    break;
                                }
                            }
                        }
                        let res = match body_err {
                            Some(e) => Err(e),
                            None => Ok((status, retry_after_ms)),
                        };
                        (res, stopped)
                    }
                }
                SendWithGrace::Response(Err(e), stopped) => {
                    maybe_unwarm_shard(pair, primary_shard, stopped, &e);
                    drop(warmup_guard);
                    (Err(e), stopped)
                }
            }
        };
        drop(_permit);
        if stopped_during_send || *rx.borrow_and_update() == ControlSignal::Stop {
            return Ok(CycleOutcome::Stopped);
        }

        let attempt_elapsed = req_started.elapsed();
        match attempt_res {
            Ok((status, _retry_after_ms)) if !is_transient_status(status) => {
                return Ok(CycleOutcome::Completed(
                    Some(status),
                    attempt_elapsed.as_secs_f64() * 1000.0,
                ));
            }
            Ok((status, retry_after_ms)) => {
                active_budget = active_budget.saturating_sub(attempt_elapsed);
                let min_budget = Duration::from_millis(MIN_RETRY_BUDGET_MS);
                if let Some(sleep_dur) = retry_sleep_dur(
                    retry_after_ms,
                    attempt,
                    worker_id,
                    cycle,
                    active_budget,
                    min_budget,
                ) {
                    attempt += 1;
                    let sleep_started = Instant::now();
                    if sleep_backoff_or_stop(rx, sleep_dur).await {
                        return Ok(CycleOutcome::Stopped);
                    }
                    active_budget = active_budget.saturating_sub(sleep_started.elapsed());
                    continue;
                }
                return Err(TabloomError::Network(format!(
                    "Remote HTTP {status} (rate limited / upstream busy)"
                )));
            }
            Err(err) => {
                active_budget = active_budget.saturating_sub(attempt_elapsed);
                if attempt < HTTP_MAX_RETRIES
                    && is_retryable_error(&err)
                    && active_budget > Duration::from_millis(MIN_RETRY_BUDGET_MS)
                {
                    let backoff = retry_backoff_ms(attempt, worker_id, cycle);
                    attempt += 1;
                    let max_sleep =
                        active_budget.saturating_sub(Duration::from_millis(MIN_RETRY_BUDGET_MS));
                    let sleep_dur = Duration::from_millis(backoff).min(max_sleep);
                    let sleep_started = Instant::now();
                    if sleep_backoff_or_stop(rx, sleep_dur).await {
                        return Ok(CycleOutcome::Stopped);
                    }
                    active_budget = active_budget.saturating_sub(sleep_started.elapsed());
                    continue;
                }
                return Err(err.into());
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

        // Pause followed by duplicate Pause then Resume (Run) -> must NOT exit on duplicate Pause!
        let (tx_res, mut rx_res) = watch::channel(ControlSignal::Pause);
        let resume_task = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(10)).await;
            let _ = tx_res.send(ControlSignal::Pause);
            tokio::time::sleep(Duration::from_millis(10)).await;
            let _ = tx_res.send(ControlSignal::Run);
        });
        assert!(check_control_signal(&mut rx_res, &workers, 0).await);
        assert_eq!(workers.lock().unwrap()[0].status, WorkerStatus::Running);
        resume_task.await.unwrap();

        // wait_or_stop normal sleep completion
        let (_tx_norm, mut rx_norm) = watch::channel(ControlSignal::Run);
        assert!(wait_or_stop(&mut rx_norm, 5, &workers, 0).await);

        // wait_or_stop interrupted by Pause then Resume
        let (tx_p, mut rx_p) = watch::channel(ControlSignal::Run);
        let _tx_p_keep = tx_p.clone();
        let pause_task = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(5)).await;
            let _ = tx_p.send(ControlSignal::Pause);
            tokio::time::sleep(Duration::from_millis(10)).await;
            let _ = tx_p.send(ControlSignal::Run);
        });
        assert!(wait_or_stop(&mut rx_p, 40, &workers, 0).await);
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

        // wait_or_stop with dropped sender returns false
        let (tx4, mut rx4) = watch::channel(ControlSignal::Run);
        drop(tx4);
        assert!(!wait_or_stop(&mut rx4, 5_000, &workers, 0).await);
    }

    #[tokio::test]
    async fn test_cached_dns_resolver_singleflight_and_stale_fallback() {
        let resolver = Arc::new(CachedDnsResolver::new(Duration::from_secs(60)));

        // Deterministic double-checked cache hit after waiting on per-host singleflight lock
        let host_lock = resolver.lock_for_host("localhost");
        let lock_guard = host_lock.lock().await;
        let waiting_fut = resolver.resolve(Name::from_str("LOCALHOST").unwrap());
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
        assert!(!addrs1.is_empty());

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

        // Exhaust all retries / deadline against closed port
        let fail_pair = build_client_pair(200, 4, 2, None, &resolver).unwrap();
        let (_tx_fail, mut rx_fail) = watch::channel(ControlSignal::Run);
        let err = execute_http_cycle(
            &fail_pair,
            &gate,
            &mut rx_fail,
            1,
            0,
            "http://127.0.0.1:1",
            None,
            200,
            200,
        )
        .await
        .unwrap_err();
        assert!(err.to_string().contains("network error:"));

        // Emergency stop during retry backoff returns CycleOutcome::Stopped cleanly
        let (tx_stop, mut rx_stop) = watch::channel(ControlSignal::Run);
        let stopper = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(25)).await;
            let _ = tx_stop.send(ControlSignal::Stop);
        });
        let outcome = execute_http_cycle(
            &fail_pair,
            &gate,
            &mut rx_stop,
            2,
            0,
            "http://127.0.0.1:1",
            None,
            2_000,
            2_000,
        )
        .await
        .unwrap();
        assert!(matches!(outcome, CycleOutcome::Stopped));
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

        let retry_pair = build_client_pair(2_000, 4, 2, None, &resolver).unwrap();
        let (_tx_ok, mut rx_ok) = watch::channel(ControlSignal::Run);
        let outcome = execute_http_cycle(
            &retry_pair,
            &gate,
            &mut rx_ok,
            0,
            0,
            &format!("http://{addr}/"),
            Some("TestUA/1"),
            2_000,
            2_000,
        )
        .await
        .unwrap();
        assert!(matches!(outcome, CycleOutcome::Completed(Some(200), _)));
        assert_eq!(attempts.load(Ordering::SeqCst), 3);
        srv.await.unwrap();
    }

    #[tokio::test]
    async fn test_dns_bounds_pool_errors_and_streaming_body_error() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        // DNS cache >1024 eviction + >256 host_locks pruning
        let resolver = Arc::new(CachedDnsResolver::new(Duration::from_secs(60)));
        {
            let mut locks = resolver.host_locks.lock().unwrap();
            for i in 0..(MAX_DNS_CACHE_ENTRIES + 5) {
                locks.insert(
                    format!("h{i}.example"),
                    Arc::new(tokio::sync::Mutex::new(())),
                );
            }
        }
        let _ = resolver.lock_for_host("fresh.example");
        assert!(resolver.host_locks.lock().unwrap().len() <= 2);

        {
            let mut cache = resolver.cache.lock().unwrap();
            for i in 0..MAX_DNS_CACHE_ENTRIES {
                cache.insert(
                    format!("c{i}.example"),
                    (Instant::now(), vec!["127.0.0.1:0".parse().unwrap()]),
                );
            }
        }
        CachedDnsResolver::insert_bounded(
            &resolver.cache,
            "evict_trigger.example".to_string(),
            Instant::now(),
            vec!["127.0.0.1:0".parse().unwrap()],
            Duration::from_secs(60),
        );
        CachedDnsResolver::insert_bounded(
            &resolver.cache,
            "prune_trigger.example".to_string(),
            Instant::now(),
            vec!["127.0.0.1:0".parse().unwrap()],
            Duration::ZERO,
        );
        let _ = resolver
            .resolve(Name::from_str("localhost").unwrap())
            .await
            .unwrap();
        assert!(resolver.cache.lock().unwrap().len() <= MAX_DNS_CACHE_ENTRIES);

        // HttpClientPool error branches
        assert!(build_client_pair(1000, 1, 1, Some("://not-a-proxy"), &resolver).is_err());
        let empty_pool = HttpClientPool {
            direct: None,
            proxies: HashMap::new(),
        };
        assert!(empty_pool.pair_for(None).is_err());
        assert!(empty_pool
            .pair_for(Some("http://user:pass@127.0.0.1:8080"))
            .is_err());

        // ControlSignal::Run branch in check_control_signal
        let workers = Arc::new(Mutex::new(Vec::<WorkerSnapshot>::new()));
        let (_tx_run, mut rx_run) = watch::channel(ControlSignal::Run);
        assert!(check_control_signal(&mut rx_run, &workers, 0).await);

        // Truncated HTTP body triggers resp.chunk() error -> retries -> format_error_chain
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 512];
            let _ = sock.read(&mut buf).await;
            let _ = sock
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 1000\r\nConnection: close\r\n\r\nhi",
                )
                .await;
            drop(sock);
        });
        let pair = build_client_pair(2_000, 4, 2, None, &resolver).unwrap();
        let gate = Semaphore::new(4);
        let (_tx_err, mut rx_err) = watch::channel(ControlSignal::Run);
        let err = execute_http_cycle(
            &pair,
            &gate,
            &mut rx_err,
            0,
            0,
            &format!("http://{addr}/"),
            None,
            2_000,
            2_000,
        )
        .await
        .unwrap_err();
        assert!(err.to_string().contains("network error:"));
        let _ = srv.await;
    }

    #[tokio::test]
    async fn test_engine_edge_branches_for_100_percent_coverage() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let resolver = Arc::new(CachedDnsResolver::new(Duration::from_secs(60)));
        let pair = build_client_pair(2_000, 4, 2, None, &resolver).unwrap();

        // 2. wait_or_stop receives ControlSignal::Run while sleeping
        let (tx_r, mut rx_r) = watch::channel(ControlSignal::Pause);
        let _tx_r_keep = tx_r.clone();
        let sender = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(5)).await;
            let _ = tx_r.send(ControlSignal::Run);
        });
        let single_worker = Arc::new(Mutex::new(vec![WorkerSnapshot {
            worker_id: 0,
            status: WorkerStatus::Running,
            url: "https://example.com".to_string(),
            cycle: 0,
            target_iterations: 1,
            last_status_code: None,
            avg_latency_ms: 0.0,
            errors: 0,
            proxy_used: None,
        }]));
        assert!(wait_or_stop(&mut rx_r, 30, &single_worker, 0).await);

        let (tx_ps, mut rx_ps) = watch::channel(ControlSignal::Run);
        let tx_ps_c = tx_ps.clone();
        let stopper = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(10)).await;
            let _ = tx_ps_c.send(ControlSignal::Pause);
            tokio::time::sleep(Duration::from_millis(10)).await;
            let _ = tx_ps_c.send(ControlSignal::Stop);
        });
        assert!(!wait_or_stop(&mut rx_ps, 200, &single_worker, 0).await);
        let _ = stopper.await;
        sender.await.unwrap();

        // 3. Closed semaphore returns Network error
        let closed_gate = Semaphore::new(1);
        closed_gate.close();
        let (_tx_c, mut rx_c) = watch::channel(ControlSignal::Run);
        let err_sem = execute_http_cycle(
            &pair,
            &closed_gate,
            &mut rx_c,
            0,
            0,
            "http://127.0.0.1:1",
            None,
            1_000,
            1_000,
        )
        .await
        .unwrap_err();
        assert!(err_sem.to_string().contains("semaphore closed"));

        // 4. Non-retryable error (invalid URL scheme/builder error) hits immediate Err return
        let open_gate = Semaphore::new(4);
        let err_non_retry = execute_http_cycle(
            &pair,
            &open_gate,
            &mut rx_c,
            0,
            0,
            "not-a-valid-url",
            None,
            1_000,
            1_000,
        )
        .await
        .unwrap_err();
        assert!(err_non_retry.to_string().contains("network error:"));

        // 5. Dropped watch sender during retry backoff returns CycleOutcome::Stopped
        let (tx_drop, mut rx_drop) = watch::channel(ControlSignal::Run);
        let dropper = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(20)).await;
            drop(tx_drop);
        });
        let stopped_outcome = execute_http_cycle(
            &pair,
            &open_gate,
            &mut rx_drop,
            0,
            0,
            "http://127.0.0.1:1",
            None,
            2_000,
            2_000,
        )
        .await
        .unwrap();
        assert_eq!(stopped_outcome, CycleOutcome::Stopped);
        dropper.await.unwrap();

        // 6. Body > MAX_BODY_DRAIN_BYTES breaks cleanly out of streaming loop
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let big_srv = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 512];
            let _ = sock.read(&mut buf).await;
            let _ = sock
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 20000000\r\nConnection: close\r\n\r\n",
                )
                .await;
            let chunk = vec![b'a'; 65536];
            for _ in 0..260 {
                let _ = sock.write_all(&chunk).await;
            }
        });
        let big_res = execute_http_cycle(
            &pair,
            &open_gate,
            &mut rx_c,
            0,
            0,
            &format!("http://{addr}/"),
            None,
            5_000,
            5_000,
        )
        .await
        .unwrap();
        assert!(matches!(big_res, CycleOutcome::Completed(Some(200), _)));
        let _ = big_srv.await;
    }

    #[tokio::test]
    async fn test_remaining_engine_branches_for_100_coverage() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        // 1. collect_non_empty_addrs empty error
        assert!(collect_non_empty_addrs("empty.test", Vec::new()).is_err());

        // 2. HttpClientPool::new with duplicate proxy URL
        let dup_pool = HttpClientPool::new_with_resolver(
            2_000,
            4,
            &[
                "http://127.0.0.1:8080".to_string(),
                "http://127.0.0.1:8080".to_string(),
            ],
            &Arc::new(CachedDnsResolver::new(Duration::from_secs(60))),
        )
        .unwrap();
        assert!(dup_pool.pair_for(Some("http://127.0.0.1:8080")).is_ok());

        // 3. is_running with remaining_workers > 0 vs 0
        let eng = TabloomEngine::new(16);
        let (tx, _rx) = watch::channel(ControlSignal::Run);
        let (done_tx, done_rx) = tokio::sync::oneshot::channel::<()>();
        let finished_handle = tokio::spawn(async move {
            let _ = done_tx.send(());
        });
        let _ = done_rx.await;
        tokio::task::yield_now().await;
        let remaining = Arc::new(AtomicUsize::new(1));
        let notify = Arc::new(Notify::new());
        *lock_unpoisoned(&eng.active_run) = Some(Arc::new(ActiveRun {
            control_tx: tx,
            handles: Mutex::new(vec![finished_handle]),
            workers_ref: Arc::new(Mutex::new(Vec::new())),
            remaining_workers: Arc::clone(&remaining),
            done_notify: Arc::clone(&notify),
            stopping: AtomicBool::new(false),
        }));
        assert!(eng.is_running());
        remaining.store(0, Ordering::Release);
        assert!(!eng.is_running());
        let _ = eng.stop().await;

        // 3a. wait_for_completion on idle engine (covers None branch in unit binary)
        TabloomEngine::new(8).wait_for_completion().await;

        // 3b. wait_for_completion when active_run is cleared before workers finish
        let eng2 = Arc::new(TabloomEngine::new(8));
        let (tx2, _rx2) = watch::channel(ControlSignal::Run);
        let gate2 = Arc::new(Notify::new());
        let gate2_c = Arc::clone(&gate2);
        let rem2 = Arc::new(AtomicUsize::new(1));
        let done2 = Arc::new(Notify::new());
        let guard2 = WorkerDoneGuard {
            remaining: Arc::clone(&rem2),
            done_notify: Arc::clone(&done2),
        };
        let h2 = tokio::spawn(async move {
            let _g = guard2;
            gate2_c.notified().await;
        });
        *lock_unpoisoned(&eng2.active_run) = Some(Arc::new(ActiveRun {
            control_tx: tx2,
            handles: Mutex::new(vec![h2]),
            workers_ref: Arc::new(Mutex::new(Vec::new())),
            remaining_workers: rem2,
            done_notify: done2,
            stopping: AtomicBool::new(false),
        }));
        let eng2_c = Arc::clone(&eng2);
        let waiter = tokio::spawn(async move { eng2_c.wait_for_completion().await });
        tokio::task::yield_now().await;
        *lock_unpoisoned(&eng2.active_run) = None;
        gate2.notify_one();
        waiter.await.unwrap();

        // 3c. wait_for_completion clearing active_run naturally + start() AlreadyRunning
        let eng3 = Arc::new(TabloomEngine::new(8));
        let (tx3, _rx3) = watch::channel(ControlSignal::Run);
        let gate3 = Arc::new(Notify::new());
        let gate3_c = Arc::clone(&gate3);
        let rem3 = Arc::new(AtomicUsize::new(1));
        let done3 = Arc::new(Notify::new());
        let guard3 = WorkerDoneGuard {
            remaining: Arc::clone(&rem3),
            done_notify: Arc::clone(&done3),
        };
        let h3 = tokio::spawn(async move {
            let _g = guard3;
            gate3_c.notified().await;
        });
        *lock_unpoisoned(&eng3.active_run) = Some(Arc::new(ActiveRun {
            control_tx: tx3,
            handles: Mutex::new(vec![h3]),
            workers_ref: Arc::new(Mutex::new(Vec::new())),
            remaining_workers: rem3,
            done_notify: done3,
            stopping: AtomicBool::new(false),
        }));
        let dup_prof = JobProfile {
            urls: vec!["http://127.0.0.1:9/".to_string()],
            ..Default::default()
        };
        assert_eq!(
            eng3.start(dup_prof).unwrap_err(),
            TabloomError::AlreadyRunning
        );
        let eng3_c = Arc::clone(&eng3);
        let waiter3 = tokio::spawn(async move { eng3_c.wait_for_completion().await });
        tokio::task::yield_now().await;
        gate3.notify_one();
        waiter3.await.unwrap();

        // 4. run_worker_loop with empty HttpClientPool -> pair_for Err branch
        let mut prof = JobProfile {
            urls: vec!["http://127.0.0.1:9/".to_string()],
            concurrency: 1,
            iterations: 1,
            ..Default::default()
        };
        prof.timing.interval_ms = 1;
        let prof = Arc::new(prof);
        let wref = Arc::new(Mutex::new(vec![WorkerSnapshot {
            worker_id: 0,
            status: WorkerStatus::Running,
            url: "http://127.0.0.1:9/".to_string(),
            cycle: 0,
            target_iterations: 1,
            last_status_code: None,
            avg_latency_ms: 0.0,
            errors: 0,
            proxy_used: None,
        }]));
        let (_tx_w, rx_w) = watch::channel(ControlSignal::Run);
        let gate_w = Arc::new(Semaphore::new(1));
        run_worker_loop(
            0,
            prof,
            Arc::clone(&wref),
            LogBuffer::new(16),
            None,
            rx_w,
            Arc::new(HttpClientPool::empty()),
            gate_w,
        )
        .await;
        assert_eq!(wref.lock().unwrap()[0].errors, 1);

        // 5. execute_http_cycle receiving non-Stop (Pause) during retry backoff
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = tokio::spawn(async move {
            let (sock, _) = listener.accept().await.unwrap();
            drop(sock);
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 512];
            let _ = sock.read(&mut buf).await;
            let _ = sock
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
                .await;
        });
        let ok_pool = HttpClientPool::new_with_resolver(
            2_000,
            4,
            &[],
            &Arc::new(CachedDnsResolver::new(Duration::from_secs(60))),
        )
        .unwrap();
        let gate = Semaphore::new(4);
        let (tx_p, mut rx_p) = watch::channel(ControlSignal::Run);
        let tx_p_clone = tx_p.clone();
        let pause_task = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(20)).await;
            let _ = tx_p_clone.send(ControlSignal::Pause);
        });
        let res = execute_http_turbo_step(
            &ok_pool,
            None,
            &gate,
            &mut rx_p,
            0,
            0,
            &format!("http://{addr}/"),
            None,
            2_000,
            2_000,
        )
        .await
        .unwrap();
        assert!(matches!(res, CycleOutcome::Completed(Some(200), ms) if ms >= 0.0));
        let _ = res;
        assert_ne!(res, CycleOutcome::Stopped);
        assert!(format!("{res:?}").contains("200"));
        assert!(format!("{:?}", CycleOutcome::Stopped).contains("Stopped"));
        // 5b. run_worker_loop receiving ControlSignal::Stop mid-HTTP-request hits CycleOutcome::Stopped
        let stop_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let stop_addr = stop_listener.local_addr().unwrap();
        let (acc_tx, acc_rx) = tokio::sync::oneshot::channel::<()>();
        let (rel_tx, rel_rx) = tokio::sync::oneshot::channel::<()>();
        let stop_srv = tokio::spawn(async move {
            let (sock, _) = stop_listener.accept().await.unwrap();
            drop(sock);
            let _ = acc_tx.send(());
            let _ = rel_rx.await;
        });
        let stop_prof = Arc::new(JobProfile {
            urls: vec![format!("http://{stop_addr}/slow")],
            concurrency: 1,
            iterations: 0,
            timing: crate::TimingConfig {
                interval_ms: 0,
                jitter_ms: 0,
                timeout_ms: 5_000,
            },
            ..Default::default()
        });
        let stop_wref = Arc::new(Mutex::new(vec![WorkerSnapshot {
            worker_id: 0,
            status: WorkerStatus::Running,
            url: format!("http://{stop_addr}/slow"),
            cycle: 0,
            target_iterations: 0,
            last_status_code: None,
            avg_latency_ms: 0.0,
            errors: 0,
            proxy_used: None,
        }]));
        let (stop_tx, stop_rx) = watch::channel(ControlSignal::Run);
        let stop_pool = Arc::new(
            HttpClientPool::new_with_resolver(
                5_000,
                2,
                &[],
                &Arc::new(CachedDnsResolver::new(Duration::from_secs(60))),
            )
            .unwrap(),
        );
        let stop_gate = Arc::new(Semaphore::new(2));
        let stop_wref_c = Arc::clone(&stop_wref);
        let worker_task = tokio::spawn(async move {
            run_worker_loop(
                0,
                stop_prof,
                stop_wref_c,
                LogBuffer::new(16),
                None,
                stop_rx,
                stop_pool,
                stop_gate,
            )
            .await;
        });
        let _ = acc_rx.await;
        let _ = stop_tx.send(ControlSignal::Stop);
        worker_task.await.unwrap();
        let _ = rel_tx.send(());
        let _ = stop_srv.await;
        assert_eq!(stop_wref.lock().unwrap()[0].status, WorkerStatus::Stopped);

        // 6. Semaphore permit acquisition times out under cycle_deadline
        let zero_gate = Semaphore::new(0);
        let gate_err = execute_http_turbo_step(
            &ok_pool,
            None,
            &zero_gate,
            &mut rx_p,
            0,
            0,
            "http://127.0.0.1:9/",
            None,
            10,
            10,
        )
        .await
        .unwrap_err();
        assert!(gate_err.to_string().contains("cycle deadline exceeded"));

        drop(tx_p);
        let _ = pause_task.await;
        let _ = srv.await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn test_restart_fairness_warm_pool_and_stop_abort_branches() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        // 1. acquire_permit_or_stop: immediate Stop, Pause->Stop, dropped sender, and closed semaphore
        let gate = Semaphore::new(0);
        let (tx_s, mut rx_s) = watch::channel(ControlSignal::Stop);
        let dl1 = TokioInstant::now() + Duration::from_secs(5);
        assert!(acquire_permit_or_stop(&gate, &mut rx_s, dl1)
            .await
            .unwrap()
            .is_none());
        drop(tx_s);

        let (tx_ps, mut rx_ps) = watch::channel(ControlSignal::Run);
        let dl2 = TokioInstant::now() + Duration::from_secs(5);
        let ps_task = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(10)).await;
            let _ = tx_ps.send(ControlSignal::Pause);
            tokio::time::sleep(Duration::from_millis(10)).await;
            let _ = tx_ps.send(ControlSignal::Stop);
        });
        assert!(acquire_permit_or_stop(&gate, &mut rx_ps, dl2)
            .await
            .unwrap()
            .is_none());
        ps_task.await.unwrap();

        let (tx_d, mut rx_d) = watch::channel(ControlSignal::Run);
        let dl3 = TokioInstant::now() + Duration::from_secs(5);
        let d_task = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(10)).await;
            drop(tx_d);
        });
        assert!(acquire_permit_or_stop(&gate, &mut rx_d, dl3)
            .await
            .unwrap()
            .is_none());
        d_task.await.unwrap();

        let closed_gate = Semaphore::new(0);
        closed_gate.close();
        let (_tx_cl, mut rx_cl) = watch::channel(ControlSignal::Run);
        let dl4 = TokioInstant::now() + Duration::from_secs(5);
        let cl_err = acquire_permit_or_stop(&closed_gate, &mut rx_cl, dl4)
            .await
            .unwrap_err();
        assert!(cl_err.to_string().contains("in-flight semaphore closed"));

        // 1b. execute_http_cycle returns CycleOutcome::Stopped both when Stop is already set
        //     and when Stop arrives while waiting on the in-flight permit semaphore.
        let pool_stop = HttpClientPool::new_with_resolver(
            2_000,
            4,
            &[],
            &Arc::new(CachedDnsResolver::new(Duration::from_secs(60))),
        )
        .unwrap();
        let gate_stop = Semaphore::new(1);
        let (_tx_es, mut rx_es) = watch::channel(ControlSignal::Stop);
        let es_out = execute_http_cycle(
            pool_stop.pair_for(None).unwrap(),
            &gate_stop,
            &mut rx_es,
            0,
            1,
            "http://127.0.0.1:1/never",
            None,
            2_000,
            2_000,
        )
        .await
        .unwrap();
        assert_eq!(es_out, CycleOutcome::Stopped);

        let zero_gate_stop = Semaphore::new(0);
        let (tx_ps2, mut rx_ps2) = watch::channel(ControlSignal::Run);
        let ps2_task = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(15)).await;
            let _ = tx_ps2.send(ControlSignal::Stop);
        });
        let es_out2 = execute_http_cycle(
            pool_stop.pair_for(None).unwrap(),
            &zero_gate_stop,
            &mut rx_ps2,
            0,
            2,
            "http://127.0.0.1:1/never",
            None,
            2_000,
            2_000,
        )
        .await
        .unwrap();
        assert_eq!(es_out2, CycleOutcome::Stopped);
        ps2_task.await.unwrap();

        // 2. Properly-framed keep-alive mock server with tracked connection handles
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server_stop = Arc::new(AtomicBool::new(false));
        let server_stop_bg = Arc::clone(&server_stop);
        let server_task = tokio::spawn(async move {
            let mut conn_handles = Vec::new();
            loop {
                let (mut sock, _) = listener.accept().await.unwrap();
                if server_stop_bg.load(Ordering::Acquire) {
                    break;
                }
                conn_handles.push(tokio::spawn(async move {
                    let mut req_buf = Vec::with_capacity(512);
                    let mut chunk = [0u8; 512];
                    loop {
                        let n = sock.read(&mut chunk).await.unwrap_or(0);
                        if n == 0 {
                            break;
                        }
                        req_buf.extend_from_slice(&chunk[..n]);
                        while let Some(pos) = req_buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            req_buf.drain(..pos + 4);
                            let _ = sock
                                .write_all(
                                    b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: keep-alive\r\n\r\nok",
                                )
                                .await;
                        }
                    }
                }));
            }
            for h in conn_handles {
                h.abort();
            }
        });

        // 2a. Warm pool reuse across clean Stop -> Start at modest concurrency (deterministic 0 aborts)
        let eng_warm = TabloomEngine::new(64);
        let warm_prof = JobProfile {
            urls: vec![format!("http://{addr}/warm")],
            concurrency: 4,
            iterations: 0,
            timing: crate::TimingConfig {
                interval_ms: 5,
                jitter_ms: 0,
                timeout_ms: 5_000,
            },
            ..Default::default()
        };
        async fn poll_until(timeout: Duration, interval: Duration, cond: &dyn Fn() -> bool) {
            tokio::time::timeout(timeout, async {
                while !cond() {
                    tokio::time::sleep(interval).await;
                }
            })
            .await
            .unwrap();
        }
        eng_warm.start(warm_prof.clone()).unwrap();
        poll_until(Duration::from_secs(5), Duration::from_millis(5), &|| {
            eng_warm.snapshot().completed_cycles > 0
        })
        .await;
        eng_warm.pause().unwrap();
        eng_warm.pause().unwrap();
        eng_warm.resume().unwrap();
        eng_warm.resume().unwrap();
        eng_warm.stop().await.unwrap();
        let pool_ptr_before = eng_warm
            .cached_http_pool
            .lock()
            .unwrap()
            .as_ref()
            .map(|(_, p)| Arc::as_ptr(p));
        let mut warm_prof2 = warm_prof;
        warm_prof2.iterations = 1;
        eng_warm.start(warm_prof2).unwrap();
        let pool_ptr_after = eng_warm
            .cached_http_pool
            .lock()
            .unwrap()
            .as_ref()
            .map(|(_, p)| Arc::as_ptr(p));
        assert!(pool_ptr_before.is_some());
        assert_eq!(pool_ptr_before, pool_ptr_after);
        poll_until(Duration::from_secs(5), Duration::from_millis(5), &|| {
            !eng_warm.is_running()
        })
        .await;
        assert_eq!(eng_warm.resume(), Err(TabloomError::NotRunning));
        eng_warm.wait_for_completion().await;
        drop(eng_warm);

        // 2b. High-concurrency (> MAX_IN_FLIGHT_SOCKETS) Run 1 -> Stop -> Run 2 fairness & post-finish stop()
        let eng = TabloomEngine::new(256);
        let workers_n = MAX_IN_FLIGHT_SOCKETS + 32;
        let run1_prof = JobProfile {
            urls: vec![format!("http://{addr}/fast")],
            concurrency: workers_n,
            iterations: 0,
            timing: crate::TimingConfig {
                interval_ms: 0,
                jitter_ms: 0,
                timeout_ms: 5_000,
            },
            ..Default::default()
        };
        eng.start(run1_prof).unwrap();
        poll_until(Duration::from_secs(10), Duration::from_millis(5), &|| {
            eng.snapshot().completed_cycles > 0
        })
        .await;
        eng.stop().await.unwrap();
        assert!(!eng.is_running());

        let run2_prof = JobProfile {
            urls: vec![format!("http://{addr}/fast")],
            concurrency: workers_n,
            iterations: 2,
            timing: crate::TimingConfig {
                interval_ms: 1,
                jitter_ms: 0,
                timeout_ms: 5_000,
            },
            ..Default::default()
        };
        eng.start(run2_prof).unwrap();
        poll_until(Duration::from_secs(10), Duration::from_millis(10), &|| {
            !eng.is_running()
        })
        .await;
        assert_eq!(eng.pause(), Err(TabloomError::NotRunning));
        assert_eq!(eng.resume(), Err(TabloomError::NotRunning));
        assert_eq!(eng.stop().await, Err(TabloomError::NotRunning));
        eng.wait_for_completion().await;
        let snap2 = eng.snapshot();
        assert_eq!(snap2.total_workers, workers_n);
        assert_eq!(snap2.total_errors, 0);
        assert!(snap2
            .workers
            .iter()
            .all(|w| w.cycle == 2 && w.status == WorkerStatus::Completed));
        drop(eng);
        server_stop.store(true, Ordering::Release);
        let _ = tokio::net::TcpStream::connect(addr).await;
        server_task.await.unwrap();

        // 3. Forced abort of stragglers evicts cached_http_pool, and concurrent stop/pause/resume/start
        // are deterministically rejected while stopping == true.
        let eng_abort = Arc::new(TabloomEngine::new(64));
        assert_eq!(eng_abort.pause(), Err(TabloomError::NotRunning));
        assert_eq!(eng_abort.resume(), Err(TabloomError::NotRunning));
        assert_eq!(eng_abort.stop().await, Err(TabloomError::NotRunning));
        // Finished active_run slot cleaned up by stop()
        let (tx_fin, _rx_fin) = watch::channel(ControlSignal::Run);
        *lock_unpoisoned(&eng_abort.active_run) = Some(Arc::new(ActiveRun {
            control_tx: tx_fin,
            handles: Mutex::new(Vec::new()),
            workers_ref: Arc::new(Mutex::new(Vec::new())),
            remaining_workers: Arc::new(AtomicUsize::new(0)),
            done_notify: Arc::new(Notify::new()),
            stopping: AtomicBool::new(false),
        }));
        assert_eq!(eng_abort.stop().await, Err(TabloomError::NotRunning));
        assert!(eng_abort
            .get_or_build_http_pool(2_000, 4, &["not a valid proxy".to_string()])
            .is_err());
        let _ = eng_abort.get_or_build_http_pool(2_000, 4, &[]).unwrap();
        let _ = eng_abort.get_or_build_http_pool(3_000, 4, &[]).unwrap();
        assert!(eng_abort.cached_http_pool.lock().unwrap().is_some());
        let (tx_a, _rx_a) = watch::channel(ControlSignal::Run);
        let stuck_handles = vec![
            tokio::spawn(std::future::pending::<()>()),
            tokio::spawn(std::future::pending::<()>()),
        ];
        let run_abort = Arc::new(ActiveRun {
            control_tx: tx_a,
            handles: Mutex::new(stuck_handles),
            workers_ref: Arc::new(Mutex::new(vec![WorkerSnapshot {
                worker_id: 0,
                url: String::new(),
                status: WorkerStatus::Running,
                cycle: 0,
                target_iterations: 0,
                last_status_code: None,
                avg_latency_ms: 0.0,
                errors: 0,
                proxy_used: None,
            }])),
            remaining_workers: Arc::new(AtomicUsize::new(2)),
            done_notify: Arc::new(Notify::new()),
            stopping: AtomicBool::new(false),
        });
        *lock_unpoisoned(&eng_abort.active_run) = Some(Arc::clone(&run_abort));

        let (r1, r2) = tokio::join!(eng_abort.stop(), async {
            assert_eq!(eng_abort.pause(), Err(TabloomError::NotRunning));
            assert_eq!(eng_abort.resume(), Err(TabloomError::NotRunning));
            assert_eq!(
                eng_abort.start(JobProfile::default()),
                Err(TabloomError::AlreadyRunning)
            );
            eng_abort.stop().await
        });
        assert!(r1.is_ok());
        assert_eq!(r2, Err(TabloomError::NotRunning));
        // Cached pool is evicted on forced stop drain to isolate rapid restarts from stragglers.
        assert!(eng_abort.cached_http_pool.lock().unwrap().is_none());

        // 4. Direct coverage for reap_straggler_handles (already-finished, finishes-in-cap, and wedged)
        let done_h = tokio::spawn(async {});
        tokio::time::sleep(Duration::from_millis(10)).await;
        let finishing_h = tokio::spawn(async {
            tokio::time::sleep(Duration::from_millis(10)).await;
        });
        let wedged_h = tokio::spawn(std::future::pending::<()>());
        reap_straggler_handles(
            vec![done_h, finishing_h, wedged_h],
            Duration::from_millis(40),
        )
        .await;

        // 5. Direct coverage for acquire_warmup_or_stop (cold -> warmed, stop, dropped sender, timeout)
        let w_lock = Arc::new(AsyncMutex::new(()));
        let w_flag = Arc::new(AtomicBool::new(false));
        let (_tx_w1, mut rx_w1) = watch::channel(ControlSignal::Run);
        let far = TokioInstant::now() + Duration::from_secs(5);
        let held_w = acquire_warmup_or_stop(&w_lock, &w_flag, &mut rx_w1, far)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        // Timeout while waiting on warmup lock
        let (_tx_wt, mut rx_wt) = watch::channel(ControlSignal::Run);
        assert!(acquire_warmup_or_stop(
            &w_lock,
            &w_flag,
            &mut rx_wt,
            TokioInstant::now() + Duration::from_millis(10),
        )
        .await
        .is_err());
        // Second caller waits while Pause arrives, then Stop exits cleanly
        let (tx_w2, mut rx_w2) = watch::channel(ControlSignal::Run);
        let w_lock2 = Arc::clone(&w_lock);
        let w_flag2 = Arc::clone(&w_flag);
        let stop_waiter = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(10)).await;
            let _ = tx_w2.send(ControlSignal::Pause);
            tokio::time::sleep(Duration::from_millis(10)).await;
            let _ = tx_w2.send(ControlSignal::Stop);
        });
        assert!(acquire_warmup_or_stop(&w_lock2, &w_flag2, &mut rx_w2, far)
            .await
            .unwrap()
            .is_none());
        stop_waiter.await.unwrap();
        // Third caller exits cleanly when sender is dropped while waiting
        let (tx_w3, mut rx_w3) = watch::channel(ControlSignal::Run);
        let drop_waiter = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(10)).await;
            drop(tx_w3);
        });
        assert!(acquire_warmup_or_stop(&w_lock, &w_flag, &mut rx_w3, far)
            .await
            .unwrap()
            .is_none());
        drop_waiter.await.unwrap();
        // Fourth caller wakes up after first marks warmed = true and returns Ok(Some(None))
        let (_tx_w4, mut rx_w4) = watch::channel(ControlSignal::Run);
        let (wait_res, ()) = tokio::join!(
            acquire_warmup_or_stop(&w_lock, &w_flag, &mut rx_w4, far),
            async {
                tokio::time::sleep(Duration::from_millis(15)).await;
                w_flag.store(true, Ordering::Release);
                drop(held_w);
            }
        );
        assert!(wait_res.unwrap().unwrap().is_none());
        // Fast-path when already warmed
        assert!(acquire_warmup_or_stop(&w_lock, &w_flag, &mut rx_w4, far)
            .await
            .unwrap()
            .unwrap()
            .is_none());

        // 6. Direct coverage for send_with_stop_grace (Pause ignored, Stop+timeout, dropped sender)
        let (tx_sg1, mut rx_sg1) = watch::channel(ControlSignal::Run);
        let sg1_sig = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(10)).await;
            let _ = tx_sg1.send(ControlSignal::Pause);
            tokio::time::sleep(Duration::from_millis(10)).await;
            let _ = tx_sg1.send(ControlSignal::Stop);
        });
        let sg1_res = send_with_stop_grace(
            Box::pin(std::future::pending::<
                std::result::Result<reqwest::Response, reqwest::Error>,
            >()),
            &mut rx_sg1,
            Duration::from_millis(15),
        )
        .await;
        assert!(matches!(sg1_res, SendWithGrace::StoppedOnTimeout));
        sg1_sig.await.unwrap();

        let (tx_sg2, mut rx_sg2) = watch::channel(ControlSignal::Run);
        let sg2_sig = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(10)).await;
            drop(tx_sg2);
        });
        let sg2_res = send_with_stop_grace(
            Box::pin(std::future::pending::<
                std::result::Result<reqwest::Response, reqwest::Error>,
            >()),
            &mut rx_sg2,
            Duration::from_millis(15),
        )
        .await;
        assert!(matches!(sg2_res, SendWithGrace::StoppedOnTimeout));
        sg2_sig.await.unwrap();
    }

    #[tokio::test]
    async fn test_sharded_pool_url_rotation_and_queue_wait_does_not_burn_active_budget() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        // 1. Cover URL rotation in record_worker_success and record_worker_error
        let w = Arc::new(Mutex::new(vec![WorkerSnapshot {
            worker_id: 0,
            status: WorkerStatus::Running,
            url: "https://a.example".to_string(),
            cycle: 0,
            target_iterations: 0,
            last_status_code: None,
            avg_latency_ms: 0.0,
            errors: 0,
            proxy_used: None,
        }]));
        record_worker_success(&w, 0, "https://b.example", 1, Some(200), 12.5, None);
        assert_eq!(w.lock().unwrap()[0].url, "https://b.example");
        record_worker_error(&w, 0, "https://c.example", 2, None);
        assert_eq!(w.lock().unwrap()[0].url, "https://c.example");

        // 2. Verify semaphore queue wait before retry does not trigger false "cycle deadline exceeded"
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = tokio::spawn(async move {
            // First attempt drops connection; second succeeds after queue wait
            let (sock, _) = listener.accept().await.unwrap();
            drop(sock);
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 512];
            let _ = sock.read(&mut buf).await;
            let _ = sock
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
                .await;
        });
        let resolver = Arc::new(CachedDnsResolver::new(Duration::from_secs(60)));
        let pair = build_client_pair(500, 8, 4, None, &resolver).unwrap();
        assert_eq!(pair.primaries.len(), 4.min(MAX_CLIENT_SHARDS));
        let gate = Arc::new(Semaphore::new(1));
        // Hold the sole permit for 180ms before releasing; active_budget is 500ms, permit_timeout is 1500ms
        let held = Arc::clone(&gate).acquire_owned().await.unwrap();
        let releaser = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(180)).await;
            drop(held);
        });
        let (_tx, mut rx) = watch::channel(ControlSignal::Run);
        let outcome = execute_http_cycle(
            &pair,
            &gate,
            &mut rx,
            3,
            0,
            &format!("http://{addr}/"),
            None,
            1_500,
            1_500,
        )
        .await
        .unwrap();
        assert!(matches!(outcome, CycleOutcome::Completed(Some(200), _)));
        releaser.await.unwrap();
        srv.await.unwrap();

        // 3. Slow response body after 200 OK headers completes cleanly on drain timeout
        //    AND when the overall request timeout fires during body drain.
        let slow_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let slow_addr = slow_listener.local_addr().unwrap();
        let slow_srv = tokio::spawn(async move {
            let mut handlers = Vec::new();
            for _ in 0..2 {
                let (mut sock, _) = slow_listener.accept().await.unwrap();
                handlers.push(tokio::spawn(async move {
                    let mut buf = [0u8; 512];
                    let _ = sock.read(&mut buf).await;
                    let _ = sock
                        .write_all(
                            b"HTTP/1.1 200 OK\r\nContent-Length: 4096\r\nConnection: close\r\n\r\n",
                        )
                        .await;
                    tokio::time::sleep(Duration::from_millis(1_700)).await;
                }));
            }
            for h in handlers {
                let _ = h.await;
            }
        });
        let slow_drain = execute_http_cycle(
            &pair,
            &gate,
            &mut rx,
            0,
            1,
            &format!("http://{slow_addr}/"),
            None,
            1_000,
            1_000,
        )
        .await
        .unwrap();
        assert!(matches!(slow_drain, CycleOutcome::Completed(Some(200), _)));

        // Overall request timeout (60ms < BODY_DRAIN_TIMEOUT_MS) firing during body read
        let tight_pair = build_client_pair(80, 4, 2, None, &resolver).unwrap();
        let tight_drain = execute_http_cycle(
            &tight_pair,
            &gate,
            &mut rx,
            1,
            2,
            &format!("http://{slow_addr}/"),
            None,
            80,
            1_000,
        )
        .await
        .unwrap();
        assert!(matches!(tight_drain, CycleOutcome::Completed(Some(200), _)));
        slow_srv.await.unwrap();

        // 4. Per-attempt timeout slicing reserves budget for shard rotation & fallback_http1 retries
        assert_eq!(
            attempt_timeout(Duration::from_secs(10), 0),
            Duration::from_secs(4)
        );
        assert_eq!(
            attempt_timeout(Duration::from_secs(10), HTTP_MAX_RETRIES),
            Duration::from_secs(10)
        );
        assert_eq!(
            attempt_timeout(Duration::from_secs(10), 2),
            Duration::from_secs(6)
        );
        assert_eq!(
            attempt_timeout(Duration::from_millis(500), 0),
            Duration::from_millis(500)
        );
        assert!(is_permanent_error_text(
            "invalid peer certificate: UnknownIssuer"
        ));
        assert!(!is_permanent_error_text("temporary connection reset"));
        // Real unresolvable DNS error must be treated as permanent (non-retryable)
        let dns_err = reqwest::Client::new()
            .get("http://tabloom-nonexistent-host.invalid/")
            .timeout(Duration::from_secs(2))
            .send()
            .await
            .unwrap_err();
        assert!(!is_retryable_error(&dns_err));

        // 5. Stop signal arriving during a failing request suppresses spurious cycle errors
        let drop_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let drop_addr = drop_listener.local_addr().unwrap();
        let (tx_stop_err, mut rx_stop_err) = watch::channel(ControlSignal::Run);
        let drop_srv = tokio::spawn(async move {
            let (sock, _) = drop_listener.accept().await.unwrap();
            let _ = tx_stop_err.send(ControlSignal::Stop);
            tokio::time::sleep(Duration::from_millis(30)).await;
            drop(sock);
        });
        let stop_on_err = execute_http_cycle(
            &pair,
            &gate,
            &mut rx_stop_err,
            0,
            3,
            &format!("http://{drop_addr}/"),
            None,
            1_000,
            1_000,
        )
        .await
        .unwrap();
        assert_eq!(stop_on_err, CycleOutcome::Stopped);
        drop_srv.await.unwrap();

        // 6. execute_http_cycle stops cleanly if Stop arrives while waiting on shard warmup lock
        let cold_pair = build_client_pair(1_000, 4, 1, None, &resolver).unwrap();
        let _hold_warm = cold_pair.shard_warmup_locks[0].lock().await;
        let (tx_ws, mut rx_ws) = watch::channel(ControlSignal::Run);
        let ws_sig = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(15)).await;
            let _ = tx_ws.send(ControlSignal::Stop);
        });
        let ws_out = execute_http_cycle(
            &cold_pair,
            &gate,
            &mut rx_ws,
            0,
            4,
            "http://127.0.0.1:1/never",
            None,
            1_000,
            1_000,
        )
        .await
        .unwrap();
        assert_eq!(ws_out, CycleOutcome::Stopped);
        ws_sig.await.unwrap();
        drop(_hold_warm);

        // 7. execute_http_cycle stops cleanly when Stop arrives during an in-flight request whose
        //    sender is dropped (hitting SendWithGrace::StoppedOnTimeout inside execute_http_cycle)
        let hang_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let hang_addr = hang_listener.local_addr().unwrap();
        let (tx_hd, mut rx_hd) = watch::channel(ControlSignal::Run);
        let hang_srv = tokio::spawn(async move {
            let (_sock, _) = hang_listener.accept().await.unwrap();
            drop(tx_hd);
            tokio::time::sleep(Duration::from_millis(50)).await;
        });
        let hd_out = execute_http_cycle(
            &pair,
            &gate,
            &mut rx_hd,
            0,
            5,
            &format!("http://{hang_addr}/hang"),
            None,
            1_000,
            1_000,
        )
        .await
        .unwrap();
        assert_eq!(hd_out, CycleOutcome::Stopped);
        hang_srv.await.unwrap();
    }
    #[tokio::test]
    async fn test_transient_429_retry_after_recovery_exhaustion_and_stop() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;
        assert!(is_transient_status(429));
        assert!(is_transient_status(502));
        assert!(is_transient_status(503));
        assert!(is_transient_status(504));
        assert!(!is_transient_status(200));
        assert!(!is_transient_status(404));

        let mut hdrs = HeaderMap::new();
        assert_eq!(parse_retry_after_ms(&hdrs), None);
        hdrs.insert(reqwest::header::RETRY_AFTER, HeaderValue::from_static("0"));
        assert_eq!(parse_retry_after_ms(&hdrs), Some(0));
        hdrs.insert(
            reqwest::header::RETRY_AFTER,
            HeaderValue::from_static("999"),
        );
        assert_eq!(parse_retry_after_ms(&hdrs), Some(999_000));
        hdrs.insert(
            reqwest::header::RETRY_AFTER,
            HeaderValue::from_static("bad"),
        );
        assert_eq!(parse_retry_after_ms(&hdrs), None);
        hdrs.insert(
            reqwest::header::RETRY_AFTER,
            HeaderValue::from_bytes(&[0xff]).unwrap(),
        );
        assert_eq!(parse_retry_after_ms(&hdrs), None);

        // 1. 429 with Retry-After: 0 followed by 200 OK recovers cleanly
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = tokio::spawn(async move {
            for i in 0..2 {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut buf = [0u8; 512];
                let _ = sock.read(&mut buf).await;
                let resp = if i == 0 {
                    b"HTTP/1.1 429 Too Many Requests
Retry-After: 0
Content-Length: 0
Connection: close

"
                    .as_slice()
                } else {
                    b"HTTP/1.1 200 OK
Content-Length: 2
Connection: close

ok"
                    .as_slice()
                };
                let _ = sock.write_all(resp).await;
            }
        });
        let resolver = Arc::new(CachedDnsResolver::new(Duration::from_secs(60)));
        let pair = build_client_pair(3_000, 4, 1, None, &resolver).unwrap();
        let gate = Arc::new(Semaphore::new(4));
        let (_tx, mut rx) = watch::channel(ControlSignal::Run);
        let outcome = execute_http_cycle(
            &pair,
            &gate,
            &mut rx,
            0,
            0,
            &format!("http://{addr}/"),
            None,
            3_000,
            1_000,
        )
        .await
        .unwrap();
        assert!(matches!(outcome, CycleOutcome::Completed(Some(200), _)));
        srv.await.unwrap();

        // 2. Persistent 429 exhausts retries and returns explicit Remote HTTP 429 error
        let listener2 = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr2 = listener2.local_addr().unwrap();
        let srv2 = tokio::spawn(async move {
            for i in 0..=HTTP_MAX_RETRIES {
                let (mut sock, _) = listener2.accept().await.unwrap();
                let mut buf = [0u8; 512];
                let _ = sock.read(&mut buf).await;
                let resp = if i == 0 {
                    b"HTTP/1.1 503 Service Unavailable
Content-Length: 0
Connection: close

"
                    .as_slice()
                } else {
                    b"HTTP/1.1 429 Too Many Requests
Retry-After: 0
Content-Length: 0
Connection: close

"
                    .as_slice()
                };
                let _ = sock.write_all(resp).await;
            }
        });
        let err = execute_http_cycle(
            &pair,
            &gate,
            &mut rx,
            0,
            0,
            &format!("http://{addr2}/"),
            None,
            3_000,
            1_000,
        )
        .await
        .unwrap_err();
        assert!(err.to_string().contains("Remote HTTP 429"));
        srv2.await.unwrap();

        // 3. Stop signal during 429 Retry-After sleep returns Stopped cleanly
        let listener3 = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr3 = listener3.local_addr().unwrap();
        let srv3 = tokio::spawn(async move {
            let (mut sock, _) = listener3.accept().await.unwrap();
            let mut buf = [0u8; 512];
            let _ = sock.read(&mut buf).await;
            let _ = sock
                .write_all(
                    b"HTTP/1.1 429 Too Many Requests
Retry-After: 5
Content-Length: 0
Connection: close

",
                )
                .await;
        });
        let (tx3, mut rx3) = watch::channel(ControlSignal::Run);
        let stopper = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(40)).await;
            let _ = tx3.send(ControlSignal::Stop);
        });
        let stopped = execute_http_cycle(
            &pair,
            &gate,
            &mut rx3,
            0,
            0,
            &format!("http://{addr3}/"),
            None,
            6_000,
            1_000,
        )
        .await
        .unwrap();
        assert_eq!(stopped, CycleOutcome::Stopped);
        stopper.await.unwrap();
        srv3.await.unwrap();

        // 4. Retry-After exceeding remaining active_budget fails fast instead of exhausting budget
        let listener4 = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr4 = listener4.local_addr().unwrap();
        let srv4 = tokio::spawn(async move {
            let (mut sock, _) = listener4.accept().await.unwrap();
            let mut buf = [0u8; 512];
            let _ = sock.read(&mut buf).await;
            let _ = sock
                .write_all(
                    b"HTTP/1.1 429 Too Many Requests\r\nRetry-After: 60\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .await;
        });
        let (_tx4, mut rx4) = watch::channel(ControlSignal::Run);
        let ra_err = execute_http_cycle(
            &pair,
            &gate,
            &mut rx4,
            0,
            0,
            &format!("http://{addr4}/"),
            None,
            1_500,
            1_000,
        )
        .await
        .unwrap_err();
        assert!(ra_err.to_string().contains("Remote HTTP 429"));
        srv4.await.unwrap();
    }

    #[tokio::test]
    async fn test_stop_cancellation_safety_drop_and_retry_helpers() {
        // Temporary DNS failure is retryable; permanent DNS failure is not
        assert!(!is_permanent_error_text(
            "failed to lookup address information: Temporary failure in name resolution"
        ));
        assert!(!is_permanent_error_text("dns error: Try again"));
        assert!(is_permanent_error_text(
            "failed to lookup address information: Name or service not known"
        ));

        // parse_retry_after_ms returns unclamped seconds; retry_sleep_dur rejects > MAX_RETRY_AFTER_MS
        let mut hdrs = HeaderMap::new();
        hdrs.insert(
            reqwest::header::RETRY_AFTER,
            HeaderValue::from_static("120"),
        );
        assert_eq!(parse_retry_after_ms(&hdrs), Some(120_000));
        assert_eq!(
            retry_sleep_dur(
                Some(120_000),
                0,
                0,
                0,
                Duration::from_secs(180),
                Duration::from_millis(500)
            ),
            None
        );

        // wait_or_stop respects already-seen Pause/Stop before sleeping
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
        let (_tx_s, mut rx_s) = watch::channel(ControlSignal::Stop);
        let _ = *rx_s.borrow_and_update();
        assert!(!wait_or_stop(&mut rx_s, 1_000, &workers, 0).await);

        // Sending ControlSignal::Run while already in Run during wait_or_stop continues waiting
        let (tx_r, mut rx_r) = watch::channel(ControlSignal::Run);
        let run_sender = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(10)).await;
            let _ = tx_r.send(ControlSignal::Run);
            tx_r
        });
        assert!(wait_or_stop(&mut rx_r, 35, &workers, 0).await);
        let _keep_tx = run_sender.await.unwrap();

        // Cancelling stop() mid-drain must NOT wedge TabloomEngine
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let accepted = Arc::new(tokio::sync::Notify::new());
        let accepted_bg = Arc::clone(&accepted);
        let release = Arc::new(tokio::sync::Notify::new());
        let release_bg = Arc::clone(&release);
        let server = tokio::spawn(async move {
            let (_sock, _) = listener.accept().await.unwrap();
            accepted_bg.notify_one();
            release_bg.notified().await;
        });
        let engine = TabloomEngine::new(16);
        let mut prof = JobProfile {
            urls: vec![format!("http://{addr}/slow")],
            concurrency: 1,
            iterations: 0,
            ..Default::default()
        };
        prof.timing.timeout_ms = 5_000;
        prof.timing.interval_ms = 0;
        engine.start(prof.clone()).unwrap();
        accepted.notified().await;
        // Cancel stop() immediately before GRACEFUL_STOP_MS elapses so StopCleanupGuard::drop runs
        assert!(
            tokio::time::timeout(Duration::from_millis(5), engine.stop())
                .await
                .is_err()
        );
        assert!(!engine.is_running());
        // Engine must be immediately restartable (not wedged)
        engine.start(prof).unwrap();
        assert!(engine.is_running());
        // Dropping running TabloomEngine aborts tasks cleanly
        drop(engine);
        release.notify_one();
        server.await.unwrap();
    }
}
