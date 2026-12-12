pub mod cdp;
pub mod config;
pub mod engine;
pub mod error;
pub mod logger;
pub mod platform;
pub mod proxy;
pub mod telemetry;

pub use config::{
    ActionStep, AppSettings, BrowserFlags, EngineMode, GuardrailConfig, JobProfile, Language,
    ProxyPoolConfig, ProxyRotation, ResourceBlockConfig, ThemeId, TimingConfig,
};
pub use engine::{EngineSnapshot, TabloomEngine, WorkerSnapshot, WorkerStatus};
pub use error::{Result, TabloomError};
pub use logger::{LogBuffer, LogEntry, LogLevel};
pub use platform::{
    capabilities_for, detect_platform, validate_engine_for_platform, PlatformCapabilities,
    TargetPlatform,
};
pub use proxy::ProxySelector;
pub use telemetry::{evaluate_guardrails, SystemMetrics, TelemetryCollector, ThrottleDecision};
