use std::sync::atomic::{AtomicUsize, Ordering};
use url::Url;

use crate::config::{ProxyPoolConfig, ProxyRotation};
use crate::error::{Result, TabloomError};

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
            let parsed = Url::parse(&normalized)
                .map_err(|e| TabloomError::InvalidProxy(trimmed.to_string(), e.to_string()))?;
            let scheme = parsed.scheme();
            if !matches!(scheme, "http" | "https" | "socks5" | "socks5h") {
                return Err(TabloomError::InvalidProxy(
                    trimmed.to_string(),
                    format!("unsupported proxy scheme '{scheme}'"),
                ));
            }
            if parsed.host_str().is_none() {
                return Err(TabloomError::InvalidProxy(
                    trimmed.to_string(),
                    "proxy URL must include a host".to_string(),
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
