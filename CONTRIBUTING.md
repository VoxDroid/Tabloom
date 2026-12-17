# Contributing to Tabloom

Thank you for your interest in contributing to **Tabloom**! Contributions are welcome across Rust core engine work, Svelte 5 UI polish, 2D SVG icons, documentation, translations, and testing.

## Table of Contents

- [Code of Conduct](#code-of-conduct)
- [Setting Up the Development Environment](#setting-up-the-development-environment)
- [Submitting a Pull Request](#submitting-a-pull-request)
- [Style & Quality Standards](#style--quality-standards)
- [Reporting Bugs & Suggesting Features](#reporting-bugs--suggesting-features)

## Code of Conduct

All contributors are expected to follow the [Code of Conduct](CODE_OF_CONDUCT.md).

## Setting Up the Development Environment

1. **Fork and Clone**:
   ```bash
   git clone https://github.com/<your-username>/Tabloom.git
   cd Tabloom
   ```

2. **Install Prerequisites**:
   - **Rust** (`stable` toolchain via `rustup`) and optionally `cargo-llvm-cov` (`cargo install cargo-llvm-cov`)
   - **Node.js 20+** and `npm`
   - **Linux only** (for Tauri WebKitGTK builds):
     ```bash
     sudo apt-get update && sudo apt-get install -y \
       libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev patchelf
     ```

3. **Install Frontend Dependencies & Run Locally**:
   ```bash
   npm ci
   npm run tauri dev
   ```

4. **Create a Feature Branch**:
   ```bash
   git checkout -b feat/your-feature
   ```

## Submitting a Pull Request

Before opening a pull request against `main`, run the full local verification suite that CI enforces:

```bash
# Rust checks & 100% coverage gate
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo llvm-cov --workspace --summary-only --fail-under-lines 100
cargo fmt --manifest-path src-tauri/Cargo.toml -- --check
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path src-tauri/Cargo.toml

# Svelte 5 checks, 100% coverage, and build
npm run check
npm run test:coverage
npm run build
```

Then push your branch and open a PR using the repository's Pull Request template.

## Style & Quality Standards

- **Rust**: Format with `cargo fmt`, keep `cargo clippy --workspace --all-targets -- -D warnings` clean, and maintain **100% line coverage** in `tabloom-core` and `tabloom-cli`.
- **Svelte 5 / TypeScript**: Pass `npm run check` with zero errors/warnings and maintain **100% lines/functions/statements** (`>=95%` branches) across `src/lib/`.
- **Visual Assets**: Keep UI styling aligned with Tabloom's hairline-divided studio canvas, WCAG 2.1 AA theme tokens, self-hosted `JetBrainsMono Nerd Font` typography, and 2D smooth-outlined inline SVG icons (`src/lib/icons.ts`).
- **Commits**: Use clear conventional commit messages (e.g., `feat(engine): ...`, `fix(cdp): ...`, `docs(readme): ...`).

## Reporting Bugs & Suggesting Features

- Search existing [Issues](https://github.com/VoxDroid/Tabloom/issues) before opening a new one.
- Use the **Bug Report** or **Feature Request** issue template and include your platform (Windows, macOS, Linux, Android, or VPS CLI), Tabloom version, and relevant logs from the **Logs** workspace.

---

**Developed by [VoxDroid](https://github.com/VoxDroid)**  
[GitHub](https://github.com/VoxDroid/Tabloom) | [Ko-fi](https://ko-fi.com/izeno)