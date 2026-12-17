use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

static TMP_FILE_COUNTER: AtomicU64 = AtomicU64::new(0);
pub(crate) const MAX_LOG_SEARCH_BYTES: usize = 1024;

use tabloom_core::config::MAX_SETTINGS_JSON_BYTES;
use tabloom_core::{
    capabilities_for, detect_platform, evaluate_guardrails, validate_engine_for_platform,
    AppSettings, EngineSnapshot, GuardrailConfig, JobProfile, LogEntry, LogLevel,
    PlatformCapabilities, SystemMetrics, TabloomEngine, TelemetryCollector, ThrottleDecision,
};
use tauri::{Manager, RunEvent, State};

pub struct AppState {
    pub engine: Arc<TabloomEngine>,
    pub telemetry: Arc<Mutex<TelemetryCollector>>,
    pub settings: Mutex<AppSettings>,
    pub settings_path: Mutex<Option<PathBuf>>,
    pub settings_io: tauri::async_runtime::Mutex<()>,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            engine: Arc::new(TabloomEngine::new(5_000)),
            telemetry: Arc::new(Mutex::new(TelemetryCollector::new())),
            settings: Mutex::new(AppSettings::default()),
            settings_path: Mutex::new(None),
            settings_io: tauri::async_runtime::Mutex::new(()),
        }
    }
}

pub(crate) fn has_remote_cdp(profile: &JobProfile) -> bool {
    profile
        .cdp_endpoint
        .as_deref()
        .is_some_and(|ep| !ep.trim().is_empty())
}

pub(crate) fn validate_log_search(search: Option<&str>) -> Result<(), String> {
    if search.is_some_and(|s| s.len() > MAX_LOG_SEARCH_BYTES) {
        return Err(format!(
            "search query must not exceed {MAX_LOG_SEARCH_BYTES} bytes"
        ));
    }
    Ok(())
}

pub(crate) fn load_settings_from_path(path: &Path) -> AppSettings {
    let Ok(meta) = fs::metadata(path) else {
        return AppSettings::default();
    };
    if meta.len() > MAX_SETTINGS_JSON_BYTES as u64 {
        return AppSettings::default();
    }
    let Ok(raw) = fs::read_to_string(path) else {
        return AppSettings::default();
    };
    AppSettings::from_json(&raw).unwrap_or_default()
}

fn write_restricted_file(path: &Path, contents: &[u8]) -> Result<(), String> {
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts
        .open(path)
        .map_err(|e| format!("failed to open settings temp file: {e}"))?;
    file.write_all(contents)
        .map_err(|e| format!("failed to write settings temp file: {e}"))?;
    file.sync_all()
        .map_err(|e| format!("failed to sync settings temp file: {e}"))?;
    Ok(())
}

fn rename_replacing(tmp: &Path, target: &Path) -> std::io::Result<()> {
    #[cfg(not(windows))]
    {
        fs::rename(tmp, target)
    }
    #[cfg(windows)]
    {
        let mut last_err = None;
        for attempt in 0..5 {
            match fs::rename(tmp, target) {
                Ok(()) => return Ok(()),
                Err(e) => {
                    let retryable = e.kind() == std::io::ErrorKind::PermissionDenied
                        || matches!(e.raw_os_error(), Some(5) | Some(32));
                    if !retryable || attempt == 4 {
                        return Err(e);
                    }
                    last_err = Some(e);
                    std::thread::sleep(std::time::Duration::from_millis(25));
                }
            }
        }
        Err(last_err.unwrap_or_else(|| std::io::Error::other("rename failed")))
    }
}

