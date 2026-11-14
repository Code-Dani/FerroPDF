# Build Release, Firma Digitale (Code Signing) e Pubblicazione `.exe`

Questa guida spiega come produrre il pacchetto `.exe` pronto per gli utenti finali, come **firmarlo digitalmente (Authenticode)** per evitare gli avvisi di Windows SmartScreen / Smart App Control, e come pubblicarlo su **GitHub Releases**.

---

## 1. Generazione Locale del Pacchetto Release (`ferropdf.exe`)

Lo script [`scripts/package-release.ps1`](../scripts/package-release.ps1) automatizza:
- Compilazione ottimizzata (`cargo build --release --workspace` con `LTO = "thin"`, `opt-level = 3`, `strip = "symbols"`).
- Sottosistema Windows GUI nativo (`windows_subsystem = "windows"` in release: **nessuna finestra terminale nera** all'avvio di `ferropdf.exe`).
- Incorporazione dell'icona `assets/icons/app.ico` e dell'Assembly Version `1.0.0.0` dentro l'eseguibile.
- Creazione della cartella standalone `dist/FerroPDF-v1.0.0-win-x64/` (con `ferropdf.exe`, `ferropdf-cli.exe`, `pdfium.dll`, licenze e `README.md`), dell'archivio `.zip` e del checksum `.sha256`.

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\package-release.ps1
```

---

## 2. Firma Digitale dell'Eseguibile (Windows Authenticode)

Windows 11 (**SmartScreen** e **Smart App Control**) mostra avvisi o blocca gli eseguibili `.exe` non firmati. Hai **3 modalità** per firmare `ferropdf.exe`:

### Opzione A — Certificato Locale Self-Signed (per test e uso personale su Windows)
Lo script `package-release.ps1` supporta il flag `-SelfSignedDev`, che genera un certificato Code Signing locale nel tuo Windows Certificate Store e firma `ferropdf.exe` e `ferropdf-cli.exe` con `Set-AuthenticodeSignature`:

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\package-release.ps1 -SelfSignedDev
```

### Opzione B — Certificato `.pfx` / `.p12` (OV / EV / Organizzazione)
Se disponi di un certificato Code Signing `.pfx`:

```powershell
$env:FERROPDF_SIGN_PFX = "C:\percorso\certificato.pfx"
$env:FERROPDF_SIGN_PASSWORD = "password-segreta"
powershell -ExecutionPolicy Bypass -File .\scripts\package-release.ps1
```
Lo script utilizza `signtool.exe sign /fd SHA256 /tr http://timestamp.digicert.com /td SHA256` per applicare firma e marca temporale RFC 3161.

### Opzione C — Firma Gratuita per Progetti Open-Source su GitHub (SignPath Foundation / Azure Trusted Signing)
Per i progetti open-source su GitHub:
- **[SignPath.io Open Source](https://signpath.io/)**: offre certificati Code Signing gratuiti riconosciuti da Microsoft SmartScreen per repository open-source pubblici.
- **GitHub Actions Automatic Release** ([`.github/workflows/release.yml`](../.github/workflows/release.yml)): configurando i secret `WINDOWS_CERT_PFX_BASE64` e `WINDOWS_CERT_PASSWORD` nelle impostazioni del repository GitHub, ogni tag `v*.*.*` firma automaticamente `ferropdf.exe` e pubblica lo `.zip` su GitHub Releases.

---

## 3. Pubblicazione su GitHub Releases

Quando sei pronto a pubblicare una nuova versione (es. `v1.0.0`):

```powershell
git add .
git commit -m "release: v1.0.0"
git tag v1.0.0
git push origin main --tags
```

Il workflow [`.github/workflows/release.yml`](../.github/workflows/release.yml) compilerà automaticamente la versione release, allegherà `pdfium.dll`, firmerà i binari (se i secret sono presenti) e creerà la pagina **GitHub Release** con `FerroPDF-v1.0.0-win-x64.zip` e `FerroPDF-v1.0.0-win-x64.zip.sha256`.
