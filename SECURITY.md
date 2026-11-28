# Security Policy

## Disclaimer — Progetto Hobbistico ("AS IS")

**FerroPDF** è un progetto hobbistico open-source sviluppato con il supporto di AI (**Gemini 4 Neon High** + **Gemini 4 Hydrogen High**) e distribuito **"AS IS" (così com'è)** sotto licenze MIT / Apache-2.0, **senza alcuna garanzia esplicita o implicita**.

- **Supporto di sicurezza non garantito**: non è garantito alcun tempo di risposta, SLA o manutenzione continuativa per eventuali vulnerabilità o bug.
- Eventuali segnalazioni tramite **GitHub Security Advisories** o **GitHub Issues** sono comunque benvenute e verranno valutate su base *best-effort* compatibilmente con il tempo disponibile.

---

## Architettura 100% Offline & Privacy

FerroPDF è progettato per funzionare **esclusivamente in locale (100% offline)**:
- **Zero connettività di rete**: nessuno dei 5 crate del workspace (`ferropdf-core`, `ferropdf-render`, `ferropdf-struct`, `ferropdf-ui`, `ferropdf-cli`) include dipendenze HTTP/di rete o telemetria.
- **Zero AI generativa nel prodotto**: sebbene il codice sia stato generato/revisionato con l'aiuto di AI, i binari distribuiti sono al 100% deterministici e non contengono modelli generativi né inviano documenti a server esterni.
- **Credenziali solo in memoria**: le password inserite per aprire PDF cifrati restano esclusivamente nella RAM della sessione attiva e non vengono mai scritte su disco.

---

## Standard di Sicurezza Applicati (Verificati)

Nonostante la natura hobbistica del progetto, durante lo sviluppo e nella pipeline CI vengono applicati controlli automatici rigorosi:

| Controllo | Implementazione Verificata |
| :--- | :--- |
| **Audit Vulnerabilità (RustSec)** | Pipeline CI automatica con `cargo-deny` (`deny.toml`) su advisories, crate *yanked*, *unsound* e conformità licenze OSS. |
| **Zero Deprecazioni & Lint Rigorosi** | In `Cargo.toml`: `deprecated = "deny"`, `future_incompatible = "deny"`, `clippy::all = "deny"`, `dbg_macro = "deny"`, `todo = "deny"`, `unimplemented = "deny"`. |
| **Superficie `unsafe` Minimale** | Zero blocchi `unsafe` in `ferropdf-core`, `ferropdf-struct`, `ferropdf-render`, `ferropdf-cli` e `ferropdf-ui/src/main.rs`. Gli unici blocchi `unsafe` (9 chiamate FFI documentate) sono isolati in `crates/ferropdf-ui/src/default_pdf.rs` per le API Win32 del Registro/Shell (evitando l'esecuzione nascosta di `reg.exe`). |
| **Cifratura PDF Standard** | Supporto **AES-256 (PDF 2.0, V=5/R=6)** e **AES-128 (V=4)** via `lopdf` con generazione chiavi tramite CSPRNG di sistema (`getrandom`). |
| **Redazione Irreversibile** | Rimozione reale dallo stream PDF degli operatori testo intersecanti, scrubbing a nero dei pixel delle immagini XObject sottostanti, eliminazione annotazioni nell'area oscurata e sanitize opzionale dei metadati (`/Info`, XMP, `/PieceInfo`, JavaScript/azioni). |
| **Build Pulite & Integrità** | Rimozione dei percorsi macchina locali dai binari (`--remap-path-prefix`), manifest PE `asInvoker` su Windows, checksum `SHA-256` generati per ogni artefatto di release. |
| **OCR Locale Deterministico** | Su Windows utilizza il motore nativo del sistema operativo (`Windows.Media.Ocr`), firmato Microsoft e 100% offline, senza scaricare eseguibili o pesi esterni. |

---

## Nota sui Componenti di Terze Parti

Il rendering ad alta fedeltà si appoggia a **Google PDFium** (`pdfium.dll` / `libpdfium.so` / `libpdfium.dylib`), scaricato in CI dai binari ufficiali di [`bblanchon/pdfium-binaries`](https://github.com/bblanchon/pdfium-binaries). Per l'apertura di PDF non fidati di origine sconosciuta valgono sempre le normali precauzioni di sicurezza di sistema.
