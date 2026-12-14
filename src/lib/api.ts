import type {
  AppSettings,
  EngineSnapshot,
  GuardrailConfig,
  JobProfile,
  Language,
  LogEntry,
  LogLevel,
  PlatformCapabilities,
  SystemMetrics,
  ThemeId,
  ThrottleDecision,
} from "./types";
import { createDefaultProfile, createDefaultSettings } from "./types";

function clonePlain<T>(value: T): T {
  return JSON.parse(JSON.stringify(value)) as T;
}

const LEGACY_THEMES: ThemeId[] = [
  "dark_navy",
  "light_blue",
  "dark_green",
  "light_green",
  "soft_pink",
  "soft_lavender",
];

const LEGACY_LANGUAGES: Language[] = ["en", "ja", "ko", "zh", "fil"];

export type InvokeFn = <T>(cmd: string, args?: Record<string, unknown>) => Promise<T>;

export interface TabloomApi {
  getPlatformCapabilities(): Promise<PlatformCapabilities>;
  getSettings(): Promise<AppSettings>;
  saveSettings(settings: AppSettings): Promise<void>;
  exportSettingsJson(): Promise<string>;
  importSettingsJson(raw: string, legacyV1: boolean): Promise<AppSettings>;
  startJob(profile: JobProfile): Promise<void>;
  pauseJob(): Promise<void>;
  resumeJob(): Promise<void>;
  stopJob(): Promise<void>;
  getEngineSnapshot(): Promise<EngineSnapshot>;
  getTelemetry(guardrails: GuardrailConfig): Promise<[SystemMetrics, ThrottleDecision]>;
  getLogs(level?: LogLevel | null, workerId?: number | null, search?: string | null): Promise<LogEntry[]>;
  clearLogs(): Promise<void>;
  exportLogsText(): Promise<string>;
}

export function createTauriApi(invoke: InvokeFn): TabloomApi {
  return {
    getPlatformCapabilities: () => invoke<PlatformCapabilities>("get_platform_capabilities"),
    getSettings: () => invoke<AppSettings>("get_settings"),
    saveSettings: (settings) => invoke<void>("save_settings", { settings }),
    exportSettingsJson: () => invoke<string>("export_settings_json"),
    importSettingsJson: (raw, legacyV1) =>
      invoke<AppSettings>("import_settings_json", { raw, legacyV1 }),
    startJob: (profile) => invoke<void>("start_job", { profile }),
    pauseJob: () => invoke<void>("pause_job"),
    resumeJob: () => invoke<void>("resume_job"),
    stopJob: () => invoke<void>("stop_job"),
    getEngineSnapshot: () => invoke<EngineSnapshot>("get_engine_snapshot"),
    getTelemetry: (guardrails) =>
      invoke<[SystemMetrics, ThrottleDecision]>("get_telemetry", { guardrails }),
    getLogs: (level = null, workerId = null, search = null) =>
      invoke<LogEntry[]>("get_logs", { level, workerId, search }),
    clearLogs: () => invoke<void>("clear_logs"),
    exportLogsText: () => invoke<string>("export_logs_text"),
  };
}

