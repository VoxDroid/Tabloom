<h1 align="center">Tabloom v2</h1>

<p align="center">
  <img src="src-tauri/icons/icon.png" alt="Tabloom v2 Cel-Shaded Emblem" width="180" />
</p>

<p align="center">
  <strong>Formerly Advanced Tab Manager</strong> — Rebuilt from the ground up with <strong>Tauri v2 + Svelte 5 + Rust</strong> and custom <strong>headless Blender</strong> cel-shaded studio icons for lightning-fast <strong>100x+ concurrency</strong> across Windows, macOS, Linux, and Android.
</p>

## What Changed in v2

- **100x+ Concurrency (3-Tier Rust Async Engine):**
  - **HTTP Turbo (`reqwest` + `tokio`):** Zero-browser async worker pool capable of 1,000+ concurrent cycles with tiny memory footprint.
  - **Pooled CDP (`tokio-tungstenite`):** Direct Chrome DevTools Protocol over WebSockets—zero ChromeDriver, multiplexing isolated `BrowserContext`s, built-in resource blocking (`Network.setBlockedURLs`), custom User-Agent overrides, proxy rotation, and no-code action recipes.
  - **Dedicated Window / Remote CDP Bridge:** Classic browser mode on desktop, or remote `ws://` CDP control from **Android** to a desktop/VPS Chromium pool.
- **Cel-Shaded Studio Instrument UI:** Bespoke Svelte 5 interface with bold ink outlines, hard cel-offset shadows, drafting dot-grid canvas, and 15 custom 2D-outlined icons rendered in headless Blender (`scripts/blender/render_icons.py`).
- **Full v1 Feature Parity + Seamless Migration:** All 6 legacy themes (Dark Navy, Light Blue, Dark Green, Light Green, Soft Pink, Soft Lavender), all 5 languages (EN, JA, KO, ZH, FIL), all 9 Chromium flags, real-time `sysinfo` telemetry + RAM/CPU auto-throttle guardrails, ring-buffer logs, and one-click v1 JSON settings migration.
- **Headless VPS Companion (`tabloom-cli`):** Run exported Tabloom profiles 24/7 on Linux servers.

## Quick Start

```bash
# 1. Regenerate cel-shaded Blender icons (optional; pre-rendered in repo)
blender --background --python scripts/blender/render_icons.py

# 2. Run Rust core + CLI 100x stress tests & coverage
cargo test --workspace
cargo llvm-cov --workspace --summary-only

# 3. Run Svelte 5 frontend checks & 100% coverage tests
npm ci
npm run check
npm run test:coverage
npm run build
```
