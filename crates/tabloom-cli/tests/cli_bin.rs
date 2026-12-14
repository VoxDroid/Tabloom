use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

#[test]
fn test_cli_binary_success_and_error_exit_codes() {
    let bin = env!("CARGO_BIN_EXE_tabloom-cli");

    let ok = Command::new(bin).arg("info").output().unwrap();
    assert!(ok.status.success());
    let stdout = String::from_utf8_lossy(&ok.stdout);
    assert!(stdout.contains("supports_http_turbo"));

    let fail = Command::new(bin)
        .arg("nonexistent-command")
        .output()
        .unwrap();
    assert!(!fail.status.success());
    let stderr = String::from_utf8_lossy(&fail.stderr);
    assert!(stderr.contains("unknown command"));
}

#[cfg(unix)]
#[test]
fn test_cli_binary_sigint_graceful_shutdown_exit_130() {
    let bin = env!("CARGO_BIN_EXE_tabloom-cli");
    let child = Command::new(bin)
        .args([
            "run",
            "--url",
            "http://127.0.0.1:1",
            "--concurrency",
            "1",
            "--iterations",
            "0",
            "--interval-ms",
            "500",
            "--timeout-ms",
            "200",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    thread::sleep(Duration::from_millis(150));
    let status = Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .unwrap();
    assert!(status.success());

    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(130));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("\"total_workers\": 1"));
}

#[test]
fn test_cli_binary_normal_run_completion() {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let srv = thread::spawn(move || {
        if let Ok((mut s, _)) = listener.accept() {
            let mut buf = [0u8; 512];
            let _ = s.read(&mut buf);
            let _ =
                s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nOK");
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
    let _ = srv.join();
}
