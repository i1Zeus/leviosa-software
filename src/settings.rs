//! Stored as JSON in %APPDATA%\LeviosaSoftware\settings.json.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// While this program is running, the main shortcut works in this mode.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Profile {
    /// File name, such as game.exe
    pub exe: String,
    pub mode: String,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Settings {
    pub shortcut: String,
    /// "toggle", "talk" (live only while held) or "mute" (muted only while held)
    pub mode: String,
    pub sound: bool,
    pub badge: bool,
    /// "top-left", "top", "top-right", "bottom" or "custom" (where it was dragged to)
    pub badge_position: String,
    /// "icon", "both" (icon and words) or "text"
    pub badge_style: String,
    /// "circle", "rounded" or "square"
    pub badge_shape: String,
    /// "#rrggbb"
    pub badge_color: String,
    pub badge_pulse: bool,
    pub badge_x: i32,
    pub badge_y: i32,
    /// "small", "medium" or "large"
    pub badge_size: String,
    /// 30 to 100
    pub badge_opacity: f32,
    /// 0 is the main display
    pub badge_monitor: u32,
    /// A brief card after a shortcut press
    pub popup: bool,
    pub mute_all: bool,
    pub lock_volume: bool,
    pub locked_level: f32,
    pub start_muted: bool,
    pub keep_in_tray: bool,
    /// 0 to 100, how loud you hear yourself
    pub monitor_volume: f32,
    /// "system", "light" or "dark"
    pub theme: String,
    /// "system" or a name from the page's palette
    pub accent: String,
    /// "mica", "mica-alt", "acrylic" or "solid"
    pub material: String,
    /// The small always-on-top window
    pub compact: bool,
    pub check_updates: bool,
    /// The newest version already announced on screen.
    pub update_seen: String,
    /// Extra shortcuts: "mute", "unmute", "talk", "volumeUp" and "volumeDown"
    pub keys: BTreeMap<String, String>,
    /// Milliseconds push-to-talk stays open after the key is let go
    pub release_delay: f32,
    pub profiles: Vec<Profile>,
    /// 0 to 100, for the mute and unmute sounds
    pub sound_volume: f32,
    /// Name of the chosen file, empty for the built-in beep
    pub mute_sound: String,
    pub unmute_sound: String,
    /// "system", "en" or "ar"
    pub language: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            shortcut: crate::shortcut::Shortcut::default().text(),
            mode: "toggle".into(),
            sound: true,
            badge: true,
            badge_position: "top".into(),
            badge_style: "icon".into(),
            badge_shape: "circle".into(),
            badge_color: "#e03131".into(),
            badge_pulse: true,
            badge_x: 0,
            badge_y: 0,
            badge_size: "medium".into(),
            badge_opacity: 100.0,
            badge_monitor: 0,
            popup: true,
            mute_all: false,
            lock_volume: false,
            locked_level: 100.0,
            start_muted: false,
            keep_in_tray: true,
            monitor_volume: 100.0,
            theme: "system".into(),
            accent: "system".into(),
            material: "mica".into(),
            compact: false,
            check_updates: true,
            update_seen: String::new(),
            keys: BTreeMap::new(),
            release_delay: 0.0,
            profiles: Vec::new(),
            sound_volume: 60.0,
            mute_sound: String::new(),
            unmute_sound: String::new(),
            language: "system".into(),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_from_an_older_version_keep_what_they_had() {
        let old: Settings = serde_json::from_str(r#"{"shortcut":"0000:PageDown","accent":"indigo","gone":1}"#).unwrap();
        assert_eq!((old.shortcut.as_str(), old.accent.as_str()), ("0000:PageDown", "indigo"));
        assert_eq!(old.badge_style, "icon");
        assert!(old.check_updates);
    }

    #[test]
    fn saved_settings_read_back_the_same() {
        let mut settings = Settings::default();
        settings.keys.insert("talk".into(), "0000:Mouse4".into());
        settings.profiles.push(Profile { exe: "game.exe".into(), mode: "talk".into() });
        let text = serde_json::to_string(&settings).unwrap();
        assert_eq!(serde_json::from_str::<Settings>(&text).unwrap(), settings);
    }
}
