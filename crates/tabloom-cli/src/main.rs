use std::env;
use std::fs;
use std::future::Future;
use std::io::Read;
use std::pin::pin;
use std::process::ExitCode;
use std::task::Poll;

use tabloom_core::config::MAX_SETTINGS_JSON_BYTES;
use tabloom_core::proxy::redact_urls_in_text;
use tabloom_core::{
    capabilities_for, detect_platform, validate_engine_for_platform, AppSettings, EngineMode,
    JobProfile, LogLevel, TabloomEngine, TargetPlatform, TimingConfig,
};

const CLI_HELP: &str = "Tabloom v2 CLI — Headless 100x Async Runner\n\
Usage:\n\
  tabloom-cli info\n\
  tabloom-cli run --url <URL> [--url <URL> ...] [--concurrency N] [--iterations N] [--interval-ms N] [--timeout-ms N]\n\
    Defaults: --concurrency 10, --iterations 1 (0 = infinite), --interval-ms 0, --timeout-ms 10000\n\
  tabloom-cli run-profile <settings.json>\n\
  tabloom-cli --version | -V\n\
  tabloom-cli --help | -h";

pub enum CliOutcome {
    Ok(String),
    Interrupted(String, u8),
}

fn emit_error_logs(engine: &TabloomEngine, total_errors: u64) {
    if total_errors == 0 {
        return;
    }
    for entry in engine.logs().query(Some(LogLevel::Error), None, None) {
        eprintln!("engine error: {}", entry.message);
    }
}

fn json_err(err: serde_json::Error) -> String {
    redact_urls_in_text(&err.to_string())
}

fn tabloom_err(err: tabloom_core::TabloomError) -> String {
    err.to_string()
}

fn io_err(err: std::io::Error) -> String {
    redact_urls_in_text(&err.to_string())
}

fn validate_profile_for_platform(
    platform: TargetPlatform,
    profile: &JobProfile,
) -> Result<(), String> {
    let has_remote_cdp = profile
        .cdp_endpoint
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty());
    validate_engine_for_platform(platform, profile.engine_mode, has_remote_cdp).map_err(tabloom_err)
}

fn extract_active_profile(settings: AppSettings) -> Result<JobProfile, String> {
    let active_id = settings.active_profile_id;
    settings
        .profiles
        .into_iter()
        .find(|p| p.id == active_id)
        .ok_or_else(|| "active profile not found".to_string())
}

#[cfg(unix)]
struct ShutdownSignals {
    sigint: tokio::signal::unix::Signal,
    sigterm: tokio::signal::unix::Signal,
}

#[cfg(unix)]
impl ShutdownSignals {
    fn install() -> Self {
        use tokio::signal::unix::{signal, SignalKind};
        let sigint = signal(SignalKind::interrupt()).expect("failed to install SIGINT handler");
        let sigterm = signal(SignalKind::terminate()).expect("failed to install SIGTERM handler");
        Self { sigint, sigterm }
    }

    async fn wait(mut self) -> u8 {
        std::future::poll_fn(|cx| {
            if self.sigint.poll_recv(cx).is_ready() {
                return Poll::Ready(130);
            }
            if self.sigterm.poll_recv(cx).is_ready() {
                return Poll::Ready(143);
            }
            Poll::Pending
        })
        .await
    }
}

#[cfg(not(unix))]
struct ShutdownSignals;

#[cfg(not(unix))]
impl ShutdownSignals {
    fn install() -> Self {
        Self
    }

    async fn wait(self) -> u8 {
        let _ = tokio::signal::ctrl_c().await;
        130
    }
}

async fn execute_profile_with_shutdown(
    profile: JobProfile,
    shutdown_fut: impl Future<Output = u8>,
) -> Result<CliOutcome, String> {
    validate_profile_for_platform(detect_platform(), &profile)?;

    let engine = TabloomEngine::new(1000);
    engine.start(profile).map_err(tabloom_err)?;

    let mut wait_fut = pin!(engine.wait_for_completion());
    let mut sig_fut = pin!(shutdown_fut);
    let signal_code = std::future::poll_fn(|cx| {
        if wait_fut.as_mut().poll(cx).is_ready() {
            return Poll::Ready(None);
        }
        if let Poll::Ready(code) = sig_fut.as_mut().poll(cx) {
            return Poll::Ready(Some(code));
        }
        Poll::Pending
    })
    .await;

    if signal_code.is_some() {
        let _ = engine.stop().await;
    }

    let snap = engine.snapshot();
    emit_error_logs(&engine, snap.total_errors);
    let json = serde_json::to_string_pretty(&snap).map_err(json_err)?;
    match signal_code {
        Some(code) => Ok(CliOutcome::Interrupted(json, code)),
        None => Ok(CliOutcome::Ok(json)),
    }
}

