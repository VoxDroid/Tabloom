use std::collections::HashSet;
use std::fmt;

use serde::{Deserialize, Serialize};
use url::Url;

use crate::error::{Result, TabloomError};
use crate::proxy::{redact_url_credentials, ProxySelector};

const MAX_TIMING_MS: u64 = 300_000;
const MAX_USER_AGENT_LEN: usize = 1024;
const MAX_PROFILE_ID_LEN: usize = 128;
pub const MAX_SETTINGS_JSON_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_PROFILES: usize = 64;
pub const MAX_URLS: usize = 1_000;
pub const MAX_USER_AGENTS: usize = 1_000;
pub const MAX_RECIPE_STEPS: usize = 128;
pub const MAX_EXTRA_ARGS: usize = 64;
pub const MAX_CUSTOM_PATTERNS: usize = 256;

/// Execution engine tier for Tabloom v2.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EngineMode {
    /// Pure Rust async HTTP engine (reqwest + tokio): 1,000+ concurrent workers.
    HttpTurbo,
    /// Pooled WebSocket CDP multiplexing isolated BrowserContexts: 100+ concurrent tabs.
    #[default]
    PooledCdp,
    /// Classic 1-browser-per-instance or remote CDP attach mode.
    DedicatedWindow,
}

/// All 6 legacy themes preserved and upgraded as Cel-Shaded Studio Instrument palettes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeId {
    #[default]
    DarkNavy,
    LightBlue,
    DarkGreen,
    LightGreen,
    SoftPink,
    SoftLavender,
}

impl ThemeId {
    /// Map legacy v1 numeric combo index (0..=5) to ThemeId.
    pub fn from_legacy_index(idx: i64) -> Self {
        match idx {
            1 => Self::LightBlue,
            2 => Self::DarkGreen,
            3 => Self::LightGreen,
            4 => Self::SoftPink,
            5 => Self::SoftLavender,
            _ => Self::DarkNavy,
        }
    }
}

/// All 5 legacy interface languages preserved.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    #[default]
    En,
    Ja,
    Ko,
    Zh,
    Fil,
}

impl Language {
    /// Map legacy v1 numeric combo index (0..=4) to Language.
    pub fn from_legacy_index(idx: i64) -> Self {
        match idx {
            1 => Self::Ja,
            2 => Self::Ko,
            3 => Self::Zh,
            4 => Self::Fil,
            _ => Self::En,
        }
    }
}

/// Strategy for assigning proxies from a proxy pool across concurrent workers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProxyRotation {
    #[default]
    RoundRobin,
    StickyPerWorker,
    Random,
}

/// Proxy pool configuration supporting single legacy proxy or multi-proxy rotation.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProxyPoolConfig {
    pub enabled: bool,
    pub rotation: ProxyRotation,
    pub proxies: Vec<String>,
}

impl fmt::Debug for ProxyPoolConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let redacted: Vec<String> = self
            .proxies
            .iter()
            .map(|p| redact_url_credentials(p))
            .collect();
        f.debug_struct("ProxyPoolConfig")
            .field("enabled", &self.enabled)
            .field("rotation", &self.rotation)
            .field("proxies", &redacted)
            .finish()
    }
}

impl Default for ProxyPoolConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            rotation: ProxyRotation::RoundRobin,
            proxies: Vec::new(),
        }
    }
}

/// CDP resource blocking switches to cut per-tab RAM & bandwidth by 60-80%.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceBlockConfig {
    pub block_images: bool,
    pub block_media: bool,
    pub block_fonts: bool,
    pub block_stylesheets: bool,
    pub block_trackers: bool,
    pub custom_patterns: Vec<String>,
}

impl Default for ResourceBlockConfig {
    fn default() -> Self {
        Self {
            block_images: true,
            block_media: true,
            block_fonts: true,
            block_stylesheets: false,
            block_trackers: true,
            custom_patterns: Vec::new(),
        }
    }
}

fn push_ext_patterns(patterns: &mut Vec<String>, exts: &[&str]) {
    for ext in exts {
        patterns.push(format!("*.{ext}"));
        patterns.push(format!("*.{ext}?*"));
    }
}

