# Contribuire a FerroPDF

**FerroPDF** è un progetto hobbistico open-source fornito **"AS IS"** (sviluppato con l'ausilio di AI: Gemini 4 Neon High + Gemini 4 Hydrogen High). Pull Request, bug report e miglioramenti sono benvenuti, tenendo presente che la revisione avviene su base *best-effort*.

## Principi del Progetto
1. **Zero AI dentro il prodotto**: nessuna dipendenza LLM, nessuna chiamata cloud, nessuna telemetria.
2. **100% Offline**: non aggiungere crate di rete nei crate applicativi.
3. **Document-First UI**: i pannelli secondari partono chiusi di default.

## Requisiti di Sviluppo

1. **Rust Toolchain** (`stable`, gestita tramite `rust-toolchain.toml`):
   - **Windows**: `rustup` con target `x86_64-pc-windows-msvc` e Visual Studio C++ Build Tools.
   - **Linux (Debian/Ubuntu)**: `sudo apt install libxkbcommon-dev libwayland-dev libx11-dev libvulkan-dev pkg-config`
   - **macOS**: Xcode Command Line Tools (`xcode-select --install`).
2. **PDFium** (opzionale per compilare/testare `ferropdf-struct` e `ferropdf-core`, necessario per rendering in `ferropdf-render`):
   - Posiziona `pdfium.dll` / `libpdfium.so` / `libpdfium.dylib` in `assets/bin/` oppure imposta `FERROPDF_PDFIUM_PATH`.

## Quality Gate Obbligatorio Prima di una Pull Request

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --workspace
```

## Convenzioni Commit

Seguiamo [Conventional Commits](https://www.conventionalcommits.org/):
- `feat(struct): ...`
- `fix(ui): ...`
- `docs: ...`
- `ci: ...`