async fn execute_profile(profile: JobProfile) -> Result<CliOutcome, String> {
    let signals = ShutdownSignals::install();
    execute_profile_with_shutdown(profile, signals.wait()).await
}

pub async fn run_cli_with_outcome(args: &[String]) -> Result<CliOutcome, String> {
    if args.len() < 2 || args[1] == "--help" || args[1] == "-h" {
        return Ok(CliOutcome::Ok(CLI_HELP.to_string()));
    }
    if args[1] == "--version" || args[1] == "-V" {
        return Ok(CliOutcome::Ok(format!(
            "tabloom-cli {}",
            env!("CARGO_PKG_VERSION")
        )));
    }

    match args[1].as_str() {
        "info" => {
            if args.len() > 2 {
                if args[2] == "--help" || args[2] == "-h" {
                    return Ok(CliOutcome::Ok(CLI_HELP.to_string()));
                }
                return Err(format!(
                    "unexpected argument: {}",
                    redact_urls_in_text(&args[2])
                ));
            }
            let caps = capabilities_for(detect_platform());
            let json = serde_json::to_string_pretty(&caps).map_err(json_err)?;
            Ok(CliOutcome::Ok(json))
        }
        "run" => {
            let mut urls: Vec<String> = Vec::new();
            let mut concurrency: usize = 10;
            let mut iterations: u64 = 1;
            let mut interval_ms: u64 = 0;
            let mut timeout_ms: u64 = TimingConfig::default().timeout_ms;

            let mut i = 2;
            while i < args.len() {
                match args[i].as_str() {
                    "--help" | "-h" => return Ok(CliOutcome::Ok(CLI_HELP.to_string())),
                    "--url" => {
                        let val = args
                            .get(i + 1)
                            .ok_or_else(|| "missing value for --url".to_string())?;
                        urls.push(val.clone());
                        i += 2;
                    }
                    "--concurrency" => {
                        let val = args
                            .get(i + 1)
                            .ok_or_else(|| "missing value for --concurrency".to_string())?;
                        concurrency = val
                            .parse()
                            .map_err(|_| "invalid --concurrency".to_string())?;
                        i += 2;
                    }
                    "--iterations" => {
                        let val = args
                            .get(i + 1)
                            .ok_or_else(|| "missing value for --iterations".to_string())?;
                        iterations = val
                            .parse()
                            .map_err(|_| "invalid --iterations".to_string())?;
                        i += 2;
                    }
                    "--interval-ms" => {
                        let val = args
                            .get(i + 1)
                            .ok_or_else(|| "missing value for --interval-ms".to_string())?;
                        interval_ms = val
                            .parse()
                            .map_err(|_| "invalid --interval-ms".to_string())?;
                        i += 2;
                    }
                    "--timeout-ms" => {
                        let val = args
                            .get(i + 1)
                            .ok_or_else(|| "missing value for --timeout-ms".to_string())?;
                        timeout_ms = val
                            .parse()
                            .map_err(|_| "invalid --timeout-ms".to_string())?;
                        i += 2;
                    }
                    other => {
                        return Err(format!("unknown argument: {}", redact_urls_in_text(other)))
                    }
                }
            }

            let profile = JobProfile {
                urls,
                concurrency,
                iterations,
                engine_mode: EngineMode::HttpTurbo,
                timing: TimingConfig {
                    interval_ms,
                    jitter_ms: 0,
                    timeout_ms,
                },
                ..JobProfile::default()
            };
            execute_profile(profile).await
        }
        "run-profile" => {
            let path = args
                .get(2)
                .ok_or_else(|| "missing profile path".to_string())?;
            if path == "--help" || path == "-h" {
                return Ok(CliOutcome::Ok(CLI_HELP.to_string()));
            }
            if args.len() > 3 {
                return Err(format!(
                    "unexpected argument: {}",
                    redact_urls_in_text(&args[3])
                ));
            }
            let safe_path = redact_urls_in_text(path);
            let file = fs::File::open(path).map_err(|e| format!("{safe_path}: {}", io_err(e)))?;
            let mut bytes = Vec::new();
            file.take((MAX_SETTINGS_JSON_BYTES + 1) as u64)
                .read_to_end(&mut bytes)
                .map_err(|e| format!("{safe_path}: {}", io_err(e)))?;
            if bytes.len() > MAX_SETTINGS_JSON_BYTES {
                return Err(format!(
                    "{safe_path}: profile file exceeds maximum allowed size"
                ));
            }
            let raw =
                String::from_utf8(bytes).map_err(|e| format!("{safe_path}: invalid UTF-8: {e}"))?;
            let settings = AppSettings::from_json(&raw)
                .map_err(|e| format!("{safe_path}: {}", tabloom_err(e)))?;
            let profile = extract_active_profile(settings)?;
            execute_profile(profile).await
        }
        cmd => Err(format!("unknown command: {}", redact_urls_in_text(cmd))),
    }
}

