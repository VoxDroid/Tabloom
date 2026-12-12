use std::env;
use std::fs;
use std::process::ExitCode;

use tabloom_core::{
    capabilities_for, detect_platform, AppSettings, EngineMode, JobProfile, TabloomEngine,
    TimingConfig,
};

pub async fn run_cli(args: &[String]) -> Result<String, String> {
    if args.len() < 2 || args[1] == "--help" || args[1] == "-h" {
        return Ok("Tabloom v2 CLI — Headless 100x Async Runner\n\
             Usage:\n\
               tabloom-cli info\n\
               tabloom-cli run --url <URL> [--concurrency N] [--iterations N] [--interval-ms N]\n\
               tabloom-cli run-profile <profile.json>"
            .to_string());
    }

    match args[1].as_str() {
        "info" => {
            let caps = capabilities_for(detect_platform());
            serde_json::to_string_pretty(&caps).map_err(|e| e.to_string())
        }
        "run" => {
            let mut url = String::new();
            let mut concurrency: usize = 10;
            let mut iterations: u64 = 1;
            let mut interval_ms: u64 = 0;

            let mut i = 2;
            while i < args.len() {
                match args[i].as_str() {
                    "--url" if i + 1 < args.len() => {
                        url = args[i + 1].clone();
                        i += 2;
                    }
                    "--concurrency" if i + 1 < args.len() => {
                        concurrency = args[i + 1]
                            .parse()
                            .map_err(|_| "invalid --concurrency".to_string())?;
                        i += 2;
                    }
                    "--iterations" if i + 1 < args.len() => {
                        iterations = args[i + 1]
                            .parse()
                            .map_err(|_| "invalid --iterations".to_string())?;
                        i += 2;
                    }
                    "--interval-ms" if i + 1 < args.len() => {
                        interval_ms = args[i + 1]
                            .parse()
                            .map_err(|_| "invalid --interval-ms".to_string())?;
                        i += 2;
                    }
                    other => return Err(format!("unknown argument: {other}")),
                }
            }

            let profile = JobProfile {
                urls: if url.is_empty() { vec![] } else { vec![url] },
                concurrency,
                iterations,
                engine_mode: EngineMode::HttpTurbo,
                timing: TimingConfig {
                    interval_ms,
                    jitter_ms: 0,
                    timeout_ms: 5_000,
                },
                ..JobProfile::default()
            };
            let engine = TabloomEngine::new(1000);
            engine.start(profile).map_err(|e| e.to_string())?;
            engine.wait_for_completion().await;
            let snap = engine.snapshot();
            serde_json::to_string_pretty(&snap).map_err(|e| e.to_string())
        }
        "run-profile" => {
            let path = args
                .get(2)
                .ok_or_else(|| "missing profile path".to_string())?;
            let raw = fs::read_to_string(path).map_err(|e| e.to_string())?;
            let settings = AppSettings::from_json(&raw).map_err(|e| e.to_string())?;
            let profile = settings
                .profiles
                .into_iter()
                .find(|p| p.id == settings.active_profile_id)
                .ok_or_else(|| "active profile not found".to_string())?;
            let engine = TabloomEngine::new(1000);
            engine.start(profile).map_err(|e| e.to_string())?;
            engine.wait_for_completion().await;
            let snap = engine.snapshot();
            serde_json::to_string_pretty(&snap).map_err(|e| e.to_string())
        }
        cmd => Err(format!("unknown command: {cmd}")),
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = env::args().collect();
    match run_cli(&args).await {
        Ok(out) => {
            println!("{out}");
            ExitCode::SUCCESS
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

    async fn mock_http() -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = listener.accept().await {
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
        format!("http://{addr}/")
    }

    #[tokio::test]
    async fn test_cli_commands_and_errors() {
        let help = run_cli(&["tabloom-cli".into()]).await.unwrap();
        assert!(help.contains("Tabloom v2 CLI"));

        let info = run_cli(&["tabloom-cli".into(), "info".into()])
            .await
            .unwrap();
        assert!(info.contains("supports_http_turbo"));

        let url = mock_http().await;
        let run_out = run_cli(&[
            "tabloom-cli".into(),
            "run".into(),
            "--url".into(),
            url.clone(),
            "--concurrency".into(),
            "5".into(),
            "--iterations".into(),
            "1".into(),
            "--interval-ms".into(),
            "0".into(),
        ])
        .await
        .unwrap();
        assert!(run_out.contains("\"completed_cycles\": 5"));

        // Profile runner
        let tmp = std::env::temp_dir().join("tabloom_cli_test_profile.json");
        let mut settings = AppSettings::default();
        settings.profiles[0].urls = vec![url];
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
        let _ = std::fs::remove_file(&tmp);

        // Error branches
        assert!(run_cli(&["tabloom-cli".into(), "unknown".into()])
            .await
            .is_err());
        assert!(
            run_cli(&["tabloom-cli".into(), "run".into(), "--bad".into()])
                .await
                .is_err()
        );
        assert!(run_cli(&[
            "tabloom-cli".into(),
            "run".into(),
            "--concurrency".into(),
            "x".into()
        ])
        .await
        .is_err());
        assert!(run_cli(&[
            "tabloom-cli".into(),
            "run".into(),
            "--iterations".into(),
            "x".into()
        ])
        .await
        .is_err());
        assert!(run_cli(&[
            "tabloom-cli".into(),
            "run".into(),
            "--interval-ms".into(),
            "x".into()
        ])
        .await
        .is_err());
        assert!(run_cli(&["tabloom-cli".into(), "run".into()])
            .await
            .is_err());
        assert!(run_cli(&["tabloom-cli".into(), "run-profile".into()])
            .await
            .is_err());
        assert!(run_cli(&[
            "tabloom-cli".into(),
            "run-profile".into(),
            "/nonexistent_tabloom.json".into()
        ])
        .await
        .is_err());
        let tmp_bad = std::env::temp_dir().join("tabloom_cli_missing_active.json");
        let s_bad = AppSettings {
            active_profile_id: "missing-id".into(),
            ..Default::default()
        };
        std::fs::write(&tmp_bad, s_bad.to_json().unwrap()).unwrap();
        assert!(run_cli(&[
            "tabloom-cli".into(),
            "run-profile".into(),
            tmp_bad.to_string_lossy().to_string()
        ])
        .await
        .is_err());
        let _ = std::fs::remove_file(&tmp_bad);
    }
}
