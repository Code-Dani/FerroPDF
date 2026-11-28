# Roadmap — FerroPDF (v1.3.0)

> Progetto hobbistico open-source fornito **"AS IS"**, senza impegno su tempistiche o completamento delle milestone future. Sviluppato con supporto AI (Gemini 4 Neon High + Gemini 4 Hydrogen High); il prodotto compilato è 100% offline e privo di AI generativa.

Legenda: `[x]` Implementato · `[~]` Parziale / Base pronta · `[ ]` Pianificato (best-effort)

## M0 — Fondamenta & Repository Open-Source
- [x] Inizializzazione Cargo Workspace (`ferropdf-core`, `ferropdf-render`, `ferropdf-struct`, `ferropdf-ui`, `ferropdf-cli`)
- [x] Configurazione VS Code (`rust-analyzer`, `clippy`, `rustfmt`, `CodeLLDB`)
- [x] Pipeline CI GitHub Actions (Windows, Linux, macOS + `cargo-deny` RustSec)
- [x] Licenze duali `MIT OR Apache-2.0`, installer Windows Inno Setup e documentazione

## M1 — Lettore Veloce & Navigazione
- [x] Apertura documenti PDF con rendering ad alta fedeltà (PDFium) e cache LRU (256 MB)
- [x] Interfaccia desktop nativa (`Iced 0.14` con `wgpu` + fallback `tiny-skia`)
- [x] Scroll continuo / pagina singola / doppia pagina + sidebar miniature
- [x] Ricerca full-text (`Ctrl+F` con focus automatico ed evidenziazione occorrenze) e zoom `Ctrl + Rotella` / `Ctrl + +/-/0`
- [~] Navigazione multi-tab, indice/segnalibri (Outline) in UI e stampa nativa OS

## M2 — Organizzazione Pagine & Strumenti Documento
- [x] Ispezione info/metadati, merge multi-PDF, estrazione pagine e rotazione permanente (GUI & CLI)
- [ ] Riordino pagine drag-and-drop nella vista griglia
- [ ] Inserimento pagine vuote, duplicazione/eliminazione pagine, ritaglio margini (`CropBox`) e watermark

## M3 — Annotazioni & Commenti
- [x] Evidenziazione snappata sul testo (`/QuadPoints`), penna a mano libera (Ink), note adesive e caselle di testo
- [x] Undo / Redo deterministico (`CommandHistory`)
- [ ] Sottolineatura/barrato dedicati, forme vettoriali, timbri e import/export XFDF

## M4 — Editing Contenuti & Redazione Reale
- [x] Inserimento, spostamento e ridimensionamento immagini (PNG con `/SMask`, JPEG, TIFF, BMP, WebP)
- [x] Modifica blocchi testo esistenti (rilevamento blocchi + modifica inline + riscrittura stream)
- [x] **Redaction irreversibile**: rimozione effettiva di glifi, annotazioni e pixel delle immagini sottostanti + sanitize

## M5 — Moduli Interattivi & Firme Digitali
- [~] Compilazione AcroForm (testo, checkbox) e rilevamento euristico su PDF piatti
- [ ] Form Builder visuale (creazione campi e tab-order)
- [ ] Firma digitale crittografica PAdES / CMS (`.p12`/`.pfx`, RFC 3161) e verifica certificati

## M6 — Sicurezza, Ottimizzazione & OCR Offline
- [x] Cifratura AES-256 / AES-128 con password di apertura/permessi, decifratura e apertura PDF protetti in GUI
- [x] Sanitize metadati (`/Info`, XMP, `/PieceInfo`, JavaScript/azioni)
- [x] Ottimizzazione/compressione PDF (ricampionamento immagini JPEG, garbage collection oggetti e Object Streams)
- [x] Export PNG/JPEG/TIFF/Text e importazione immagini in PDF multipagina
- [x] OCR locale offline deterministico (Windows native `Windows.Media.Ocr` + layer testo invisibile ricercabile `3 Tr`)
