# Tabloom Changelog

All notable changes to **Tabloom** (formerly *Advanced Tab Manager*) are documented in this file.

## v2.0.1 (2026-12-17) — Latest

Hotfix release addressing all findings from the 10-subagent adversarial audit.

### Fixed & Hardened (`tabloom-core`, `tabloom-cli`, `src-tauri`, UI)
- **TLS Trust Store & Non-Retryable Failures**: Enabled `rustls-tls-native-roots` alongside `rustls-tls-webpki-roots` for `reqwest` and `tokio-tungstenite`, and excluded permanent TLS/certificate and DNS errors from retry loops and `shard_warmed` resets.
- **Retry-After Budget Guard & HTTP/1.1 Fallback**: Raised `MIN_RETRY_BUDGET_MS` to `500 ms` so `Retry-After` sleeps never exhaust the remaining budget into a guaranteed timeout, adjusted `attempt_timeout()` slicing so `fallback_http1` stays reachable at `timeout_ms = 5_000`, set `fallback_http1` to `pool_max = 0` for fresh sockets, and tuned HTTP/2 keep-alive (`10s` interval, `5s` timeout, `while_idle = true`).
- **Concurrency & Rapid Lifecycle**: Acquired `shard_warmup_locks` before `in_flight_gate` permits, skipped body drain on transient/stopped responses, evicted `cached_http_pool` on forced stop drain to isolate rapid restarts from stragglers, reset `paused` on natural completion, prevented torn reads in `snapshot()`, and awaited aborted handles in `reap_straggler_handles()`.
- **Security & Redaction**: Fixed `redact_urls_in_text()` for passwords containing delimiters, enforced ASCII control-character checks on proxy URIs and `cdp_endpoint`, redacted logs centrally inside `LogBuffer::push()`, redacted `reqwest::Proxy::all` and CLI argument errors, and added `errorText`/redaction checks in `cdp.rs`.
- **CLI & Tauri Backend**: Aligned `tabloom-cli` default `timeout_ms` with `TimingConfig::default()` (`10_000 ms`), surfaced `engine.logs()` errors on `stderr`, fixed 32-bit size checks and bounded reads in `run-profile`, added `settings_io` async lock in `src-tauri` to eliminate save/import races, and removed `|| true` / filtered APK selection in `release-v2.yml`.
- **Tauri Backend & Least-Privilege Security**: Switched temp settings writes to `O_EXCL` (`create_new(true)`) + `sync_all()`, set `0o700` on newly created Unix config directories, added bounded Windows rename retries, enforced desktop `set_resizable(!lock_window_size)`, ran `start_job` in `spawn_blocking`, capped `get_logs` search queries at `1,024` bytes, emptied `capabilities/default.json` permissions, tightened CSP directives, and flushed `settings_io` on `RunEvent::Exit`.
- **UI, Accessibility & Translations**: Raised dark-theme `--control-border` contrast and `::placeholder` / `forced-colors` / `color-scheme` support, added CJK font fallbacks and `favicon.svg`, added independent poll sequence guards + `Promise.allSettled` + `flushSaves`, monotonic profile IDs, keyboard-accessible `role="log"` console, live-region wrapper, non-fighting numeric inputs, text labels beside worker LEDs, and translated all remaining UI strings across all 5 locales (`en`, `ja`, `ko`, `zh`, `fil`).
- **CI/CD Hardening**: Added `verify-version` tag/manifest gate, exact single-APK `mapfile` check, `--locked` Cargo builds, `src-tauri` `cargo fmt` check, `icon.icns` verification, and safe `LC_ALL=C sha256sum -- *` generation.

---

## v2.0.0 (2026-12-16)

Stable v2.0.0 release with HTTP/2 core engine hardening, a hairline-divided studio UI redesign, self-hosted typography, and flat 2D inline SVG icons.

### Engine Hardening (`crates/tabloom-core`)
- **Bounded Drain & Timeouts**: Configured `MAX_BODY_DRAIN_BYTES` (`512 KiB` Android / `1 MiB` desktop) with a `1,500 ms` `BODY_DRAIN_TIMEOUT_MS` clamped to the request timeout.
- **HTTP/2 & Fallback Pooling**: Pooled the `fallback_http1` client (`pool_max.clamp(1, 16)`), tuned HTTP/2 keep-alive (`interval = 20s`, `timeout = 10s`, `while_idle = false`), and reordered semaphore permit acquisition before shard warmup.
- **Transient Retry & Backoff**: Added `is_transient_status` (`429`, `502`, `503`, `504`), `parse_retry_after_ms` capped at `30,000 ms`, and `sleep_backoff_or_stop` for responsive cancellation.