pub async fn run_cli(args: &[String]) -> Result<String, String> {
    match run_cli_with_outcome(args).await? {
        CliOutcome::Ok(out) | CliOutcome::Interrupted(out, _) => Ok(out),
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = env::args().collect();
    match run_cli_with_outcome(&args).await {
        Ok(CliOutcome::Ok(out)) => {
            println!("{out}");
            ExitCode::SUCCESS
        }
        Ok(CliOutcome::Interrupted(out, code)) => {
            println!("{out}");
            ExitCode::from(code)
        }
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    async fn mock_http(max_requests: usize) -> (String, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            for _ in 0..max_requests {
                let (mut s, _) = listener.accept().await.unwrap();
                tokio::spawn(async move {
                    let mut buf = [0u8; 512];
                    let _ = s.read(&mut buf).await;
                    let _ = s
                        .write_all(
                            b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nOK",
                        )
                        .await;
                });
            }
        });
        (format!("http://{addr}/"), handle)
    }

    fn uniq_tmp(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("tabloom_{}_{name}", std::process::id()))
    }

    #[tokio::test]
    async fn test_cli_commands_and_errors() {
        let help = run_cli(&["tabloom-cli".into()]).await.unwrap();
        assert!(help.contains("Tabloom v2 CLI"));

        let ver = run_cli(&["tabloom-cli".into(), "--version".into()])
            .await
            .unwrap();
        assert!(ver.contains("tabloom-cli"));

        assert!(
            run_cli(&["tabloom-cli".into(), "info".into(), "--help".into()])
                .await
                .unwrap()
                .contains("Usage:")
        );
        assert!(
            run_cli(&["tabloom-cli".into(), "run".into(), "--help".into()])
                .await
                .unwrap()
                .contains("Usage:")
        );
        assert!(
            run_cli(&["tabloom-cli".into(), "run-profile".into(), "--help".into()])
                .await
                .unwrap()
                .contains("Usage:")
        );

        let info = run_cli(&["tabloom-cli".into(), "info".into()])
            .await
            .unwrap();
        assert!(info.contains("supports_http_turbo"));
        assert!(
            run_cli(&["tabloom-cli".into(), "info".into(), "extra".into()])
                .await
                .is_err()
        );

        // Multiple --url flags collected into multi-URL queue
        let (url, server_handle) = mock_http(8).await;
        let run_out = run_cli(&[
            "tabloom-cli".into(),
            "run".into(),
            "--url".into(),
            url.clone(),
            "--url".into(),
            format!("{url}second"),
            "--concurrency".into(),
            "5".into(),
            "--iterations".into(),
            "1".into(),
            "--interval-ms".into(),
            "0".into(),
            "--timeout-ms".into(),
            "2000".into(),
        ])
        .await
        .unwrap();
        assert!(run_out.contains("\"completed_cycles\": 5"));
        assert!(run_out.contains("/second"));

        // Profile runner
        let tmp = uniq_tmp("cli_test_profile.json");
        let mut settings = AppSettings::default();
        settings.profiles[0].urls = vec![url.clone()];
        settings.profiles[0].concurrency = 3;
        settings.profiles[0].iterations = 1;
        settings.profiles[0].timing.interval_ms = 0;
        std::fs::write(&tmp, settings.to_json().unwrap()).unwrap();
        let prof_out = run_cli(&[
            "tabloom-cli".into(),
            "run-profile".into(),
            tmp.to_string_lossy().to_string(),
        ])
        .await
        .unwrap();
        assert!(prof_out.contains("\"completed_cycles\": 3"));
        assert!(run_cli(&[
            "tabloom-cli".into(),
            "run-profile".into(),
            tmp.to_string_lossy().to_string(),
            "extra".into(),
        ])
        .await
        .is_err());
        let _ = std::fs::remove_file(&tmp);
        server_handle.await.unwrap();

        // Interrupted shutdown path via execute_profile_with_shutdown
        let mut inf_prof = JobProfile {
            urls: vec!["http://127.0.0.1:1/".into()],
            concurrency: 1,
            iterations: 0,
            ..Default::default()
        };
        inf_prof.timing.interval_ms = 5_000;
        let outcome = execute_profile_with_shutdown(inf_prof, async {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            130
        })
        .await
        .unwrap();
        assert!(matches!(
            outcome,
            CliOutcome::Interrupted(ref json, 130) if json.contains("\"running\": false")
        ));

        // Reading a directory as profile triggers read_to_end I/O error
        let dir_err = run_cli(&[
            "tabloom-cli".into(),
            "run-profile".into(),
            std::env::temp_dir().to_string_lossy().to_string(),
        ])
        .await
        .unwrap_err();
        assert!(!dir_err.is_empty());

        // Error branches, missing flag values, and credential redaction
        for err_args in [
            vec!["tabloom-cli", "http://alice:pw@example.com"],
            vec!["tabloom-cli", "info", "http://alice:pw@example.com"],
            vec![
                "tabloom-cli",
                "run-profile",
                "http://alice:pw@example.com/a.json",
            ],
            vec![
                "tabloom-cli",
                "run-profile",
                "a.json",
                "http://alice:pw@example.com",
            ],
            vec!["tabloom-cli", "run", "--bad=http://alice:pw@example.com"],
            vec!["tabloom-cli", "run", "--url"],
            vec!["tabloom-cli", "run", "--concurrency"],
            vec!["tabloom-cli", "run", "--concurrency", "x"],
            vec!["tabloom-cli", "run", "--iterations"],
            vec!["tabloom-cli", "run", "--iterations", "x"],
            vec!["tabloom-cli", "run", "--interval-ms"],
            vec!["tabloom-cli", "run", "--interval-ms", "x"],
            vec!["tabloom-cli", "run", "--timeout-ms"],
            vec!["tabloom-cli", "run", "--timeout-ms", "x"],
            vec!["tabloom-cli", "run"],
            vec!["tabloom-cli", "run-profile"],
            vec!["tabloom-cli", "run-profile", "/nonexistent_tabloom.json"],
        ] {
            let owned: Vec<String> = err_args.into_iter().map(String::from).collect();
            let err = run_cli(&owned).await.unwrap_err();
            assert!(!err.contains("pw"), "credential leaked in error: {err}");
        }

        // Invalid JSON profile file
        let tmp_invalid_json = uniq_tmp("cli_invalid_json.json");
        std::fs::write(&tmp_invalid_json, "{not-valid-json").unwrap();
        assert!(run_cli(&[
            "tabloom-cli".into(),
            "run-profile".into(),
            tmp_invalid_json.to_string_lossy().to_string()
        ])
        .await
        .is_err());
        let _ = std::fs::remove_file(&tmp_invalid_json);

        // Oversized profile file with multi-byte UTF-8 char at boundary reports oversized error
        let huge_path = uniq_tmp("cli_huge.json");
        let mut huge_bytes = vec![b' '; MAX_SETTINGS_JSON_BYTES - 1];
        huge_bytes.extend_from_slice("€".as_bytes());
        std::fs::write(&huge_path, huge_bytes).unwrap();
        let huge_err = run_cli(&[
            "tabloom-cli".into(),
            "run-profile".into(),
            huge_path.to_string_lossy().to_string(),
        ])
        .await
        .unwrap_err();
        assert!(huge_err.contains("exceeds maximum allowed size"));
        let _ = std::fs::remove_file(&huge_path);

        // Non-UTF8 profile file rejected
        let bad_utf8 = uniq_tmp("cli_bad_utf8.json");
        std::fs::write(&bad_utf8, [0xffu8, 0xfe]).unwrap();
        assert!(run_cli(&[
            "tabloom-cli".into(),
            "run-profile".into(),
            bad_utf8.to_string_lossy().to_string()
        ])
        .await
        .is_err());
        let _ = std::fs::remove_file(&bad_utf8);

        // Platform validation (including whitespace-only cdp_endpoint) & active profile helper
        let cdp_prof = JobProfile {
            engine_mode: EngineMode::PooledCdp,
            cdp_endpoint: Some("   ".to_string()),
            ..Default::default()
        };
        assert!(validate_profile_for_platform(TargetPlatform::Android, &cdp_prof).is_err());

        let bad_settings = AppSettings {
            active_profile_id: "missing".to_string(),
            ..Default::default()
        };
        assert!(extract_active_profile(bad_settings).is_err());

        // Exercise error-log emission branch when total_errors > 0
        let err_run = run_cli(&[
            "tabloom-cli".into(),
            "run".into(),
            "--url".into(),
            "http://127.0.0.1:1/".into(),
            "--concurrency".into(),
            "1".into(),
            "--iterations".into(),
            "1".into(),
            "--timeout-ms".into(),
            "200".into(),
        ])
        .await
        .unwrap();
        assert!(err_run.contains("\"total_errors\": 1"));

        assert!(!json_err(serde_json::from_str::<serde_json::Value>("{").unwrap_err()).is_empty());
    }
}
