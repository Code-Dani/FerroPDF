# Changelog

Tutte le modifiche rilevanti a **FerroPDF** saranno documentate in questo file.
Il formato segue [Keep a Changelog](https://keepachangelog.com/it/1.1.0/) e il progetto adotta [Semantic Versioning](https://semver.org/).

## [0.1.0] - 2026-11-14 (Inizializzazione Workspace & Fondamenta M0/M1)

### Aggiunto
- Struttura Cargo Workspace modulare (`ferropdf-core`, `ferropdf-render`, `ferropdf-struct`, `ferropdf-cli`, `ferropdf-ui`).
- `ferropdf-core`: modello sessione documento (`DocumentSession`), `CommandHistory` per Undo/Redo e `PageCache` LRU thread-safe.
- `ferropdf-struct`: ispezione metadati/pagine, `merge`, `extract`, `rotate` permanente e generazione PDF demo in pure Rust (`lopdf`).
- `ferropdf-render`: integrazione `pdfium-render` con risoluzione automatica libreria condivisa (`FERROPDF_PDFIUM_PATH`, `./assets/bin/`, sistema).
- `ferropdf-ui`: shell desktop nativa basata su `Iced 0.14` (`wgpu` + fallback `tiny-skia`) con apertura file, generazione demo, navigazione pagine, zoom, rotazione vista e pannello ispettore.
- `ferropdf-cli`: comandi `info`, `merge`, `extract`, `rotate`, `sample` e `render-check`.
- Configurazione Git, `.gitignore`, dual-license `MIT OR Apache-2.0`, `.vscode/`, CI GitHub Actions e documentazione iniziale.