### UI/UX Redesign & Icons
- **Hairline-Divided Studio Canvas**: Unified all 7 workspaces across all 6 WCAG 2.1 AA verified themes (`dark_navy`, `light_blue`, `dark_green`, `light_green`, `soft_pink`, `soft_lavender`).
- **Self-Hosted Typography**: Bundled 4 `JetBrainsMono Nerd Font` (`woff2`) weights in `src/lib/assets/fonts/` with `@font-face` declarations, eliminating external font CDNs under Tauri's strict `'self'` CSP.
- **2D Studio SVG Icons**: Replaced 3D icons with 15 flat 2D smooth-outlined inline SVGs (`src/lib/icons.ts`) and regenerated all desktop, Android, and `.ico` app icons.

### Security & Hardening
- **Content Security Policy**: Configured strict CSP in `src-tauri/tauri.conf.json` (`default-src 'self'`, no unsafe script execution).
- **Credential Redaction**: Redacted embedded userinfo credentials in proxy and target URLs before logging or exposing worker snapshots.
- **Bounded HTTP & CDP Safety**: Added per-cycle deadline enforcement, singleflight TTL DNS caching, and CDP handshake/response timeouts.
- **Android Network & Page-Size Compliance**: Upgraded release builds to Android API 35 (`build-tools;35.0.0`, NDK 27), enabled 16 KB ELF page-size alignment (`zipalign -P 16`), replaced global `usesCleartextTraffic` with a scoped `network_security_config.xml` (`localhost`, `127.0.0.1`, `10.0.2.2`), and enforced fail-fast signing secret checks on all release workflow runs.

### Changed & Fixed
- **CLI Graceful Shutdown**: Replaced `tokio::select!` with an `AtomicBool` + `ctrl_c` handler in `tabloom-cli`, ensuring clean engine shutdown and exit code `130` on `SIGINT`.
- **Frontend & Accessibility**: Hardened Svelte 5 state handling, i18n coverage, and ARIA accessibility attributes with component tests (`src/App.test.ts`) at 100% Vitest coverage.
- **CI/CD & Release Pipeline**: Added least-privilege workflow permissions, `Swatinem/rust-cache@v2`, `aarch64-linux-android` compilation check, `src-tauri` Clippy + unit tests, universal macOS bundles, and automated GitHub Release attachment for the Android APK, CLI binaries, and `SHA256SUMS.txt`.

---

## v2.0.0-beta.2 (2026-12-15)

- **Android Launch & Layout Fixes**: Fixed Android launch crash (`async fn start_job` for Tokio runtime) and system navigation bar overlap (`WindowInsetsCompat` in `MainActivity.kt` + CSS safe-area insets).
- **Persistent Android Signing**: Configured persistent keystore signing (`v1`/`v2`/`v3`) for release APKs.

---

## v2.0.0-beta.1 (2026-12-12)

Complete ground-up architectural revamp from Python/PyQt6/Selenium to **Rust + Tauri v2 + Svelte 5**, engineered for 100x+ concurrency, small memory footprint, and cross-platform reach.

### Added
- **3-Tier Rust Async Engine (`crates/tabloom-core`)**:
  - `http_turbo` (`reqwest` + `tokio`) pure async worker pool capable of 1,000+ concurrent cycles.
  - `pooled_cdp` (`tokio-tungstenite`) direct WebSocket Chrome DevTools Protocol multiplexer with isolated `BrowserContext`s, resource blocking (`Network.setBlockedURLs`), custom User-Agent overrides, proxy pool rotation (`round_robin`, `random`, `sticky_per_worker`), and no-code action recipes (`wait_ms`, `scroll_y`, `click_selector`, `assert_text`).
  - `dedicated_window` mode and Android **Remote CDP Bridge** (`ws://` / `wss://`).
- **Live Telemetry & Guardrails**: Real-time CPU/RAM monitoring via `sysinfo` with safe concurrency recommendations.
- **Headless VPS CLI (`crates/tabloom-cli`)**: Standalone `tabloom-cli` (`info`, `run`, `run-profile`) for 24/7 server execution.
- **Cross-Platform UI (`src/App.svelte`)**: Initial Svelte 5 interface with 7 workspaces (`Deck`, `Profiles`, `Engine`, `Telemetry`, `Logs`, `Settings`, `About`).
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