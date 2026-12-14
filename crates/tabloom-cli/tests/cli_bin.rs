use std::io::{Read, Write};
use std::net::TcpListener;
use std::process::{Command, Stdio};
use std::thread;

#[test]
fn test_cli_binary_success_help_version_and_error_exit_codes() {
    let bin = env!("CARGO_BIN_EXE_tabloom-cli");

    let ok = Command::new(bin).arg("info").output().unwrap();
    assert!(ok.status.success());
    let stdout = String::from_utf8_lossy(&ok.stdout);
    assert!(stdout.contains("supports_http_turbo"));

    let help = Command::new(bin).arg("--help").output().unwrap();
    assert!(help.status.success());
    assert!(String::from_utf8_lossy(&help.stdout).contains("Tabloom v2 Headless CLI"));

    let ver = Command::new(bin).arg("--version").output().unwrap();
    assert!(ver.status.success());
    assert!(String::from_utf8_lossy(&ver.stdout).contains("tabloom-cli"));

    let fail = Command::new(bin)
        .arg("nonexistent-command")
        .output()
        .unwrap();
    assert!(!fail.status.success());
    let stderr = String::from_utf8_lossy(&fail.stderr);
    assert!(stderr.contains("unknown command"));
}

#[cfg(unix)]
fn assert_signal_graceful_shutdown(sig_flag: &str, expected_code: i32) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();

    let bin = env!("CARGO_BIN_EXE_tabloom-cli");
    let child = Command::new(bin)
        .args([
            "run",
            "--url",
            &format!("http://alice:SuperSecretUrlPass@{addr}/"),
            "--concurrency",
            "1",
            "--iterations",
            "0",
            "--interval-ms",
            "5000",
            "--timeout-ms",
            "1000",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    // Wait until the worker connects to the local listener, proving signal handlers are active.
    let (mut stream, _) = listener.accept().unwrap();
    let mut buf = [0u8; 512];
    let _ = stream.read(&mut buf);
    let _ =
        stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nOK");
    drop(stream);

    let status = Command::new("kill")
        .args([sig_flag, &child.id().to_string()])
        .status()
        .unwrap();
    assert!(status.success());

    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(expected_code));
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stdout.contains("\"total_workers\": 1"));
    assert!(
        !stdout.contains("SuperSecretUrlPass") && !stderr.contains("SuperSecretUrlPass"),
        "URL credentials leaked in CLI output"
    );
}

#[cfg(unix)]
#[test]
fn test_cli_binary_sigint_and_sigterm_graceful_shutdown() {
    assert_signal_graceful_shutdown("-INT", 130);
    assert_signal_graceful_shutdown("-TERM", 143);
}

#[test]
fn test_cli_binary_normal_run_and_run_profile_redaction() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let srv = thread::spawn(move || {
        for _ in 0..2 {
            if let Ok((mut s, _)) = listener.accept() {
                let mut buf = [0u8; 512];
                let _ = s.read(&mut buf);
                let _ = s.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nOK",
                );
            }
        }
    });

    let bin = env!("CARGO_BIN_EXE_tabloom-cli");
    let out = Command::new(bin)
        .args([
            "run",
            "--url",
            &format!("http://{addr}/"),
            "--concurrency",
            "1",
            "--iterations",
            "1",
            "--interval-ms",
            "0",
        ])
        .output()
        .unwrap();
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("\"completed_cycles\": 1"));

    // Test run-profile with valid local profile
    let tmp_dir = std::env::temp_dir();
    let ok_profile = tmp_dir.join(format!("tabloom_cli_ok_{}.json", std::process::id()));
    let profile_json = format!(
        r#"{{
            "id": "cli-test",
            "name": "CLI Test",
            "urls": ["http://{addr}/"],
            "engine_mode": "http_turbo",
            "concurrency": 1,
            "iterations": 1,
            "timing": {{ "interval_ms": 0, "jitter_ms": 0, "timeout_ms": 2000 }}
        }}"#
    );
    std::fs::write(&ok_profile, profile_json).unwrap();
    let prof_out = Command::new(bin)
        .args(["run-profile", ok_profile.to_str().unwrap()])
        .output()
        .unwrap();
    let _ = std::fs::remove_file(&ok_profile);
    assert!(prof_out.status.success());
    assert!(String::from_utf8_lossy(&prof_out.stdout).contains("\"completed_cycles\": 1"));

    // Test run-profile with invalid proxy containing secret credentials -> must be redacted
    let bad_profile = tmp_dir.join(format!("tabloom_cli_bad_{}.json", std::process::id()));
    let bad_json = r#"{
        "id": "bad-proxy",
        "name": "Bad Proxy",
        "urls": ["https://example.com"],
        "engine_mode": "http_turbo",
        "concurrency": 1,
        "iterations": 1,
        "proxy_pool": { "enabled": true, "rotation": "round_robin", "proxies": ["ftp://alice:SuperSecret99@badproxy:8080"] }
    }"#;
    std::fs::write(&bad_profile, bad_json).unwrap();
    let bad_out = Command::new(bin)
        .args(["run-profile", bad_profile.to_str().unwrap()])
        .output()
        .unwrap();
    let _ = std::fs::remove_file(&bad_profile);
    assert!(!bad_out.status.success());
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&bad_out.stdout),
        String::from_utf8_lossy(&bad_out.stderr)
    );
    assert!(combined.contains("***@badproxy:8080"));
    assert!(!combined.contains("SuperSecret99"));

    let _ = srv.join();
}
