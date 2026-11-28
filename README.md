<div align="center">
  <img src="assets/branding/banner.jpg" alt="FerroPDF Banner" width="100%" />

  <h1>FerroPDF</h1>
  <p><strong>Lettore ed editor PDF desktop in Rust, leggero, Document-First e 100% offline — zero AI nel prodotto.</strong></p>

  <p>
    <img alt="Version" src="https://img.shields.io/badge/Version-1.3.0-D9532F" />
    <img alt="Rust" src="https://img.shields.io/badge/Rust-1.88%2B-orange?logo=rust" />
    <img alt="License" src="https://img.shields.io/badge/License-MIT%20OR%20Apache--2.0-blue" />
    <img alt="GUI" src="https://img.shields.io/badge/GUI-Iced%200.14%20(wgpu)-5B6EE1" />
    <img alt="Engine" src="https://img.shields.io/badge/Engine-PDFium%20%2B%20lopdf-2EA043" />
    <img alt="Offline" src="https://img.shields.io/badge/Network-100%25%20Offline-2EA043" />
  </p>
</div>

---

> [!NOTE]
> **Disclaimer — Progetto Hobbistico ("AS IS") & Trasparenza AI**
> - **FerroPDF è un progetto hobbistico fornito "AS IS" (così com'è)**, senza garanzie esplicite o implicite e senza impegno di supporto continuativo (vedi [`LICENSE-MIT`](LICENSE-MIT) e [`LICENSE-APACHE`](LICENSE-APACHE)).
> - **Sviluppo assistito da AI**: il codice sorgente e la documentazione di questo repository sono stati progettati e generati tramite l'uso di AI (**Gemini 4 Neon High** + **Gemini 4 Hydrogen High**).
> - **Zero AI dentro il prodotto**: l'eseguibile finale **non include alcun modello LLM/AI generativa**, non effettua chiamate di rete e non raccoglie alcuna telemetria. Tutto gira al 100% in locale in modo deterministico.

---

## Panoramica

**FerroPDF** è un lettore ed editor PDF desktop scritto in Rust pensato per aprire documenti istantaneamente, lavorare in modo completamente offline e offrire strumenti concreti di modifica (annotazioni, compilazione moduli, inserimento immagini, modifica testo, redazione reale irreversibile, cifratura AES-256, ottimizzazione e OCR offline) in ~25 MB su disco.

### Anteprima Interfaccia

<p align="center">
  <img src="assets/screenshots/ui-preview.png" alt="FerroPDF Interfaccia Reale" width="90%" />
</p>

---

## Funzionalità Disponibili (v1.3.0)

| Area | Funzionalità | Stato |
| :--- | :--- | :---: |
| **Rendering Fedele** | Motore **PDFium** con cache LRU thread-safe (256 MB) per zoom e scorrimento fluidi | ✅ Disponibile |
| **GUI Nativa GPU** | Interfaccia **Iced 0.14** (`wgpu` + fallback software `tiny-skia`), layout Document-First (~95% pagina) | ✅ Disponibile |
| **Navigazione & Ricerca** | Vista continua / 2 pagine / singola, miniature, `Ctrl + F` (focus automatico, `Esc` chiude), `Ctrl + Rotella Mouse`, `Ctrl + +/-/0` | ✅ Disponibile |
| **Organizzazione Pagine** | Ispezione metadati, Merge multi-PDF, Estrazione pagine, Rotazione permanente (GUI & CLI) | ✅ Disponibile |
| **Undo / Redo** | Command pattern deterministico (`CommandHistory`) per rotazioni, annotazioni e modifiche | ✅ Disponibile |
| **Annotazioni Zero-Flash** | Evidenziazione snappata sul testo (`/QuadPoints`), penna libera, note adesive, caselle di testo | ✅ Disponibile |
| **Compilazione Moduli** | AcroForm nativi + rilevamento euristico deterministico su PDF piatti (campi testo e checkbox) | ✅ Disponibile |
| **Editing & Redaction (M4)** | Inserimento/ridimensionamento immagini (PNG `/SMask`, JPEG, TIFF, BMP, WebP), modifica blocchi testo, **redazione irreversibile** (rimozione reale glifi + scrubbing pixel immagini + sanitize) | ✅ Disponibile |
| **Sicurezza, Export & OCR (M6)** | Cifratura **AES-256 / AES-128** e apertura PDF protetti, sanitize metadati/script, ottimizzatore PDF, export PNG/JPEG/TIFF/TXT, import immagini → PDF, **OCR offline** Windows nativo (`Windows.Media.Ocr`) per PDF ricercabili (`3 Tr`) | ✅ Disponibile |

Consulta i dettagli in [`docs/ROADMAP.md`](docs/ROADMAP.md).

---

## Prestazioni & Confronto Tempi di Apertura

I tempi sotto per **FerroPDF** sono stati misurati direttamente sul binario `--release` Windows x64 (`ferropdf-cli.exe` + `pdfium.dll`) per apertura e rasterizzazione della prima pagina a `1200 px` di larghezza. I valori per **Adobe Acrobat Reader** e **Google Chrome / Edge** sono riferimenti tipici su PC desktop Windows moderni (SSD NVMe):

| Applicazione | Impronta su Disco | Apertura + 1ª Pagina (Cold) | Apertura + 1ª Pagina (Warm) | Processi in Background / Rete | Editing, Redaction & AES-256 Offline |
| :--- | :---: | :---: | :---: | :---: | :---: |
| **FerroPDF v1.3.0** | **~25 MB** *(Setup ~10.5 MB)* | **~165 ms** *(5 pag.)* | **~21–30 ms** *(5–50 pag.)* | **Nessuno (100% offline)** | ✅ Inclusi e gratuiti |
| **Chrome / Edge (PDF Viewer)** | ~400–600 MB *(browser)* | ~200–500 ms *(browser già aperto)* / ~1–2 s *(cold)* | ~30–80 ms | Browser completo + servizi aggiornamento | ❌ Solo lettura / annotazioni base |
| **Adobe Acrobat Reader** | ~1.0–1.5 GB | ~1.5–4.0 s | ~0.7–1.5 s | Servizi updater / cloud attivi | ❌ Richiede abbonamento Pro |

> **Nota onesta**: se ti serve solo leggere rapidamente un PDF, **Chrome / Edge** sono già velocissimi perché usano lo stesso motore di rendering (**PDFium**) di FerroPDF. FerroPDF ha senso quando vuoi un'app desktop nativa leggera (~25 MB), completamente offline, senza dover tenere aperto un browser e con strumenti reali di **editing, redazione irreversibile, cifratura AES-256, ottimizzazione e OCR offline**.

---

## Requisiti Minimi di Sistema

| Componente | Requisito Minimo | Consigliato |
| :--- | :--- | :--- |
| **Sistema Operativo** | Windows 10 (build 1903+) / Windows 11 64-bit (`x64`) *(compilabile anche su Linux x64 / macOS)* | Windows 11 64-bit |
| **CPU** | Qualsiasi processore 64-bit dual-core (`x86_64`) | Quad-core o superiore |
| **RAM** | **512 MB** liberi *(cache render interna limitata a 256 MB)* | **2 GB+** per PDF pesanti ad alto zoom |
| **GPU** | **Nessuna GPU dedicata richiesta** *(fallback software automatico `tiny-skia`)* | GPU compatibile DirectX 12 / Vulkan / Metal (`wgpu`) |
| **Spazio su Disco** | **~35 MB** installato (~11 MB installer `.exe`) | 100 MB liberi per file temporanei/export |
| **Connessione Internet** | **Nessuna** (funziona al 100% offline) | — |
| **OCR Offline (Windows)** | Pacchetto lingua Windows già incluso nel sistema operativo (`Windows.Media.Ocr`) | — |

---

## Standard di Sicurezza & Privacy Applicati

FerroPDF applica standard di ingegneria e sicurezza verificati nel codice e in CI (dettagli completi in [`SECURITY.md`](SECURITY.md)):
- **100% Offline verificato**: zero crate HTTP/di rete nei manifest `Cargo.toml` del workspace; nessuna telemetria, nessun controllo aggiornamenti, nessun traffico cloud.
- **Audit automatico dipendenze**: pipeline CI con `cargo-deny` (database **RustSec**), `deprecated = "deny"`, `future_incompatible = "deny"`, `clippy::all = "deny"`.
- **Memory safety Rust**: zero blocchi `unsafe` nei crate core, parsing/riscrittura PDF, rendering e CLI; le uniche chiamate `unsafe` sono confinate alle API Win32 native di registrazione `.pdf` (`default_pdf.rs`, senza spawn nascosti di `reg.exe`).
- **Crittografia & Privacy**: cifratura standard **AES-256 (PDF 2.0)** e **AES-128** con chiavi generate da CSPRNG di sistema (`getrandom`); le password di apertura dei PDF cifrati restano **solo in RAM** e non vengono mai salvate su disco.
- **Redazione reale**: rimozione effettiva di operatori testo dallo stream e sovrascrittura a nero dei pixel delle immagini sottostanti (non una semplice barra nera sovrapposta).
- **Integrità release**: checksum `SHA-256` per ogni archivio/installer e rimozione dei percorsi locali dai binari (`--remap-path-prefix`).

> **Nota sul supporto sicurezza**: trattandosi di un progetto hobbistico fornito *as is*, non è garantito alcun SLA o supporto formale per vulnerabilità (vedi [`SECURITY.md`](SECURITY.md)).

---

## Installazione Rapida (Windows)

Scarica dalla pagina **[GitHub Releases](https://github.com/Code-Dani/FerroPDF/releases)**:
- **Installer Windows**: `FerroPDF-v1.3.0-win-x64-Setup.exe` (installazione per-utente senza privilegi di amministratore, associazione `.pdf` e disinstallatore nativo).
- **Versione Portatile**: `FerroPDF-v1.3.0-win-x64.zip` (estrai ed esegui `ferropdf.exe`).

> [!TIP]
> Poiché le release open-source pubbliche non usano un certificato commerciale a pagamento, Windows SmartScreen può mostrare l'avviso *"Windows ha protetto il PC"* al primo avvio. Puoi verificare l'integrità tramite il file `.sha256` allegato alla release oppure compilare direttamente dai sorgenti.

---

## Scorciatoie da Tastiera & Mouse

| Combinazione | Azione |
| :--- | :--- |
| `Ctrl + Rotella Mouse` | Zoom avanti / indietro fluido (senza scorrere la pagina) |
| `Ctrl + +` / `Ctrl + =` / `Ctrl + Numpad+` | Zoom avanti |
| `Ctrl + -` / `Ctrl + Numpad-` | Zoom indietro |
| `Ctrl + 0` / `Ctrl + Numpad0` | Reset zoom al 100% |
| `Ctrl + F` | Apri ricerca full-text con focus automatico (`Esc` chiude) |

---

## Architettura & Build da Sorgente

```text
crates/
├── ferropdf-core     # Modello sessione, Undo/Redo CommandHistory, Tile/Page LRU Cache
├── ferropdf-render   # Wrapper PDFium (rendering RGBA8, estrazione testo, export, Windows OCR)
├── ferropdf-struct   # Manipolazione pure-Rust via lopdf (merge, split, edit, redact, AES-256, optimize)
├── ferropdf-ui       # Applicazione desktop Iced 0.14 (wgpu / tiny-skia)
└── ferropdf-cli      # CLI batch per automazione e test end-to-end
```

### Prerequisiti
- **Rust** (`stable` via [rustup](https://rustup.rs/)).
- **Windows**: Visual Studio C++ Build Tools (MSVC).
- **Linux (Debian/Ubuntu)**:
  ```bash
  sudo apt-get install libxkbcommon-dev libwayland-dev libx11-dev libvulkan-dev pkg-config
  ```
- **PDFium** (per il rendering ad alta fedeltà): scarica `pdfium.dll` / `libpdfium.so` / `libpdfium.dylib` da [pdfium-binaries](https://github.com/bblanchon/pdfium-binaries/releases) e copialo in `assets/bin/` (oppure imposta `FERROPDF_PDFIUM_PATH`).

### Compilazione, Avvio & Test
```bash
git clone https://github.com/Code-Dani/FerroPDF.git
cd FerroPDF

# Avvia l'app desktop
cargo run -p ferropdf-ui

# Esempi CLI
cargo run -p ferropdf-cli -- sample --output samples/minimal_sample.pdf --pages 5
cargo run -p ferropdf-cli -- info samples/minimal_sample.pdf
cargo run -p ferropdf-cli -- optimize samples/minimal_sample.pdf -o optimized.pdf

# Quality gate completo
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Approfondimenti in [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md), [`docs/RELEASE_AND_SIGNING.md`](docs/RELEASE_AND_SIGNING.md) e [`docs/CONTRIBUTING.md`](docs/CONTRIBUTING.md).

---

## Licenza

Distribuito sotto doppia licenza a scelta tra:
- [MIT License](LICENSE-MIT)
- [Apache License, Version 2.0](LICENSE-APACHE)

Fornito **"AS IS"**, senza alcuna garanzia.