pub(crate) fn persist_settings_to_path(
    path: Option<&Path>,
    settings: &AppSettings,
) -> Result<(), String> {
    let json = settings.to_json().map_err(|e| e.to_string())?;
    if json.len() > MAX_SETTINGS_JSON_BYTES {
        return Err(format!(
            "settings JSON exceeds maximum size of {MAX_SETTINGS_JSON_BYTES} bytes"
        ));
    }
    let Some(target) = path else {
        return Ok(());
    };
    if let Some(parent) = target.parent() {
        let existed = parent.exists();
        fs::create_dir_all(parent).map_err(|e| format!("failed to create config dir: {e}"))?;
        #[cfg(unix)]
        if !existed {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
        }
        #[cfg(not(unix))]
        let _ = existed;
    }
    let seq = TMP_FILE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp = target.with_extension(format!("json.{}.{seq}.tmp", std::process::id()));
    write_restricted_file(&tmp, json.as_bytes())?;
    if let Err(e) = rename_replacing(&tmp, target) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("failed to finalize settings file: {e}"));
    }
    Ok(())
}

pub(crate) fn validate_and_persist_settings(
    path: Option<&Path>,
    settings: &AppSettings,
) -> Result<(), String> {
    settings.validate().map_err(|e| e.to_string())?;
    persist_settings_to_path(path, settings)
}

pub(crate) fn parse_and_persist_import(
    path: Option<&Path>,
    raw: &str,
    legacy_v1: bool,
) -> Result<AppSettings, String> {
    if raw.len() > MAX_SETTINGS_JSON_BYTES {
        return Err(format!(
            "settings JSON exceeds maximum size of {MAX_SETTINGS_JSON_BYTES} bytes"
        ));
    }
    let parsed = if legacy_v1 {
        AppSettings::from_legacy_v1_json(raw)
    } else {
        AppSettings::from_json(raw)
    }
    .map_err(|e| e.to_string())?;
    persist_settings_to_path(path, &parsed)?;
    Ok(parsed)
}

pub(crate) fn serialize_settings(settings: &AppSettings) -> Result<String, String> {
    settings.to_json().map_err(|e| e.to_string())
}

pub(crate) fn compute_telemetry(
    telemetry: &Mutex<TelemetryCollector>,
    guardrails: &GuardrailConfig,
) -> Result<(SystemMetrics, ThrottleDecision), String> {
    guardrails.validate().map_err(|e| e.to_string())?;
    let metrics = telemetry.lock().unwrap_or_else(|e| e.into_inner()).sample();
    let decision = evaluate_guardrails(&metrics, guardrails);
    Ok((metrics, decision))
}

fn apply_window_lock(app: &tauri::AppHandle, lock_window_size: bool) {
    #[cfg(desktop)]
    {
        if let Some(win) = app.get_webview_window("main") {
            let _ = win.set_resizable(!lock_window_size);
        }
    }
    #[cfg(not(desktop))]
    {
        let _ = (app, lock_window_size);
    }
}

#[tauri::command]
fn get_platform_capabilities() -> PlatformCapabilities {
    capabilities_for(detect_platform())
}

