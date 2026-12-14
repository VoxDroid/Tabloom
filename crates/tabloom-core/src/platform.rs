use serde::{Deserialize, Serialize};

use crate::config::EngineMode;
use crate::error::{Result, TabloomError};

/// Supported Tabloom v2 target platforms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetPlatform {
    Windows,
    #[serde(rename = "macos")]
    MacOs,
    Linux,
    Android,
}

impl TargetPlatform {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Windows => "windows",
            Self::MacOs => "macos",
            Self::Linux => "linux",
            Self::Android => "android",
        }
    }
}

/// Platform-specific features and engine capabilities across Desktop and Android.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlatformCapabilities {
    pub platform: TargetPlatform,
    pub supports_http_turbo: bool,
    pub supports_local_cdp: bool,
    pub supports_remote_cdp: bool,
    pub supports_dedicated_browser: bool,
    pub supports_system_tray: bool,
    pub supports_global_shortcuts: bool,
    pub supports_autostart: bool,
    pub supports_wake_lock: bool,
    pub supports_foreground_service: bool,
    pub max_recommended_http_workers: usize,
    pub max_recommended_cdp_workers: usize,
    pub default_engine: EngineMode,
    pub platform_highlights: Vec<String>,
}

/// Detect the compiled runtime platform.
pub fn detect_platform() -> TargetPlatform {
    #[cfg(target_os = "android")]
    {
        TargetPlatform::Android
    }
    #[cfg(target_os = "windows")]
    {
        TargetPlatform::Windows
    }
    #[cfg(target_os = "macos")]
    {
        TargetPlatform::MacOs
    }
    #[cfg(all(
        not(target_os = "android"),
        not(target_os = "windows"),
        not(target_os = "macos")
    ))]
    {
        TargetPlatform::Linux
    }
}

/// Return full platform-specific capabilities and recommended concurrency envelopes.
pub fn capabilities_for(platform: TargetPlatform) -> PlatformCapabilities {
    match platform {
        TargetPlatform::Windows => PlatformCapabilities {
            platform,
            supports_http_turbo: true,
            supports_local_cdp: true,
            supports_remote_cdp: true,
            supports_dedicated_browser: true,
            supports_system_tray: true,
            supports_global_shortcuts: true,
            supports_autostart: true,
            supports_wake_lock: true,
            supports_foreground_service: false,
            max_recommended_http_workers: 2000,
            max_recommended_cdp_workers: 150,
            default_engine: EngineMode::PooledCdp,
            platform_highlights: vec![
                "WebView2 native shell + Job Object instant process teardown".to_string(),
                "System tray quick-stop & Windows autostart registry integration".to_string(),
                "Auto-detects Chrome, Edge, and Brave local CDP binaries".to_string(),
            ],
        },
        TargetPlatform::MacOs => PlatformCapabilities {
            platform,
            supports_http_turbo: true,
            supports_local_cdp: true,
            supports_remote_cdp: true,
            supports_dedicated_browser: true,
            supports_system_tray: true,
            supports_global_shortcuts: true,
            supports_autostart: true,
            supports_wake_lock: true,
            supports_foreground_service: false,
            max_recommended_http_workers: 2000,
            max_recommended_cdp_workers: 150,
            default_engine: EngineMode::PooledCdp,
            platform_highlights: vec![
                "WKWebView native shell with Apple Silicon & Intel universal builds".to_string(),
                "Menu bar instrument status item & LaunchAgent autostart".to_string(),
                "Zero ChromeDriver Gatekeeper/quarantine friction via direct CDP".to_string(),
            ],
        },
        TargetPlatform::Linux => PlatformCapabilities {
            platform,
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
            default_engine: EngineMode::PooledCdp,
            platform_highlights: vec![
                "WebKitGTK native shell + companion headless tabloom-cli for VPS".to_string(),
                "XDG autostart desktop entry & AppIndicator tray support".to_string(),
                "Auto-detects Chromium, Chrome, and Brave with /dev/shm guard".to_string(),
            ],
        },
        TargetPlatform::Android => PlatformCapabilities {
            platform,
            supports_http_turbo: true,
            supports_local_cdp: false,
            supports_remote_cdp: true,
            supports_dedicated_browser: false,
            supports_system_tray: false,
            supports_global_shortcuts: false,
            supports_autostart: false,
            supports_wake_lock: false,
            supports_foreground_service: false,
            max_recommended_http_workers: 500,
            max_recommended_cdp_workers: 100,
            default_engine: EngineMode::HttpTurbo,
            platform_highlights: vec![
                "Native Rust Tokio HTTP Turbo engine (500+ concurrent workers on mobile)"
                    .to_string(),
                "Remote CDP Bridge: control desktop/VPS Chromium pools over ws:// or wss://"
                    .to_string(),
                "Android-tuned socket & DNS pooling (48 in-flight / 16 idle per host)".to_string(),
            ],
        },
    }
}

/// Validate whether an engine mode + optional remote CDP endpoint is supported on a platform.
pub fn validate_engine_for_platform(
    platform: TargetPlatform,
    mode: EngineMode,
    has_remote_cdp: bool,
) -> Result<()> {
    let caps = capabilities_for(platform);
    match mode {
        EngineMode::HttpTurbo => Ok(()),
        EngineMode::PooledCdp => {
            if caps.supports_local_cdp || (caps.supports_remote_cdp && has_remote_cdp) {
                Ok(())
            } else {
                Err(TabloomError::UnsupportedPlatformFeature {
                    platform: platform.as_str().to_string(),
                    feature: "local_cdp (provide a remote ws:// CDP endpoint on Android)"
                        .to_string(),
                })
            }
        }
        EngineMode::DedicatedWindow => {
            if caps.supports_dedicated_browser || (caps.supports_remote_cdp && has_remote_cdp) {
                Ok(())
            } else {
                Err(TabloomError::UnsupportedPlatformFeature {
                    platform: platform.as_str().to_string(),
                    feature: "dedicated_browser".to_string(),
                })
            }
        }
    }
}
