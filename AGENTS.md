# AGENTS.md — Regole Operative e Versioning per Agenti AI

Questo documento definisce le regole **obbligatorie** per qualsiasi agente AI (Antigravity, Copilot, Cursor, Claude Code, ecc.) o sviluppatore umano che modifica il repository **FerroPDF**.

---

## 1. Filosofia del Progetto

1. **Zero AI dentro il prodotto**: FerroPDF non deve mai includere LLM, chatbot, riassunti generativi o chiamate cloud. Ogni funzionalità (incluso l'eventuale OCR futuro) deve essere deterministica e 100% offline.
2. **Document-First UI**: Il documento PDF deve occupare la quasi totalità della finestra (~95%). Pannelli secondari (miniature, ispettore, ricerca, commenti) partono chiusi di default e usano colori neutri a basso contrasto.
3. **Zero Deprecazioni & Zero Vulnerabilità**:
   - In `Cargo.toml` è attivo `deprecated = "deny"`, `future_incompatible = "deny"`, `clippy::all = "deny"`.
   - Tutte le dipendenze devono essere mantenute alle ultime release stabili/LTS compatibili e superare `cargo-deny` (`deny.toml`).

---

## 2. Struttura e Regole di Versioning (`MAJOR.MINOR.PATCH`)

La versione corrente è **`1.3.0`**.

### Single Source of Truth (3 punti sincronizzati)
Ogni bump di versione **deve** aggiornare contestualmente:
1. [`VERSION`](VERSION) (es. `1.0.0`)
2. [`Cargo.toml`](Cargo.toml) → `[workspace.package] version = "1.0.0"`
   *(Nota: `crates/ferropdf-ui/build.rs` e `crates/ferropdf-cli/build.rs` leggono automaticamente `CARGO_PKG_VERSION` e aggiornano l'**Assembly Version Windows PE** `FileVersion` e `ProductVersion` a `MAJOR.MINOR.PATCH.0` dentro `ferropdf.exe` e `ferropdf-cli.exe`).*
3. [`CHANGELOG.md`](CHANGELOG.md) → nuova sezione `## [X.Y.Z] - YYYY-MM-DD`

### Quando incrementare quale numero
| Tipo di modifica | Incremento | Esempio |
| :--- | :--- | :--- |
| **Bugfix, ottimizzazione performance, fix UI, bump dipendenze patch/minor interne** | **PATCH** (`1.0.x`) | `1.0.0` → `1.0.1` |
| **Nuova funzionalità utente retrocompatibile** (es. ricerca testo, annotazioni, merge da GUI, firme PAdES) | **MINOR** (`1.x.0`) | `1.0.1` → `1.1.0` |
| **Cambiamento incompatibile** (breaking change CLI, cambio architettura workspace o formato configurazione) | **MAJOR** (`x.0.0`) | `1.4.2` → `2.0.0` |

---

## 3. Quality Gate Obbligatorio (Prima di Concludere Qualsiasi Task)

Nessun agente può dichiarare concluso un task senza aver eseguito e verificato con `exit code 0`:

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --workspace
```

---

## 4. Packaging, Firma e Release `.exe`

Per generare la build di distribuzione Windows (`dist/FerroPDF-vX.Y.Z-win-x64.zip` + `.sha256` + firma Authenticode opzionale):

```powershell
powershell -ExecutionPolicy Bypass -File scripts/package-release.ps1
```

Consulta [`docs/VERSIONING.md`](docs/VERSIONING.md) e [`docs/RELEASE_AND_SIGNING.md`](docs/RELEASE_AND_SIGNING.md) per i dettagli completi.
