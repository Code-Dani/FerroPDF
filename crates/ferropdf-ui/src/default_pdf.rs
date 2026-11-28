//! Default PDF file association detection and registration helpers.
//!
//! Uses direct Win32 Registry and Shell APIs on Windows (zero hidden `reg.exe` / `explorer.exe`
//! child processes) to stay clean and avoid antivirus/Windows Security heuristic false positives.

#[cfg(windows)]
mod win {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr;

    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CLASSES_ROOT, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_EXPAND_SZ,
        REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey, RegCreateKeyExW, RegOpenKeyExW,
        RegQueryValueExW, RegSetValueExW,
    };
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    const FERROPDF_PROG_ID: &str = "FerroPDF.PDF";
    const APP_NAME: &str = "FerroPDF";

    fn to_wide_null(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(Some(0)).collect()
    }

    fn reg_query_value(root: HKEY, subkey: &str, value_name: Option<&str>) -> Option<String> {
        let subkey_w = to_wide_null(subkey);
        let value_w = value_name.map(to_wide_null);
        let value_ptr = value_w.as_ref().map_or(ptr::null(), |v| v.as_ptr());

        let mut hkey: HKEY = ptr::null_mut();
        // SAFETY: Valid root HKEY and NUL-terminated UTF-16 subkey string; handle closed below.
        let open_res = unsafe { RegOpenKeyExW(root, subkey_w.as_ptr(), 0, KEY_READ, &mut hkey) };
        if open_res != ERROR_SUCCESS {
            return None;
        }

        let mut reg_type: u32 = 0;
        let mut byte_len: u32 = 0;
        // SAFETY: Querying required buffer length for an open HKEY.
        let size_res = unsafe {
            RegQueryValueExW(
                hkey,
                value_ptr,
                ptr::null_mut(),
                &mut reg_type,
                ptr::null_mut(),
                &mut byte_len,
            )
        };
        if size_res != ERROR_SUCCESS
            || byte_len == 0
            || (reg_type != REG_SZ && reg_type != REG_EXPAND_SZ)
        {
            // SAFETY: Valid handle opened by RegOpenKeyExW.
            unsafe { RegCloseKey(hkey) };
            return None;
        }

        let word_len = (byte_len as usize).div_ceil(2);
        let mut buf = vec![0_u16; word_len];
        let mut actual_len = (word_len * 2) as u32;
        // SAFETY: `buf` has capacity `actual_len` bytes and is valid for writes.
        let read_res = unsafe {
            RegQueryValueExW(
                hkey,
                value_ptr,
                ptr::null_mut(),
                &mut reg_type,
                buf.as_mut_ptr().cast::<u8>(),
                &mut actual_len,
            )
        };
        // SAFETY: Valid handle opened by RegOpenKeyExW.
        unsafe { RegCloseKey(hkey) };

        if read_res != ERROR_SUCCESS {
            return None;
        }

        let read_words = (actual_len as usize / 2).min(buf.len());
        let trimmed = &buf[..read_words];
        let end = trimmed
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(trimmed.len());
        let decoded = String::from_utf16_lossy(&trimmed[..end]).trim().to_owned();
        if decoded.is_empty() {
            None
        } else {
            Some(decoded)
        }
    }

    fn reg_set_sz(
        root: HKEY,
        subkey: &str,
        value_name: Option<&str>,
        data: &str,
    ) -> Result<(), String> {
        let subkey_w = to_wide_null(subkey);
        let value_w = value_name.map(to_wide_null);
        let value_ptr = value_w.as_ref().map_or(ptr::null(), |v| v.as_ptr());
        let data_w = to_wide_null(data);
        let data_bytes = (data_w.len() * 2) as u32;

        let mut hkey: HKEY = ptr::null_mut();
        // SAFETY: Valid HKEY root and NUL-terminated UTF-16 subkey; handle closed below.
        let create_res = unsafe {
            RegCreateKeyExW(
                root,
                subkey_w.as_ptr(),
                0,
                ptr::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_WRITE,
                ptr::null(),
                &mut hkey,
                ptr::null_mut(),
            )
        };
        if create_res != ERROR_SUCCESS {
            return Err(format!(
                "Impossibile creare chiave registro ({subkey}): codice {create_res}"
            ));
        }

        // SAFETY: `data_w` is a valid NUL-terminated UTF-16 buffer of length `data_bytes`.
        let set_res = unsafe {
            RegSetValueExW(
                hkey,
                value_ptr,
                0,
                REG_SZ,
                data_w.as_ptr().cast::<u8>(),
                data_bytes,
            )
        };
        // SAFETY: Valid handle opened by RegCreateKeyExW.
        unsafe { RegCloseKey(hkey) };

        if set_res == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(format!(
                "Aggiornamento registro fallito ({subkey}): codice {set_res}"
            ))
        }
    }

    fn open_shell_uri(uri: &str) -> bool {
        let verb = to_wide_null("open");
        let target = to_wide_null(uri);
        // SAFETY: Valid NUL-terminated UTF-16 strings passed to ShellExecuteW.
        let res = unsafe {
            ShellExecuteW(
                ptr::null_mut(),
                verb.as_ptr(),
                target.as_ptr(),
                ptr::null(),
                ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        (res as isize) > 32
    }

    fn active_pdf_prog_id() -> Option<String> {
        reg_query_value(
            HKEY_CURRENT_USER,
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.pdf\UserChoiceLatest\ProgId",
            Some("ProgId"),
        )
        .or_else(|| {
            reg_query_value(
                HKEY_CURRENT_USER,
                r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.pdf\UserChoice",
                Some("ProgId"),
            )
        })
        .or_else(|| reg_query_value(HKEY_CLASSES_ROOT, ".pdf", None))
    }

    pub fn is_default_pdf_reader() -> bool {
        let Some(prog_id) = active_pdf_prog_id() else {
            return false;
        };
        if prog_id.eq_ignore_ascii_case(FERROPDF_PROG_ID) {
            return true;
        }
        let open_cmd_key = format!(r"{prog_id}\shell\open\command");
        if let Some(cmd_line) = reg_query_value(HKEY_CLASSES_ROOT, &open_cmd_key, None) {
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
        let prog_key = format!(r"Software\Classes\{FERROPDF_PROG_ID}");
        reg_set_sz(HKEY_CURRENT_USER, &prog_key, None, "FerroPDF Document")?;
        reg_set_sz(
            HKEY_CURRENT_USER,
            &format!(r"{prog_key}\DefaultIcon"),
            None,
            &format!("\"{exe_str}\",0"),
        )?;
        reg_set_sz(
            HKEY_CURRENT_USER,
            &format!(r"{prog_key}\shell\open\command"),
            None,
            &format!("\"{exe_str}\" \"%1\""),
        )?;

        reg_set_sz(
            HKEY_CURRENT_USER,
            r"Software\Classes\.pdf\OpenWithProgids",
            Some(FERROPDF_PROG_ID),
            "",
        )?;

        // Register application capabilities so Windows Settings -> Default Apps lists FerroPDF for .pdf.
        reg_set_sz(
            HKEY_CURRENT_USER,
            r"Software\FerroPDF\Capabilities",
            Some("ApplicationName"),
            APP_NAME,
        )?;
        reg_set_sz(
            HKEY_CURRENT_USER,
            r"Software\FerroPDF\Capabilities",
            Some("ApplicationDescription"),
            "Lettore ed editor PDF nativo offline",
        )?;
        reg_set_sz(
            HKEY_CURRENT_USER,
            r"Software\FerroPDF\Capabilities\FileAssociations",
            Some(".pdf"),
            FERROPDF_PROG_ID,
        )?;
        reg_set_sz(
            HKEY_CURRENT_USER,
            r"Software\RegisteredApplications",
            Some(APP_NAME),
            r"Software\FerroPDF\Capabilities",
        )?;

        if is_default_pdf_reader() {
            return Ok(true);
        }

        // Open the official Windows Default Apps Settings screen directly via ShellExecuteW.
        let deep_link = format!("ms-settings:defaultapps?registeredAppUser={APP_NAME}");
        if !open_shell_uri(&deep_link) && !open_shell_uri("ms-settings:defaultapps") {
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