impl ResourceBlockConfig {
    /// Compile active resource block toggles into CDP `Network.setBlockedURLs` wildcard patterns.
    pub fn to_cdp_patterns(&self) -> Vec<String> {
        let mut patterns = Vec::new();
        if self.block_images {
            push_ext_patterns(
                &mut patterns,
                &["png", "jpg", "jpeg", "gif", "webp", "svg", "ico", "avif"],
            );
        }
        if self.block_media {
            push_ext_patterns(
                &mut patterns,
                &["mp4", "webm", "mp3", "wav", "ogg", "m3u8", "m4s", "ts"],
            );
        }
        if self.block_fonts {
            push_ext_patterns(&mut patterns, &["woff", "woff2", "ttf", "otf", "eot"]);
        }
        if self.block_stylesheets {
            push_ext_patterns(&mut patterns, &["css"]);
        }
        if self.block_trackers {
            patterns.extend(
                [
                    "*google-analytics.com*",
                    "*googletagmanager.com*",
                    "*doubleclick.net*",
                    "*facebook.net*",
                ]
                .into_iter()
                .map(String::from),
            );
        }
        for pat in &self.custom_patterns {
            let trimmed = pat.trim();
            if !trimmed.is_empty() {
                patterns.push(trimmed.to_string());
            }
        }
        patterns
    }
}

/// All 9 legacy Chrome flags preserved + custom CLI arguments.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowserFlags {
    pub headless: bool,
    pub disable_gpu: bool,
    pub incognito: bool,
    pub disable_extensions: bool,
    pub start_maximized: bool,
    pub disable_notifications: bool,
    pub disable_web_security: bool,
    pub no_sandbox: bool,
    pub disable_dev_shm: bool,
    pub extra_args: Vec<String>,
}

impl Default for BrowserFlags {
    fn default() -> Self {
        Self {
            headless: true,
            disable_gpu: true,
            incognito: true,
            disable_extensions: true,
            start_maximized: false,
            disable_notifications: true,
            disable_web_security: false,
            no_sandbox: false,
            disable_dev_shm: true,
            extra_args: Vec::new(),
        }
    }
}

impl BrowserFlags {
    /// Convert flags into Chromium CLI arguments.
    pub fn to_cli_args(&self) -> Vec<String> {
        let mut args = Vec::new();
        if self.headless {
            args.push("--headless=new".to_string());
        }
        if self.disable_gpu {
            args.push("--disable-gpu".to_string());
        }
        if self.incognito {
            args.push("--incognito".to_string());
        }
        if self.disable_extensions {
            args.push("--disable-extensions".to_string());
        }
        if self.start_maximized {
            args.push("--start-maximized".to_string());
        }
        if self.disable_notifications {
            args.push("--disable-notifications".to_string());
        }
        if self.disable_web_security {
            args.push("--disable-web-security".to_string());
        }
        if self.no_sandbox {
            args.push("--no-sandbox".to_string());
        }
        if self.disable_dev_shm {
            args.push("--disable-dev-shm-usage".to_string());
        }
        for extra in &self.extra_args {
            let trimmed = extra.trim();
            if !trimmed.is_empty() {
                args.push(trimmed.to_string());
            }
        }
        args
    }
}

/// Timing & humanized jitter controls per worker cycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimingConfig {
    pub interval_ms: u64,
    pub jitter_ms: u64,
    pub timeout_ms: u64,
}

impl Default for TimingConfig {
    fn default() -> Self {
        Self {
            interval_ms: 1000,
            jitter_ms: 0,
            timeout_ms: 10_000,
        }
    }
}

impl TimingConfig {
    /// Compute deterministic jittered delay for a given worker & cycle seed.
    pub fn effective_delay_ms(&self, worker_id: usize, cycle: u64) -> u64 {
        if self.jitter_ms == 0 {
            return self.interval_ms;
        }
        // Lightweight deterministic LCG-style spread across [interval - jitter, interval + jitter]
        let mix = ((worker_id as u64).wrapping_mul(6364136223846793005))
            .wrapping_add(cycle.wrapping_mul(1442695040888963407));
        let span = self.jitter_ms.saturating_mul(2).saturating_add(1);
        let offset = mix % span;
        self.interval_ms
            .saturating_sub(self.jitter_ms)
            .saturating_add(offset)
    }
}

/// No-code lightweight action recipe step for CDP mode.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ActionStep {
    WaitMs { ms: u64 },
    ScrollY { pixels: i32 },
    ClickSelector { selector: String },
    AssertText { text: String },
}

