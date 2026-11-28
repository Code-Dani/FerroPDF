# Build Release, Firma Digitale Gratuita (Code Signing) e Windows Security

Questa guida spiega come produrre il pacchetto `.exe` pronto per gli utenti finali, come ridurre i falsi positivi di **Windows Security (Defender / SmartScreen)** sui binari Rust e come **firmare digitalmente `ferropdf.exe` gratuitamente**.

---

## 1. Perché Windows Security può segnalare binari Rust (e come FerroPDF lo evita)

Windows Defender e SmartScreen applicano regole euristiche severe sugli eseguibili Rust non firmati. FerroPDF adotta le seguenti protezioni strutturali:
1. **Zero processi nascosti**: la registrazione del lettore PDF predefinito in `crates/ferropdf-ui/src/default_pdf.rs` usa esclusivamente **API Win32 native** (`RegOpenKeyExW`, `RegSetValueExW`, `ShellExecuteW`), senza mai lanciare `reg.exe` o `cmd.exe` in background.
2. **Windows Application Manifest incorporato**: `ferropdf.exe` e `ferropdf-cli.exe` includono manifest PE (`asInvoker`, Windows 10/11 `supportedOS`, DPI `PerMonitorV2`) e `VersionInfo` completa.
3. **OCR Nativo di Sistema**: su Windows l'OCR offline usa `Windows.Media.Ocr` (componente firmato Microsoft già incluso nel sistema operativo), senza scaricare né impacchettare eseguibili o DLL di terze parti.

---

## 2. Generazione Locale del Pacchetto Release (`ferropdf.exe`)

Lo script [`scripts/package-release.ps1`](../scripts/package-release.ps1) automatizza build `--release`, bundling di `pdfium.dll`, firma Authenticode opzionale, archivio `.zip` e checksum `.sha256`:

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\package-release.ps1
```

---

## 3. Firma Digitale 100% Gratuita (3 Modalità)

### Opzione A — Firma Locale Gratuita con Trust Automatico sul tuo PC (Consigliata per uso personale)
Genera un certificato Code Signing locale (`CN=FerroPDF Local Dev`), firma `ferropdf.exe`, `ferropdf-cli.exe` e `pdfium.dll`, e con `-TrustLocalCert` installa il certificato pubblico nell'archivio attendibile del tuo utente (`Cert:\CurrentUser\Root` e `Cert:\CurrentUser\TrustedPublisher`, **senza privilegi di amministratore**):

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\package-release.ps1 -SelfSignedDev -TrustLocalCert
```

Puoi verificare la firma valida con:
```powershell
Get-AuthenticodeSignature .\dist\FerroPDF-v1.3.0-win-x64\ferropdf.exe
```

### Opzione B — Firma Pubblica Gratuita per Open Source: SignPath Foundation (Riconosciuta da SmartScreen)
Per distribuire `ferropdf.exe` pubblicamente su GitHub **senza avvisi SmartScreen** e **a costo zero**:
1. Richiedi l'accesso gratuito OSS su **[SignPath Foundation](https://signpath.org/)** collegando il repository GitHub pubblico (la policy richiesta è già presente in [`SECURITY.md`](../SECURITY.md)).
2. Configura i seguenti **Repository Secrets** su GitHub (`Settings → Secrets and variables → Actions`):
   - `SIGNPATH_API_TOKEN`
   - `SIGNPATH_ORGANIZATION_ID`
   - `SIGNPATH_PROJECT_SLUG` (es. `ferropdf`)
   - `SIGNPATH_SIGNING_POLICY_SLUG` (es. `release-signing`)
3. A ogni tag `v*.*.*`, il workflow [`.github/workflows/release.yml`](../.github/workflows/release.yml) invierà automaticamente gli artefatti a SignPath per la firma HSM con certificato OV della SignPath Foundation e pubblicherà lo `.zip` firmato su GitHub Releases.

### Opzione C — Certificato `.pfx` / `.p12` Personale o Aziendale
Se possiedi già un certificato Code Signing `.pfx`:

```powershell
$env:FERROPDF_SIGN_PFX = "C:\percorso\certificato.pfx"
$env:FERROPDF_SIGN_PASSWORD = "password-segreta"
powershell -ExecutionPolicy Bypass -File .\scripts\package-release.ps1
```

Su GitHub Actions puoi configurare `WINDOWS_CERT_PFX_BASE64` e `WINDOWS_CERT_PASSWORD`.

---

## 4. Segnalazione Falsi Positivi a Microsoft Defender (Gratuito)

Se dopo una nuova compilazione Windows Defender segnala un falso positivo su un binario pulito:
1. Invia il file `ferropdf.exe` tramite il portale ufficiale **[Microsoft Security Intelligence](https://www.microsoft.com/en-us/wdsi/filesubmission)** selezionando *Software developer → Incorrectly detected as malware/malicious*.
2. Microsoft aggiorna normalmente le firme cloud Defender entro 24–48 ore.
3. Durante lo sviluppo locale, puoi aggiungere la sola cartella `target\` del workspace alle esclusioni di Windows Security per velocizzare `cargo build` ed evitare scansioni ripetute dei binari intermedi di debug.

---

## 5. Pubblicazione su GitHub Releases

```powershell
git add .
git commit -m "release: v1.3.0"
git tag v1.3.0
git push origin main --tags
```
