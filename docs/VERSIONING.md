# Struttura di Versioning — FerroPDF

FerroPDF adotta **Semantic Versioning 2.0.0 (`MAJOR.MINOR.PATCH`)** sincronizzato con **Windows PE Assembly Versioning (`MAJOR.MINOR.PATCH.0`)**.

Versione corrente: **`1.3.0`**.

## Single Source of Truth

```mermaid
flowchart LR
    V["VERSION (1.3.0)"] --> CARGO["Cargo.toml ([workspace.package] version = 1.3.0)"]
    CARGO --> CRATES["Tutti i 5 crate (version.workspace = true)"]
    CRATES --> BUILD["build.rs (winresource + Windows Manifest)"]
    BUILD --> EXE["ferropdf.exe & ferropdf-cli.exe (PE FileVersion: 1.3.0.0)"]
    CARGO --> CL["CHANGELOG.md"]
```

## Regole di Incremento

1. **`MAJOR` (`X.0.0`)**: breaking changes CLI, cambio architettura workspace o formato configurazione.
2. **`MINOR` (`1.X.0`)**: nuove funzionalità utente retrocompatibili (es. M4 editing/redaction, M6 cifratura/ottimizzazione/OCR).
3. **`PATCH` (`1.3.X`)**: bugfix, miglioramenti UI/prestazioni, aggiornamenti dipendenze interni.

## Verifica dell'Assembly Version su Windows

```powershell
(Get-Item .\target\release\ferropdf.exe).VersionInfo | Select-Object FileVersion, ProductVersion, ProductName, FileDescription
```
