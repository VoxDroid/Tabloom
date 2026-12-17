use serde::{Deserialize, Serialize};
use sysinfo::{Disks, System};

use crate::config::GuardrailConfig;

/// Real-time host telemetry snapshot (replaces Python psutil).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SystemMetrics {
    pub cpu_percent: f32,
    pub ram_used_mb: u64,
    pub ram_total_mb: u64,
    pub ram_percent: f32,
    pub disk_used_gb: f32,
    pub disk_total_gb: f32,
    pub disk_percent: f32,
}

/// Auto-throttle decision returned by guardrail evaluation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThrottleDecision {
    Allow,
    ThrottleRam,
    ThrottleCpu,
}

fn sanitize_percent(val: f32) -> f32 {
    if val.is_finite() {
        val.clamp(0.0, 100.0)
    } else {
        0.0
    }
}

/// Evaluate whether the engine should throttle new cycles based on host telemetry.
pub fn evaluate_guardrails(
    metrics: &SystemMetrics,
    guardrails: &GuardrailConfig,
) -> ThrottleDecision {
    if !guardrails.auto_throttle {
        return ThrottleDecision::Allow;
    }
    if sanitize_percent(metrics.ram_percent) >= guardrails.max_ram_percent {
        return ThrottleDecision::ThrottleRam;
    }
    if sanitize_percent(metrics.cpu_percent) >= guardrails.max_cpu_percent {
        return ThrottleDecision::ThrottleCpu;
    }
    ThrottleDecision::Allow
}

/// Lightweight sysinfo-backed system telemetry collector.
pub struct TelemetryCollector {
    sys: System,
    disks: Disks,
}

impl Default for TelemetryCollector {
    fn default() -> Self {
        Self::new()
    }
}

impl TelemetryCollector {
    pub fn new() -> Self {
        let mut sys = System::new();
        sys.refresh_cpu_usage();
        sys.refresh_memory();
        let disks = Disks::new_with_refreshed_list();
        Self { sys, disks }
    }

    pub fn sample(&mut self) -> SystemMetrics {
        self.sys.refresh_cpu_usage();
        self.sys.refresh_memory();
        self.disks.refresh(true);

        let cpu_percent = sanitize_percent(self.sys.global_cpu_usage());
        let ram_total_bytes = self.sys.total_memory();
        let ram_used_bytes = self.sys.used_memory();
        let ram_total_mb = ram_total_bytes / (1024 * 1024);
        let ram_used_mb = ram_used_bytes / (1024 * 1024);
        let ram_percent = compute_percent(ram_used_bytes, ram_total_bytes);

        let (disk_total_bytes, disk_avail_bytes) =
            self.disks.iter().fold((0u64, 0u64), |(tot, av), d| {
                (
                    tot.saturating_add(d.total_space()),
                    av.saturating_add(d.available_space()),
                )
            });
        let disk_used_bytes = disk_total_bytes.saturating_sub(disk_avail_bytes);
        let gib = 1024.0_f32 * 1024.0 * 1024.0;
        let disk_total_gb = disk_total_bytes as f32 / gib;
        let disk_used_gb = disk_used_bytes as f32 / gib;
        let disk_percent = compute_percent(disk_used_bytes, disk_total_bytes);

        SystemMetrics {
            cpu_percent,
            ram_used_mb,
            ram_total_mb,
            ram_percent,
            disk_used_gb,
            disk_total_gb,
            disk_percent,
        }
    }
}

fn compute_percent(used: u64, total: u64) -> f32 {
    if total > 0 {
        (used as f32 / total as f32) * 100.0
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_compute_percent_and_sanitize() {
        assert_eq!(compute_percent(0, 0), 0.0);
        assert_eq!(compute_percent(10, 0), 0.0);
        assert_eq!(compute_percent(25, 100), 25.0);
        assert_eq!(sanitize_percent(f32::NAN), 0.0);
        assert_eq!(sanitize_percent(f32::INFINITY), 0.0);
        assert_eq!(sanitize_percent(-5.0), 0.0);
        assert_eq!(sanitize_percent(150.0), 100.0);
        assert_eq!(sanitize_percent(42.5), 42.5);
    }
}
