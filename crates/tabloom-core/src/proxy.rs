use std::fmt;
use std::sync::atomic::{AtomicUsize, Ordering};
use url::{Host, Url};

use crate::config::{ProxyPoolConfig, ProxyRotation};
use crate::error::{Result, TabloomError};

pub const MAX_PROXIES: usize = 1_000;

/// Redact any embedded `user:pass@` credentials from a URL or proxy string before logging or display.
pub fn redact_url_credentials(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some((scheme, after_scheme)) = trimmed.split_once("://") {
        if let Ok(mut parsed) = Url::parse(trimmed) {
            if !parsed.username().is_empty() || parsed.password().is_some() {
                let _ = parsed.set_username("***");
                let _ = parsed.set_password(None);
                return parsed.to_string();
            }
            return trimmed.to_string();
        }
        let auth_end = after_scheme
            .find(['/', '?', '#'])
            .unwrap_or(after_scheme.len());
        let (authority, suffix) = after_scheme.split_at(auth_end);
        if let Some((_, host)) = authority.rsplit_once('@') {
            return format!("{scheme}://***@{host}{suffix}");
        }
        if let Some((_, host_and_suffix)) = after_scheme.rsplit_once('@') {
            return format!("{scheme}://***@{host_and_suffix}");
        }
        return trimmed.to_string();
    }
    if let Some((_, rest)) = trimmed.rsplit_once('@') {
        return format!("***@{rest}");
    }
    trimmed.to_string()
}

/// Redact credentials from any embedded `scheme://user:pass@host` URLs inside an arbitrary text or error message.
pub fn redact_urls_in_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(scheme_pos) = rest.find("://") {
        let before = &rest[..scheme_pos];
        let scheme_start = before
            .char_indices()
            .rev()
            .find(|(_, c)| !(c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')))
            .map_or(0, |(idx, c)| idx + c.len_utf8());
        out.push_str(&rest[..scheme_start]);
        let after_scheme = &rest[scheme_start..];
        let ws_end = after_scheme
            .find(char::is_whitespace)
            .unwrap_or(after_scheme.len());
        let token_end = if let Some(at_pos) = after_scheme[..ws_end].rfind('@') {
            after_scheme[at_pos..ws_end]
                .find([')', ']', '}', '"', '\'', ',', ';'])
                .map_or(ws_end, |rel| at_pos + rel)
        } else {
            after_scheme[..ws_end]
                .find([')', ']', '}', '"', '\'', ',', ';'])
                .unwrap_or(ws_end)
        };
        let token = &after_scheme[..token_end];
        out.push_str(&redact_url_credentials(token));
        rest = &after_scheme[token_end..];
    }
    out.push_str(rest);
    out
}

fn has_valid_scheme_prefix(s: &str) -> bool {
    let Some((scheme, _)) = s.split_once("://") else {
        return false;
    };
    let mut chars = scheme.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

/// Validates and selects proxies across concurrent workers.
pub struct ProxySelector {
    rotation: ProxyRotation,
    proxies: Vec<String>,
    cursor: AtomicUsize,
}

impl fmt::Debug for ProxySelector {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let redacted: Vec<String> = self
            .proxies
            .iter()
            .map(|p| redact_url_credentials(p))
            .collect();
        f.debug_struct("ProxySelector")
            .field("rotation", &self.rotation)
            .field("proxies", &redacted)
            .field("cursor", &self.cursor.load(Ordering::Relaxed))
            .finish()
    }
}

impl ProxySelector {
    pub fn from_config(config: &ProxyPoolConfig) -> Result<Option<Self>> {
        if !config.enabled {
            return Ok(None);
        }
        if config.proxies.len() > MAX_PROXIES {
            return Err(TabloomError::InvalidConfig(format!(
                "proxy pool must not exceed {MAX_PROXIES} entries"
            )));
        }
        let mut validated = Vec::new();
        for raw in &config.proxies {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            let normalized = if has_valid_scheme_prefix(trimmed) {
                trimmed.to_string()
            } else {
                format!("http://{trimmed}")
            };
            let safe_display = redact_url_credentials(trimmed);
            if trimmed.bytes().any(|b| b < 0x20 || b == 0x7f) {
                return Err(TabloomError::InvalidProxy(
                    safe_display,
                    "proxy URL must not contain ASCII control characters".to_string(),
                ));
            }
            let parsed = Url::parse(&normalized).map_err(|e| {
                TabloomError::InvalidProxy(
                    safe_display.clone(),
                    redact_urls_in_text(&e.to_string()),
                )
            })?;
            let scheme = parsed.scheme();
            if !matches!(scheme, "http" | "https" | "socks5" | "socks5h") {
                return Err(TabloomError::InvalidProxy(
                    safe_display,
                    format!("unsupported proxy scheme '{scheme}'"),
                ));
            }
            let Some(host) = parsed.host_str().filter(|h| !h.is_empty()) else {
                return Err(TabloomError::InvalidProxy(
                    safe_display,
                    "proxy URL must include a host".to_string(),
                ));
            };
            if Host::parse(host).is_err() {
                return Err(TabloomError::InvalidProxy(
                    safe_display,
                    "proxy URL contains an invalid host".to_string(),
                ));
            }
            if !matches!(parsed.path(), "" | "/")
                || parsed.query().is_some()
                || parsed.fragment().is_some()
            {
                return Err(TabloomError::InvalidProxy(
                    safe_display,
                    "proxy URL must not include a path, query, or fragment".to_string(),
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
                let mut mix = ((worker_id as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15))
                    .wrapping_add(cycle.wrapping_mul(0xbf58_476d_1ce4_e5b9));
                mix = (mix ^ (mix >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
                mix = (mix ^ (mix >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
                mix ^= mix >> 31;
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
