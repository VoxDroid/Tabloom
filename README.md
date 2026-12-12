<h1 align="center">Tabloom</h1>

<p align="center">
  <img src="src-tauri/icons/icon.png" alt="Tabloom v2 Cel-Shaded Studio Emblem" width="180" />
</p>

<p align="center">
  <strong>Lightning-fast, lightweight cross-platform tab automation studio</strong><br />
  Formerly <em>Advanced Tab Manager</em> — rebuilt from the ground up with <strong>Tauri v2 + Svelte 5 + Rust</strong> and custom <strong>headless Blender</strong> cel-shaded studio assets for <strong>100x+ concurrency</strong> across Windows, macOS, Linux, Android, and headless VPS servers.
</p>

<p align="center">
  <a href="https://github.com/VoxDroid/Tabloom/actions/workflows/ci-v2.yml">
    <img src="https://github.com/VoxDroid/Tabloom/actions/workflows/ci-v2.yml/badge.svg?branch=main" alt="Tabloom v2 CI" />
  </a>
  <a href="https://github.com/VoxDroid/Tabloom/releases">
    <img src="https://img.shields.io/github/v/release/VoxDroid/Tabloom?include_prereleases&label=release&color=38bdf8" alt="Latest Release" />
  </a>
  <a href="https://github.com/VoxDroid/Tabloom/actions/workflows/ci-v2.yml">
    <img src="https://img.shields.io/badge/coverage-100%25%20Rust%20%26%20Svelte-22c55e" alt="100% Test Coverage" />
  </a>
  <a href="LICENSE">
    <img src="https://img.shields.io/github/license/VoxDroid/Tabloom?color=f59e0b" alt="MIT License" />
  </a>
</p>

---

## Table of Contents

