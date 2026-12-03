use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub check_on_startup: bool,
    pub show_splash_on_launch: bool,
    pub language: crate::i18n::Language,
    pub theme: Theme,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    Light,
    #[default]
    #[serde(other)]
    Dark,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            check_on_startup: true,
            show_splash_on_launch: true,
            language: crate::i18n::Language::default(),
            theme: Theme::default(),
        }
    }
}

pub fn data_dir() -> Result<PathBuf> {
    let local = std::env::var_os("LOCALAPPDATA")
        .context("LOCALAPPDATA is unavailable; settings cannot be stored")?;
    Ok(PathBuf::from(local).join("AppUninstaller"))
}
pub fn load(dir: &Path) -> Result<Settings> {
    let path = dir.join("settings.json");
    if !path.exists() {
        return Ok(Settings::default());
    }
    ensure!(
        fs::metadata(&path)?.len() <= 64 * 1024,
        "Settings file is too large"
    );
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}
pub fn save(dir: &Path, settings: &Settings) -> Result<()> {
    save_json(dir, "settings.json", settings)
}

pub(crate) fn save_json(dir: &Path, filename: &str, value: &impl Serialize) -> Result<()> {
    fs::create_dir_all(dir)?;
    let temp = dir.join(format!("{filename}-{}.tmp", uuid::Uuid::new_v4()));
    fs::write(&temp, serde_json::to_vec_pretty(value)?)?;
    // Both paths share a directory. std applies the native long-path handling on Windows.
    if let Err(error) = fs::rename(&temp, dir.join(filename)) {
        let _ = fs::remove_file(&temp);
        return Err(error.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn older_settings_keep_update_preference_and_gain_display_defaults() {
        let settings: Settings = serde_json::from_str(r#"{"check_on_startup":false}"#).unwrap();
        assert!(!settings.check_on_startup);
        assert!(settings.show_splash_on_launch);
        assert_eq!(settings.language, crate::i18n::Language::English);
        assert_eq!(settings.theme, Theme::Dark);
    }

    #[test]
    fn unknown_future_display_choices_fall_back_without_enabling_startup_checks() {
        let settings: Settings = serde_json::from_str(
            r#"{"check_on_startup":false,"language":"future_language","theme":"future_theme"}"#,
        )
        .unwrap();
        assert!(!settings.check_on_startup);
        assert_eq!(settings.language, crate::i18n::Language::English);
        assert_eq!(settings.theme, Theme::Dark);
    }

    #[test]
    fn display_choices_survive_atomic_settings_roundtrip() {
        let temporary = tempfile::tempdir().unwrap();
        let directory = temporary
            .path()
            .join("profile".repeat(18))
            .join("settings".repeat(18));
        let settings = Settings {
            language: crate::i18n::Language::Russian,
            theme: Theme::Light,
            check_on_startup: false,
            show_splash_on_launch: false,
        };
        save(&directory, &settings).unwrap();
        let restored = load(&directory).unwrap();
        assert_eq!(restored.language, settings.language);
        assert_eq!(restored.theme, settings.theme);
        assert!(!restored.check_on_startup);
        assert!(!restored.show_splash_on_launch);
    }
}
