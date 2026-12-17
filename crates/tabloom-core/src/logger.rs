use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

pub(crate) fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum LogLevel {
    Debug,
    Info,
    Warn,
    Error,
}

impl LogLevel {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Debug => "DEBUG",
            Self::Info => "INFO",
            Self::Warn => "WARN",
            Self::Error => "ERROR",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogEntry {
    pub id: u64,
    pub timestamp_ms: u64,
    pub level: LogLevel,
    pub worker_id: Option<usize>,
    pub message: String,
}

#[derive(Debug)]
struct InnerLogBuffer {
    next_id: u64,
    capacity: usize,
    entries: VecDeque<LogEntry>,
}

/// Thread-safe bounded ring-buffer logger designed for 100+ concurrent workers.
#[derive(Debug, Clone)]
pub struct LogBuffer {
    inner: Arc<Mutex<InnerLogBuffer>>,
}

impl LogBuffer {
    pub fn new(capacity: usize) -> Self {
        let cap = capacity.max(1);
        Self {
            inner: Arc::new(Mutex::new(InnerLogBuffer {
                next_id: 1,
                capacity: cap,
                entries: VecDeque::with_capacity(cap),
            })),
        }
    }

    pub fn push(
        &self,
        level: LogLevel,
        worker_id: Option<usize>,
        message: impl Into<String>,
    ) -> LogEntry {
        let timestamp_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let redacted = crate::proxy::redact_urls_in_text(&message.into());
        let mut guard = lock_unpoisoned(&self.inner);
        let id = guard.next_id;
        guard.next_id += 1;
        let entry = LogEntry {
            id,
            timestamp_ms,
            level,
            worker_id,
            message: redacted,
        };
        if guard.entries.len() == guard.capacity {
            guard.entries.pop_front();
        }
        guard.entries.push_back(entry.clone());
        entry
    }

    pub fn query(
        &self,
        level_filter: Option<LogLevel>,
        worker_filter: Option<usize>,
        search: Option<&str>,
    ) -> Vec<LogEntry> {
        let needle = search.map(str::to_lowercase);
        let guard = lock_unpoisoned(&self.inner);
        guard
            .entries
            .iter()
            .filter(|e| level_filter.is_none_or(|lvl| e.level == lvl))
            .filter(|e| worker_filter.is_none_or(|wid| e.worker_id == Some(wid)))
            .filter(|e| {
                needle
                    .as_ref()
                    .is_none_or(|q| e.message.to_lowercase().contains(q))
            })
            .cloned()
            .collect()
    }

    pub fn clear(&self) {
        let mut guard = lock_unpoisoned(&self.inner);
        guard.entries.clear();
    }

    pub fn len(&self) -> usize {
        lock_unpoisoned(&self.inner).entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn export_text(&self) -> String {
        let guard = lock_unpoisoned(&self.inner);
        guard
            .entries
            .iter()
            .map(|e| {
                let wk = e
                    .worker_id
                    .map(|w| format!("W{w}"))
                    .unwrap_or_else(|| "SYS".to_string());
                format!(
                    "[{}][{}][{}] {}",
                    e.timestamp_ms,
                    e.level.as_str(),
                    wk,
                    e.message
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}
