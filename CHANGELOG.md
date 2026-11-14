# Changelog

Tutte le modifiche rilevanti a **FerroPDF** sono documentate in questo file.
Il formato segue [Keep a Changelog](https://keepachangelog.com/it/1.1.0/) e il progetto adotta [Semantic Versioning](https://semver.org/) sincronizzato con Windows PE Assembly Versioning (`MAJOR.MINOR.PATCH.0`).

## [1.0.0] - 2026-11-14

### Aggiunto
- **Assembly & Workspace Version `1.0.0`** (`FileVersion 1.0.0.0` / `ProductVersion 1.0.0.0` incorporati in `ferropdf.exe` e `ferropdf-cli.exe` tramite `winresource`).
- **Icona Applicazione**: generata `assets/icons/app.ico` multi-risoluzione (`16`–`256` px) + `assets/icons/app.svg` incorporata nell'eseguibile Windows e nella barra del titolo/taskbar di `Iced`.
- **UI Document-First Completa (`ferropdf-ui`)**:
  - Scorrimento continuo multipagina (`Vista: Continua`), vista a **2 Pagine Affiancate** (`Vista: 2 Pagine`) e `Vista: Singola`.
  - **Ricerca Full-Text nel PDF (`Cerca`)**: barra di ricerca a comparsa con conteggio occorrenze e salto rapido tra le pagine trovate.
  - **Azioni PDF Dirette da GUI**: `Estrai Pagina`, `Unisci PDF` e `Salva Ruotato` con dialoghi file nativi.
  - Sottosistema nativo Windows GUI (`windows_subsystem = "windows"` in release, nessuna console nera in background).
- **Release, Code Signing & Versioning Governance**:
  - `AGENTS.md` e `docs/VERSIONING.md` con regole rigorose per agenti AI e sviluppatori.
  - `scripts/package-release.ps1`, `.github/workflows/release.yml` e `docs/RELEASE_AND_SIGNING.md` per build `--release` (LTO + strip), firma Authenticode (`.pfx` o `-SelfSignedDev`) e pubblicazione su GitHub Releases.
  - `deny.toml` e audit CI **RustSec** contro vulnerabilità e crate deprecati (`deprecated = "deny"`).
