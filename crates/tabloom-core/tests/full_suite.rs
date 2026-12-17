use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_tungstenite::accept_async;
use tokio_tungstenite::tungstenite::Message;

use tabloom_core::cdp::CdpClient;
use tabloom_core::{
    capabilities_for, detect_platform, evaluate_guardrails, validate_engine_for_platform,
    ActionStep, AppSettings, BrowserFlags, EngineMode, GuardrailConfig, JobProfile, Language,
    LogBuffer, LogLevel, ProxyPoolConfig, ProxyRotation, ProxySelector, ResourceBlockConfig,
    SystemMetrics, TabloomEngine, TabloomError, TargetPlatform, TelemetryCollector, ThemeId,
    ThrottleDecision, TimingConfig, WorkerStatus,
};

/// Spawn a lightweight local HTTP/1.1 server returning 200 OK for high-concurrency stress tests.
async fn spawn_mock_http_server() -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_clone = Arc::clone(&hits);

    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let h = Arc::clone(&hits_clone);
            tokio::spawn(async move {
                let mut buf = [0u8; 1024];
                let _ = stream.read(&mut buf).await;
                h.fetch_add(1, Ordering::Relaxed);
                let resp = b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nOK";
                let _ = stream.write_all(resp).await;
            });
        }
    });

    (format!("http://{addr}/test"), hits)
}

#[derive(Clone, Copy)]
enum MockCdpMode {
    Normal { assert_found: bool },
    ErrorOnNavigate,
    MissingContextId,
    MissingTargetId,
    MissingSessionId,
    CloseImmediately,
    InvalidJson,
}

/// Spawn an in-process mock Chrome DevTools Protocol WebSocket server.
async fn spawn_mock_cdp_server(mode: MockCdpMode) -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let contexts_created = Arc::new(AtomicUsize::new(0));
    let ctx_clone = Arc::clone(&contexts_created);

    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                break;
            };
            let counter = Arc::clone(&ctx_clone);
            tokio::spawn(async move {
                let Ok(mut ws) = accept_async(stream).await else {
                    return;
                };
                if matches!(mode, MockCdpMode::CloseImmediately) {
                    let _ = ws.close(None).await;
                    return;
                }
                while let Some(Ok(msg)) = ws.next().await {
                    let Message::Text(txt) = msg else {
                        continue;
                    };
                    if matches!(mode, MockCdpMode::InvalidJson) {
                        let _ = ws.send(Message::Text("not-json".into())).await;
                        return;
                    }
                    let Ok(req) = serde_json::from_str::<Value>(&txt) else {
                        continue;
                    };
                    let id = req["id"].as_u64().unwrap_or(0);
                    let method = req["method"].as_str().unwrap_or("");

                    // Send an unsolicited event first to verify client ignores non-matching frames
                    let _ = ws
                        .send(Message::Text(
                            json!({ "method": "Page.loadEventFired", "params": {} })
                                .to_string()
                                .into(),
                        ))
                        .await;

                    let reply = match method {
                        "Target.createBrowserContext" => {
                            let n = counter.fetch_add(1, Ordering::Relaxed);
                            if matches!(mode, MockCdpMode::MissingContextId) {
                                json!({ "id": id, "result": {} })
                            } else {
                                json!({ "id": id, "result": { "browserContextId": format!("ctx-{n}") } })
                            }
                        }
                        "Target.createTarget" => {
                            if matches!(mode, MockCdpMode::MissingTargetId) {
                                json!({ "id": id, "result": {} })
                            } else {
                                json!({ "id": id, "result": { "targetId": "tgt-1" } })
                            }
                        }
                        "Target.attachToTarget" => {
                            if matches!(mode, MockCdpMode::MissingSessionId) {
                                json!({ "id": id, "result": {} })
                            } else {
                                json!({ "id": id, "result": { "sessionId": "sess-1" } })
                            }
                        }
                        "Page.navigate" => {
                            if matches!(mode, MockCdpMode::ErrorOnNavigate) {
                                json!({ "id": id, "error": { "code": -32000, "message": "nav failed" } })
                            } else {
                                json!({ "id": id, "result": { "frameId": "f1" } })
                            }
                        }
                        "Runtime.evaluate" => {
                            let found = match mode {
                                MockCdpMode::Normal { assert_found } => assert_found,
                                _ => true,
                            };
                            json!({ "id": id, "result": { "result": { "value": found } } })
                        }
                        _ => json!({ "id": id, "result": {} }),
                    };
                    let _ = ws.send(Message::Text(reply.to_string().into())).await;
                }
            });
        }
    });

    (
        format!("ws://{addr}/devtools/browser/mock"),
        contexts_created,
    )
}

#[test]
fn test_config_defaults_and_legacy_mappings() {
    assert_eq!(EngineMode::default(), EngineMode::PooledCdp);
    assert_eq!(ThemeId::default(), ThemeId::DarkNavy);
    assert_eq!(Language::default(), Language::En);
    assert_eq!(ProxyRotation::default(), ProxyRotation::RoundRobin);

    for (idx, expected) in [
        (0, ThemeId::DarkNavy),
        (1, ThemeId::LightBlue),
        (2, ThemeId::DarkGreen),
        (3, ThemeId::LightGreen),
        (4, ThemeId::SoftPink),
        (5, ThemeId::SoftLavender),
        (99, ThemeId::DarkNavy),
    ] {
        assert_eq!(ThemeId::from_legacy_index(idx), expected);
    }

    for (idx, expected) in [
        (0, Language::En),
        (1, Language::Ja),
        (2, Language::Ko),
        (3, Language::Zh),
        (4, Language::Fil),
        (-1, Language::En),
    ] {
        assert_eq!(Language::from_legacy_index(idx), expected);
    }
}

#[test]
fn test_resource_blocking_and_browser_flags() {
    let rb = ResourceBlockConfig {
        block_images: true,
        block_media: true,
        block_fonts: true,
        block_stylesheets: true,
        block_trackers: true,
        custom_patterns: vec!["  *.ads.example/*  ".to_string(), "   ".to_string()],
    };
    let patterns = rb.to_cdp_patterns();
    assert!(patterns.contains(&"*.png".to_string()));
    assert!(patterns.contains(&"*.mp4".to_string()));
    assert!(patterns.contains(&"*.woff2".to_string()));
    assert!(patterns.contains(&"*.css".to_string()));
    assert!(patterns.contains(&"*google-analytics.com*".to_string()));
    assert!(patterns.contains(&"*.ads.example/*".to_string()));

    let flags = BrowserFlags {
        headless: true,
        disable_gpu: true,
        incognito: true,
        disable_extensions: true,
        start_maximized: true,
        disable_notifications: true,
        disable_web_security: true,
        no_sandbox: true,
        disable_dev_shm: true,
        extra_args: vec![" --window-size=1280,720 ".to_string(), "".to_string()],
    };
    let cli = flags.to_cli_args();
    assert_eq!(cli.len(), 10);
    assert!(cli.contains(&"--headless=new".to_string()));
    assert!(cli.contains(&"--window-size=1280,720".to_string()));
}

