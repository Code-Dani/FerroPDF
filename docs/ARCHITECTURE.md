# Architettura di FerroPDF

FerroPDF è progettato come un **Cargo Workspace** modulare per garantire separazione netta delle responsabilità, compilazione incrementale rapida, testabilità end-to-end senza interfaccia grafica e indipendenza dal framework UI.

## Diagramma dei Crate

```mermaid
flowchart TD
    UI["ferropdf-ui (Iced 0.14 - wgpu / tiny-skia)"] --> CORE["ferropdf-core (Sessione, Command/Undo-Redo, TileCache LRU)"]
    CLI["ferropdf-cli (Automazione batch & test E2E)"] --> CORE
    CORE --> RENDER["ferropdf-render (pdfium-render worker pool asincrono)"]
    CORE --> STRUCT["ferropdf-struct (lopdf / pdf-writer: Merge, Split, Metadata, Redact)"]
```

## Principi di Design

1. **Zero blocchi sul Thread UI**:
   Ogni rasterizzazione di pagina o miniatura avviene su worker dedicati in `ferropdf-render`. La GUI riceve bitmap RGBA pronti per la GPU (`wgpu` texture o `tiny-skia` software fallback).
2. **Tile Cache LRU (`ferropdf-core::cache`)**:
   Le pagine ad alto zoom (es. 400%–1600%) vengono suddivise o memorizzate in cache LRU limitata in memoria, evitando esplosioni di RAM e scatti durante pan e scroll.
3. **Command Pattern (`ferropdf-core::command`)**:
   Ogni modifica al documento (rotazione, spostamento pagina, annotazione, editing testo, redazione) è incapsulata in un `DocumentCommand` con `execute()` e `undo()`, abilitando Undo/Redo illimitato e serializzabile.
4. **Doppio Motore PDF**:
   - **Lettura & Rendering Fedele (`ferropdf-render`)**: basato su `pdfium-render` (Google PDFium), il riferimento industriale per compatibilità su PDF complessi, font CJK/legacy, trasparenze e AcroForm.
   - **Manipolazione Strutturale (`ferropdf-struct`)**: basato su `lopdf` in pure-Rust per merge, split, rotazioni permanenti, rimozione metadati, watermark, cifratura e redazione reale sugli stream PDF.