/** Deterministic in-browser preview/test backend when running outside Tauri runtime. */
export function createMockApi(): TabloomApi {
  let settings = createDefaultSettings();
  let running = false;
  let paused = false;
  let logs: LogEntry[] = [];
  let nextLogId = 1;
  let activeProfile = settings.profiles[0];

  const pushLog = (level: LogLevel, worker_id: number | null, message: string) => {
    logs.push({
      id: nextLogId++,
      timestamp_ms: Date.now(),
      level,
      worker_id,
      message,
    });
  };

  return {
    async getPlatformCapabilities() {
      return {
        platform: "linux",
        supports_http_turbo: true,
        supports_local_cdp: true,
        supports_remote_cdp: true,
        supports_dedicated_browser: true,
        supports_system_tray: true,
        supports_global_shortcuts: true,
        supports_autostart: true,
        supports_wake_lock: false,
        supports_foreground_service: false,
        max_recommended_http_workers: 3000,
        max_recommended_cdp_workers: 200,
        default_engine: "pooled_cdp",
        platform_highlights: [
          "WebKitGTK native shell + companion headless tabloom-cli for VPS",
          "XDG autostart desktop entry & AppIndicator tray support",
        ],
      };
    },
    async getSettings() {
      return clonePlain(settings);
    },
    async saveSettings(next) {
      if (!next.profiles || next.profiles.length === 0) {
        throw new Error("at least one profile is required");
      }
      settings = clonePlain(next);
    },
    async exportSettingsJson() {
      return JSON.stringify(settings, null, 2);
    },
    async importSettingsJson(raw, legacyV1) {
      const obj = JSON.parse(raw) as Record<string, unknown>;
      if (legacyV1) {
        const next = createDefaultSettings();
        const themeIdx = typeof obj.theme_index === "number" ? obj.theme_index : 0;
        const langIdx = typeof obj.language_index === "number" ? obj.language_index : 0;
        next.theme = LEGACY_THEMES[themeIdx] ?? "dark_navy";
        next.language = LEGACY_LANGUAGES[langIdx] ?? "en";
        const prof = createDefaultProfile("migrated-v1", "Migrated v1 Deck");
        if (Array.isArray(obj.urls)) {
          const urls = obj.urls.filter((u): u is string => typeof u === "string" && u.trim().length > 0);
          if (urls.length > 0) prof.urls = urls;
        }
        if (typeof obj.concurrency === "number" && obj.concurrency >= 1) {
          prof.concurrency = Math.min(10000, Math.floor(obj.concurrency));
        }
        next.active_profile_id = prof.id;
        next.profiles = [prof];
        settings = next;
        return clonePlain(settings);
      }
      const parsed = obj as unknown as AppSettings;
      if (!Array.isArray(parsed.profiles) || parsed.profiles.length === 0) {
        throw new Error("at least one profile is required");
      }
      settings = clonePlain(parsed);
      return clonePlain(settings);
    },
    async startJob(profile) {
      activeProfile = clonePlain(profile);
      running = true;
      paused = false;
      pushLog("INFO", null, `Launched ${profile.concurrency} workers in ${profile.engine_mode} mode`);
    },
    async pauseJob() {
      paused = true;
      pushLog("INFO", null, "Engine paused");
    },
    async resumeJob() {
      paused = false;
      pushLog("INFO", null, "Engine resumed");
    },
    async stopJob() {
      running = false;
      paused = false;
      pushLog("WARN", null, "Emergency stop executed");
    },
    async getEngineSnapshot() {
      const count = activeProfile.concurrency;
      const status = !running ? "stopped" : paused ? "paused" : "running";
      return {
        running,
        paused,
        engine_mode: activeProfile.engine_mode,
        total_workers: count,
        active_workers: running ? count : 0,
        completed_cycles: running ? count * 3 : 0,
        total_errors: 0,
        workers: Array.from({ length: count }, (_, i) => ({
          worker_id: i,
          status,
          url: activeProfile.urls[i % activeProfile.urls.length] ?? "https://example.com",
          cycle: running ? 3 : 0,
          target_iterations: activeProfile.iterations,
          last_status_code: running ? 200 : null,
          avg_latency_ms: running ? 18.4 : 0,
          errors: 0,
          proxy_used: null,
        })),
      };
    },
    async getTelemetry(guardrails) {
      const metrics: SystemMetrics = {
        cpu_percent: running ? 22.5 : 4.2,
        ram_used_mb: running ? 412 : 128,
        ram_total_mb: 16384,
        ram_percent: running ? 2.5 : 0.8,
        disk_used_gb: 112.4,
        disk_total_gb: 512.0,
        disk_percent: 21.9,
      };
      const decision: ThrottleDecision =
        guardrails.auto_throttle && metrics.ram_percent >= guardrails.max_ram_percent
          ? "throttle_ram"
          : guardrails.auto_throttle && metrics.cpu_percent >= guardrails.max_cpu_percent
            ? "throttle_cpu"
            : "allow";
      return [metrics, decision];
    },
    async getLogs(level = null, workerId = null, search = null) {
      const q = search ? search.toLowerCase() : null;
      return logs.filter(
        (e) =>
          (level === null || e.level === level) &&
          (workerId === null || e.worker_id === workerId) &&
          (q === null || e.message.toLowerCase().includes(q)),
      );
    },
    async clearLogs() {
      logs = [];
    },
    async exportLogsText() {
      return logs
        .map(
          (e) =>
            `[${e.timestamp_ms}][${e.level}][${e.worker_id !== null ? `W${e.worker_id}` : "SYS"}] ${e.message}`,
        )
        .join("\n");
    },
  };
}
