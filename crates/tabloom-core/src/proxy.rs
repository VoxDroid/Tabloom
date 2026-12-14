use std::sync::atomic::{AtomicUsize, Ordering};
use url::Url;

use crate::config::{ProxyPoolConfig, ProxyRotation};
use crate::error::{Result, TabloomError};

/// Redact any embedded `user:pass@` credentials from a URL or proxy string before logging or display.
pub fn redact_url_credentials(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Ok(mut parsed) = Url::parse(trimmed) {
        if !parsed.username().is_empty() || parsed.password().is_some() {
            let _ = parsed.set_username("***");
            let _ = parsed.set_password(None);
            return parsed.to_string();
        }
        return trimmed.to_string();
    }
    if let Some((scheme_and_creds, rest)) = trimmed.split_once('@') {
        if let Some((scheme, _creds)) = scheme_and_creds.split_once("://") {
            return format!("{scheme}://***@{rest}");
        }
        return format!("***@{rest}");
    }
    trimmed.to_string()
}

/// Validates and selects proxies across concurrent workers.
#[derive(Debug)]
pub struct ProxySelector {
    rotation: ProxyRotation,
    proxies: Vec<String>,
    cursor: AtomicUsize,
}

impl ProxySelector {
    pub fn from_config(config: &ProxyPoolConfig) -> Result<Option<Self>> {
        if !config.enabled {
            return Ok(None);
        }
        let mut validated = Vec::new();
        for raw in &config.proxies {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            let normalized = if trimmed.contains("://") {
                trimmed.to_string()
            } else {
                format!("http://{trimmed}")
            };
            let safe_display = redact_url_credentials(trimmed);
            let parsed = Url::parse(&normalized)
                .map_err(|e| TabloomError::InvalidProxy(safe_display.clone(), e.to_string()))?;
            let scheme = parsed.scheme();
            if !matches!(scheme, "http" | "https" | "socks5" | "socks5h") {
                return Err(TabloomError::InvalidProxy(
                    safe_display,
                    format!("unsupported proxy scheme '{scheme}'"),
                ));
            }
            if parsed.host_str().is_none_or(str::is_empty) {
                return Err(TabloomError::InvalidProxy(
                    safe_display,
                    "proxy URL must include a host".to_string(),
                ));
            }
            if parsed.port() == Some(0) {
                return Err(TabloomError::InvalidProxy(
                    safe_display,
                    "proxy port must not be 0".to_string(),
                ));
            }
            validated.push(normalized);
        }
        if validated.is_empty() {
            return Err(TabloomError::InvalidConfig(
                "proxy pool is enabled but contains no valid proxy addresses".to_string(),
            ));
        }
        Ok(Some(Self {
            rotation: config.rotation,
            proxies: validated,
            cursor: AtomicUsize::new(0),
        }))
    }

    pub fn proxies(&self) -> &[String] {
        &self.proxies
    }

    pub fn select(&self, worker_id: usize, cycle: u64) -> &str {
        let len = self.proxies.len();
        let idx = match self.rotation {
            ProxyRotation::RoundRobin => self.cursor.fetch_add(1, Ordering::Relaxed) % len,
            ProxyRotation::StickyPerWorker => worker_id % len,
            ProxyRotation::Random => {
                let mix = ((worker_id as u64).wrapping_mul(2862933555777941757))
                    .wrapping_add(cycle.wrapping_mul(3037000493));
                (mix as usize) % len
            }
        };
        &self.proxies[idx]
    }

    pub fn len(&self) -> usize {
        self.proxies.len()
    }

    pub fn is_empty(&self) -> bool {
        self.proxies.is_empty()
    }
}
