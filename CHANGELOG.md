# Tabloom Changelog

All notable changes to **Tabloom** (formerly *Advanced Tab Manager*) are documented in this file.

## v2.0.0-beta.1 (2026-12-12) — Latest

Complete ground-up architectural revamp from Python/PyQt6/Selenium to **Rust + Tauri v2 + Svelte 5**, engineered for 100x+ concurrency, small memory footprint, and cross-platform reach.

### Added
- **3-Tier Rust Async Engine (`crates/tabloom-core`)**:
  - `http_turbo` (`reqwest` + `tokio`) pure async worker pool capable of 1,000+ concurrent cycles.
  - `pooled_cdp` (`tokio-tungstenite`) direct WebSocket Chrome DevTools Protocol multiplexer with isolated `BrowserContext`s, resource blocking (`Network.setBlockedURLs`), custom User-Agent overrides, proxy pool rotation (`round_robin`, `random`, `per_worker`), and no-code action recipes (`navigate`, `wait`, `click`, `scroll`, `eval_js`).
  - `dedicated_window` mode and Android **Remote CDP Bridge** (`ws://` / `wss://`).
- **Live Telemetry & Auto-Throttle Guardrails**: Real-time CPU/RAM monitoring via `sysinfo` with automatic worker throttling.
- **Headless VPS CLI (`crates/tabloom-cli`)**: Standalone `tabloom-cli` (`info`, `run`, `run-profile`) for 24/7 server execution.
- **Cross-Platform UI (`src/App.svelte`)**: Svelte 5 interface with 7 workspaces (`Deck`, `Profiles`, `Engine`, `Telemetry`, `Logs`, `Settings`, `About`) and custom headless Blender-generated icons (`scripts/blender/render_icons.py`).
- **Full v1 Feature Parity & Migration**: All 6 themes (`dark_navy`, `light_blue`, `dark_green`, `light_green`, `soft_pink`, `soft_lavender`), all 5 languages (`en`, `ja`, `ko`, `zh`, `fil`), all 9 Chromium flags, and automatic v1 JSON settings import.
- **100% Test Coverage & Cross-Platform Release CI**:
  - `ci-v2.yml` enforcing 100.00% Rust line coverage (`--fail-under-lines 100`), 100% Svelte Vitest coverage, zero Clippy warnings, and Tauri v2 checks across Linux, macOS, and Windows.
  - `release-v2.yml` building Windows (`.msi`, `-setup.exe`), macOS (`.dmg`, `.app.tar.gz`), Linux (`.AppImage`, `.deb`, `.rpm`), Android (`.apk`), and headless CLI binaries.

### Changed
- Renamed project from **Advanced Tab Manager** to **Tabloom** and retired legacy v1 releases (`v1.1.0`–`v1.4.0`).
- Switched legacy v1 Python workflow (`.github/workflows/build.yml`) to manual `workflow_dispatch`.

---

## Legacy v1 Archive (Retired)

### v1.4.0 (2026-02-19)
- Added full UI/log translation support (EN, JA, KO, ZH, FIL), integrated Proxy Test UI, Firefox Selenium support, and macOS Apple Silicon driver verification fixes.

### v1.2.0 (2025-04-12)
- Added version checking and Briefcase packaging integrations.