/// Smart auto-throttling guardrails to prevent OOM/CPU starvation at 100x+ concurrency.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct GuardrailConfig {
    pub auto_throttle: bool,
    pub max_ram_percent: f32,
    pub max_cpu_percent: f32,
}

impl Default for GuardrailConfig {
    fn default() -> Self {
        Self {
            auto_throttle: true,
            max_ram_percent: 85.0,
            max_cpu_percent: 90.0,
        }
    }
}

impl GuardrailConfig {
    pub fn validate(&self) -> Result<()> {
        if !self.max_ram_percent.is_finite() || !(1.0..=100.0).contains(&self.max_ram_percent) {
            return Err(TabloomError::InvalidConfig(
                "max_ram_percent must be between 1 and 100".to_string(),
            ));
        }
        if !self.max_cpu_percent.is_finite() || !(1.0..=100.0).contains(&self.max_cpu_percent) {
            return Err(TabloomError::InvalidConfig(
                "max_cpu_percent must be between 1 and 100".to_string(),
            ));
        }
        Ok(())
    }
}

/// A saved job profile supporting multi-URL queues and up to 10,000 concurrent workers.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct JobProfile {
    pub id: String,
    pub name: String,
    pub urls: Vec<String>,
    /// 0 means infinite cycles until stopped.
    pub iterations: u64,
    /// Number of concurrent workers (1..=10_000).
    pub concurrency: usize,
    pub engine_mode: EngineMode,
    pub cdp_endpoint: Option<String>,
    pub timing: TimingConfig,
    pub user_agents: Vec<String>,
    pub proxy_pool: ProxyPoolConfig,
    pub resource_block: ResourceBlockConfig,
    pub browser_flags: BrowserFlags,
    pub recipe: Vec<ActionStep>,
}

impl fmt::Debug for JobProfile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let redacted_urls: Vec<String> = self
            .urls
            .iter()
            .map(|u| redact_url_credentials(u))
            .collect();
        let redacted_cdp = self.cdp_endpoint.as_deref().map(redact_url_credentials);
        f.debug_struct("JobProfile")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("urls", &redacted_urls)
            .field("iterations", &self.iterations)
            .field("concurrency", &self.concurrency)
            .field("engine_mode", &self.engine_mode)
            .field("cdp_endpoint", &redacted_cdp)
            .field("timing", &self.timing)
            .field("user_agents", &self.user_agents)
            .field("proxy_pool", &self.proxy_pool)
            .field("resource_block", &self.resource_block)
            .field("browser_flags", &self.browser_flags)
            .field("recipe", &self.recipe)
            .finish()
    }
}

impl Default for JobProfile {
    fn default() -> Self {
        Self {
            id: "default".to_string(),
            name: "Default Studio Deck".to_string(),
            urls: vec!["https://example.com".to_string()],
            iterations: 0,
            concurrency: 10,
            engine_mode: EngineMode::HttpTurbo,
            cdp_endpoint: None,
            timing: TimingConfig::default(),
            user_agents: Vec::new(),
            proxy_pool: ProxyPoolConfig::default(),
            resource_block: ResourceBlockConfig::default(),
            browser_flags: BrowserFlags::default(),
            recipe: Vec::new(),
        }
    }
}

fn has_ascii_control_chars(s: &str) -> bool {
    s.bytes().any(|b| b < 0x20 || b == 0x7f)
}

fn is_blocked_browser_flag(arg: &str) -> bool {
    let name = arg.split('=').next().unwrap_or(arg);
    matches!(
        name.to_ascii_lowercase().as_str(),
        "--renderer-cmd-prefix"
            | "--gpu-launcher"
            | "--utility-cmd-prefix"
            | "--ppapi-plugin-launcher"
            | "--load-extension"
    )
}

