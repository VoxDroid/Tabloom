# Pull Request

Thank you for contributing to **Tabloom**! Please complete this template to help review your changes efficiently.

## Description

Describe what this PR changes and why.

## Related Issue

Link any related issue (e.g., `Fixes #123`).

## Type of Change

- [ ] Bug fix (non-breaking change that fixes an issue)
- [ ] New feature (non-breaking change that adds functionality)
- [ ] Breaking change (fix or feature that changes existing functionality)
- [ ] Documentation update
- [ ] CI / Build / Release update
- [ ] Security fix

## Verification & Testing

- **Platforms tested**: (e.g., Windows, macOS, Linux, Android, Headless VPS CLI)
- **Rust core & CLI checks**: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo llvm-cov --workspace --summary-only --fail-under-lines 100`
- **Tauri backend checks**: `cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings`, `cargo test --manifest-path src-tauri/Cargo.toml`
- **Frontend checks**: `npm run check`, `npm run test:coverage`, `npm run build`
- **Additional scenarios tested**:

## Checklist

- [ ] My code follows [CONTRIBUTING.md](CONTRIBUTING.md) and [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md).
- [ ] Rust and Svelte 5 test coverage remains at **100%**.
- [ ] Documentation (`README.md`, `CHANGELOG.md`, `SECURITY.md`, `SUPPORT.md`) is updated where applicable.
- [ ] No unintended build artifacts or secrets are committed.
- [ ] For security-related changes, I followed [SECURITY.md](SECURITY.md).

## Screenshots or Logs (if applicable)

Attach screenshots or logs demonstrating UI or engine changes.