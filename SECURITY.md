# Security Policy for Tabloom

The security of **Tabloom** is a top priority. This document outlines supported versions, how to report vulnerabilities responsibly, and our core security practices.

## Supported Versions

| Version | Status |
| :--- | :--- |
| `v2.x` (`v2.0.0`+, Latest) | ✅ Actively supported |
| `v1.x` (Legacy Advanced Tab Manager) | ❌ Retired — removed from Releases; please upgrade to v2 |

Download the latest release and verify `SHA256SUMS.txt` from [GitHub Releases](https://github.com/VoxDroid/Tabloom/releases/latest).

## Reporting a Vulnerability

If you discover a security vulnerability, please report it privately before any public disclosure:

1. **Email**: Send details to [izeno.contact@gmail.com](mailto:izeno.contact@gmail.com) with the subject line `"Security Vulnerability: Tabloom"`.
2. **Include**:
   - A clear description of the vulnerability and affected component (Rust core, CDP bridge, Tauri IPC, Android APK, or CLI).
   - Steps to reproduce or a proof of concept.
   - Potential impact and any suggested mitigation.
3. **Response Timeline**:
   - Acknowledgment within **48 hours**.
   - Investigation, fix development, and coordinated release with optional reporter credit.

For non-sensitive security hardening suggestions, you may also use the **Security Report** template on [GitHub Issues](https://github.com/VoxDroid/Tabloom/issues).

## Security Practices

- **Memory-Safe Async Core**: Engine execution, WebSocket CDP framing, proxy URI validation, and config deserialization are implemented in safe Rust (`crates/tabloom-core`) with bounded response body draining (`512 KiB` on Android / `1 MiB` on desktop, `1,500 ms` drain timeout) and per-cycle timeouts.
- **Tauri v2 CSP & Capability Scoping**: Frontend-to-backend permissions are explicitly declared in `src-tauri/capabilities/default.json`, and `src-tauri/tauri.conf.json` enforces a strict Content Security Policy (`default-src 'self'`).
- **Scoped Android Network Security**: The Android APK uses `res/xml/network_security_config.xml` with cleartext disabled globally and permitted only for loopback/emulator targets (`localhost`, `127.0.0.1`, `10.0.2.2`).
- **Automatic Credential Redaction**: Proxy and target URL credentials (`user:pass@host`) are redacted before entering ring-buffer logs or worker snapshots. Users should still review exported logs before sharing them publicly.
- **Release Integrity**: Tagged releases fail fast if Android signing secrets are missing and publish `SHA256SUMS.txt` alongside all desktop, Android, and CLI artifacts.
- **Least Privilege & Recipe Caution**: Avoid exposing remote Chromium CDP endpoints to untrusted public networks without authentication or SSH tunneling, and only run CDP action recipes (`click_selector`, `assert_text`, `scroll_y`, `wait_ms`) from trusted profiles.

---

**Developed by [VoxDroid](https://github.com/VoxDroid)**  
[GitHub](https://github.com/VoxDroid/Tabloom) | [Ko-fi](https://ko-fi.com/izeno)