impl JobProfile {
    /// Validate profile constraints before launching workers.
    pub fn validate(&self) -> Result<()> {
        if self.urls.is_empty() || self.urls.len() > MAX_URLS {
            return Err(TabloomError::InvalidConfig(format!(
                "urls must contain between 1 and {MAX_URLS} target URLs"
            )));
        }
        if self.user_agents.len() > MAX_USER_AGENTS {
            return Err(TabloomError::InvalidConfig(format!(
                "user_agents must not exceed {MAX_USER_AGENTS} entries"
            )));
        }
        if self.recipe.len() > MAX_RECIPE_STEPS {
            return Err(TabloomError::InvalidConfig(format!(
                "recipe must not exceed {MAX_RECIPE_STEPS} steps"
            )));
        }
        if self.browser_flags.extra_args.len() > MAX_EXTRA_ARGS {
            return Err(TabloomError::InvalidConfig(format!(
                "browser_flags extra_args must not exceed {MAX_EXTRA_ARGS} entries"
            )));
        }
        if self.resource_block.custom_patterns.len() > MAX_CUSTOM_PATTERNS {
            return Err(TabloomError::InvalidConfig(format!(
                "resource_block custom_patterns must not exceed {MAX_CUSTOM_PATTERNS} entries"
            )));
        }
        for raw in &self.urls {
            let safe_display = redact_url_credentials(raw);
            if has_ascii_control_chars(raw) {
                return Err(TabloomError::InvalidUrl(
                    safe_display,
                    "URL contains invalid control characters".to_string(),
                ));
            }
            let parsed = Url::parse(raw)
                .map_err(|e| TabloomError::InvalidUrl(safe_display.clone(), e.to_string()))?;
            if parsed.scheme() != "http" && parsed.scheme() != "https" {
                return Err(TabloomError::InvalidUrl(
                    safe_display,
                    "only http and https URLs are supported".to_string(),
                ));
            }
            if parsed.port() == Some(0) {
                return Err(TabloomError::InvalidUrl(
                    safe_display,
                    "URL port must not be 0".to_string(),
                ));
            }
        }
        if self.concurrency == 0 || self.concurrency > 10_000 {
            return Err(TabloomError::InvalidConfig(
                "concurrency must be between 1 and 10000".to_string(),
            ));
        }
        if self.timing.timeout_ms == 0 || self.timing.timeout_ms > MAX_TIMING_MS {
            return Err(TabloomError::InvalidConfig(format!(
                "timeout_ms must be between 1 and {MAX_TIMING_MS}"
            )));
        }
        if self.timing.interval_ms > MAX_TIMING_MS || self.timing.jitter_ms > MAX_TIMING_MS {
            return Err(TabloomError::InvalidConfig(format!(
                "interval_ms and jitter_ms must not exceed {MAX_TIMING_MS}"
            )));
        }
        for ua in &self.user_agents {
            if ua.trim().is_empty() {
                continue;
            }
            if ua.len() > MAX_USER_AGENT_LEN || !ua.bytes().all(|b| (0x20..=0x7e).contains(&b)) {
                return Err(TabloomError::InvalidConfig(
                    "user_agent must be printable ASCII and <= 1024 bytes".to_string(),
                ));
            }
        }
        for pat in &self.resource_block.custom_patterns {
            if pat.len() > MAX_USER_AGENT_LEN || has_ascii_control_chars(pat) {
                return Err(TabloomError::InvalidConfig(
                    "resource_block custom_patterns must be <= 1024 bytes and free of control characters"
                        .to_string(),
                ));
            }
        }
        for step in &self.recipe {
            match step {
                ActionStep::WaitMs { ms } if *ms > MAX_TIMING_MS => {
                    return Err(TabloomError::InvalidConfig(format!(
                        "recipe wait_ms must not exceed {MAX_TIMING_MS}"
                    )));
                }
                ActionStep::ClickSelector { selector }
                    if selector.trim().is_empty()
                        || selector.len() > MAX_USER_AGENT_LEN
                        || has_ascii_control_chars(selector) =>
                {
                    return Err(TabloomError::InvalidConfig(
                        "recipe click_selector must be non-empty, <= 1024 bytes, and free of control characters"
                            .to_string(),
                    ));
                }
                ActionStep::AssertText { text }
                    if text.trim().is_empty()
                        || text.len() > MAX_USER_AGENT_LEN
                        || has_ascii_control_chars(text) =>
                {
                    return Err(TabloomError::InvalidConfig(
                        "recipe assert_text must be non-empty, <= 1024 bytes, and free of control characters"
                            .to_string(),
                    ));
                }
                _ => {}
            }
        }
        for arg in &self.browser_flags.extra_args {
            let trimmed = arg.trim();
            if !trimmed.starts_with("--")
                || arg.len() > MAX_USER_AGENT_LEN
                || has_ascii_control_chars(arg)
                || is_blocked_browser_flag(trimmed)
            {
                return Err(TabloomError::InvalidConfig(
                    "browser_flags extra_args must start with '--', be <= 1024 bytes, free of control characters, and not use blocked launcher/extension flags"
                        .to_string(),
                ));
            }
        }
        ProxySelector::from_config(&self.proxy_pool)?;
        if let Some(ep) = &self.cdp_endpoint {
            let safe_display = redact_url_credentials(ep);
            if has_ascii_control_chars(ep) {
                return Err(TabloomError::InvalidUrl(
                    safe_display,
                    "CDP endpoint must not contain control characters".to_string(),
                ));
            }
            let parsed = Url::parse(ep).map_err(|e| {
                TabloomError::InvalidUrl(
                    safe_display.clone(),
                    crate::proxy::redact_urls_in_text(&e.to_string()),
                )
            })?;
            if parsed.scheme() != "ws" && parsed.scheme() != "wss" {
                return Err(TabloomError::InvalidUrl(
                    safe_display,
                    "CDP endpoint must use ws:// or wss://".to_string(),
                ));
            }
            if parsed.port() == Some(0) {
                return Err(TabloomError::InvalidUrl(
                    safe_display,
                    "CDP endpoint port must not be 0".to_string(),
                ));
            }
        }
        Ok(())
    }

