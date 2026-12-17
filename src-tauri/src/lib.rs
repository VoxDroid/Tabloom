use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

static TMP_FILE_COUNTER: AtomicU64 = AtomicU64::new(0);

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
    opts.write(true).create(true).truncate(true);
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
    Ok(())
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
        fs::create_dir_all(parent).map_err(|e| format!("failed to create config dir: {e}"))?;
    }
    let seq = TMP_FILE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp = target.with_extension(format!("json.{}.{seq}.tmp", std::process::id()));
    write_restricted_file(&tmp, json.as_bytes())?;
    if let Err(e) = fs::rename(&tmp, target) {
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
async fn save_settings(state: State<'_, AppState>, settings: AppSettings) -> Result<(), String> {
    let _io = state.settings_io.lock().await;
    let path = state
        .settings_path
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let settings_for_disk = settings.clone();
    tauri::async_runtime::spawn_blocking(move || {
        validate_and_persist_settings(path.as_deref(), &settings_for_disk)
    })
    .await
    .map_err(|e| e.to_string())??;
    *state.settings.lock().unwrap_or_else(|e| e.into_inner()) = settings;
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
    *state.settings.lock().unwrap_or_else(|e| e.into_inner()) = parsed.clone();
    Ok(parsed)
}

#[tauri::command]
async fn start_job(state: State<'_, AppState>, profile: JobProfile) -> Result<(), String> {
    validate_engine_for_platform(
        detect_platform(),
        profile.engine_mode,
        profile.cdp_endpoint.is_some(),
    )
    .map_err(|e| e.to_string())?;
    state.engine.start(profile).map_err(|e| e.to_string())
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
                let state = app.state::<AppState>();
                *state.settings.lock().unwrap_or_else(|e| e.into_inner()) = loaded;
                *state
                    .settings_path
                    .lock()
                    .unwrap_or_else(|e| e.into_inner()) = Some(path);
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
            if state.engine.snapshot().running {
                let engine = Arc::clone(&state.engine);
                tauri::async_runtime::block_on(async move {
                    let _ = engine.stop().await;
                });
            }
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
