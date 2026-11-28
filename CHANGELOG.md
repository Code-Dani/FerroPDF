# Changelog

Tutte le modifiche rilevanti a **FerroPDF** sono documentate in questo file.
Il formato segue [Keep a Changelog](https://keepachangelog.com/it/1.1.0/) e il progetto adotta [Semantic Versioning](https://semver.org/) sincronizzato con Windows PE Assembly Versioning (`MAJOR.MINOR.PATCH.0`).

## [1.3.0] - 2026-11-25

### Aggiunto
- **Milestone M4 — Editing Contenuti & Redazione Reale (`ferropdf-core`, `ferropdf-struct`, `ferropdf-ui`, `ferropdf-cli`)**:
  - **Inserimento, Spostamento e Ridimensionamento Immagini**: supporto PNG (con preservazione trasparenza `/SMask`), JPEG (`/DCTDecode` lossless passthrough), TIFF, BMP e WebP con maniglie interattive `⋮⋮` / `↔` / `✕` in UI e sottocomando CLI `insert-image`.
  - **Modifica Blocchi Testo Esistenti**: rilevamento automatico dei blocchi di testo (`EditableTextBlock`), editing inline su pagina in UI (`Modifica Testo`) con rimozione chirurgica degli operatori testo sottostanti e sostituzione batch via CLI `replace-text`.
  - **Redazione Irreversibile (`Oscura` / `redact`)**: rimozione effettiva dallo stream PDF dei glifi (`Tj`/`TJ`/`'`/`"`), scrubbing a nero dei pixel delle immagini XObject sottostanti, rimozione di annotazioni/widget nell'area oscurata, barra nera opaca permanente e sanitize automatico dei metadati.
- **Milestone M6 — Sicurezza, Ottimizzazione, Export/Import & OCR Offline**:
  - **Cifratura AES-256 (PDF 2.0) e AES-128** con password apertura/proprietario e permessi granulari (`Stampa`, `Copia`, `Modifica`), decifratura (`decrypt`) e barra inline di sblocco password per aprire PDF cifrati in GUI (password mantenuta solo in RAM).
  - **Sanitize Metadati (`sanitize`)**: rimozione `/Info`, stream XMP `/Metadata`, `/PieceInfo`, `/JavaScript`/`/JS`/`/OpenAction`/`/AA` e pruning oggetti orfani.
  - **Ottimizzazione & Compressione PDF (`optimize`)**: garbage collection oggetti, ricampionamento/ricompressione JPEG adattiva delle immagini XObject sovradimensionate, compressione Flate e Object/XRef Streams PDF 1.5+.
  - **Export & Import (`export-images`, `export-text`, `import-images`)**: esportazione pagine in PNG, JPEG, TIFF (DPI configurabile) e testo `.txt`; creazione PDF multipagina da una o più immagini.
  - **OCR Offline Deterministico (Zero AI generativa)**: motore nativo Windows **`Windows.Media.Ocr`** (firmato Microsoft, 100% offline, zero download modelli) con estrazione testo e iniezione di **layer testo invisibile ricercabile (`3 Tr`)** per rendere ricercabili (`Ctrl+F`) i PDF scansionati.
- **Scorciatoie Zoom & Ricerca (`ferropdf-ui`)**: supporto nativo `Ctrl + Rotella Mouse` (zoom fluido senza scorrimento pagina), `Ctrl + +` / `Ctrl + =` / `Ctrl + Numpad+` (zoom avanti), `Ctrl + -` / `Ctrl + Numpad-` (zoom indietro), `Ctrl + 0` (reset 100%) e `Ctrl + F` (ricerca con focus automatico, `Esc` per chiudere).
- **Hardening Windows Security & Firma Digitale Gratuita**:
  - Rimosso completamente lo spawn nascosto di `reg.exe` / `explorer.exe` in `default_pdf.rs`, sostituito da **API Win32 native** (`RegOpenKeyExW`, `RegCreateKeyExW`, `RegSetValueExW`, `ShellExecuteW`) per prevenire falsi positivi di Windows Defender.
  - Incorporato **Windows Application Manifest** (`asInvoker`, Windows 10/11, `PerMonitorV2` DPI) in `ferropdf.exe` e `ferropdf-cli.exe`.
  - Aggiunta opzione `-TrustLocalCert` a `scripts/package-release.ps1` per firma locale gratuita attendibile sul proprio PC (`Cert:\CurrentUser\Root` + `TrustedPublisher`).
  - Integrata firma gratuita open-source **SignPath Foundation** in `.github/workflows/release.yml` con policy dedicata in `SECURITY.md`.

## [1.2.0] - 2026-11-14

### Aggiunto
- **Evidenziazione Intelligente Ancorata al Testo (`snap_highlight_to_text`)**: trascinando con lo strumento `Evidenzia`, l'evidenziatore si aggancia con precisione ai singoli glifi e alle righe del PDF tramite PDFium (stile Google Chrome / Microsoft Edge) salvando `/QuadPoints` multi-riga reali.
- **Rilevamento Automatico e Compilazione Moduli (`Compila Moduli`)**:
  - Supporta sia **campi AcroForm nativi** (`/Widget` `/Tx` e `/Btn`) sia **rilevamento euristico in stile Apple Preview** su PDF piatti (linee di sottolineatura `____`, caselle rettangolari vuote e checkbox `☐` / `[ ]`).
  - Sovrapposizione interattiva di `text_input` e checkbox direttamente sulle coordinate esatte del foglio PDF con salvataggio permanente nel file finale.
- **Rendering Multi-Livello Zero-Flash**: separazione netta tra immagine base immutabile (`Layer 0`) e overlay trasparente/vettoriale (`Layer 1–2`) tramite `iced::widget::stack`, eliminando qualsiasi sfarfallio bianco o ricaricamento PDFium durante disegno e annotazione.

### Rimosso
- Rimossa l'opzione **Firma** (`AnnotationKind::Signature`) su richiesta utente.

## [1.1.0] - 2026-11-14

### Aggiunto
- **Barra Strumenti a Comparsa `Annota / Firma` (`ferropdf-ui`)**:
  - **Evidenziatore (`Highlight`)**: trascinamento interattivo sul testo con fusione *Multiply* (il testo nero sottostante rimane nitido al 100%) e salvataggio nel dizionario `/Annots` (`/Subtype /Highlight` + `/QuadPoints`) e content stream PDF.
  - **Disegno a Mano Libera (`Penna / Ink`)**: tracciamento polilinea fluido a 60 FPS sulla pagina con spessore e colore personalizzabili (`Giallo`, `Rosso`, `Blu`, `Verde`, `Nero`) e salvataggio vettoriale nel content stream PDF.
  - **Note Adesive (`StickyNote`)**: inserimento di badge e riquadri nota con testo personalizzato e dizionario standard `/Annots` (`/Subtype /Text`).
  - **Aggiunta di Testo (`TextBox`)**: scrittura diretta di testo sulla pagina PDF con scelta colore e dimensione carattere (`8pt`–`42pt`, font Type1 `Helvetica`).
  - **Firma Visiva e Calligrafica (`Signature`)**: supporto sia per firma disegnata a mano libera sia per timbro calligrafico (`Times-BoldItalic`) con nome del firmatario, riquadro di verifica e salvataggio permanente nel PDF.
- **Undo / Redo Completo per Annotazioni (`ferropdf-core`)**:
  - Nuovi comandi reversibili `AddAnnotationCommand` e `ClearPageAnnotationsCommand` integrati in `CommandHistory`.
- **Salvataggio PDF Annotato (`ferropdf-struct`)**:
  - Nuova API `apply_annotations_to_pdf` che incapsula lo stato grafico originale (`q ... Q`), registra i font standard Type1 (`Helvetica`, `Helvetica-Bold`, `Times-BoldItalic`) anche su dizionari `/Resources` indiretti e salva permanentemente tutte le annotazioni, i testi, le firme e le rotazioni.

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
