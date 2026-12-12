# Tabloom Changelog

All notable changes to **Tabloom** (formerly *Advanced Tab Manager*) are documented in this file.

## v2.0.0-beta.1 (2026-12-12)

Complete ground-up architectural revamp from Python/PyQt6/Selenium to **Tauri v2 + Svelte 5 + Rust**, engineered for 100x+ concurrency, small memory footprint, and cross-platform reach.

### Added
- **3-Tier Rust Async Engine (`crates/tabloom-core`)**:
  - `http_turbo` (`reqwest` + `tokio`) pure async worker pool capable of 1,000+ concurrent cycles.
  - `pooled_cdp` (`tokio-tungstenite`) direct WebSocket Chrome DevTools Protocol multiplexer with isolated `BrowserContext`s, resource blocking (`Network.setBlockedURLs`), custom User-Agent overrides, proxy pool rotation (`round_robin`, `random`, `per_worker`), and no-code action recipes (`navigate`, `wait`, `click`, `scroll`, `eval_js`).
  - `dedicated_window` mode and Android **Remote CDP Bridge** (`ws://` / `wss://`).
- **Live Telemetry & Auto-Throttle Guardrails**: Real-time CPU/RAM monitoring via `sysinfo` with automatic worker throttling.
- **Headless VPS CLI (`crates/tabloom-cli`)**: Standalone `tabloom-cli` (`info`, `run`, `run-profile`) for 24/7 server execution.
- **Cel-Shaded Studio Instrument UI (`src/App.svelte`)**: Svelte 5 interface with 7 workspaces (`Deck`, `Profiles`, `Engine`, `Telemetry`, `Logs`, `Settings`, `About`), bold ink outlines, cel-offset shadows, and drafting dot-grid canvas.
- **Headless Blender Icon Pipeline (`scripts/blender/render_icons.py`)**: 15 custom flat 2D cel-shaded studio icons + app emblem exported for Windows (`.ico`), macOS (`.icns`), Linux (`.png`), and Android (`mipmap-*` adaptive densities).
- **Full v1 Feature Parity & Migration**: All 6 themes (`dark_navy`, `light_blue`, `dark_green`, `light_green`, `soft_pink`, `soft_lavender`), all 5 languages (`en`, `ja`, `ko`, `zh`, `fil`), all 9 Chromium flags, and automatic v1 JSON settings import.
- **100% Test Coverage & Cross-Platform Release CI**:
  - `ci-v2.yml` enforcing 100.00% Rust line coverage (`--fail-under-lines 100`), 100% Svelte Vitest coverage, zero Clippy warnings, and Tauri v2 checks across Linux, macOS, and Windows.
  - `release-v2.yml` building Windows (`.msi`, `-setup.exe`), macOS (`.dmg`, `.app.tar.gz`), Linux (`.AppImage`, `.deb`, `.rpm`), Android (`.apk`), and headless CLI binaries.

### Changed
- Renamed project from **Advanced Tab Manager** to **Tabloom**.
- Switched legacy v1 Python workflow (`.github/workflows/build.yml`) to manual `workflow_dispatch`.

---

## v1.4.0 (2026-02-19) — Legacy Advanced Tab Manager

A maintenance release focused on driver reliability (macOS Apple Silicon fixes), internationalization, modular refactors, and improved browser options.

### Added
- Full translation support for UI and log messages (English, Japanese, Korean, Chinese, Filipino).
- Advanced browser options and an integrated Proxy Test UI (`ProxyTestThread`).
- Firefox automation support via Selenium (service + driver handling).
- Driver verification and fallback utilities (`_verify_executable`, `_install_driver`).

### Fixed
- Detected and gracefully handled `Exec format error` for driver binaries on Apple Silicon with clearer error reporting.
- Guarded accesses to `Service.process` during start/stop/cleanup to avoid runtime warnings and crashes.
- Linux connection-stability improvements and more robust WebDriver retry handling.
- Fixed `resource_path` resolution from the project root.

### Changed / Refactored
- Refactored translations into external files and modularized main app components.
- Improved driver/process cleanup and logging for reliable shutdowns.

## v1.2.0 (2025-04-12) — Legacy Advanced Tab Manager
- Added version checking.
- Added Briefcase packaging integrations.