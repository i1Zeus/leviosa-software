//! Stored as JSON in %APPDATA%\LeviosaSoftware\settings.json.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Settings {
    pub shortcut: String,
    /// "toggle", "talk" (live only while held) or "mute" (muted only while held)
    pub mode: String,
    pub sound: bool,
    pub badge: bool,
    /// "top-left", "top", "top-right" or "bottom"
    pub badge_position: String,
    pub mute_all: bool,
    pub lock_volume: bool,
    pub locked_level: f32,
    pub start_muted: bool,
    pub keep_in_tray: bool,
    /// 0 to 100, how loud you hear yourself
    pub monitor_volume: f32,
    /// "system", "light" or "dark"
    pub theme: String,
    pub accent: String,
    pub check_updates: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            shortcut: crate::shortcut::Shortcut::default().text(),
            mode: "toggle".into(),
            sound: true,
            badge: true,
            badge_position: "top".into(),
            mute_all: false,
            lock_volume: false,
            locked_level: 100.0,
            start_muted: false,
            keep_in_tray: true,
            monitor_volume: 100.0,
            theme: "system".into(),
            accent: "orange".into(),
            check_updates: true,
        }
    }
}

pub fn folder(variable: &str) -> PathBuf {
    PathBuf::from(std::env::var_os(variable).unwrap_or_default()).join("LeviosaSoftware")
}

impl Settings {
    pub fn load() -> Self {
        std::fs::read_to_string(folder("APPDATA").join("settings.json"))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(folder("APPDATA"))?;
        std::fs::write(folder("APPDATA").join("settings.json"), serde_json::to_string_pretty(self)?)
    }
}