    /// Pick the URL assigned to a worker & cycle (round-robin across multi-URL queues).
    pub fn url_for(&self, worker_id: usize, cycle: u64) -> &str {
        if self.urls.is_empty() {
            return "";
        }
        let idx = ((worker_id as u64).wrapping_add(cycle) % (self.urls.len() as u64)) as usize;
        &self.urls[idx]
    }

    /// Pick an optional User-Agent string for a worker (round-robin if multiple configured).
    pub fn user_agent_for(&self, worker_id: usize) -> Option<&str> {
        if self.user_agents.is_empty() {
            None
        } else {
            let ua = self.user_agents[worker_id % self.user_agents.len()].trim();
            if ua.is_empty() {
                None
            } else {
                Some(ua)
            }
        }
    }
}

/// Complete Tabloom v2 application settings (compatible with JSON import/export & v1 migration).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppSettings {
    pub theme: ThemeId,
    pub language: Language,
    pub font_size: u16,
    pub autostart: bool,
    pub lock_window_size: bool,
    pub guardrails: GuardrailConfig,
    pub active_profile_id: String,
    pub profiles: Vec<JobProfile>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: ThemeId::DarkNavy,
            language: Language::En,
            font_size: 13,
            autostart: false,
            lock_window_size: false,
            guardrails: GuardrailConfig::default(),
            active_profile_id: "default".to_string(),
            profiles: vec![JobProfile::default()],
        }
    }
}

impl AppSettings {
    pub fn validate(&self) -> Result<()> {
        if self.profiles.is_empty() || self.profiles.len() > MAX_PROFILES {
            return Err(TabloomError::InvalidConfig(format!(
                "settings must include between 1 and {MAX_PROFILES} profiles"
            )));
        }
        if !(10..=24).contains(&self.font_size) {
            return Err(TabloomError::InvalidConfig(
                "font_size must be between 10 and 24".to_string(),
            ));
        }
        self.guardrails.validate()?;
        let mut seen_ids = HashSet::with_capacity(self.profiles.len());
        for p in &self.profiles {
            if p.id.trim().is_empty()
                || p.id.len() > MAX_PROFILE_ID_LEN
                || has_ascii_control_chars(&p.id)
            {
                return Err(TabloomError::InvalidConfig(
                    "profile id must be non-empty, <= 128 bytes, and free of control characters"
                        .to_string(),
                ));
            }
            if !seen_ids.insert(p.id.as_str()) {
                return Err(TabloomError::InvalidConfig(format!(
                    "duplicate profile id '{}'",
                    p.id
                )));
            }
        }
        if !seen_ids.contains(self.active_profile_id.as_str()) {
            return Err(TabloomError::InvalidConfig(
                "active_profile_id does not match any configured profile".to_string(),
            ));
        }
        for p in &self.profiles {
            p.validate()?;
        }
        Ok(())
    }

    pub fn to_json(&self) -> Result<String> {
        Ok(serde_json::to_string_pretty(self)?)
    }

