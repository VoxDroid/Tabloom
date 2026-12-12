use std::process::Command;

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