#[tauri::command]
fn get_settings(state: State<'_, AppState>) -> AppSettings {
    state
        .settings
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

#[tauri::command]
async fn save_settings(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    settings: AppSettings,
) -> Result<(), String> {
    let _io = state.settings_io.lock().await;
    let path = state
        .settings_path
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let lock_window_size = settings.lock_window_size;
    let settings_for_disk = settings.clone();
    tauri::async_runtime::spawn_blocking(move || {
        validate_and_persist_settings(path.as_deref(), &settings_for_disk)
    })
    .await
    .map_err(|e| e.to_string())??;
    *state.settings.lock().unwrap_or_else(|e| e.into_inner()) = settings;
    apply_window_lock(&app, lock_window_size);
    Ok(())
}

#[tauri::command]
async fn export_settings_json(state: State<'_, AppState>) -> Result<String, String> {
    let settings = state
        .settings
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    tauri::async_runtime::spawn_blocking(move || serialize_settings(&settings))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn import_settings_json(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    raw: String,
    legacy_v1: bool,
) -> Result<AppSettings, String> {
    let _io = state.settings_io.lock().await;
    let path = state
        .settings_path
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let parsed = tauri::async_runtime::spawn_blocking(move || {
        parse_and_persist_import(path.as_deref(), &raw, legacy_v1)
    })
    .await
    .map_err(|e| e.to_string())??;
    let lock_window_size = parsed.lock_window_size;
    *state.settings.lock().unwrap_or_else(|e| e.into_inner()) = parsed.clone();
    apply_window_lock(&app, lock_window_size);
    Ok(parsed)
}

#[tauri::command]
async fn start_job(state: State<'_, AppState>, profile: JobProfile) -> Result<(), String> {
    validate_engine_for_platform(
        detect_platform(),
        profile.engine_mode,
        has_remote_cdp(&profile),
    )
    .map_err(|e| e.to_string())?;
    let engine = Arc::clone(&state.engine);
    tauri::async_runtime::spawn_blocking(move || engine.start(profile))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn pause_job(state: State<'_, AppState>) -> Result<(), String> {
    state.engine.pause().map_err(|e| e.to_string())
}

#[tauri::command]
fn resume_job(state: State<'_, AppState>) -> Result<(), String> {
    state.engine.resume().map_err(|e| e.to_string())
}

#[tauri::command]
async fn stop_job(state: State<'_, AppState>) -> Result<(), String> {
    state.engine.stop().await.map_err(|e| e.to_string())
}

#[tauri::command]
fn get_engine_snapshot(state: State<'_, AppState>) -> EngineSnapshot {
    state.engine.snapshot()
}

#[tauri::command]
async fn get_telemetry(
    state: State<'_, AppState>,
    guardrails: GuardrailConfig,
) -> Result<(SystemMetrics, ThrottleDecision), String> {
    guardrails.validate().map_err(|e| e.to_string())?;
    let telemetry = Arc::clone(&state.telemetry);
    tauri::async_runtime::spawn_blocking(move || compute_telemetry(&telemetry, &guardrails))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn get_logs(
    state: State<'_, AppState>,
    level: Option<LogLevel>,
    worker_id: Option<usize>,
    search: Option<String>,
) -> Result<Vec<LogEntry>, String> {
    validate_log_search(search.as_deref())?;
    let engine = Arc::clone(&state.engine);
    tauri::async_runtime::spawn_blocking(move || {
        engine.logs().query(level, worker_id, search.as_deref())
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
fn clear_logs(state: State<'_, AppState>) {
    state.engine.logs().clear();
}

#[tauri::command]
async fn export_logs_text(state: State<'_, AppState>) -> Result<String, String> {
    let engine = Arc::clone(&state.engine);
    tauri::async_runtime::spawn_blocking(move || engine.logs().export_text())
        .await
        .map_err(|e| e.to_string())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app = tauri::Builder::default()
        .manage(AppState::default())
        .setup(|app| {
            if let Ok(dir) = app.path().app_config_dir() {
                let path = dir.join("settings.json");
                let loaded = load_settings_from_path(&path);
                let lock_window_size = loaded.lock_window_size;
                let state = app.state::<AppState>();
                *state.settings.lock().unwrap_or_else(|e| e.into_inner()) = loaded;
                *state
                    .settings_path
                    .lock()
                    .unwrap_or_else(|e| e.into_inner()) = Some(path);
                apply_window_lock(app.handle(), lock_window_size);
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_platform_capabilities,
            get_settings,
            save_settings,
            export_settings_json,
            import_settings_json,
            start_job,
            pause_job,
            resume_job,
            stop_job,
            get_engine_snapshot,
            get_telemetry,
            get_logs,
            clear_logs,
            export_logs_text,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Tabloom v2");

    app.run(|app_handle, event| {
        if let RunEvent::Exit = event {
            let state = app_handle.state::<AppState>();
            if state.engine.is_running() {
                let engine = Arc::clone(&state.engine);
                tauri::async_runtime::block_on(async move {
                    let _ = engine.stop().await;
                });
            }
            tauri::async_runtime::block_on(async {
                let _io = state.settings_io.lock().await;
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_settings_file(name: &str) -> PathBuf {
        let mut p = std::env::temp_dir();
        p.push(format!(
            "tabloom_tauri_test_{}_{}.json",
            std::process::id(),
            name
        ));
        p
    }

    #[test]
    fn test_settings_persistence_roundtrip_and_validation() {
        let path = temp_settings_file("roundtrip");
        let _ = fs::remove_file(&path);

        let settings = AppSettings {
            font_size: 15,
            ..Default::default()
        };
        validate_and_persist_settings(Some(&path), &settings).expect("save valid settings");
        assert!(path.exists());

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "settings.json must be owner-only 0600");
        }

        let loaded = load_settings_from_path(&path);
        assert_eq!(loaded.font_size, 15);

        let exported = serialize_settings(&loaded).expect("export");
        assert!(exported.contains("\"font_size\": 15"));

        // Invalid settings (empty profiles) rejected
        let mut bad = AppSettings::default();
        bad.profiles.clear();
        assert!(validate_and_persist_settings(Some(&path), &bad).is_err());

        // Oversized save rejected (> MAX_SETTINGS_JSON_BYTES)
        let mut oversized = AppSettings::default();
        oversized.profiles[0].urls = vec!["https://example.com/".to_string(); 120_000];
        let oversized_err = persist_settings_to_path(Some(&path), &oversized).unwrap_err();
        assert!(oversized_err.contains("exceeds maximum size"));

        // Oversized import rejected
        let huge = " ".repeat(MAX_SETTINGS_JSON_BYTES + 1);
        assert!(parse_and_persist_import(Some(&path), &huge, false).is_err());

        // Legacy v1 import works and persists
        let legacy = r#"{"theme": 4, "language": 1, "url": "https://example.com"}"#;
        let migrated = parse_and_persist_import(Some(&path), legacy, true).expect("legacy migrate");
        assert_eq!(migrated.theme, tabloom_core::ThemeId::SoftPink);
        assert_eq!(migrated.language, tabloom_core::Language::Ja);

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn test_write_restricted_file_rejects_existing_and_sets_dir_mode() {
        let dir = std::env::temp_dir().join(format!("tabloom_tauri_dir_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("settings.json");

        let settings = AppSettings::default();
        validate_and_persist_settings(Some(&path), &settings).expect("save into new dir");
        assert!(path.exists());

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let dir_mode = fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
            assert_eq!(dir_mode, 0o700, "config dir must be owner-only 0700");
        }

        // create_new must reject overwriting an existing temp path
        assert!(write_restricted_file(&path, b"{}").is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_has_remote_cdp_and_log_search_cap() {
        let mut profile = JobProfile::default();
        assert!(!has_remote_cdp(&profile));
        profile.cdp_endpoint = Some("   ".to_string());
        assert!(!has_remote_cdp(&profile));
        profile.cdp_endpoint = Some("ws://127.0.0.1:9222/devtools/browser/1".to_string());
        assert!(has_remote_cdp(&profile));

        assert!(validate_log_search(None).is_ok());
        assert!(validate_log_search(Some("ok")).is_ok());
        let at_limit = "a".repeat(MAX_LOG_SEARCH_BYTES);
        assert!(validate_log_search(Some(&at_limit)).is_ok());
        let over_limit = "a".repeat(MAX_LOG_SEARCH_BYTES + 1);
        assert!(validate_log_search(Some(&over_limit)).is_err());
    }

    #[test]
    fn test_load_settings_missing_and_corrupt_fallbacks() {
        let missing = temp_settings_file("missing_never_created");
        let _ = fs::remove_file(&missing);
        assert_eq!(load_settings_from_path(&missing), AppSettings::default());

        let corrupt = temp_settings_file("corrupt");
        fs::write(&corrupt, "{not valid json").unwrap();
        assert_eq!(load_settings_from_path(&corrupt), AppSettings::default());
        let _ = fs::remove_file(&corrupt);
    }

    #[test]
    fn test_compute_telemetry_validates_guardrails() {
        let state = AppState::default();
        let valid = GuardrailConfig::default();
        let (metrics, _) = compute_telemetry(&state.telemetry, &valid).expect("valid guardrails");
        assert!(metrics.ram_total_mb > 0);

        let invalid = GuardrailConfig {
            auto_throttle: true,
            max_ram_percent: 150.0,
            max_cpu_percent: 90.0,
        };
        assert!(compute_telemetry(&state.telemetry, &invalid).is_err());
    }
}
