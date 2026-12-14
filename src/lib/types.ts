export type EngineMode = "http_turbo" | "pooled_cdp" | "dedicated_window";

export type ThemeId =
  | "dark_navy"
  | "light_blue"
  | "dark_green"
  | "light_green"
  | "soft_pink"
  | "soft_lavender";

export type Language = "en" | "ja" | "ko" | "zh" | "fil";

export type ProxyRotation = "round_robin" | "sticky_per_worker" | "random";

export type TargetPlatform = "windows" | "macos" | "linux" | "android";

export type LogLevel = "DEBUG" | "INFO" | "WARN" | "ERROR";

export type WorkerStatus =
  | "idle"
  | "running"
  | "paused"
  | "completed"
  | "stopped"
  | "error";

export type ThrottleDecision = "allow" | "throttle_ram" | "throttle_cpu";

export interface ProxyPoolConfig {
  enabled: boolean;
  rotation: ProxyRotation;
  proxies: string[];
}

export interface ResourceBlockConfig {
  block_images: boolean;
  block_media: boolean;
  block_fonts: boolean;
  block_stylesheets: boolean;
  block_trackers: boolean;
  custom_patterns: string[];
}

export interface BrowserFlags {
  headless: boolean;
  disable_gpu: boolean;
  incognito: boolean;
  disable_extensions: boolean;
  start_maximized: boolean;
  disable_notifications: boolean;
  disable_web_security: boolean;
  no_sandbox: boolean;
  disable_dev_shm: boolean;
  extra_args: string[];
}

export interface TimingConfig {
  interval_ms: number;
  jitter_ms: number;
  timeout_ms: number;
}

export type ActionStep =
  | { type: "wait_ms"; ms: number }
  | { type: "scroll_y"; pixels: number }
  | { type: "click_selector"; selector: string }
  | { type: "assert_text"; text: string };

export interface GuardrailConfig {
  auto_throttle: boolean;
  max_ram_percent: number;
  max_cpu_percent: number;
}

export interface JobProfile {
  id: string;
  name: string;
  urls: string[];
  iterations: number;
  concurrency: number;
  engine_mode: EngineMode;
  cdp_endpoint: string | null;
  timing: TimingConfig;
  user_agents: string[];
  proxy_pool: ProxyPoolConfig;
  resource_block: ResourceBlockConfig;
  browser_flags: BrowserFlags;
  recipe: ActionStep[];
}

export interface AppSettings {
  theme: ThemeId;
  language: Language;
  font_size: number;
  autostart: boolean;
  lock_window_size: boolean;
  guardrails: GuardrailConfig;
  active_profile_id: string;
  profiles: JobProfile[];
}

export interface PlatformCapabilities {
  platform: TargetPlatform;
  supports_http_turbo: boolean;
  supports_local_cdp: boolean;
  supports_remote_cdp: boolean;
  supports_dedicated_browser: boolean;
  supports_system_tray: boolean;
  supports_global_shortcuts: boolean;
  supports_autostart: boolean;
  supports_wake_lock: boolean;
  supports_foreground_service: boolean;
  max_recommended_http_workers: number;
  max_recommended_cdp_workers: number;
  default_engine: EngineMode;
  platform_highlights: string[];
}

export interface WorkerSnapshot {
  worker_id: number;
  status: WorkerStatus;
  url: string;
  cycle: number;
  target_iterations: number;
  last_status_code: number | null;
  avg_latency_ms: number;
  errors: number;
  proxy_used: string | null;
}

export interface EngineSnapshot {
  running: boolean;
  paused: boolean;
  engine_mode: EngineMode;
  total_workers: number;
  active_workers: number;
  completed_cycles: number;
  total_errors: number;
  workers: WorkerSnapshot[];
}

export interface SystemMetrics {
  cpu_percent: number;
  ram_used_mb: number;
  ram_total_mb: number;
  ram_percent: number;
  disk_used_gb: number;
  disk_total_gb: number;
  disk_percent: number;
}

export interface LogEntry {
  id: number;
  timestamp_ms: number;
  level: LogLevel;
  worker_id: number | null;
  message: string;
}

export function createDefaultProfile(
  id = "default",
  name = "Default Studio Deck",
): JobProfile {
  return {
    id,
    name,
    urls: ["https://example.com"],
    iterations: 0,
    concurrency: 10,
    engine_mode: "http_turbo",
    cdp_endpoint: null,
    timing: {
      interval_ms: 1000,
      jitter_ms: 0,
      timeout_ms: 10000,
    },
    user_agents: [],
    proxy_pool: {
      enabled: false,
      rotation: "round_robin",
      proxies: [],
    },
    resource_block: {
      block_images: true,
      block_media: true,
      block_fonts: true,
      block_stylesheets: false,
      block_trackers: true,
      custom_patterns: [],
    },
    browser_flags: {
      headless: true,
      disable_gpu: true,
      incognito: true,
      disable_extensions: true,
      start_maximized: false,
      disable_notifications: true,
      disable_web_security: false,
      no_sandbox: false,
      disable_dev_shm: true,
      extra_args: [],
    },
    recipe: [],
  };
}

export function createDefaultSettings(): AppSettings {
  return {
    theme: "dark_navy",
    language: "en",
    font_size: 13,
    autostart: false,
    lock_window_size: false,
    guardrails: {
      auto_throttle: true,
      max_ram_percent: 85,
      max_cpu_percent: 90,
    },
    active_profile_id: "default",
    profiles: [createDefaultProfile()],
  };
}
