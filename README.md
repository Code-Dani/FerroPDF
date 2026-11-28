<div align="center">
  <img src="assets/branding/banner.jpg" alt="FerroPDF Banner" width="100%" />

  <h1>FerroPDF</h1>
  <p><strong>Editor e lettore PDF desktop open-source in Rust, Document-First, veloce e 100% offline — senza AI.</strong></p>

  <p>
    <img alt="Rust" src="https://img.shields.io/badge/Rust-1.88%2B-orange?logo=rust" />
    <img alt="License" src="https://img.shields.io/badge/License-MIT%20OR%20Apache--2.0-blue" />
    <img alt="GUI" src="https://img.shields.io/badge/GUI-Iced%200.14%20(wgpu)-5B6EE1" />
    <img alt="Engine" src="https://img.shields.io/badge/Engine-PDFium%20%2B%20lopdf-2EA043" />
    <img alt="Platform" src="https://img.shields.io/badge/OS-Windows%20%7C%20Linux%20%7C%20macOS-lightgrey" />
  </p>
</div>

---

## Panoramica

**FerroPDF** nasce con un obiettivo preciso: offrire un lettore ed editor PDF **100% open-source, nativo e ad altissime prestazioni** per lettura, manipolazione pagine, annotazione e compilazione moduli — **senza telemetria, senza abbonamenti e senza funzionalità di AI generativa**.

### Anteprima Interfaccia Reale (v1.2.0)

<p align="center">
  <img src="assets/screenshots/ui-preview.png" alt="FerroPDF Interfaccia Reale v1.2.0" width="90%" />
</p>

---

## Caratteristiche Principali & Roadmap

| Area | Funzionalità | Stato |
| :--- | :--- | :---: |
| **Rendering Fedele** | Motore **PDFium** con cache LRU thread-safe (`ferropdf-core`) per zoom e navigazione fluidi | ✅ Disponibile |
| **GUI Nativa GPU** | Interfaccia **Iced 0.14** (`wgpu` + fallback software `tiny-skia`) con layout Document-First (~95% pagina) | ✅ Disponibile |
| **Organizzazione Pagine** | Ispezione metadati, Merge multi-PDF, Split/Estrazione, Rotazione permanente | ✅ Core, UI & CLI |
| **Undo / Redo** | Command pattern deterministico (`CommandHistory`) per rotazioni e annotazioni | ✅ Disponibile |
| **Annotazioni Zero-Flash** | Evidenziazione snappata sul testo (`/QuadPoints`), penna libera, note adesive e aggiunta testo | ✅ Disponibile |
| **Compilazione Moduli** | AcroForm nativi + rilevamento automatico deterministico su PDF piatti (campi testo e checkbox) | ✅ Disponibile |
| **Editing & Redaction** | Inserimento/ridimensionamento immagini (`/SMask`), modifica blocchi testo + redazione irreversibile da stream e pixel | ✅ Disponibile (M4) |
| **Sicurezza & OCR Offline** | Cifratura AES-256/128, apertura PDF cifrati, sanitize metadati, ottimizzatore, export PNG/JPEG/TIFF/TXT, import immagini, OCR offline deterministico (PDF ricercabili) | ✅ Disponibile (M6) |

Consulta la roadmap dettagliata in [`docs/ROADMAP.md`](docs/ROADMAP.md).

---

## Architettura del Workspace

```text
crates/
├── ferropdf-core     # Modello sessione, Undo/Redo CommandHistory, Tile/Page LRU Cache
├── ferropdf-render   # Wrapper PDFium ad alta fedeltà (rendering RGBA8 & estrazione testo)
├── ferropdf-struct   # Manipolazione strutturale pure-Rust via lopdf (merge, split, rotate)
├── ferropdf-ui       # Applicazione desktop Iced (wgpu / tiny-skia)
└── ferropdf-cli      # CLI batch per automazione e test end-to-end
```

Approfondimenti architetturali in [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md).

---

## Avvio Rapido (Build da Sorgente)

### 1. Prerequisiti

- **Rust** (`stable` — gestito da `rust-toolchain.toml`, installabile tramite [rustup](https://rustup.rs/)).
- **Windows**: Visual Studio C++ Build Tools (MSVC).
- **Linux (Debian/Ubuntu)**:
  ```bash
  sudo apt-get install libxkbcommon-dev libwayland-dev libx11-dev libvulkan-dev pkg-config
  ```
- *(Opzionale per rendering pixel-perfect)*: scarica `pdfium.dll` / `libpdfium.so` / `libpdfium.dylib` (es. da [pdfium-binaries](https://github.com/bblanchon/pdfium-binaries/releases)) e copialo in `assets/bin/` oppure imposta `FERROPDF_PDFIUM_PATH`.

### 2. Compilazione e Avvio

```bash
# Clona il repository
git clone https://github.com/<your-username>/ferropdf.git
cd ferropdf

# Avvia l'editor desktop
cargo run -p ferropdf-ui

# Oppure usa la CLI per generare un PDF di prova, ispezionarlo o unire più file
cargo run -p ferropdf-cli -- sample --output samples/minimal_sample.pdf --pages 5
cargo run -p ferropdf-cli -- info samples/minimal_sample.pdf
cargo run -p ferropdf-cli -- merge -o merged.pdf a.pdf b.pdf
```

### 3. Test e Qualità del Codice

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

---

## Sviluppo con Visual Studio Code

Il repository include la configurazione pronta in `.vscode/`:
- Estensioni consigliate (`rust-analyzer`, `even-better-toml`, `CodeLLDB`, `crates`)
- Formattazione automatica al salvataggio e controlli `clippy` in tempo reale
- Profili di debug pronti in `launch.json` sia per `ferropdf` (GUI) che per `ferropdf-cli`

Leggi [`docs/CONTRIBUTING.md`](docs/CONTRIBUTING.md) prima di aprire una Pull Request.

---

## Licenza

Distribuito sotto doppia licenza a tua scelta tra:
- [MIT License](LICENSE-MIT)
- [Apache License, Version 2.0](LICENSE-APACHE)

Compatibile con uso personale, redistribuzione e uso commerciale.
