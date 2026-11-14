//! Default PDF file association detection and registration helpers.

#[cfg(windows)]
mod win {
    use std::os::windows::process::CommandExt;
    use std::path::PathBuf;
    use std::process::Command;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const FERROPDF_PROG_ID: &str = "FerroPDF.PDF";
    const APP_NAME: &str = "FerroPDF";

    fn system_root_bin(relative: &str) -> PathBuf {
        std::env::var_os("SystemRoot")
            .map(PathBuf::from)
            .map(|root| root.join(relative))
            .filter(|p| p.is_file())
            .unwrap_or_else(|| PathBuf::from(relative))
    }

    fn reg_query_value(key: &str, value_name: Option<&str>) -> Option<String> {
        let reg_exe = system_root_bin("System32\\reg.exe");
        let mut cmd = Command::new(reg_exe);
        cmd.creation_flags(CREATE_NO_WINDOW);
        cmd.args(["query", key]);
        match value_name {
            Some(name) => {
                cmd.args(["/v", name]);
            }
            None => {
                cmd.arg("/ve");
            }
        }

        let output = cmd.output().ok()?;
        if !output.status.success() {
            return None;
        }
        let stdout = String::from_utf8_lossy(&output.stdout);
        for line in stdout.lines() {
            let trimmed = line.trim();
            if let Some(pos) = trimmed.find("REG_SZ") {
                let val = trimmed[pos + "REG_SZ".len()..].trim();
                if val != "(value not set)" && !val.is_empty() {
                    return Some(val.to_owned());
                }
            } else if let Some(pos) = trimmed.find("REG_EXPAND_SZ") {
                let val = trimmed[pos + "REG_EXPAND_SZ".len()..].trim();
                if val != "(value not set)" && !val.is_empty() {
                    return Some(val.to_owned());
                }
            }
        }
        None
    }

    fn reg_set_sz(key: &str, value_name: Option<&str>, data: &str) -> Result<(), String> {
        let reg_exe = system_root_bin("System32\\reg.exe");
        let mut cmd = Command::new(reg_exe);
        cmd.creation_flags(CREATE_NO_WINDOW);
        cmd.args(["add", key]);
        match value_name {
            Some(name) => {
                cmd.args(["/v", name]);
            }
            None => {
                cmd.arg("/ve");
            }
        }
        cmd.args(["/t", "REG_SZ", "/d", data, "/f"]);

        let output = cmd
            .output()
            .map_err(|e| format!("Impossibile avviare reg.exe: {e}"))?;
        if output.status.success() {
            Ok(())
        } else {
            let err = String::from_utf8_lossy(&output.stderr);
            Err(format!("Aggiornamento registro fallito: {}", err.trim()))
        }
    }

    fn active_pdf_prog_id() -> Option<String> {
        reg_query_value(
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.pdf\UserChoiceLatest\ProgId",
            Some("ProgId"),
        )
        .or_else(|| {
            reg_query_value(
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.pdf\UserChoice",
                Some("ProgId"),
            )
        })
        .or_else(|| reg_query_value(r"HKCR\.pdf", None))
    }

    pub fn is_default_pdf_reader() -> bool {
        let Some(prog_id) = active_pdf_prog_id() else {
            return false;
        };
        if prog_id.eq_ignore_ascii_case(FERROPDF_PROG_ID) {
            return true;
        }
        let open_cmd_key = format!(r"HKCR\{prog_id}\shell\open\command");
        if let Some(cmd_line) = reg_query_value(&open_cmd_key, None) {
            let lower = cmd_line.to_ascii_lowercase();
            if lower.contains("ferropdf.exe") {
                return true;
            }
            if let Ok(exe) = std::env::current_exe()
                && let Some(exe_str) = exe.to_str()
                && lower.contains(&exe_str.to_ascii_lowercase())
            {
                return true;
            }
        }
        false
    }

    pub fn register_and_open_default_apps() -> Result<bool, String> {
        let exe = std::env::current_exe()
            .map_err(|e| format!("Impossibile determinare il percorso dell'eseguibile: {e}"))?;
        let exe_str = exe
            .to_str()
            .ok_or_else(|| "Percorso eseguibile non valido UTF-8.".to_owned())?;

        // Per-user ProgID registration (no administrator privileges required).
        let prog_key = format!(r"HKCU\Software\Classes\{FERROPDF_PROG_ID}");
        reg_set_sz(&prog_key, None, "FerroPDF Document")?;
        reg_set_sz(
            &format!(r"{prog_key}\DefaultIcon"),
            None,
            &format!("\"{exe_str}\",0"),
        )?;
        reg_set_sz(
            &format!(r"{prog_key}\shell\open\command"),
            None,
            &format!("\"{exe_str}\" \"%1\""),
        )?;

        reg_set_sz(
            r"HKCU\Software\Classes\.pdf\OpenWithProgids",
            Some(FERROPDF_PROG_ID),
            "",
        )?;

        // Register application capabilities so Windows Settings -> Default Apps lists FerroPDF for .pdf.
        reg_set_sz(
            r"HKCU\Software\FerroPDF\Capabilities",
            Some("ApplicationName"),
            APP_NAME,
        )?;
        reg_set_sz(
            r"HKCU\Software\FerroPDF\Capabilities",
            Some("ApplicationDescription"),
            "Lettore ed editor PDF nativo offline",
        )?;
        reg_set_sz(
            r"HKCU\Software\FerroPDF\Capabilities\FileAssociations",
            Some(".pdf"),
            FERROPDF_PROG_ID,
        )?;
        reg_set_sz(
            r"HKCU\Software\RegisteredApplications",
            Some(APP_NAME),
            r"Software\FerroPDF\Capabilities",
        )?;

        if is_default_pdf_reader() {
            return Ok(true);
        }

        // Open the official Windows Default Apps Settings screen directly on FerroPDF so the user can confirm `.pdf`.
        let explorer = system_root_bin("explorer.exe");
        let deep_link = format!("ms-settings:defaultapps?registeredAppUser={APP_NAME}");
        let launched = Command::new(&explorer).arg(&deep_link).spawn().is_ok()
            || Command::new(&explorer)
                .arg("ms-settings:defaultapps")
                .spawn()
                .is_ok();
        if !launched {
            return Err(
                "FerroPDF registrato, ma non è stato possibile aprire Impostazioni > App predefinite."
                    .to_owned(),
            );
        }

        Ok(false)
    }
}

#[cfg(not(windows))]
mod win {
    pub fn is_default_pdf_reader() -> bool {
        true
    }

    pub fn register_and_open_default_apps() -> Result<bool, String> {
        Ok(true)
    }
}

/// Returns `true` if FerroPDF is already registered as the active default handler for `.pdf` files.
pub fn is_default_pdf_reader() -> bool {
    win::is_default_pdf_reader()
}

/// Registers FerroPDF per-user `.pdf` capabilities and opens Windows Default Apps if not yet active.
/// Returns `Ok(true)` if already active as default, `Ok(false)` if Windows Settings was opened to complete selection.
pub fn register_and_open_default_apps() -> Result<bool, String> {
    win::register_and_open_default_apps()
}
