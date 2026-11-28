# Security Policy & Code Signing Policy

## Supported Versions

| Version | Supported |
| :--- | :---: |
| `1.3.x` | ✅ |
| `< 1.3.0` | ❌ |

## Reporting a Vulnerability

FerroPDF is a **100% offline, deterministic** PDF reader and editor with zero cloud connectivity or telemetry.
If you discover a security vulnerability (for example, a parser crash, memory issue, or redaction/encryption flaw), please report it privately via GitHub Security Advisories or by contacting the maintainers before public disclosure.

---

## Code Signing Policy (SignPath Foundation)

This project supports free code signing for open-source releases provided by **[SignPath.io](https://signpath.io/)**, using a certificate by the **SignPath Foundation**:

- **Build & Signing Pipeline**: All official signed Windows releases are built reproducibly from tagged commits (`v*.*.*`) via public GitHub Actions ([`.github/workflows/release.yml`](.github/workflows/release.yml)).
- **Approvers & Authors**: Repository maintainers listed in the GitHub project organization review and approve release builds before signing.
- **Privacy**: FerroPDF does not collect, transmit, or share any user data, telemetry, or document contents. All operations (rendering, editing, redaction, AES-256 encryption, optimization, and offline OCR) execute strictly locally on the user's device.