#[test]
fn test_timing_jitter_and_profile_validation() {
    let t0 = TimingConfig {
        interval_ms: 500,
        jitter_ms: 0,
        timeout_ms: 5000,
    };
    assert_eq!(t0.effective_delay_ms(1, 2), 500);

    let tj = TimingConfig {
        interval_ms: 1000,
        jitter_ms: 250,
        timeout_ms: 5000,
    };
    for wid in 0..20 {
        let d = tj.effective_delay_ms(wid, 3);
        assert!((750..=1250).contains(&d));
    }

    let mut p = JobProfile {
        urls: vec!["https://a.com".into(), "https://b.com".into()],
        ..Default::default()
    };
    assert_eq!(p.url_for(0, 0), "https://a.com");
    assert_eq!(p.url_for(0, 1), "https://b.com");
    assert_eq!(p.user_agent_for(0), None);
    p.user_agents = vec!["   ".into(), "TabloomBot/2.0".into()];
    assert_eq!(p.user_agent_for(0), None);
    assert_eq!(p.user_agent_for(1), Some("TabloomBot/2.0"));
    assert!(p.validate().is_ok());

    // Error paths
    p.urls.clear();
    assert!(matches!(p.validate(), Err(TabloomError::InvalidConfig(_))));

    p.urls = vec!["not a url".into()];
    assert!(matches!(p.validate(), Err(TabloomError::InvalidUrl(_, _))));

    p.urls = vec!["ftp://example.com".into()];
    assert!(matches!(p.validate(), Err(TabloomError::InvalidUrl(_, _))));

    p.urls = vec!["https://example.com".into()];
    p.concurrency = 0;
    assert!(matches!(p.validate(), Err(TabloomError::InvalidConfig(_))));
    p.concurrency = 10_001;
    assert!(matches!(p.validate(), Err(TabloomError::InvalidConfig(_))));
    p.concurrency = 5;

    p.timing.timeout_ms = 0;
    assert!(matches!(p.validate(), Err(TabloomError::InvalidConfig(_))));
    p.timing.timeout_ms = 5000;

    p.engine_mode = EngineMode::PooledCdp;
    p.cdp_endpoint = Some("bad ws".into());
    assert!(matches!(p.validate(), Err(TabloomError::InvalidUrl(_, _))));
    p.cdp_endpoint = Some("http://127.0.0.1:9222".into());
    assert!(matches!(p.validate(), Err(TabloomError::InvalidUrl(_, _))));
    p.cdp_endpoint = Some("ws://127.0.0.1:9222".into());
    assert!(p.validate().is_ok());
}

#[test]
fn test_settings_json_roundtrip_and_v1_migration() {
    let settings = AppSettings::default();
    let json = settings.to_json().unwrap();
    let restored = AppSettings::from_json(&json).unwrap();
    assert_eq!(settings, restored);

    assert!(matches!(
        AppSettings::from_json("{invalid"),
        Err(TabloomError::Serialization(_))
    ));

    let empty_profiles = json!({
        "theme": "dark_navy",
        "language": "en",
        "font_size": 12,
        "autostart": false,
        "lock_window_size": false,
        "guardrails": { "auto_throttle": true, "max_ram_percent": 80.0, "max_cpu_percent": 90.0 },
        "active_profile_id": "x",
        "profiles": []
    });
    assert!(matches!(
        AppSettings::from_json(&empty_profiles.to_string()),
        Err(TabloomError::InvalidConfig(_))
    ));

    // Legacy v1 migration with values
    let v1_json = json!({
        "url": "https://voxdroid.dev",
        "iterations": "50",
        "interval": 2,
        "instances": 10,
        "theme": 4,
        "language": 4,
        "font_size": 14,
        "headless": "true",
        "disable_gpu": true,
        "incognito": true,
        "user_agent": "CustomUA/1.0",
        "use_proxy": true,
        "proxy_address": "127.0.0.1:8080",
        "autostart": true,
        "lock_window_size": false
    });
    let migrated = AppSettings::from_legacy_v1_json(&v1_json.to_string()).unwrap();
    assert_eq!(migrated.theme, ThemeId::SoftPink);
    assert_eq!(migrated.language, Language::Fil);
    assert_eq!(migrated.font_size, 14);
    assert_eq!(migrated.profiles[0].concurrency, 10);
    assert_eq!(migrated.profiles[0].timing.interval_ms, 2000);
    assert!(migrated.profiles[0].proxy_pool.enabled);
    assert_eq!(migrated.profiles[0].user_agents, vec!["CustomUA/1.0"]);

    // Legacy v1 empty UA & proxy
    let v1_min = json!({ "url": "https://example.com" });
    let migrated_min = AppSettings::from_legacy_v1_json(&v1_min.to_string()).unwrap();
    assert!(!migrated_min.profiles[0].proxy_pool.enabled);
    assert!(migrated_min.profiles[0].user_agents.is_empty());

    // Legacy errors
    assert!(matches!(
        AppSettings::from_legacy_v1_json("not-json"),
        Err(TabloomError::Serialization(_))
    ));
    assert!(matches!(
        AppSettings::from_legacy_v1_json("[1,2,3]"),
        Err(TabloomError::InvalidConfig(_))
    ));
}

#[test]
fn test_platform_capabilities_all_targets() {
    let detected = detect_platform();
    assert!(!detected.as_str().is_empty());

    for plat in [
        TargetPlatform::Windows,
        TargetPlatform::MacOs,
        TargetPlatform::Linux,
        TargetPlatform::Android,
    ] {
        let caps = capabilities_for(plat);
        assert_eq!(caps.platform, plat);
        assert!(caps.supports_http_turbo);
        assert!(!caps.platform_highlights.is_empty());
        assert!(validate_engine_for_platform(plat, EngineMode::HttpTurbo, false).is_ok());
    }

    assert!(
        validate_engine_for_platform(TargetPlatform::Linux, EngineMode::PooledCdp, false).is_ok()
    );
    assert!(validate_engine_for_platform(
        TargetPlatform::Windows,
        EngineMode::DedicatedWindow,
        false
    )
    .is_ok());
    assert!(
        validate_engine_for_platform(TargetPlatform::Android, EngineMode::PooledCdp, true).is_ok()
    );
    assert!(validate_engine_for_platform(
        TargetPlatform::Android,
        EngineMode::DedicatedWindow,
        true
    )
    .is_ok());
    assert!(matches!(
        validate_engine_for_platform(TargetPlatform::Android, EngineMode::PooledCdp, false),
        Err(TabloomError::UnsupportedPlatformFeature { .. })
    ));
    assert!(matches!(
        validate_engine_for_platform(TargetPlatform::Android, EngineMode::DedicatedWindow, false),
        Err(TabloomError::UnsupportedPlatformFeature { .. })
    ));
}

#[test]
fn test_proxy_selector_modes_and_errors() {
    let disabled = ProxyPoolConfig::default();
    assert!(ProxySelector::from_config(&disabled).unwrap().is_none());

    let cfg = ProxyPoolConfig {
        enabled: true,
        rotation: ProxyRotation::RoundRobin,
        proxies: vec![
            "127.0.0.1:8080".into(),
            "socks5://127.0.0.1:1080".into(),
            "   ".into(),
        ],
    };
    let sel = ProxySelector::from_config(&cfg).unwrap().unwrap();
    assert_eq!(sel.len(), 2);
    assert!(!sel.is_empty());
    assert_eq!(sel.select(0, 0), "http://127.0.0.1:8080");
    assert_eq!(sel.select(0, 1), "socks5://127.0.0.1:1080");

    let sticky = ProxySelector::from_config(&ProxyPoolConfig {
        enabled: true,
        rotation: ProxyRotation::StickyPerWorker,
        proxies: vec!["http://p1:80".into(), "https://p2:443".into()],
    })
    .unwrap()
    .unwrap();
    assert_eq!(sticky.select(1, 0), "https://p2:443");
    assert_eq!(sticky.select(1, 5), "https://p2:443");

    let random = ProxySelector::from_config(&ProxyPoolConfig {
        enabled: true,
        rotation: ProxyRotation::Random,
        proxies: vec!["http://p1:80".into(), "socks5h://p2:1080".into()],
    })
    .unwrap()
    .unwrap();
    let chosen = random.select(3, 7);
    assert!(chosen == "http://p1:80" || chosen == "socks5h://p2:1080");

    // Error cases
    assert!(matches!(
        ProxySelector::from_config(&ProxyPoolConfig {
            enabled: true,
            rotation: ProxyRotation::RoundRobin,
            proxies: vec!["   ".into()],
        }),
        Err(TabloomError::InvalidConfig(_))
    ));
    assert!(matches!(
        ProxySelector::from_config(&ProxyPoolConfig {
            enabled: true,
            rotation: ProxyRotation::RoundRobin,
            proxies: vec!["ftp://bad:21".into()],
        }),
        Err(TabloomError::InvalidProxy(_, _))
    ));
    assert!(matches!(
        ProxySelector::from_config(&ProxyPoolConfig {
            enabled: true,
            rotation: ProxyRotation::RoundRobin,
            proxies: vec!["http://:bad".into()],
        }),
        Err(TabloomError::InvalidProxy(_, _))
    ));
    assert!(matches!(
        ProxySelector::from_config(&ProxyPoolConfig {
            enabled: true,
            rotation: ProxyRotation::RoundRobin,
            proxies: vec!["socks5:///nohost".into()],
        }),
        Err(TabloomError::InvalidProxy(_, _))
    ));
}

