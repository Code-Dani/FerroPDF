# Roadmap — Equivalente Adobe Acrobat in Rust (Zero AI)

Legenda: `[x]` Implementato · `[~]` In corso / Base pronta · `[ ]` Pianificato

## M0 — Fondamenta & Repository Open-Source
- [x] Inizializzazione Cargo Workspace (`ferropdf-core`, `ferropdf-render`, `ferropdf-struct`, `ferropdf-ui`, `ferropdf-cli`)
- [x] Configurazione VS Code (`rust-analyzer`, `clippy`, `rustfmt`, `CodeLLDB`)
- [x] Pipeline CI GitHub Actions (Windows, Linux, macOS)
- [x] Licenze duali `MIT OR Apache-2.0` e documentazione iniziale

## M1 — Lettore Veloce & Navigazione
- [~] Apertura documenti PDF con rendering ad alta fedeltà (PDFium) e cache LRU
- [~] Interfaccia desktop nativa (`Iced` con `wgpu` + fallback `tiny-skia`)
- [ ] Navigazione multi-tab, scroll continuo / pagina singola / doppia pagina
- [ ] Sidebar miniature (thumbnails), indice/segnalibri (Outline) e allegati
- [ ] Ricerca full-text (`Ctrl+F`) con evidenziazione istantanea e selezione testo
- [ ] Modalità scura adattiva, rotazione vista temporanea, stampa nativa OS

## M2 — Organizzazione Pagine & Strumenti Documento
- [~] Ispezione info/metadati, merge multi-PDF e split pagine (disponibili via core & CLI)
- [ ] Riordino pagine drag-and-drop nella vista griglia
- [ ] Inserimento pagine vuote o da altri documenti, duplicazione ed eliminazione
- [ ] Rotazione permanente, ritaglio margini (`CropBox` / `MediaBox`)
- [ ] Intestazioni, piè di pagina, numerazione Bates e filigrane (watermark)

## M3 — Annotazioni, Commenti & Misurazione
- [ ] Evidenziazione, sottolineatura, barrato e note adesive (sticky notes)
- [ ] Penna a mano libera (Ink), caselle di testo e forme vettoriali
- [ ] Timbri standard e personalizzati + pannello commenti filtrabile
- [ ] Import/Export annotazioni in formato standard XFDF

## M4 — Editing Contenuti & Redazione Reale
- [x] Inserimento, spostamento e ridimensionamento immagini (PNG con `/SMask`, JPEG, TIFF, BMP, WebP)
- [x] Modifica blocchi testo esistenti (ispezione bounding box/font + riscrittura stream)
- [x] **Redaction irreversibile**: rimozione effettiva di glyph, annotazioni e pixel delle immagini sottostanti + sanitize

## M5 — Moduli Interattivi & Firme Digitali
- [~] Compilazione completa AcroForm (testo, checkbox) e rilevamento euristico su PDF piatti
- [ ] Form Builder visuale (creazione campi e gestione tab-order)
- [ ] Firma digitale crittografica PAdES / CMS (`.p12`/`.pfx`, RFC 3161) e verifica certificati

## M6 — Sicurezza, Ottimizzazione & OCR Offline
- [x] Cifratura AES-128 / AES-256 con password di apertura/permessi, decifratura e apertura PDF protetti in GUI
- [x] Sanitize metadati (`/Info`, XMP, `/PieceInfo`, JavaScript/azioni)
- [x] Ottimizzazione/compressione PDF (ricampionamento immagini JPEG, garbage collection oggetti e Object Streams)
- [x] Export PNG/JPEG/TIFF/Text e importazione immagini in PDF multipagina
- [x] OCR locale offline deterministico (Windows native `Windows.Media.Ocr` + layer testo invisibile ricercabile `3 Tr`, zero AI generativa)
