use std::sync::Mutex;

use tabloom_core::{
    capabilities_for, detect_platform, evaluate_guardrails, validate_engine_for_platform,
    AppSettings, EngineSnapshot, GuardrailConfig, JobProfile, LogEntry, LogLevel,
    PlatformCapabilities, SystemMetrics, TabloomEngine, TelemetryCollector, ThrottleDecision,
};
use tauri::State;

pub struct AppState {
    pub engine: TabloomEngine,
    pub telemetry: Mutex<TelemetryCollector>,
    pub settings: Mutex<AppSettings>,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            engine: TabloomEngine::new(5_000),
            telemetry: Mutex::new(TelemetryCollector::new()),
            settings: Mutex::new(AppSettings::default()),
        }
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
fn save_settings(state: State<'_, AppState>, settings: AppSettings) -> Result<(), String> {
    if settings.profiles.is_empty() {
        return Err("at least one profile is required".to_string());
    }
    *state.settings.lock().unwrap_or_else(|e| e.into_inner()) = settings;
    Ok(())
}

#[tauri::command]
fn export_settings_json(state: State<'_, AppState>) -> Result<String, String> {
    let settings = state
        .settings
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    settings.to_json().map_err(|e| e.to_string())
}

#[tauri::command]
fn import_settings_json(
    state: State<'_, AppState>,
    raw: String,
    legacy_v1: bool,
) -> Result<AppSettings, String> {
    let parsed = if legacy_v1 {
        AppSettings::from_legacy_v1_json(&raw)
    } else {
        AppSettings::from_json(&raw)
    }
    .map_err(|e| e.to_string())?;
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
fn get_telemetry(
    state: State<'_, AppState>,
    guardrails: GuardrailConfig,
) -> (SystemMetrics, ThrottleDecision) {
    let metrics = state
        .telemetry
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .sample();
    let decision = evaluate_guardrails(&metrics, &guardrails);
    (metrics, decision)
}

#[tauri::command]
fn get_logs(
    state: State<'_, AppState>,
    level: Option<LogLevel>,
    worker_id: Option<usize>,
    search: Option<String>,
) -> Vec<LogEntry> {
    state
        .engine
        .logs()
        .query(level, worker_id, search.as_deref())
}

#[tauri::command]
fn clear_logs(state: State<'_, AppState>) {
    state.engine.logs().clear();
}

#[tauri::command]
fn export_logs_text(state: State<'_, AppState>) -> String {
    state.engine.logs().export_text()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(AppState::default())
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
        .run(tauri::generate_context!())
        .expect("error while running Tabloom v2");
}