#[test]
fn test_logger_ring_buffer_and_filtering() {
    let buf = LogBuffer::new(3);
    assert!(buf.is_empty());
    buf.push(LogLevel::Debug, None, "boot");
    buf.push(LogLevel::Info, Some(1), "Worker 1 started");
    buf.push(LogLevel::Warn, Some(2), "Slow response");
    buf.push(LogLevel::Error, Some(1), "Timeout occurred");
    assert_eq!(buf.len(), 3); // evicted "boot"

    let errs = buf.query(Some(LogLevel::Error), None, None);
    assert_eq!(errs.len(), 1);
    assert_eq!(buf.query(None, Some(1), None).len(), 2);
    assert_eq!(buf.query(None, None, Some("slow")).len(), 1);

    let exported = buf.export_text();
    assert!(exported.contains("[W1] Worker 1 started"));
    assert!(exported.contains("[W2] Slow response"));

    buf.clear();
    assert!(buf.is_empty());
}

#[test]
fn test_telemetry_and_guardrails() {
    let mut collector = TelemetryCollector::default();
    let sample = collector.sample();
    assert!(sample.ram_percent >= 0.0);
    assert!(sample.disk_percent >= 0.0);

    let g_off = GuardrailConfig {
        auto_throttle: false,
        max_ram_percent: 10.0,
        max_cpu_percent: 10.0,
    };
    let high_ram = SystemMetrics {
        cpu_percent: 40.0,
        ram_used_mb: 9000,
        ram_total_mb: 10000,
        ram_percent: 90.0,
        disk_used_gb: 50.0,
        disk_total_gb: 100.0,
        disk_percent: 50.0,
    };
    assert_eq!(
        evaluate_guardrails(&high_ram, &g_off),
        ThrottleDecision::Allow
    );

    let g_on = GuardrailConfig::default();
    assert_eq!(
        evaluate_guardrails(&high_ram, &g_on),
        ThrottleDecision::ThrottleRam
    );

    let high_cpu = SystemMetrics {
        ram_percent: 40.0,
        cpu_percent: 95.0,
        ..high_ram
    };
    assert_eq!(
        evaluate_guardrails(&high_cpu, &g_on),
        ThrottleDecision::ThrottleCpu
    );

    let normal = SystemMetrics {
        ram_percent: 40.0,
        cpu_percent: 30.0,
        ..high_ram
    };
    assert_eq!(evaluate_guardrails(&normal, &g_on), ThrottleDecision::Allow);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn test_150_concurrent_http_turbo_workers_stress() {
    let (url, hits) = spawn_mock_http_server().await;
    let engine = TabloomEngine::new(500);

    let profile = JobProfile {
        urls: vec![url],
        iterations: 2,
        concurrency: 150,
        engine_mode: EngineMode::HttpTurbo,
        timing: TimingConfig {
            interval_ms: 0,
            jitter_ms: 0,
            timeout_ms: 5_000,
        },
        user_agents: vec!["TabloomStress/2.0".into()],
        ..JobProfile::default()
    };

    engine.start(profile).unwrap();
    engine.wait_for_completion().await;

    let snap = engine.snapshot();
    assert!(!snap.running);
    assert_eq!(snap.total_workers, 150);
    assert_eq!(snap.completed_cycles, 300);
    assert_eq!(snap.total_errors, 0);
    assert_eq!(hits.load(Ordering::Relaxed), 300);
    assert!(snap
        .workers
        .iter()
        .all(|w| w.status == WorkerStatus::Completed));
    assert!(snap.workers.iter().all(|w| w.last_status_code == Some(200)));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn test_100_concurrent_pooled_cdp_workers_and_recipes() {
    let (ws_url, ctx_count) =
        spawn_mock_cdp_server(MockCdpMode::Normal { assert_found: true }).await;
    let engine = TabloomEngine::new(500);

    let profile = JobProfile {
        urls: vec!["https://example.com".into()],
        iterations: 1,
        concurrency: 100,
        engine_mode: EngineMode::PooledCdp,
        cdp_endpoint: Some(ws_url),
        timing: TimingConfig {
            interval_ms: 0,
            jitter_ms: 0,
            timeout_ms: 5_000,
        },
        user_agents: vec!["TabloomCDP/2.0".into()],
        proxy_pool: ProxyPoolConfig {
            enabled: true,
            rotation: ProxyRotation::RoundRobin,
            proxies: vec!["http://127.0.0.1:8080".into()],
        },
        recipe: vec![
            ActionStep::WaitMs { ms: 1 },
            ActionStep::ScrollY { pixels: 200 },
            ActionStep::ClickSelector {
                selector: "#go".into(),
            },
            ActionStep::AssertText {
                text: "Hello".into(),
            },
        ],
        ..JobProfile::default()
    };

    engine.start(profile).unwrap();
    engine.wait_for_completion().await;

    let snap = engine.snapshot();
    assert_eq!(snap.total_workers, 100);
    assert_eq!(snap.completed_cycles, 100);
    assert_eq!(snap.total_errors, 0);
    assert_eq!(ctx_count.load(Ordering::Relaxed), 100);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn test_break_tests_pause_resume_emergency_stop_and_errors() {
    let (url, _) = spawn_mock_http_server().await;
    let engine = TabloomEngine::new(100);

    // Operations before start fail cleanly
    assert_eq!(engine.pause(), Err(TabloomError::NotRunning));
    assert_eq!(engine.resume(), Err(TabloomError::NotRunning));
    assert_eq!(engine.stop().await, Err(TabloomError::NotRunning));

    // Missing CDP endpoint error
    let bad_cdp = JobProfile {
        engine_mode: EngineMode::PooledCdp,
        cdp_endpoint: None,
        ..Default::default()
    };
    assert!(matches!(
        engine.start(bad_cdp),
        Err(TabloomError::InvalidConfig(_))
    ));

    // Launch 120 infinite workers, double-start fails, pause, resume, then emergency stop
    let infinite = JobProfile {
        urls: vec![url],
        iterations: 0,
        concurrency: 120,
        engine_mode: EngineMode::HttpTurbo,
        timing: TimingConfig {
            interval_ms: 80,
            jitter_ms: 0,
            timeout_ms: 5_000,
        },
        ..JobProfile::default()
    };
    engine.start(infinite.clone()).unwrap();
    assert!(engine.is_running());
    assert_eq!(engine.start(infinite), Err(TabloomError::AlreadyRunning));

    tokio::time::sleep(Duration::from_millis(40)).await;
    engine.pause().unwrap();
    assert!(engine.snapshot().paused);
    tokio::time::sleep(Duration::from_millis(120)).await;
    engine.resume().unwrap();
    assert!(!engine.snapshot().paused);

    engine.stop().await.unwrap();
    assert!(!engine.is_running());
    assert!(engine.logs().len() >= 3);

    // Network error path (unreachable port) + HTTP proxy error path
    let fail_prof = JobProfile {
        urls: vec!["http://127.0.0.1:1/unreachable".into()],
        iterations: 1,
        concurrency: 2,
        engine_mode: EngineMode::HttpTurbo,
        proxy_pool: ProxyPoolConfig {
            enabled: true,
            rotation: ProxyRotation::StickyPerWorker,
            proxies: vec!["http://127.0.0.1:1".into()],
        },
        timing: TimingConfig {
            interval_ms: 0,
            jitter_ms: 0,
            timeout_ms: 500,
        },
        ..JobProfile::default()
    };
    engine.start(fail_prof).unwrap();
    engine.wait_for_completion().await;
    let snap = engine.snapshot();
    assert_eq!(snap.total_errors, 2);
}

#[tokio::test]
async fn test_cdp_error_branches_exhaustively() {
    let rb = ResourceBlockConfig {
        block_images: false,
        block_media: false,
        block_fonts: false,
        block_stylesheets: false,
        block_trackers: false,
        custom_patterns: vec![],
    };

    // Unreachable WS
    let c_dead = CdpClient::new("ws://127.0.0.1:1/bad", 300);
    assert!(c_dead
        .run_isolated_tab_cycle("https://example.com", None, None, &rb, &[])
        .await
        .is_err());

    // Assertion failed
    let (ws_assert, _) = spawn_mock_cdp_server(MockCdpMode::Normal {
        assert_found: false,
    })
    .await;
    let err = CdpClient::new(ws_assert, 1000)
        .run_isolated_tab_cycle(
            "https://example.com",
            None,
            None,
            &rb,
            &[ActionStep::AssertText {
                text: "Missing".into(),
            }],
        )
        .await
        .unwrap_err();
    assert!(matches!(err, TabloomError::Cdp(_)));

    // All protocol failure modes
    for mode in [
        MockCdpMode::ErrorOnNavigate,
        MockCdpMode::MissingContextId,
        MockCdpMode::MissingTargetId,
        MockCdpMode::MissingSessionId,
        MockCdpMode::CloseImmediately,
        MockCdpMode::InvalidJson,
    ] {
        let (ws, _) = spawn_mock_cdp_server(mode).await;
        let res = CdpClient::new(ws, 1000)
            .run_isolated_tab_cycle("https://example.com", None, None, &rb, &[])
            .await;
        assert!(res.is_err());
    }
}

#[test]
fn test_all_platform_names_and_empty_flags_and_sys_log() {
    assert_eq!(TargetPlatform::Windows.as_str(), "windows");
    assert_eq!(TargetPlatform::MacOs.as_str(), "macos");
    assert_eq!(TargetPlatform::Linux.as_str(), "linux");
    assert_eq!(TargetPlatform::Android.as_str(), "android");

    let empty_flags = BrowserFlags {
        headless: false,
        disable_gpu: false,
        incognito: false,
        disable_extensions: false,
        start_maximized: false,
        disable_notifications: false,
        disable_web_security: false,
        no_sandbox: false,
        disable_dev_shm: false,
        extra_args: vec![],
    };
    assert!(empty_flags.to_cli_args().is_empty());

    let buf = LogBuffer::new(2);
    buf.push(LogLevel::Info, None, "system ready");
    assert!(buf.export_text().contains("[SYS] system ready"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_stop_while_paused_and_stop_during_delay() {
    let (url, _) = spawn_mock_http_server().await;
    let engine = TabloomEngine::new(50);

    let prof = JobProfile {
        urls: vec![url.clone()],
        iterations: 0,
        concurrency: 4,
        engine_mode: EngineMode::HttpTurbo,
        timing: TimingConfig {
            interval_ms: 5_000,
            jitter_ms: 0,
            timeout_ms: 4_000,
        },
        ..JobProfile::default()
    };
    async fn wait_until<F: Fn() -> bool>(cond: F) {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
        while !cond() {
            assert!(
                tokio::time::Instant::now() < deadline,
                "wait_until timed out"
            );
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    engine.start(prof.clone()).unwrap();
    wait_until(|| engine.snapshot().completed_cycles >= 1).await;
    engine.pause().unwrap();
    wait_until(|| {
        engine
            .snapshot()
            .workers
            .iter()
            .any(|w| w.status == WorkerStatus::Paused)
    })
    .await;
    engine.stop().await.unwrap();
    assert!(!engine.is_running());

    // Stop directly while workers are sleeping in wait_or_stop (no prior pause)
    engine.start(prof).unwrap();
    wait_until(|| engine.snapshot().completed_cycles >= 1).await;
    engine.stop().await.unwrap();
    assert!(!engine.is_running());

    // Zero-delay worker: pause -> resume -> stop exercises check_control_signal Run, Pause->Run, and Stop
    let fast_prof = JobProfile {
        urls: vec![url],
        iterations: 0,
        concurrency: 8,
        engine_mode: EngineMode::HttpTurbo,
        timing: TimingConfig {
            interval_ms: 0,
            jitter_ms: 0,
            timeout_ms: 4_000,
        },
        ..JobProfile::default()
    };
    engine.start(fast_prof.clone()).unwrap();
    wait_until(|| engine.snapshot().completed_cycles >= 1).await;
    engine.pause().unwrap();
    wait_until(|| {
        engine
            .snapshot()
            .workers
            .iter()
            .any(|w| w.status == WorkerStatus::Paused)
    })
    .await;
    engine.resume().unwrap();
    let before_resume = engine.snapshot().completed_cycles;
    wait_until(|| engine.snapshot().completed_cycles > before_resume).await;
    engine.stop().await.unwrap();
    assert!(!engine.is_running());

    // Immediate stop right after start hits ControlSignal::Stop on initial loop check
    engine.start(fast_prof).unwrap();
    engine.stop().await.unwrap();
    assert!(!engine.is_running());
}

#[tokio::test]
async fn test_cdp_handshake_timeout_and_response_timeout() {
    let rb = ResourceBlockConfig {
        block_images: false,
        block_media: false,
        block_fonts: false,
        block_stylesheets: false,
        block_trackers: false,
        custom_patterns: vec![],
    };

    // 1. Handshake timeout: TCP server accepts socket and stalls without HTTP/WS upgrade
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let stall_handshake = tokio::spawn(async move {
        if let Ok((_sock, _)) = listener.accept().await {
            tokio::time::sleep(Duration::from_millis(400)).await;
        }
    });
    let err = CdpClient::new(format!("ws://{addr}/devtools/browser"), 100)
        .run_isolated_tab_cycle("https://example.com", None, None, &rb, &[])
        .await
        .unwrap_err();
    assert!(
        err.to_string().contains("connection timed out"),
        "unexpected err: {err}"
    );
    let _ = stall_handshake.await;

    // 2. Response timeout: WS server completes handshake, reads request, then stalls without replying
    let listener2 = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr2 = listener2.local_addr().unwrap();
    let stall_resp = tokio::spawn(async move {
        if let Ok((stream, _)) = listener2.accept().await {
            if let Ok(mut ws) = tokio_tungstenite::accept_async(stream).await {
                let _ = ws.next().await;
                tokio::time::sleep(Duration::from_millis(400)).await;
            }
        }
    });
    let err2 = CdpClient::new(format!("ws://{addr2}/devtools/browser"), 100)
        .run_isolated_tab_cycle("https://example.com", None, None, &rb, &[])
        .await
        .unwrap_err();
    assert!(
        err2.to_string().contains("timeout waiting for"),
        "unexpected err2: {err2}"
    );
    let _ = stall_resp.await;
}

#[tokio::test]
async fn test_cdp_clean_socket_close_and_engine_bad_proxy_and_mid_request_stop() {
    // 1. Clean WebSocket close frame from server -> triggers `socket closed during ...`
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
        let _ = ws.next().await;
        let _ = ws.close(None).await;
    });
    let err = CdpClient::new(format!("ws://{addr}"), 1_000)
        .run_isolated_tab_cycle(
            "https://example.com",
            None,
            None,
            &ResourceBlockConfig::default(),
            &[],
        )
        .await
        .unwrap_err();
    assert!(err.to_string().contains("socket closed during"));
    server.await.unwrap();

    // 2. Engine start with invalid proxy pool fails fast
    let engine = TabloomEngine::new(32);
    let bad_prof = JobProfile {
        proxy_pool: ProxyPoolConfig {
            enabled: true,
            proxies: vec!["ftp://invalid.proxy:8080".into()],
            ..Default::default()
        },
        ..Default::default()
    };
    assert!(engine.start(bad_prof).is_err());

    // 3. Engine stop while worker is mid-request aborts Running worker cleanly
    let listener2 = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr2 = listener2.local_addr().unwrap();
    let (done_tx, done_rx) = tokio::sync::oneshot::channel::<()>();
    let stall = tokio::spawn(async move {
        let (_s, _) = listener2.accept().await.unwrap();
        let _ = done_rx.await;
    });
    let stall_prof = JobProfile {
        urls: vec![format!("http://{addr2}/")],
        concurrency: 1,
        iterations: 0,
        engine_mode: EngineMode::HttpTurbo,
        timing: TimingConfig {
            interval_ms: 0,
            jitter_ms: 0,
            timeout_ms: 5_000,
        },
        ..Default::default()
    };
    engine.start(stall_prof).unwrap();
    tokio::time::sleep(Duration::from_millis(30)).await;
    engine.stop().await.unwrap();
    assert_eq!(engine.snapshot().workers[0].status, WorkerStatus::Stopped);
    let _ = done_tx.send(());
    stall.await.unwrap();

    // 4. On current_thread runtime, start() followed immediately by stop().await guarantees
    //    workers observe ControlSignal::Stop on their very first check_control_signal call.
    let immediate_prof = JobProfile {
        urls: vec!["http://127.0.0.1:1/".into()],
        concurrency: 2,
        iterations: 0,
        engine_mode: EngineMode::HttpTurbo,
        ..Default::default()
    };
    engine.start(immediate_prof).unwrap();
    engine.stop().await.unwrap();
    assert_eq!(engine.snapshot().workers[0].status, WorkerStatus::Stopped);
}

#[tokio::test]
async fn test_500_concurrent_http_turbo_workers_stress() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                let mut buf = [0u8; 1024];
                while matches!(sock.read(&mut buf).await, Ok(n) if n > 0) {
                    if sock
                        .write_all(
                            b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: keep-alive\r\n\r\nok",
                        )
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
            });
        }
    });

    let engine = TabloomEngine::new(512);
    let prof = JobProfile {
        urls: vec![format!("http://{addr}/")],
        concurrency: 520,
        iterations: 2,
        engine_mode: EngineMode::HttpTurbo,
        timing: TimingConfig {
            interval_ms: 0,
            jitter_ms: 0,
            timeout_ms: 5_000,
        },
        ..Default::default()
    };
    engine.start(prof).unwrap();
    engine.wait_for_completion().await;
    let snap = engine.snapshot();
    assert_eq!(snap.total_workers, 520);
    assert_eq!(snap.completed_cycles, 1_040);
    assert_eq!(snap.total_errors, 0);
    srv.abort();
}

#[tokio::test]
async fn test_start_bad_proxy_and_stagger_stop() {
    let engine = TabloomEngine::new(32);
    let bad_prof = JobProfile {
        proxy_pool: ProxyPoolConfig {
            enabled: true,
            proxies: vec!["ftp://invalid.proxy:8080".into()],
            ..Default::default()
        },
        ..Default::default()
    };
    assert!(engine.start(bad_prof).is_err());

    // Stalled TCP server with 40 workers (>32) exercises both launch stagger stop and mid-request stop
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (done_tx, done_rx) = tokio::sync::oneshot::channel::<()>();
    let stall = tokio::spawn(async move {
        let (_s, _) = listener.accept().await.unwrap();
        let _ = done_rx.await;
    });

    let stall_prof = JobProfile {
        urls: vec![format!("http://{addr}/")],
        concurrency: 40,
        iterations: 0,
        engine_mode: EngineMode::HttpTurbo,
        timing: TimingConfig {
            interval_ms: 0,
            jitter_ms: 0,
            timeout_ms: 5_000,
        },
        ..Default::default()
    };
    engine.start(stall_prof).unwrap();
    tokio::time::sleep(Duration::from_millis(10)).await;
    engine.stop().await.unwrap();
    assert_eq!(engine.snapshot().workers[0].status, WorkerStatus::Stopped);
    let _ = done_tx.send(());
    stall.await.unwrap();
}

#[tokio::test]
async fn test_validation_redaction_and_logger_debug_coverage() {
    use tabloom_core::config::MAX_SETTINGS_JSON_BYTES;
    use tabloom_core::proxy::redact_url_credentials;
    use tabloom_core::GuardrailConfig;

    // redact_url_credentials across valid URL, malformed scheme://creds@rest, and bare creds@rest
    assert_eq!(
        redact_url_credentials("http://alice:secret@127.0.0.1:8080/path"),
        "http://***@127.0.0.1:8080/path"
    );
    assert_eq!(
        redact_url_credentials("http://alice:secret@[::1"),
        "http://***@[::1"
    );
    assert_eq!(redact_url_credentials("//alice:secret@bad"), "***@bad");

    // Proxy port 0 rejected
    let port_zero_proxy = ProxyPoolConfig {
        enabled: true,
        rotation: ProxyRotation::RoundRobin,
        proxies: vec!["http://127.0.0.1:0".into()],
    };
    assert!(ProxySelector::from_config(&port_zero_proxy).is_err());

    // LogLevel::Debug in export_text
    let logger = LogBuffer::new(10);
    logger.push(LogLevel::Debug, Some(0), "debug trace");
    assert!(logger.export_text().contains("[DEBUG][W0] debug trace"));

    // GuardrailConfig::validate
    let bad_ram = GuardrailConfig {
        auto_throttle: true,
        max_ram_percent: 0.0,
        max_cpu_percent: 50.0,
    };
    assert!(bad_ram.validate().is_err());
    let bad_cpu = GuardrailConfig {
        auto_throttle: true,
        max_ram_percent: 50.0,
        max_cpu_percent: 120.0,
    };
    assert!(bad_cpu.validate().is_err());

    // JobProfile::validate edge cases
    let mut p = JobProfile {
        urls: vec!["https://example.com/\x01".into()],
        ..Default::default()
    };
    assert!(p.validate().is_err());

    p.urls = vec!["http://".into()];
    assert!(p.validate().is_err());

    p.urls = vec!["http://example.com:0".into()];
    assert!(p.validate().is_err());

    p = JobProfile::default();
    p.timing.interval_ms = 400_000;
    assert!(p.validate().is_err());

    p = JobProfile::default();
    p.user_agents = vec!["Bad\nUA".into()];
    assert!(p.validate().is_err());

    p = JobProfile::default();
    p.engine_mode = EngineMode::PooledCdp;
    p.cdp_endpoint = Some("ws://".into());
    assert!(p.validate().is_err());

    p.cdp_endpoint = Some("ws://127.0.0.1:0/devtools".into());
    assert!(p.validate().is_err());

    // AppSettings::validate & size limits
    let mut s = AppSettings {
        font_size: 8,
        ..Default::default()
    };
    assert!(s.validate().is_err());

    s = AppSettings::default();
    s.active_profile_id = "missing-id".into();
    assert!(s.validate().is_err());

    let huge = " ".repeat(MAX_SETTINGS_JSON_BYTES + 1);
    assert!(AppSettings::from_json(&huge).is_err());
    assert!(AppSettings::from_legacy_v1_json(&huge).is_err());
}

#[tokio::test]
async fn test_dedicated_window_mode_and_finished_lifecycle_and_cdp_close() {
    use futures_util::{SinkExt, StreamExt};
    use tokio::net::TcpListener;
    use tokio_tungstenite::tungstenite::Message;

    // 1. CDP server that immediately sends Close frame after receiving first command
    let close_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let close_addr = close_listener.local_addr().unwrap();
    let close_srv = tokio::spawn(async move {
        let (stream, _) = close_listener.accept().await.unwrap();
        let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
        if let Some(Ok(_)) = ws.next().await {
            let _ = ws.send(Message::Close(None)).await;
        }
    });
    let client = CdpClient::new(format!("ws://{close_addr}/"), 2_000);
    let err = client
        .run_isolated_tab_cycle(
            "https://example.com",
            None,
            None,
            &ResourceBlockConfig::default(),
            &[],
        )
        .await
        .unwrap_err();
    assert!(err.to_string().contains("closed"));
    close_srv.await.unwrap();

    // 2. Mock CDP server handling Target.createBrowserContext -> DedicatedWindow engine run
    let cdp_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let cdp_addr = cdp_listener.local_addr().unwrap();
    let cdp_srv = tokio::spawn(async move {
        let (stream, _) = cdp_listener.accept().await.unwrap();
        let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
        while let Some(Ok(msg)) = ws.next().await {
            if let Message::Text(txt) = msg {
                let v: serde_json::Value = serde_json::from_str(&txt).unwrap();
                let id = v["id"].as_u64().unwrap();
                let method = v["method"].as_str().unwrap();
                let res = match method {
                    "Target.createBrowserContext" => {
                        serde_json::json!({ "id": id, "result": { "browserContextId": "ctx-1" } })
                    }
                    "Target.createTarget" => {
                        serde_json::json!({ "id": id, "result": { "targetId": "tgt-1" } })
                    }
                    "Target.attachToTarget" => {
                        serde_json::json!({ "id": id, "result": { "sessionId": "ses-1" } })
                    }
                    _ => serde_json::json!({ "id": id, "result": {} }),
                };
                let _ = ws.send(Message::Text(res.to_string().into())).await;
                if method == "Target.disposeBrowserContext" {
                    break;
                }
            }
        }
    });

    let engine = TabloomEngine::new(50);
    let prof = JobProfile {
        urls: vec!["https://example.com".into()],
        concurrency: 1,
        iterations: 1,
        engine_mode: EngineMode::DedicatedWindow,
        cdp_endpoint: Some(format!("ws://{cdp_addr}/")),
        timing: TimingConfig {
            interval_ms: 0,
            jitter_ms: 0,
            timeout_ms: 4_000,
        },
        ..Default::default()
    };
    engine.start(prof).unwrap();
    engine.wait_for_completion().await;
    // Second wait_for_completion when already finished
    engine.wait_for_completion().await;

    // Lifecycle calls after workers naturally finished return NotRunning
    assert!(matches!(engine.pause(), Err(TabloomError::NotRunning)));
    assert!(matches!(engine.resume(), Err(TabloomError::NotRunning)));
    assert!(matches!(engine.stop().await, Err(TabloomError::NotRunning)));
    cdp_srv.await.unwrap();
}

#[tokio::test]
async fn test_post_finish_controls_without_wait_and_cdp_ping_and_drop() {
    use futures_util::{SinkExt, StreamExt};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    use tokio_tungstenite::tungstenite::Message;

    // 1. CDP server sends Ping before response, covering non-Text/Close WS frames
    let ping_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let ping_addr = ping_listener.local_addr().unwrap();
    let ping_srv = tokio::spawn(async move {
        let (stream, _) = ping_listener.accept().await.unwrap();
        let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
        while let Some(Ok(msg)) = ws.next().await {
            if let Message::Text(txt) = msg {
                let v: serde_json::Value = serde_json::from_str(&txt).unwrap();
                let id = v["id"].as_u64().unwrap();
                let method = v["method"].as_str().unwrap();
                if id == 1 {
                    let _ = ws.send(Message::Ping(vec![1, 2, 3].into())).await;
                }
                let res = match method {
                    "Target.createBrowserContext" => {
                        serde_json::json!({ "id": id, "result": { "browserContextId": "ctx-1" } })
                    }
                    "Target.createTarget" => {
                        serde_json::json!({ "id": id, "result": { "targetId": "tgt-1" } })
                    }
                    "Target.attachToTarget" => {
                        serde_json::json!({ "id": id, "result": { "sessionId": "ses-1" } })
                    }
                    _ => serde_json::json!({ "id": id, "result": {} }),
                };
                let _ = ws.send(Message::Text(res.to_string().into())).await;
                if method == "Target.disposeBrowserContext" {
                    break;
                }
            }
        }
    });

    let client = CdpClient::new(format!("ws://{ping_addr}/"), 2_000);
    client
        .run_isolated_tab_cycle(
            "https://example.com",
            None,
            None,
            &ResourceBlockConfig::default(),
            &[],
        )
        .await
        .unwrap();
    ping_srv.await.unwrap();

    // 2. CDP server accepts WS then abruptly drops stream (None from ws.next)
    let drop_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let drop_addr = drop_listener.local_addr().unwrap();
    let drop_srv = tokio::spawn(async move {
        let (stream, _) = drop_listener.accept().await.unwrap();
        let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
        let _ = ws.next().await;
        drop(ws);
    });
    let drop_client = CdpClient::new(format!("ws://{drop_addr}/"), 2_000);
    assert!(drop_client
        .run_isolated_tab_cycle(
            "https://example.com",
            None,
            None,
            &ResourceBlockConfig::default(),
            &[]
        )
        .await
        .is_err());
    drop_srv.await.unwrap();

    // 3. 1-iteration HTTP job finishes naturally; without wait_for_completion(), pause/resume/stop return NotRunning and start() succeeds
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv = tokio::spawn(async move {
        for _ in 0..5 {
            if let Ok((mut sock, _)) = listener.accept().await {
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

    let prof = JobProfile {
        urls: vec![format!("http://{addr}/")],
        concurrency: 1,
        iterations: 1,
        engine_mode: EngineMode::HttpTurbo,
        timing: TimingConfig {
            interval_ms: 0,
            jitter_ms: 0,
            timeout_ms: 4_000,
        },
        ..Default::default()
    };

    let engine = TabloomEngine::new(50);
    // Double pause/resume on active job exercises send_if_modified false branches
    let long_prof = JobProfile {
        urls: vec![format!("http://{addr}/")],
        concurrency: 1,
        iterations: 0,
        engine_mode: EngineMode::HttpTurbo,
        timing: TimingConfig {
            interval_ms: 500,
            jitter_ms: 0,
            timeout_ms: 4_000,
        },
        ..Default::default()
    };
    engine.start(long_prof).unwrap();
    engine.pause().unwrap();
    engine.pause().unwrap();
    engine.resume().unwrap();
    engine.resume().unwrap();
    engine.stop().await.unwrap();

    async fn wait_idle(eng: &TabloomEngine) {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
        while eng.is_running() {
            assert!(
                tokio::time::Instant::now() < deadline,
                "wait_idle timed out"
            );
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    // Start right after 1-iteration job finishes without wait_for_completion()
    engine.start(prof.clone()).unwrap();
    wait_idle(&engine).await;
    assert!(!engine.is_running());
    engine.start(prof.clone()).unwrap();
    wait_idle(&engine).await;
    assert!(matches!(engine.pause(), Err(TabloomError::NotRunning)));

    engine.start(prof.clone()).unwrap();
    wait_idle(&engine).await;
    assert!(matches!(engine.resume(), Err(TabloomError::NotRunning)));

    engine.start(prof.clone()).unwrap();
    wait_idle(&engine).await;
    assert!(matches!(engine.stop().await, Err(TabloomError::NotRunning)));
    srv.abort();
}

#[tokio::test]
async fn test_http_turbo_connection_refused_records_error() {
    let net_eng = TabloomEngine::new(16);
    let net_prof = JobProfile {
        urls: vec!["http://127.0.0.1:1/".into()],
        concurrency: 1,
        iterations: 1,
        engine_mode: EngineMode::HttpTurbo,
        timing: TimingConfig {
            interval_ms: 0,
            jitter_ms: 0,
            timeout_ms: 4_000,
        },
        ..Default::default()
    };
    net_eng.start(net_prof).unwrap();
    net_eng.wait_for_completion().await;
    assert_eq!(net_eng.snapshot().total_errors, 1);
}

#[tokio::test]
async fn test_round2_redaction_validation_and_lifecycle_hardening() {
    use tabloom_core::proxy::{redact_url_credentials, redact_urls_in_text};

    // 1. ProxySelector manual Debug redacts credentials
    let sel = ProxySelector::from_config(&ProxyPoolConfig {
        enabled: true,
        rotation: ProxyRotation::RoundRobin,
        proxies: vec!["http://alice:TopSecretPass@127.0.0.1:8080".into()],
    })
    .unwrap()
    .unwrap();
    let dbg = format!("{sel:?}");
    assert!(dbg.contains("***@127.0.0.1:8080"));
    assert!(!dbg.contains("TopSecretPass"));

    // 2. redact_url_credentials handles @ inside password + no-creds malformed scheme + bare creds
    assert_eq!(
        redact_url_credentials("http://user:p@ss@bad host:8080/path"),
        "http://***@bad host:8080/path"
    );
    assert_eq!(
        redact_url_credentials("http://bad host:8080/path"),
        "http://bad host:8080/path"
    );
    assert_eq!(
        redact_url_credentials("user:p@ss@proxy:8080"),
        "***@proxy:8080"
    );

    // 3. redact_urls_in_text strips embedded URL credentials from error chains
    let msg = "error sending request for url (http://alice:Secret123@127.0.0.1:9/a): via socks5://bob:Secret456@127.0.0.1:1080;";
    let cleaned = redact_urls_in_text(msg);
    assert!(!cleaned.contains("Secret123"));
    assert!(!cleaned.contains("Secret456"));
    assert!(cleaned.contains("***@127.0.0.1:9/a"));
    assert!(cleaned.contains("***@127.0.0.1:1080"));
    // Multi-byte UTF-8 delimiters immediately before scheme:// must not panic
    let utf8_msg = "接続エラー“https://alice:Utf8Secret@example.com/path”";
    let utf8_cleaned = redact_urls_in_text(utf8_msg);
    assert!(!utf8_cleaned.contains("Utf8Secret"));
    assert!(utf8_cleaned.contains("“https://***@example.com/path"));
    // Delimiter inside password before '@' must still redact credentials
    let delim_msg = "failed via http://alice:p,a;ss@proxy.example:8080/path);";
    let delim_cleaned = redact_urls_in_text(delim_msg);
    assert!(!delim_cleaned.contains("p,a;ss"));
    assert!(delim_cleaned.contains("http://***@proxy.example:8080/path"));

    // ASCII control characters rejected in proxy URLs and CDP endpoint
    let ctrl_proxy = ProxySelector::from_config(&ProxyPoolConfig {
        enabled: true,
        rotation: ProxyRotation::RoundRobin,
        proxies: vec!["http://alice:pass@127.0.0.1:8080\n/path".into()],
    });
    assert!(ctrl_proxy.is_err());
    let bad_port_proxy = ProxySelector::from_config(&ProxyPoolConfig {
        enabled: true,
        rotation: ProxyRotation::RoundRobin,
        proxies: vec!["http://alice:pass@127.0.0.1:99999".into()],
    });
    assert!(bad_port_proxy.is_err());

    let ctrl_cdp = JobProfile {
        engine_mode: EngineMode::PooledCdp,
        cdp_endpoint: Some("ws://127.0.0.1:9222\n/devtools".into()),
        ..Default::default()
    };
    assert!(ctrl_cdp.validate().is_err());

    // 4. JobProfile::validate rejects out-of-bounds recipe steps & extra_args
    let bad_wait = JobProfile {
        recipe: vec![ActionStep::WaitMs { ms: 999_999 }],
        ..Default::default()
    };
    assert!(bad_wait.validate().is_err());

    let bad_sel = JobProfile {
        recipe: vec![ActionStep::ClickSelector {
            selector: "  ".into(),
        }],
        ..Default::default()
    };
    assert!(bad_sel.validate().is_err());

    let bad_assert = JobProfile {
        recipe: vec![ActionStep::AssertText {
            text: "bad\ntext".into(),
        }],
        ..Default::default()
    };
    assert!(bad_assert.validate().is_err());

    let mut ok_extra = JobProfile::default();
    ok_extra.browser_flags.extra_args = vec!["--disable-gpu".into()];
    assert!(ok_extra.validate().is_ok());

    let mut bad_extra = JobProfile::default();
    bad_extra.browser_flags.extra_args = vec!["--flag\r\n".into()];
    assert!(bad_extra.validate().is_err());

    // 5. initial_workers redacts URL credentials AND start() rejects AlreadyRunning while wait_for_completion is active
    //    AND stop() cleanly terminates workers sleeping in interval_ms after WorkerStatus::Error
    let eng = Arc::new(TabloomEngine::new(32));
    let err_prof = JobProfile {
        urls: vec!["http://alice:EarlySecret@127.0.0.1:1/".into()],
        concurrency: 1,
        iterations: 0,
        engine_mode: EngineMode::HttpTurbo,
        timing: TimingConfig {
            interval_ms: 5_000,
            jitter_ms: 0,
            timeout_ms: 200,
        },
        ..Default::default()
    };
    eng.start(err_prof.clone()).unwrap();
    let initial_snap = eng.snapshot();
    assert!(!initial_snap.workers[0].url.contains("EarlySecret"));
    assert!(initial_snap.workers[0].url.contains("***@127.0.0.1:1/"));

    let eng_wait = Arc::clone(&eng);
    let waiter = tokio::spawn(async move { eng_wait.wait_for_completion().await });

    // Wait until worker records its first error and enters interval_ms sleep
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    while eng.snapshot().total_errors == 0 {
        assert!(
            tokio::time::Instant::now() < deadline,
            "expected worker error"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    // start() must still return AlreadyRunning even while wait_for_completion() is awaiting
    assert_eq!(
        eng.start(err_prof).unwrap_err(),
        TabloomError::AlreadyRunning
    );
    // Error logs must not leak EarlySecret
    for entry in eng.logs().query(None, None, None) {
        assert!(!entry.message.contains("EarlySecret"));
    }
    // stop() must succeed even though all workers are in WorkerStatus::Error
    eng.stop().await.unwrap();
    waiter.await.unwrap();
    assert!(!eng.is_running());

    // 6. Deterministic stop while HTTP worker is mid-request -> hits CycleOutcome::Stopped branch
    let hang_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let hang_addr = hang_listener.local_addr().unwrap();
    let (accepted_tx, accepted_rx) = tokio::sync::oneshot::channel::<()>();
    let (release_tx, release_rx) = tokio::sync::oneshot::channel::<()>();
    let hang_srv = tokio::spawn(async move {
        if let Ok((sock, _)) = hang_listener.accept().await {
            drop(sock);
            let _ = accepted_tx.send(());
            let _ = release_rx.await;
        }
    });
    let stop_eng = TabloomEngine::new(32);
    stop_eng
        .start(JobProfile {
            urls: vec![format!("http://{hang_addr}/slow")],
            concurrency: 1,
            iterations: 0,
            timing: TimingConfig {
                interval_ms: 0,
                jitter_ms: 0,
                timeout_ms: 5_000,
            },
            ..Default::default()
        })
        .unwrap();
    let _ = accepted_rx.await;
    stop_eng.stop().await.unwrap();
    let _ = release_tx.send(());
    let _ = hang_srv.await;
    assert_eq!(stop_eng.snapshot().workers[0].status, WorkerStatus::Stopped);
}

#[test]
fn test_final_adversarial_hardening_100_percent_coverage() {
    use tabloom_core::config::{
        MAX_CUSTOM_PATTERNS, MAX_EXTRA_ARGS, MAX_RECIPE_STEPS, MAX_USER_AGENTS,
    };
    use tabloom_core::proxy::{redact_url_credentials, MAX_PROXIES};

    // 1. Debug formatting redacts credentials in ProxyPoolConfig and JobProfile
    let prof = JobProfile {
        urls: vec!["https://alice:topsecret@example.com/path".into()],
        cdp_endpoint: Some("ws://bob:cdpsecret@127.0.0.1:9222".into()),
        proxy_pool: ProxyPoolConfig {
            enabled: true,
            rotation: ProxyRotation::RoundRobin,
            proxies: vec!["http://carol:proxysecret@127.0.0.1:8080".into()],
        },
        ..Default::default()
    };
    let dbg_str = format!("{prof:?}");
    assert!(!dbg_str.contains("topsecret"));
    assert!(!dbg_str.contains("cdpsecret"));
    assert!(!dbg_str.contains("proxysecret"));
    assert!(dbg_str.contains("***@example.com"));
    assert!(dbg_str.contains("***@127.0.0.1:9222"));
    assert!(dbg_str.contains("***@127.0.0.1:8080"));

    // 2. Collection cap validations
    let p = JobProfile {
        user_agents: vec!["UA".into(); MAX_USER_AGENTS + 1],
        ..Default::default()
    };
    assert!(p.validate().is_err());

    let p = JobProfile {
        recipe: vec![ActionStep::WaitMs { ms: 1 }; MAX_RECIPE_STEPS + 1],
        ..Default::default()
    };
    assert!(p.validate().is_err());

    let mut p = JobProfile::default();
    p.browser_flags.extra_args = vec!["--flag".into(); MAX_EXTRA_ARGS + 1];
    assert!(p.validate().is_err());

    let mut p = JobProfile::default();
    p.resource_block.custom_patterns = vec!["*.png".into(); MAX_CUSTOM_PATTERNS + 1];
    assert!(p.validate().is_err());

    // 3. custom_patterns control char and oversized validation
    p.resource_block.custom_patterns = vec!["bad\npattern".into()];
    assert!(p.validate().is_err());

    p.resource_block.custom_patterns = vec!["a".repeat(1025)];
    assert!(p.validate().is_err());
    p.resource_block.custom_patterns = vec!["*.png".into()];
    assert!(p.validate().is_ok());

    // 4. url_for empty guard
    let empty_urls = JobProfile {
        urls: vec![],
        ..Default::default()
    };
    assert_eq!(empty_urls.url_for(0, 0), "");

    // 5. AppSettings::validate invalid & duplicate profile IDs
    let mut s = AppSettings::default();
    s.profiles[0].id = "".into();
    assert!(s.validate().is_err());

    let mut s = AppSettings::default();
    let dup = s.profiles[0].clone();
    s.profiles.push(dup);
    assert!(s.validate().is_err());

    // 6. from_legacy_v1_json get_bool false/0 and invalid fallback
    let legacy = AppSettings::from_legacy_v1_json(
        r#"{"url":"https://example.com","autostart":"false","headless":"maybe"}"#,
    )
    .unwrap();
    assert!(!legacy.autostart);
    assert!(!legacy.profiles[0].browser_flags.headless);

    // 7. proxy.rs credential redaction fallback, MAX_PROXIES, invalid host, and path/query rejection
    assert_eq!(
        redact_url_credentials("http://u:p/a@host:8080"),
        "http://***@host:8080"
    );

    let too_many_proxies = ProxyPoolConfig {
        enabled: true,
        rotation: ProxyRotation::RoundRobin,
        proxies: vec!["http://127.0.0.1:8080".into(); MAX_PROXIES + 1],
    };
    assert!(ProxySelector::from_config(&too_many_proxies).is_err());

    let bad_host = ProxyPoolConfig {
        enabled: true,
        rotation: ProxyRotation::RoundRobin,
        proxies: vec!["socks5://evil;http=127.0.0.1:8080".into()],
    };
    assert!(ProxySelector::from_config(&bad_host).is_err());

    let with_path = ProxyPoolConfig {
        enabled: true,
        rotation: ProxyRotation::RoundRobin,
        proxies: vec!["http://127.0.0.1:8080/secret".into()],
    };
    assert!(ProxySelector::from_config(&with_path).is_err());

    let with_query = ProxyPoolConfig {
        enabled: true,
        rotation: ProxyRotation::RoundRobin,
        proxies: vec!["http://127.0.0.1:8080?x=1".into()],
    };
    assert!(ProxySelector::from_config(&with_query).is_err());
}

#[tokio::test]
async fn test_cdp_ping_binary_eval_exception_and_session_id_matching() {
    use futures_util::{SinkExt, StreamExt};
    use serde_json::{json, Value};
    use tokio::net::TcpListener;
    use tokio_tungstenite::{accept_async, tungstenite::Message};

    // 4. Ping/Pong, null error, sessionId matching, and eval exception handling
    let listener4 = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr4 = listener4.local_addr().unwrap();
    let server4 = tokio::spawn(async move {
        let (stream, _) = listener4.accept().await.unwrap();
        let mut ws = accept_async(stream).await.unwrap();
        let mut sent_ping = false;
        while let Some(Ok(frame)) = ws.next().await {
            if let Message::Text(txt) = frame {
                let v: Value = serde_json::from_str(&txt).unwrap();
                let id = v["id"].as_u64().unwrap();
                let method = v["method"].as_str().unwrap_or("");
                if !sent_ping {
                    sent_ping = true;
                    let _ = ws.send(Message::Ping(vec![1, 2, 3].into())).await;
                    let _ = ws.send(Message::Binary(vec![0].into())).await;
                }
                let result = match method {
                    "Target.createBrowserContext" => json!({ "browserContextId": "ctx-1" }),
                    "Target.createTarget" => json!({ "targetId": "tgt-1" }),
                    "Target.attachToTarget" => json!({ "sessionId": "sess-1" }),
                    "Runtime.evaluate" => json!({
                        "exceptionDetails": { "text": "Uncaught ReferenceError" }
                    }),
                    _ => json!({}),
                };
                let resp = json!({ "id": id, "error": Value::Null, "result": result });
                let _ = ws.send(Message::Text(resp.to_string().into())).await;
            }
        }
    });
    let eval_err = CdpClient::new(format!("ws://{addr4}"), 2_000)
        .run_isolated_tab_cycle(
            "https://example.com",
            Some("socks5h://127.0.0.1:1080"),
            None,
            &ResourceBlockConfig::default(),
            &[ActionStep::ScrollY { pixels: 100 }],
        )
        .await
        .unwrap_err();
    assert!(eval_err
        .to_string()
        .contains("ScrollY evaluation exception"));
    server4.await.unwrap();

    // 5. Page.navigate returning non-empty errorText -> returns redacted Cdp error
    let listener5 = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr5 = listener5.local_addr().unwrap();
    let server5 = tokio::spawn(async move {
        let (stream, _) = listener5.accept().await.unwrap();
        let mut ws = accept_async(stream).await.unwrap();
        while let Some(Ok(Message::Text(txt))) = ws.next().await {
            let v: Value = serde_json::from_str(&txt).unwrap();
            let id = v["id"].as_u64().unwrap();
            let method = v["method"].as_str().unwrap_or("");
            let result = match method {
                "Target.createBrowserContext" => json!({ "browserContextId": "ctx-1" }),
                "Target.createTarget" => json!({ "targetId": "tgt-1" }),
                "Target.attachToTarget" => json!({ "sessionId": "sess-1" }),
                "Page.navigate" => json!({ "errorText": "net::ERR_CONNECTION_REFUSED" }),
                _ => json!({}),
            };
            let mut resp = json!({ "id": id, "result": result });
            if let Some(sid) = v.get("sessionId").cloned() {
                let wrong = json!({ "id": id, "sessionId": "other-sess", "result": {} });
                let _ = ws.send(Message::Text(wrong.to_string().into())).await;
                resp["sessionId"] = sid;
            }
            let _ = ws.send(Message::Text(resp.to_string().into())).await;
        }
    });
    let nav_err = CdpClient::new(format!("ws://{addr5}"), 2_000)
        .run_isolated_tab_cycle(
            "https://example.com",
            None,
            None,
            &ResourceBlockConfig::default(),
            &[],
        )
        .await
        .unwrap_err();
    assert!(nav_err
        .to_string()
        .contains("navigation failed: net::ERR_CONNECTION_REFUSED"));
    server5.await.unwrap();
}
