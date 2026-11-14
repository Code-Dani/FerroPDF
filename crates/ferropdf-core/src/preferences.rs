use std::fs;
use std::path::PathBuf;

use crate::document::{DocumentSession, ViewMode};

const PREF_VERSION: &str = "1";

/// Persistent deterministic user preferences stored offline in the user's config directory.
#[derive(Debug, Clone, PartialEq)]
pub struct UserPreferences {
    pub view_mode: ViewMode,
    pub zoom: f32,
    pub show_pages_sidebar: bool,
    pub show_inspector: bool,
}

impl Default for UserPreferences {
    fn default() -> Self {
        Self {
            view_mode: ViewMode::ContinuousScroll,
            zoom: 1.0,
            show_pages_sidebar: true,
            show_inspector: false,
        }
    }
}

impl UserPreferences {
    /// Returns the per-user configuration file path (`%APPDATA%\FerroPDF\preferences.cfg` on Windows).
    #[must_use]
    pub fn default_path() -> Option<PathBuf> {
        #[cfg(windows)]
        {
            std::env::var_os("APPDATA")
                .map(PathBuf::from)
                .map(|dir| dir.join("FerroPDF").join("preferences.cfg"))
        }
        #[cfg(not(windows))]
        {
            std::env::var_os("XDG_CONFIG_HOME")
                .map(PathBuf::from)
                .or_else(|| {
                    std::env::var_os("HOME")
                        .map(PathBuf::from)
                        .map(|h| h.join(".config"))
                })
                .map(|dir| dir.join("ferropdf").join("preferences.cfg"))
        }
    }

    /// Parses preferences from key-value text, falling back safely to defaults on unknown or invalid fields.
    #[must_use]
    pub fn parse(raw: &str) -> Self {
        let mut prefs = Self::default();
        for line in raw.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let Some((key, val)) = trimmed.split_once('=') else {
                continue;
            };
            let key = key.trim();
            let val = val.trim();
            match key {
                "view_mode" => {
                    prefs.view_mode = match val {
                        "continuous" | "ContinuousScroll" => ViewMode::ContinuousScroll,
                        "single" | "SinglePage" => ViewMode::SinglePage,
                        "two_page" | "TwoPage" => ViewMode::TwoPage,
                        _ => prefs.view_mode,
                    };
                }
                "zoom" => {
                    if let Ok(z) = val.parse::<f32>()
                        && z.is_finite()
                    {
                        prefs.zoom = z.clamp(DocumentSession::MIN_ZOOM, DocumentSession::MAX_ZOOM);
                    }
                }
                "show_pages_sidebar" => {
                    if let Ok(b) = val.parse::<bool>() {
                        prefs.show_pages_sidebar = b;
                    }
                }
                "show_inspector" => {
                    if let Ok(b) = val.parse::<bool>() {
                        prefs.show_inspector = b;
                    }
                }
                _ => {}
            }
        }
        prefs
    }

    /// Serializes preferences into deterministic plain-text `key=value` format.
    #[must_use]
    pub fn serialize(&self) -> String {
        let mode_str = match self.view_mode {
            ViewMode::ContinuousScroll => "continuous",
            ViewMode::SinglePage => "single",
            ViewMode::TwoPage => "two_page",
        };
        let clamped_zoom = if self.zoom.is_finite() {
            self.zoom
                .clamp(DocumentSession::MIN_ZOOM, DocumentSession::MAX_ZOOM)
        } else {
            1.0
        };
        format!(
            "version={PREF_VERSION}\nview_mode={mode_str}\nzoom={clamped_zoom:.4}\nshow_pages_sidebar={}\nshow_inspector={}\n",
            self.show_pages_sidebar, self.show_inspector
        )
    }

    /// Loads preferences from the default per-user file, returning defaults if missing or unreadable.
    #[must_use]
    pub fn load_default() -> Self {
        let Some(path) = Self::default_path() else {
            return Self::default();
        };
        match fs::read_to_string(path) {
            Ok(content) => Self::parse(&content),
            Err(_) => Self::default(),
        }
    }

    /// Persists preferences to the default per-user file.
    pub fn save_default(&self) -> std::io::Result<()> {
        let Some(path) = Self::default_path() else {
            return Ok(());
        };
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, self.serialize())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_invalid_values() {
        let original = UserPreferences {
            view_mode: ViewMode::TwoPage,
            zoom: 1.44,
            show_pages_sidebar: false,
            show_inspector: true,
        };
        let encoded = original.serialize();
        let decoded = UserPreferences::parse(&encoded);
        assert_eq!(decoded.view_mode, ViewMode::TwoPage);
        assert!((decoded.zoom - 1.44).abs() < 0.001);
        assert!(!decoded.show_pages_sidebar);
        assert!(decoded.show_inspector);

        let corrupted = UserPreferences::parse(
            "view_mode=unknown\nzoom=999.0\nshow_pages_sidebar=not_a_bool\n",
        );
        assert_eq!(corrupted.view_mode, ViewMode::ContinuousScroll);
        assert!((corrupted.zoom - DocumentSession::MAX_ZOOM).abs() < 0.001);
        assert!(corrupted.show_pages_sidebar);
    }
}
