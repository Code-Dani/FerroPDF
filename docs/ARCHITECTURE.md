# Architettura di FerroPDF

FerroPDF è strutturato come un **Cargo Workspace** modulare per mantenere separazione netta tra stato applicativo, rendering, manipolazione strutturale PDF, GUI desktop e CLI.

> Progetto hobbistico 100% offline fornito **"AS IS"** (sviluppo assistito da AI: Gemini 4 Neon High + Gemini 4 Hydrogen High; zero AI generativa dentro il prodotto).

## Diagramma dei Crate

```mermaid
flowchart TD
    UI["ferropdf-ui (Iced 0.14 - wgpu / tiny-skia)"] --> CORE["ferropdf-core (Sessione, Command/Undo-Redo, LRU Cache)"]
    CLI["ferropdf-cli (Automazione batch & test E2E)"] --> CORE
    CORE --> RENDER["ferropdf-render (PDFium, export PNG/JPEG/TIFF/TXT, Windows.Media.Ocr)"]
    CORE --> STRUCT["ferropdf-struct (lopdf + image: Merge, Split, Edit, Redact, AES-256, Optimize)"]
```

## Principi di Design

1. **Zero Dipendenze di Rete (100% Offline)**:
   Nessun crate del workspace include librerie HTTP o telemetria. Ogni operazione (incluso l'OCR locale via `Windows.Media.Ocr`) avviene strettamente sul dispositivo dell'utente.
2. **Rendering Zero-Flash Multi-Livello (`ferropdf-ui`)**:
   Ogni pagina è composta da 3 layer sovrapposti (`iced::widget::stack`): raster base PDFium immutabile (`Layer 0`), overlay trasparente leggero per evidenziazioni/inchiostro/anteprime redazione (`Layer 1`) e widget interattivi vettoriali per note, testo, immagini e campi modulo (`Layer 2`).
3. **LRU Page Cache (`ferropdf-core::cache`)**:
   La cache delle bitmap renderizzate è limitata a **256 MB** con eviction LRU, mantenendo fluido lo zoom e limitando il consumo di RAM.
4. **Command Pattern (`ferropdf-core::command`)**:
   Rotazioni, inserimenti/rimozioni di annotazioni, immagini, modifiche testo e aree di redazione passano da `CommandHistory` per Undo/Redo deterministico.
5. **Doppio Motore PDF**:
   - **Lettura, Rendering, Export & OCR (`ferropdf-render`)**: `pdfium-render` (Google PDFium) + `image` + `Windows.Media.Ocr` su Windows (con trait estensibile `OfflineOcrEngine`).
   - **Manipolazione Strutturale (`ferropdf-struct`)**: `lopdf` + `image` in pure Rust per merge, split, rotazioni, inserimento immagini con `/SMask`, riscrittura blocchi testo, redazione reale (stream + pixel), cifratura AES-256/128, sanitize metadati, ottimizzazione con Object Streams e iniezione layer OCR invisibile (`3 Tr`).
