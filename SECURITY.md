# Security Policy for Tabloom

The security of **Tabloom** is a top priority. This document outlines supported versions, how to report vulnerabilities responsibly, and our core security practices.

## Supported Versions

| Version | Status |
| :--- | :--- |
| `v2.x` (`v2.0.0-beta.1`+) | ✅ Actively supported |
| `v1.4.0` (Legacy Python) | ⚠️ Critical security fixes only |
| `< v1.4.0` | ❌ Unsupported — please upgrade |

Check the [Releases](https://github.com/VoxDroid/Tabloom/releases) page for the latest version.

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

- **Memory-Safe Async Core**: Engine execution, WebSocket CDP framing, proxy URI validation, and config deserialization are implemented in safe Rust (`crates/tabloom-core`).
- **Tauri v2 Capability Scoping**: Frontend-to-backend permissions are explicitly declared in `src-tauri/capabilities/default.json`.
- **Resource Guardrails**: Built-in `sysinfo` CPU/RAM guardrails prevent runaway worker exhaustion.
- **No Credential Storage in Logs**: Ring-buffer logs avoid leaking sensitive credentials; users should still review exported logs before sharing them publicly.
- **Least Privilege**: Avoid running Tabloom or remote Chromium CDP endpoints exposed to untrusted public networks without authentication or SSH tunneling.

---

**Developed by [VoxDroid](https://github.com/VoxDroid)**  
[GitHub](https://github.com/VoxDroid/Tabloom) | [Ko-fi](https://ko-fi.com/izeno)