- [Why Tabloom v2? (v1 vs v2)](#why-tabloom-v2-v1-vs-v2)
- [Core Architecture & 3-Tier Async Engine](#core-architecture--3-tier-async-engine)
- [Cel-Shaded Studio UI & Blender Icon Pipeline](#cel-shaded-studio-ui--blender-icon-pipeline)
- [Feature Overview](#feature-overview)
- [Installation & Downloads](#installation--downloads)
- [Headless VPS CLI (`tabloom-cli`)](#headless-vps-cli-tabloom-cli)
- [Migrating from Advanced Tab Manager v1](#migrating-from-advanced-tab-manager-v1)
- [Repository Structure](#repository-structure)
- [Development, Building & Testing](#development-building--testing)
- [Contributing, Security & Support](#contributing-security--support)
- [License](#license)

---

## Why Tabloom v2? (v1 vs v2)

Advanced Tab Manager v1 relied on Python, PyQt6, and Selenium WebDriver—launching a separate browser process per instance and capping practical concurrency at ~10 tabs. **Tabloom v2** replaces the entire stack with an async Rust core, direct Chrome DevTools Protocol (CDP) multiplexing, and a lightweight Tauri v2 + Svelte 5 frontend.

| Capability | Advanced Tab Manager (v1) | Tabloom (v2) |
| :--- | :--- | :--- |
| **Stack** | Python + PyQt6 + Selenium | Rust (`tokio`) + Tauri v2 + Svelte 5 |
| **Concurrency** | Up to ~10 browser instances | **100x+ pooled CDP tabs** / **1,000+ HTTP Turbo workers** |
| **Browser Protocol** | Selenium + ChromeDriver binaries | Direct WebSocket **CDP** (`tokio-tungstenite`) & async **HTTP** (`reqwest`) |
| **Platforms** | Windows, macOS, Linux | **Windows, macOS, Linux, Android (APK), Headless VPS CLI** |
| **Visual System** | Qt / qtawesome | **Cel-Shaded Studio Instrument** + 15 headless Blender icons |
| **Resource Control** | Manual monitoring | Live `sysinfo` telemetry + automatic RAM/CPU throttle guardrails |
| **Test Coverage** | Partial unit tests | **100.00% line & function coverage** enforced in CI (Rust + Svelte) |

---

## Core Architecture & 3-Tier Async Engine

Tabloom's core engine (`crates/tabloom-core`) is decoupled from the UI so the exact same engine powers the desktop app, Android mobile app, and headless VPS CLI.

1. **`http_turbo` (HTTP Turbo — `reqwest` + `tokio`)**
   - Pure async Rust worker pool with zero browser overhead.
   - Ideal for high-volume page pings, endpoint checks, warming caches, and 1,000+ concurrent refresh cycles at a tiny memory footprint.
2. **`pooled_cdp` (Pooled CDP — `tokio-tungstenite`)**
   - Connects directly to Chromium's DevTools WebSocket endpoint—no ChromeDriver required.
   - Multiplexes isolated `BrowserContext` sessions inside a shared browser process for 100+ concurrent tabs.
   - Supports built-in resource blocking (`Network.setBlockedURLs` for images, media, fonts, stylesheets, trackers), custom User-Agent overrides, proxy pool rotation, and no-code action recipes.
3. **`dedicated_window` (Dedicated Window / Remote CDP Bridge)**
   - Classic one-browser-per-instance desktop workflow when full window visibility is needed.
   - On **Android**, operates as a **Remote CDP Bridge** (`ws://` / `wss://`), letting you control a desktop or VPS Chromium pool directly from your phone.

### Built-In Safety & Control
- **Auto-Throttle Guardrails**: Continuously polls host CPU and memory via `sysinfo` and dynamically throttles or pauses worker spawning when thresholds are exceeded.
- **Proxy Pool Rotation**: Supports `round_robin`, `random`, and `per_worker` rotation strategies with URI validation.
- **No-Code Action Recipes**: Composable step sequences (`navigate`, `wait`, `click`, `scroll`, `eval_js`) executed per cycle.
- **Ring-Buffer Logger**: Bounded, lock-safe log ring buffer with level filtering and plain-text export.

---

## Cel-Shaded Studio UI & Blender Icon Pipeline

Tabloom v2 uses a custom **Cel-Shaded Studio Instrument** visual language—crisp ink outlines, hard cel-offset shadows, drafting dot-grid backgrounds, and zero generic icon packs.

<p align="center">
  <img src="assets/v2-preview/icons_contact_sheet.png" alt="Tabloom v2 Headless Blender Icon Sheet" width="760" />
</p>

- **15 Studio Icons + App Emblem**: All icons (`src/lib/assets/icons/` and `src-tauri/icons/`) are procedurally modeled and rendered in headless **Blender** via [`scripts/blender/render_icons.py`](scripts/blender/render_icons.py), producing flat 2D cel-shaded artwork with clean outlines for desktop (`.icns`, `.ico`, `.png`) and Android (`mipmap-*` adaptive launcher densities).
- **7 Dedicated Workspaces**:
  - **Deck**: Launch, pause, resume, and emergency-stop active runs with live worker throughput.
  - **Profiles**: Create, edit, import, export, and switch automation profiles.
  - **Engine**: Choose `http_turbo`, `pooled_cdp`, or `dedicated_window`, configure resource blocking, proxy pools, timing jitter, and all 9 Chromium flags (`headless`, `disable_gpu`, `incognito`, `disable_extensions`, `start_maximized`, `disable_notifications`, `disable_web_security`, `no_sandbox`, `disable_dev_shm`, plus `extra_args`).
  - **Telemetry**: Live CPU, RAM, and worker metrics with auto-throttle guardrail configuration.
  - **Logs**: Real-time filterable ring-buffer logs with one-click text export.
  - **Settings**: Theme switcher, language switcher, and one-click v1 JSON settings migration.
  - **About**: Platform capabilities, version info, and project links.
- **6 Themes** (all legacy v1 palettes preserved & upgraded): `dark_navy`, `light_blue`, `dark_green`, `light_green`, `soft_pink`, `soft_lavender`.
- **5 Languages**: English (`en`), Japanese (`ja`), Korean (`ko`), Chinese (`zh`), and Filipino (`fil`).

---

## Installation & Downloads

Download pre-built binaries from the [GitHub Releases](https://github.com/VoxDroid/Tabloom/releases) page:

| Platform | Available Packages |
| :--- | :--- |
| **Windows** | `Tabloom_*_x64_en-US.msi`, `Tabloom_*_x64-setup.exe` |
| **macOS (Apple Silicon)** | `Tabloom_*_aarch64.dmg`, `Tabloom_aarch64.app.tar.gz` |
| **Linux** | `Tabloom_*_amd64.AppImage`, `Tabloom_*_amd64.deb`, `Tabloom-*-1.x86_64.rpm` |
| **Android** | `Tabloom_*_android-universal-unsigned.apk` |
| **Headless VPS CLI** | `tabloom-cli-linux-x86_64`, `tabloom-cli-macos-arm64`, `tabloom-cli-windows-x86_64.exe` |

> **Note on Beta / Unsigned Builds**: Pre-release binaries (including the Android APK) are currently unsigned. On macOS, Windows, or Android you may need to allow installation from unknown/unidentified developers when testing beta builds.

---

## Headless VPS CLI (`tabloom-cli`)

Run Tabloom profiles 24/7 on a Linux VPS, macOS server, or Windows machine without a GUI:

```bash
# Inspect detected platform, capabilities, and engine defaults
tabloom-cli info

# Run a quick HTTP Turbo workload directly from flags
tabloom-cli run \
  --url https://example.com \
  --concurrency 100 \
  --iterations 5 \
  --interval-ms 500

# Run a saved or exported Tabloom profile JSON file
tabloom-cli run-profile ./my-profile.json
```

---

## Migrating from Advanced Tab Manager v1

Tabloom v2 preserves full backward compatibility with v1 settings:
- Open **Settings → Import JSON** in Tabloom v2 and load your legacy `settings.json` from Advanced Tab Manager v1.
- Legacy numeric theme indices (`0..5`) and language indices (`0..4`) map automatically to v2's `ThemeId` and `Language` values, and all 9 Chromium flags carry over cleanly.
- The legacy Python/PyQt6 v1 source remains archived under `src/advancedtabmanager/` with its manual workflow (`.github/workflows/build.yml` via `workflow_dispatch`) for reference.

---

## Repository Structure

```text
Tabloom/
├── crates/
│   ├── tabloom-core/         # 3-tier async engine, CDP multiplexer, config, proxies, telemetry, logger
│   └── tabloom-cli/          # Headless VPS CLI runner
├── src-tauri/                # Tauri v2 desktop & Android mobile host, IPC commands, native icons
├── src/
│   ├── App.svelte            # Cel-Shaded Studio Instrument Svelte 5 UI
│   ├── app.css               # Studio styling, ink outlines, cel-offset shadows, dot-grid canvas
│   └── lib/                  # Typed Tauri IPC bridge, themes, i18n, Blender icon manifest, Vitest suite
├── scripts/blender/
│   └── render_icons.py       # Headless Blender Cycles CPU cel-shaded icon generator
├── assets/v2-preview/        # Contact sheet & icon previews
├── src/advancedtabmanager/   # Archived legacy v1 (Python/PyQt6) source
└── .github/workflows/        # ci-v2.yml (100% coverage gate), release-v2.yml, manual legacy build.yml
```

---

## Development, Building & Testing

### Prerequisites
- **Rust** (`stable` toolchain via `rustup`) + optional `cargo-llvm-cov` for local coverage reports
- **Node.js 20+** and `npm`
- **Linux desktop builds only**:
  ```bash
  sudo apt-get update && sudo apt-get install -y \
    libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev patchelf
  ```
- **Optional (Android APK builds)**: Java 17, Android SDK (`platform-tools`, `platforms;android-34`, `build-tools;34.0.0`, `ndk;26.3.11579264`), and `rustup target add aarch64-linux-android`
- **Optional (Regenerating Blender icons)**: Blender 4.x (`blender --background --python scripts/blender/render_icons.py`)

### Local Development & Verification

```bash
# Install frontend dependencies
npm ci

# Run Tauri v2 desktop app in development mode
npm run tauri dev

# Frontend type-check, 100% coverage tests, and production bundle
npm run check
npm run test:coverage
npm run build

# Rust formatting, Clippy (zero warnings), 100x stress tests, and 100% line coverage gate
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo llvm-cov --workspace --summary-only --fail-under-lines 100

# Build release desktop installers or headless CLI
npm run tauri build
cargo build --release -p tabloom-cli
```

---

## Contributing, Security & Support

- **Contributing**: See [CONTRIBUTING.md](CONTRIBUTING.md) for branch workflow, Rust/Svelte style standards, and 100% coverage requirements.
- **Changelog**: See [CHANGELOG.md](CHANGELOG.md) for v2.0.0-beta.1 and historical v1.x release notes.
- **Security**: See [SECURITY.md](SECURITY.md) for supported versions and responsible vulnerability reporting.
- **Support**: See [SUPPORT.md](SUPPORT.md) or join [GitHub Discussions](https://github.com/VoxDroid/Tabloom/discussions).
- **Code of Conduct**: See [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md).

---

## License

Tabloom is open-source software licensed under the [MIT License](LICENSE).

<p align="center">
  Developed by <a href="https://github.com/VoxDroid">VoxDroid</a> ·
  <a href="https://ko-fi.com/izeno">Support on Ko-fi</a>
</p>
