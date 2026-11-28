# Build Release, Installer Windows e Firma Locale

Questa guida documenta come compilare i pacchetti release di **FerroPDF** (`Setup.exe` e `.zip` portatile), come vengono gestiti gli avvisi di Windows Security e come firmare eventualmente i binari per uso personale locale.

> [!NOTE]
> FerroPDF è un progetto hobbistico fornito **"AS IS"**. Le release pubbliche su GitHub non includono un certificato Code Signing commerciale a pagamento.

---

## 1. Generazione Locale del Pacchetto Release (`win-x64`)

Lo script [`scripts/package-release.ps1`](../scripts/package-release.ps1) esegue automaticamente:
- Build ottimizzata (`cargo build --release --workspace` con `LTO = "thin"`, `opt-level = 3`, `strip = "symbols"`).
- **Rimozione dei percorsi locali** dai binari tramite `--remap-path-prefix` (`CARGO_ENCODED_RUSTFLAGS`), così nessun nome utente o percorso del PC di compilazione finisce in `ferropdf.exe`.
- Incorporazione di icona `assets/icons/app.ico`, Windows Application Manifest (`asInvoker`, `PerMonitorV2` DPI) e PE `VersionInfo` (`MAJOR.MINOR.PATCH.0`).
- Creazione della cartella standalone `dist/FerroPDF-vX.Y.Z-win-x64/`, dell'archivio `.zip`, dell'installer Windows **`FerroPDF-vX.Y.Z-win-x64-Setup.exe`** (se [Inno Setup 6](https://jrsoftware.org/isinfo.php) è installato) e dei relativi checksum `.sha256`.

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\package-release.ps1
```

---

## 2. Windows Security / SmartScreen & Accorgimenti nel Codice

Su Windows 10/11, gli eseguibili Rust non firmati da una CA commerciale possono attivare avvisi SmartScreen o falsi positivi euristici. FerroPDF riduce questi problemi a livello architetturale:
1. **Zero processi nascosti**: `crates/ferropdf-ui/src/default_pdf.rs` usa esclusivamente API Win32 native (`RegOpenKeyExW`, `RegSetValueExW`, `ShellExecuteW`), senza lanciare `reg.exe` o `cmd.exe`.
2. **Application Manifest & VersionInfo completi** in `ferropdf.exe` e `ferropdf-cli.exe`.
3. **OCR nativo di sistema** (`Windows.Media.Ocr` su Windows), senza DLL/modelli non firmati esterni.

### Firma Locale Self-Signed (Solo per il Proprio PC, 100% Gratuita)
Se compili FerroPDF sul tuo PC e vuoi una firma Authenticode valida sul tuo account Windows (senza privilegi di amministratore):

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\package-release.ps1 -SelfSignedDev -TrustLocalCert
```

- Genera un certificato locale `CN=FerroPDF Local Dev` in `Cert:\CurrentUser\My`.
- Firma `ferropdf.exe`, `ferropdf-cli.exe`, `pdfium.dll` e `Setup.exe`.
- Con `-TrustLocalCert`, installa il solo certificato pubblico in `Cert:\CurrentUser\Root` e `TrustedPublisher` (Windows chiederà una conferma grafica una sola volta).

*(Per uso aziendale o distribuzione con certificato `.pfx` personale, lo script supporta anche `$env:FERROPDF_SIGN_PFX` + `$env:FERROPDF_SIGN_PASSWORD` via `signtool.exe`.)*

---

## 3. Pubblicazione Automatica su GitHub Releases

Ogni push di un tag `v*.*.*` attiva [`.github/workflows/release.yml`](../.github/workflows/release.yml) su un runner pulito `windows-latest`, che compila e allega automaticamente `.zip`, `Setup.exe` e `.sha256` alla pagina GitHub Release:

```powershell
git tag -a v1.3.0 -m "FerroPDF v1.3.0"
git push origin main --tags
```
