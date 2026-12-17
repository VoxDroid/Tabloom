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

const MAX_LOG_SEARCH_BYTES = 1024;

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

function validateV2Settings(obj: unknown): asserts obj is AppSettings {
  if (typeof obj !== "object" || obj === null || Array.isArray(obj)) {
    throw new Error("settings JSON must be an object");
  }
  const candidate = obj as Record<string, unknown>;
  if (!Array.isArray(candidate.profiles) || candidate.profiles.length === 0) {
    throw new Error("at least one profile is required");
  }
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
      validateV2Settings(next);
      settings = clonePlain(next);
    },
    async exportSettingsJson() {
      return JSON.stringify(settings, null, 2);
    },
    async importSettingsJson(raw, legacyV1) {
      const obj = JSON.parse(raw) as unknown;
      if (typeof obj !== "object" || obj === null || Array.isArray(obj)) {
        throw new Error("settings JSON must be an object");
      }
      if (legacyV1) {
        const rec = obj as Record<string, unknown>;
        const next = createDefaultSettings();
        const themeIdx = typeof rec.theme === "number" ? rec.theme : 0;
        const langIdx = typeof rec.language === "number" ? rec.language : 0;
        next.theme = LEGACY_THEMES[themeIdx] ?? "dark_navy";
        next.language = LEGACY_LANGUAGES[langIdx] ?? "en";
        const prof = createDefaultProfile("migrated-v1", "Migrated v1 Deck");
        if (typeof rec.url === "string" && rec.url.trim().length > 0) {
          prof.urls = [rec.url.trim()];
        }
        if (typeof rec.instances === "number" && rec.instances >= 1) {
          prof.concurrency = Math.min(10000, Math.floor(rec.instances));
        }
        next.active_profile_id = prof.id;
        next.profiles = [prof];
        settings = next;
        return clonePlain(settings);
      }
      validateV2Settings(obj);
      settings = clonePlain(obj);
      return clonePlain(settings);
    },
    async startJob(profile) {
      if (!Number.isInteger(profile.concurrency) || profile.concurrency < 1 || profile.concurrency > 10000) {
        throw new Error("concurrency must be between 1 and 10000");
      }
      activeProfile = clonePlain(profile);
      running = true;
      paused = false;
      pushLog("INFO", null, `Launched ${profile.concurrency} workers in ${profile.engine_mode} mode`);
    },
    async pauseJob() {
      if (!running) {
        throw new Error("engine is not running");
      }
      paused = true;
      pushLog("INFO", null, "Engine paused");
    },
    async resumeJob() {
      if (!running) {
        throw new Error("engine is not running");
      }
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
      if (search !== null && search.length > MAX_LOG_SEARCH_BYTES) {
        throw new Error(`search query must not exceed ${MAX_LOG_SEARCH_BYTES} bytes`);
      }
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