    pub fn from_json(raw: &str) -> Result<Self> {
        if raw.len() > MAX_SETTINGS_JSON_BYTES {
            return Err(TabloomError::InvalidConfig(
                "settings JSON payload exceeds maximum allowed size".to_string(),
            ));
        }
        let settings: Self = serde_json::from_str(raw)?;
        settings.validate()?;
        Ok(settings)
    }

    /// Migrate a legacy Advanced Tab Manager v1 exported JSON settings file into Tabloom v2.
    pub fn from_legacy_v1_json(raw: &str) -> Result<Self> {
        if raw.len() > MAX_SETTINGS_JSON_BYTES {
            return Err(TabloomError::InvalidConfig(
                "legacy settings JSON payload exceeds maximum allowed size".to_string(),
            ));
        }
        let val: serde_json::Value = serde_json::from_str(raw)?;
        let obj = val.as_object().ok_or_else(|| {
            TabloomError::InvalidConfig("legacy settings must be a JSON object".to_string())
        })?;

        let get_bool = |k: &str, def: bool| -> bool {
            obj.get(k)
                .and_then(|v| {
                    v.as_bool().or_else(|| {
                        v.as_str()
                            .and_then(|s| match s.trim().to_ascii_lowercase().as_str() {
                                "true" | "1" => Some(true),
                                "false" | "0" => Some(false),
                                _ => None,
                            })
                    })
                })
                .unwrap_or(def)
        };
        let get_u64 = |k: &str, def: u64| -> u64 {
            obj.get(k)
                .and_then(|v| {
                    v.as_u64()
                        .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
                })
                .unwrap_or(def)
        };
        let get_str = |k: &str, def: &str| -> String {
            obj.get(k)
                .and_then(|v| v.as_str())
                .unwrap_or(def)
                .to_string()
        };

        let url = get_str("url", "https://example.com");
        let iterations = get_u64("iterations", 0);
        let interval_sec = get_u64("interval", 1);
        let instances = get_u64("instances", 1).clamp(1, 10_000) as usize;
        let theme = ThemeId::from_legacy_index(get_u64("theme", 0) as i64);
        let language = Language::from_legacy_index(get_u64("language", 0) as i64);
        let font_size = get_u64("font_size", 12).clamp(10, 24) as u16;
        let ua = get_str("user_agent", "");
        let use_proxy = get_bool("use_proxy", false);
        let proxy_addr = get_str("proxy_address", "");

        let profile = JobProfile {
            id: "migrated-v1".to_string(),
            name: "Migrated v1 Profile".to_string(),
            urls: vec![url],
            iterations,
            concurrency: instances,
            engine_mode: EngineMode::HttpTurbo,
            cdp_endpoint: None,
            timing: TimingConfig {
                interval_ms: interval_sec.saturating_mul(1000).min(MAX_TIMING_MS),
                jitter_ms: 0,
                timeout_ms: 10_000,
            },
            user_agents: if ua.trim().is_empty() {
                Vec::new()
            } else {
                vec![ua]
            },
            proxy_pool: ProxyPoolConfig {
                enabled: use_proxy && !proxy_addr.trim().is_empty(),
                rotation: ProxyRotation::RoundRobin,
                proxies: if proxy_addr.trim().is_empty() {
                    Vec::new()
                } else {
                    vec![proxy_addr]
                },
            },
            resource_block: ResourceBlockConfig::default(),
            browser_flags: BrowserFlags {
                headless: get_bool("headless", false),
                disable_gpu: get_bool("disable_gpu", false),
                incognito: get_bool("incognito", false),
                disable_extensions: get_bool("disable_extensions", false),
                start_maximized: get_bool("start_maximized", false),
                disable_notifications: get_bool("disable_notifications", false),
                disable_web_security: get_bool("disable_web_security", false),
                no_sandbox: get_bool("no_sandbox", false),
                disable_dev_shm: get_bool("disable_dev_shm", false),
                extra_args: Vec::new(),
            },
            recipe: Vec::new(),
        };

        let settings = Self {
            theme,
            language,
            font_size,
            autostart: get_bool("autostart", false),
            lock_window_size: get_bool("lock_window_size", true),
            guardrails: GuardrailConfig::default(),
            active_profile_id: "migrated-v1".to_string(),
            profiles: vec![profile],
        };
        settings.validate()?;
        Ok(settings)
    }
}
