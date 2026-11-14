# Struttura di Versioning — FerroPDF

FerroPDF adotta **Semantic Versioning 2.0.0 (`MAJOR.MINOR.PATCH`)** sincronizzato con **Windows PE Assembly Versioning (`MAJOR.MINOR.PATCH.0`)**.

## Architettura della Versione

```mermaid
flowchart LR
    V["VERSION (1.0.0)"] --> CARGO["Cargo.toml ([workspace.package] version = 1.0.0)"]
    CARGO --> CRATES["Tutti i 5 crate (version.workspace = true)"]
    CRATES --> BUILD["build.rs (winresource)"]
    BUILD --> EXE["ferropdf.exe & ferropdf-cli.exe (PE FileVersion: 1.0.0.0)"]
    CARGO --> CL["CHANGELOG.md"]
```

## Regole di Incremento

1. **`MAJOR` (`X.0.0`)**:
   - Modifiche architetturali incompatibili o cambio radicale dei comandi CLI / API pubbliche di `ferropdf-core` e `ferropdf-struct`.
2. **`MINOR` (`1.X.0`)**:
   - Aggiunta di nuove funzionalità stile Adobe Acrobat (es. ricerca full-text, estrazione/unione da GUI, annotazioni, compilazione AcroForm, redaction, firme PAdES).
3. **`PATCH` (`1.0.X`)**:
   - Bugfix, miglioramenti di fluidità/memoria, aggiornamenti di sicurezza delle dipendenze, correzioni grafiche.

## Verifica dell'Assembly Version su Windows

Dopo aver compilato (`cargo build` o `cargo build --release`), puoi verificare i metadati PE incorporati nell'eseguibile tramite PowerShell:

```powershell
(Get-Item .\target\debug\ferropdf.exe).VersionInfo | Select-Object FileVersion, ProductVersion, ProductName, FileDescription
```
