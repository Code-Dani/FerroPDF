# Contribuire a FerroPDF

Grazie per il tuo interesse nel contribuire a **FerroPDF**!

## Requisiti di Sviluppo

1. **Rust Toolchain** (`stable`, gestita automaticamente tramite `rust-toolchain.toml`):
   - Windows: installa `rustup` con target `x86_64-pc-windows-msvc` e Visual Studio C++ Build Tools.
   - Linux (Debian/Ubuntu): `sudo apt install libxkbcommon-dev libwayland-dev libx11-dev libvulkan-dev pkg-config`
   - macOS: Xcode Command Line Tools (`xcode-select --install`).
2. **PDFium Dynamic Library** (per `ferropdf-render`):
   - Posiziona `pdfium.dll` (Windows), `libpdfium.so` (Linux) o `libpdfium.dylib` (macOS) nella cartella dell'eseguibile, in `assets/bin/`, oppure imposta `FERROPDF_PDFIUM_PATH`.
   - I comandi strutturali in `ferropdf-struct` / `ferropdf-cli` (`info`, `merge`, `split`, `rotate`) funzionano in **pure Rust** anche senza `pdfium.dll`.

## Controlli Prima di una Pull Request

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## Convenzioni Commit

Seguiamo [Conventional Commits](https://www.conventionalcommits.org/):
- `feat(render): ...`
- `fix(struct): ...`
- `docs: ...`
- `chore(ci): ...`
