//! The event loop: mute state, shortcut, tray and the window (which exists only while open).
use crate::apps;
use crate::fonts;
use crate::keys::{Act, Keys};
use crate::lang::{arabic, tr};
use crate::sound;
use crate::look::{apply_material, system_accent, system_dark, tray_pixels};
use crate::overlay::{ARABIC, COMMANDS, Overlay, SHOW_REQUESTED, display_names};
use crate::settings::{Profile, Settings, folder};
use crate::shortcut::{Recorded, Shortcut, record};
use crate::stream::{Control, Engine, IDLE, PLAYING, RECORDING};
use crate::update::{self, Check};
use crate::audio;
use global_hotkey::{GlobalHotKeyEvent, HotKeyState};
use serde_json::{Value, json};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy, EventLoopWindowTarget};
use tao::platform::windows::{IconExtWindows, WindowBuilderExtWindows, WindowExtWindows};
use tao::window::{Theme, Window, WindowBuilder};
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use windows::Win32::Media::Audio::{eCapture, eRender};
use wry::{WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows};

const PAGE: &str = include_str!("ui.html");
const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_NAME: &str = "LeviosaSoftware";
const FULL: LogicalSize<f64> = LogicalSize::new(940.0, 640.0);
const COMPACT: LogicalSize<f64> = LogicalSize::new(320.0, 92.0);

/// What a second launch can ask for.
pub const TOGGLE: usize = 1;
pub const MUTE: usize = 2;
pub const UNMUTE: usize = 3;
pub const QUIT: usize = 4;

/// How often GitHub is asked while the app runs.
const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// The extra shortcuts and what they do.
const EXTRAS: [(&str, Act); 5] = [
    ("mute", Act::Mute),
    ("unmute", Act::Unmute),
    ("talk", Act::Talk),
    ("volumeUp", Act::VolumeUp),
    ("volumeDown", Act::VolumeDown),
];

/// The profile in force, and how the mic was before it.
struct Active {
    profile: Profile,
    muted_before: bool,
}

enum Signal {
    Ui(String),
    Hotkey(u32),
    Checked(Check),
    Downloaded(Result<PathBuf, &'static str>),
    /// A sound file chosen for muting (true) or unmuting.
    Sound(bool, PathBuf),
    Menu(String),
    Open,
}

fn reg(args: &[&str]) -> bool {
    std::process::Command::new("reg")
        .args(args)
        .creation_flags(0x0800_0000) // no console window
        .output()
        .is_ok_and(|o| o.status.success())
}

fn set_autostart(on: bool) -> bool {
    if !on {
        return reg(&["delete", RUN_KEY, "/v", RUN_NAME, "/f"]);
    }
    let Ok(exe) = std::env::current_exe() else { return false };
    let value = format!("\"{}\" --tray", exe.display());
    reg(&["add", RUN_KEY, "/v", RUN_NAME, "/t", "REG_SZ", "/d", &value, "/f"])
}

/// None follows Windows.
fn window_theme(name: &str) -> Option<Theme> {
    match name {
        "light" => Some(Theme::Light),
        "dark" => Some(Theme::Dark),
        _ => None,
    }
}

fn tray_icon(color: [u8; 3], crossed: bool) -> tray_icon::Icon {
    tray_icon::Icon::from_rgba(tray_pixels(color, crossed), 32, 32).expect("icon buffer is 32x32 RGBA")
}

/// Tray menu entries, kept to tick them and to change their language.
struct Ticks {
    open: MenuItem,
    mute: MenuItem,
    quit: MenuItem,
    badge: CheckMenuItem,
    popup: CheckMenuItem,
    compact: CheckMenuItem,
}

struct App {
    settings: Settings,
    shortcut: Shortcut,
    proxy: EventLoopProxy<Signal>,
    // The webview must be dropped before its window.
    view: Option<(WebView, Window)>,
    web: WebContext,
    ready: bool,
    tray: Option<TrayIcon>,
    overlay: Option<Overlay>,
    ticks_menu: Ticks,
    /// The material Windows actually accepted.
    material: &'static str,
    /// Whether that material was drawn dark.
    dark: bool,
    accent: Option<(String, String)>,
    displays: Vec<String>,
    moving_badge: bool,
    tooltip: String,
    keys: Keys,
    /// When push-to-talk closes, after the release delay.
    release_at: Option<Instant>,
    active: Option<Active>,
    profiles_checked: Instant,
    /// Programs with a window, for the profile list.
    apps: Vec<String>,
    arabic: bool,
    mic: Option<audio::Endpoint>,
    /// The microphone last used, to notice a different one taking its place.
    mic_id: Option<String>,
    /// The mute state to carry over when the microphone changes or the PC wakes.
    wanted: Option<bool>,
    scanned: Instant,
    awake: std::time::SystemTime,
    /// "", "checking", "latest", "available", "failed" or "installing"
    update: &'static str,
    newest: String,
    checked: Option<Instant>,
    menu: Menu,
    update_entry: Option<MenuItem>,
    muted: Option<bool>,
    control: Arc<Control>,
    engine: Option<Engine>,
    engine_started: Instant,
    devices: Value,
    autostart: bool,
    /// The shortcut being recorded.
    recording: Option<String>,
    error: String,
    sent: String,
    ticks: u64,
    quit: bool,
}

impl App {
    /// How the main shortcut works right now: a profile overrides the setting.
    fn mode(&self) -> &str {
        self.active.as_ref().map_or(&self.settings.mode, |a| &a.profile.mode)
    }

    fn hold_mode(&self) -> bool {
        self.mode() != "toggle"
    }

    fn bound(&self, name: &str) -> Option<Shortcut> {
        if name == "main" {
            return Some(self.shortcut.clone());
        }
        self.settings.keys.get(name).and_then(|text| Shortcut::parse(text))
    }

    /// (Re)claims every shortcut.
    fn register(&mut self) {
        if self.recording.is_some() {
            self.keys.clear();
            return;
        }
        let main = match self.mode() {
            "talk" => Act::Talk,
            "mute" => Act::HoldMute,
            _ => Act::Toggle,
        };
        let mut list = vec![(self.shortcut.clone(), main)];
        list.extend(EXTRAS.iter().filter_map(|(name, act)| Some((self.bound(name)?, *act))));
        if let Some(taken) = self.keys.set(list) {
            self.error = format!("{} is already used by another program. Pick another shortcut.", taken.parts().join(" + "));
        }
    }

    /// Carries out a shortcut: `down` is pressed or released.
    fn act(&mut self, act: Act, down: bool) {
        match act {
            Act::Toggle if down => {
                self.toggle();
                self.popup();
            }
            Act::Mute | Act::Unmute if down => self.switch(act == Act::Mute, true),
            Act::HoldMute => self.switch(down, false),
            Act::Talk if down => {
                self.release_at = None;
                self.switch(false, false);
            }
            Act::Talk => {
                self.release_at = Some(Instant::now() + Duration::from_millis(self.settings.release_delay as u64));
            }
            Act::VolumeUp | Act::VolumeDown if down => {
                let step = if act == Act::VolumeUp { 5.0 } else { -5.0 };
                let Some(mic) = &self.mic else { return };
                let level = (mic.level() + step).clamp(0.0, 100.0).round();
                self.volume(level);
            }
            _ => {}
        }
    }

    /// Mutes or unmutes, with the sound, and the popup if asked for.
    fn switch(&mut self, muted: bool, popup: bool) {
        if self.muted != Some(muted) {
            self.set_muted(muted);
            self.sound(muted);
        }
        if popup {
            self.popup();
        }
    }

    fn command_line(&mut self, command: usize) {
        match command {
            TOGGLE => {
                self.toggle();
                self.popup();
            }
            MUTE => self.switch(true, true),
            UNMUTE => self.switch(false, true),
            QUIT => self.quit = true,
            _ => {}
        }
    }

    fn volume(&mut self, level: f32) {
        if let Some(mic) = &self.mic {
            mic.set_level(level);
        }
        if self.settings.lock_volume {
            self.settings.locked_level = level;
            self.save();
        }
    }

    /// Switches profile when its program starts or stops.
    fn check_profiles(&mut self) {
        self.profiles_checked = Instant::now();
        if self.settings.profiles.is_empty() && self.active.is_none() {
            return;
        }
        let running = apps::running();
        let found = self.settings.profiles.iter().find(|p| running.iter().any(|r| r.eq_ignore_ascii_case(&p.exe))).cloned();
        if found.as_ref() == self.active.as_ref().map(|a| &a.profile) {
            return;
        }
        let before = self.active.as_ref().map_or(self.muted == Some(true), |a| a.muted_before);
        self.active = found.map(|profile| Active { profile, muted_before: before });
        self.release_at = None;
        self.register();
        match self.active.as_ref().map(|a| a.profile.mode.clone()).as_deref() {
            Some("talk") => self.set_muted(true),
            Some("mute") => self.set_muted(false),
            Some(_) => {}
            // Back to how it was, except that push-to-talk as your own setting stays muted.
            None => self.set_muted(before || self.settings.mode == "talk"),
        }
    }

    fn language(&mut self) {
        self.arabic = arabic(&self.settings.language);
        ARABIC.store(self.arabic, Relaxed);
        let ar = self.arabic;
        let t = &self.ticks_menu;
        t.open.set_text(tr(ar, "Open Leviosa Software"));
        t.mute.set_text(tr(ar, "Mute / unmute"));
        t.quit.set_text(tr(ar, "Quit"));
        t.badge.set_text(tr(ar, "Badge while muted"));
        t.popup.set_text(tr(ar, "Popup on shortcut"));
        t.compact.set_text(tr(ar, "Compact window"));
        if let Some(entry) = &self.update_entry {
            entry.set_text(format!("{} {}", tr(ar, "Update to"), self.newest));
        }
    }

    fn check_update(&mut self) {
        self.checked = Some(Instant::now());
        if self.update == "checking" || self.update == "installing" {
            return;
        }
        self.update = "checking";
        let proxy = self.proxy.clone();
        std::thread::spawn(move || proxy.send_event(Signal::Checked(update::check())).ok());
    }

    fn found(&mut self, result: Check) {
        match result {
            Check::Latest => self.update = "latest",
            // A failed check does not hide an update already found.
            Check::Failed => self.update = if self.newest.is_empty() { "failed" } else { "available" },
            Check::Newer(version) => {
                if self.newest.is_empty() {
                    let entry = MenuItem::with_id("update", "", true, None);
                    let _ = self.menu.insert(&entry, 0);
                    self.update_entry = Some(entry);
                }
                self.newest = version;
                self.update = "available";
                self.language();
                // Said once per version, for those who only ever use the tray.
                if self.settings.update_seen != self.newest {
                    if let Some(overlay) = &self.overlay {
                        overlay.announce_update(&self.settings);
                    }
                    self.settings.update_seen = self.newest.clone();
                    self.save();
                }
            }
        }
    }

    fn install_update(&mut self) {
        if self.update != "available" || !update::installed() {
            return;
        }
        self.update = "installing";
        self.error.clear();
        let proxy = self.proxy.clone();
        let version = self.newest.clone();
        std::thread::spawn(move || proxy.send_event(Signal::Downloaded(update::download(&version))).ok());
    }

    fn run_setup(&mut self, result: Result<PathBuf, &'static str>) {
        let started = result.and_then(|setup| {
            std::process::Command::new(setup).arg("/S").spawn().map_err(|_| "The setup program could not be started.")
        });
        match started {
            // Leave so the setup program can replace this file; it opens the new version.
            Ok(_) => self.quit = true,
            Err(message) => {
                self.update = "available";
                self.error = message.into();
            }
        }
    }

    fn choose_sound(&mut self, muted: bool) {
        let owner = self.view.as_ref().map_or(0, |(_, w)| w.hwnd());
        let proxy = self.proxy.clone();
        // On its own thread, so the shortcuts keep working while the box is open.
        std::thread::spawn(move || {
            if let Some(path) = sound::ask_for_file(owner) {
                let _ = proxy.send_event(Signal::Sound(muted, path));
            }
        });
    }

    fn save(&mut self) {
        if let Err(e) = self.settings.save() {
            self.error = format!("Could not save settings: {e}");
        }
    }

    fn set_muted(&mut self, muted: bool) {
        self.wanted = Some(muted);
        if let Some(mic) = &self.mic {
            mic.set_muted(muted);
        }
        if self.settings.mute_all {
            audio::set_all_muted(muted);
        }
        self.sync();
    }

    fn toggle(&mut self) {
        let Some(muted) = self.mic.as_ref().and_then(audio::Endpoint::muted) else { return };
        self.set_muted(!muted);
        self.sound(!muted);
    }

    fn sound(&self, muted: bool) {
        if self.settings.sound {
            self.play(muted);
        }
    }

    fn play(&self, muted: bool) {
        let name = if muted { &self.settings.mute_sound } else { &self.settings.unmute_sound };
        sound::play(muted, !name.is_empty(), self.settings.sound_volume);
    }

    /// Looks the microphone up again. One that was not in use a moment ago is given
    /// the mute state you had, so unplugging never leaves you live by surprise.
    fn refresh_mic(&mut self) {
        self.mic = audio::mic();
        let id = self.mic.as_ref().map(|m| m.id.clone());
        if id != self.mic_id {
            self.mic_id = id;
            self.restore_mute();
        }
    }

    fn restore_mute(&mut self) {
        let Some(muted) = self.wanted else { return };
        if let Some(mic) = &self.mic {
            mic.set_muted(muted);
        }
        if self.settings.mute_all {
            audio::set_all_muted(muted);
        }
    }

    /// Notices mute changes made here or anywhere else.
    fn sync(&mut self) {
        let mut now = self.mic.as_ref().and_then(audio::Endpoint::muted);
        if now.is_none() {
            // Gone, or restarted: forget it, so that whatever comes back is restored.
            self.mic_id = None;
            self.refresh_mic();
            now = self.mic.as_ref().and_then(audio::Endpoint::muted);
        }
        if now.is_some() {
            self.wanted = now;
        }
        if now != self.muted {
            self.muted = now;
            self.show_state();
        }
    }

    fn show_state(&mut self) {
        let muted = self.muted == Some(true);
        if let Some(overlay) = &self.overlay {
            overlay.show_badge(muted, &self.settings);
        }
        self.ticks_menu.badge.set_checked(self.settings.badge);
        self.ticks_menu.popup.set_checked(self.settings.popup);
        self.ticks_menu.compact.set_checked(self.settings.compact);
        if let Some(tray) = &self.tray {
            let color = match self.muted {
                Some(true) => [224, 49, 49],
                Some(false) => [22, 150, 70],
                None => [120, 120, 120],
            };
            let _ = tray.set_icon(Some(tray_icon(color, muted)));
        }
        self.tooltip.clear();
        self.show_tooltip();
    }

    fn show_tooltip(&mut self) {
        let Some(tray) = &self.tray else { return };
        let tip = match (self.muted, &self.mic) {
            (Some(muted), Some(mic)) => {
                let state = tr(self.arabic, if muted { "muted" } else { "live" });
                format!("Leviosa Software: {state}, {} {}%", tr(self.arabic, "volume"), mic.level().round())
            }
            _ => format!("Leviosa Software: {}", tr(self.arabic, "no microphone")),
        };
        if tip != self.tooltip {
            let _ = tray.set_tooltip(Some(&tip));
            self.tooltip = tip;
        }
    }

    /// The card that confirms a press of the shortcut or the tray entry.
    fn popup(&self) {
        if self.settings.popup
            && let (Some(overlay), Some(muted)) = (&self.overlay, self.muted)
        {
            overlay.popup(muted, &self.settings);
        }
    }

    fn move_badge(&mut self, moving: bool) {
        let Some(overlay) = &self.overlay else { return };
        if !moving && self.moving_badge {
            (self.settings.badge_x, self.settings.badge_y) = overlay.badge_origin();
            self.settings.badge_position = "custom".into();
        }
        self.moving_badge = moving;
        overlay.set_movable(moving);
        self.save();
        self.show_state();
    }

    fn wants_dark(&self) -> bool {
        window_theme(&self.settings.theme).map_or_else(system_dark, |t| t == Theme::Dark)
    }

    /// (Re)draws the material, which Windows tints light or dark on its own.
    fn paint_material(&mut self) {
        let dark = self.wants_dark();
        if let Some((_, window)) = &self.view {
            self.material = apply_material(window, &self.settings.material, dark);
            self.dark = dark;
        }
    }

    fn set_compact(&mut self, compact: bool) {
        if compact {
            self.move_badge(false);
        }
        self.option(|s| s.compact = compact);
        if let Some((_, window)) = &self.view {
            window.set_always_on_top(compact);
            window.set_inner_size(if compact { COMPACT } else { FULL });
        }
    }

    fn scan(&mut self) {
        // Picks up a mic that was plugged in or unplugged.
        self.scanned = Instant::now();
        self.refresh_mic();
        let list = |flow| {
            let current = audio::default_id(flow);
            audio::list(flow)
                .unwrap_or_default()
                .into_iter()
                .map(|d| json!({"on": Some(&d.id) == current.as_ref(), "id": d.id, "name": d.name}))
                .collect::<Vec<_>>()
        };
        self.devices = json!({"inputs": list(eCapture), "outputs": list(eRender)});
        self.accent = system_accent();
        self.displays = display_names();
        if self.view.is_some() {
            self.apps = apps::windowed();
        }
    }

    fn open_window(&mut self, target: &EventLoopWindowTarget<Signal>) -> wry::Result<()> {
        if let Some((_, window)) = &self.view {
            window.set_minimized(false);
            window.set_visible(true);
            window.set_focus();
            return Ok(());
        }
        let icon = tao::window::Icon::from_resource(1, None).ok();
        let window = WindowBuilder::new()
            .with_title("Leviosa Software")
            .with_inner_size(if self.settings.compact { COMPACT } else { FULL })
            .with_always_on_top(self.settings.compact)
            .with_theme(window_theme(&self.settings.theme))
            .with_resizable(false)
            .with_decorations(false)
            .with_transparent(true)
            .with_undecorated_shadow(true)
            // No opaque surface of its own, so the material behind can show.
            .with_no_redirection_bitmap(true)
            .with_window_icon(icon)
            .build(target)
            .expect("Windows could not create the window");
        self.dark = self.wants_dark();
        self.material = apply_material(&window, &self.settings.material, self.dark);
        let proxy = self.proxy.clone();
        let view = WebViewBuilder::new_with_web_context(&mut self.web)
            .with_transparent(true)
            .with_html(fonts::page(PAGE))
            .with_devtools(false)
            .with_browser_accelerator_keys(false)
            .with_ipc_handler(move |request| {
                let _ = proxy.send_event(Signal::Ui(request.into_body()));
            })
            .build(&window)?;
        self.view = Some((view, window));
        self.ready = false;
        self.sent.clear();
        self.apps = apps::windowed();
        Ok(())
    }

    fn close_window(&mut self) {
        self.move_badge(false);
        // Dropping the webview gives its memory back while the app waits in the tray.
        self.view = None;
        self.ready = false;
        self.control.monitor.store(false, Relaxed);
        self.control.test.store(IDLE, Relaxed);
        if self.recording.take().is_some() {
            self.register();
        }
        if !self.settings.keep_in_tray || self.tray.is_none() {
            self.quit = true;
        }
    }

    fn command(&mut self, text: &str) {
        let Ok(message) = serde_json::from_str::<Value>(text) else { return };
        let value = &message["value"];
        let flag = value.as_bool().unwrap_or(false);
        let number = value.as_f64().unwrap_or(0.0) as f32;
        let word = value.as_str().unwrap_or_default().to_string();
        match message["cmd"].as_str().unwrap_or_default() {
            "ready" => {
                self.ready = true;
                self.sent.clear();
            }
            "drag" => {
                if let Some((_, w)) = &self.view {
                    let _ = w.drag_window();
                }
            }
            "minimize" => {
                if let Some((_, w)) = &self.view {
                    w.set_minimized(true);
                }
            }
            "close" => self.close_window(),
            "quit" => self.quit = true,
            // The address is fixed here so the page cannot open anything else.
            "dismiss" => self.error.clear(),
            "checkNow" => self.check_update(),
            "installUpdate" => self.install_update(),
            "openRelease" => {
                let page = "https://github.com/i1Zeus/leviosa-software/releases/latest";
                let _ = std::process::Command::new("explorer").arg(page).spawn();
            }
            "checkUpdates" => self.option(|s| s.check_updates = flag),
            "toggle" => {
                if !self.hold_mode() {
                    self.toggle();
                }
            }
            "volume" => self.volume(number),
            "input" | "output" => {
                if let Err(e) = audio::set_default(&word) {
                    self.error = format!("Could not switch device: {e}");
                }
                self.engine = None;
                self.scan();
            }
            "monitor" => self.control.monitor.store(flag, Relaxed),
            "monitorVolume" => {
                self.settings.monitor_volume = number;
                self.save();
            }
            "test" => self.control.test.store(RECORDING, Relaxed),
            "record" => {
                self.error.clear();
                self.recording = Some(word);
                // Released so the current shortcuts can be captured again.
                self.register();
            }
            "clearKey" => {
                self.error.clear();
                self.option(|s| {
                    s.keys.remove(&word);
                });
                self.register();
            }
            "releaseDelay" => self.option(|s| s.release_delay = number.clamp(0.0, 1000.0)),
            "addProfile" if !word.is_empty() => {
                self.option(|s| {
                    s.profiles.retain(|p| !p.exe.eq_ignore_ascii_case(&word));
                    s.profiles.push(Profile { exe: word, mode: "talk".into() });
                });
                self.check_profiles();
            }
            "profileMode" => {
                let exe = value["exe"].as_str().unwrap_or_default().to_string();
                let mode = value["mode"].as_str().unwrap_or_default().to_string();
                if ["toggle", "talk", "mute"].contains(&mode.as_str()) {
                    self.option(|s| s.profiles.iter_mut().filter(|p| p.exe == exe).for_each(|p| p.mode = mode.clone()));
                    self.check_profiles();
                }
            }
            "removeProfile" => {
                self.option(|s| s.profiles.retain(|p| p.exe != word));
                self.check_profiles();
            }
            "soundVolume" => self.option(|s| s.sound_volume = number.clamp(0.0, 100.0)),
            "chooseSound" => self.choose_sound(word == "mute"),
            "testSound" => self.play(word == "mute"),
            "resetSound" => {
                let muted = word == "mute";
                let _ = std::fs::remove_file(sound::file(muted));
                self.option(|s| if muted { s.mute_sound.clear() } else { s.unmute_sound.clear() });
            }
            "language" => {
                self.option(|s| s.language = word);
                self.language();
            }
            "autostart" => {
                if set_autostart(flag) {
                    self.autostart = flag;
                } else {
                    self.error = "Windows did not accept the start-up change.".into();
                }
            }
            "mode" if ["toggle", "talk", "mute"].contains(&word.as_str()) => {
                self.settings.mode = word;
                self.error.clear();
                self.release_at = None;
                self.save();
                self.register();
                // Push-to-talk starts muted; leaving a hold mode never leaves you stuck muted.
                if self.active.is_none() {
                    self.set_muted(self.settings.mode == "talk");
                }
            }
            "theme" => {
                self.option(|s| s.theme = word);
                if let Some((_, window)) = &self.view {
                    window.set_theme(window_theme(&self.settings.theme));
                }
                self.paint_material();
            }
            "accent" => self.option(|s| s.accent = word),
            "material" => {
                self.option(|s| s.material = word);
                self.paint_material();
            }
            "compact" => self.set_compact(flag),
            "popup" => self.option(|s| s.popup = flag),
            "moveBadge" => self.move_badge(flag),
            "badgeSize" => self.look(|s| s.badge_size = word),
            "badgeOpacity" => self.look(|s| s.badge_opacity = number),
            "badgeStyle" => self.look(|s| s.badge_style = word),
            "badgeShape" => self.look(|s| s.badge_shape = word),
            "badgeColor" => self.look(|s| s.badge_color = word),
            "badgePulse" => self.look(|s| s.badge_pulse = flag),
            "badgeMonitor" => self.option(|s| {
                s.badge_monitor = word.parse().unwrap_or(0);
                if s.badge_position == "custom" {
                    s.badge_position = "top".into();
                }
            }),
            "sound" => self.option(|s| s.sound = flag),
            "badge" => self.option(|s| s.badge = flag),
            "badgePosition" => {
                self.move_badge(false);
                self.option(|s| s.badge_position = word);
            }
            "muteAll" => self.option(|s| s.mute_all = flag),
            "lockVolume" => {
                let level = self.mic.as_ref().map_or(100.0, audio::Endpoint::level);
                self.option(|s| {
                    s.lock_volume = flag;
                    s.locked_level = level;
                });
            }
            "startMuted" => self.option(|s| s.start_muted = flag),
            "keepInTray" => self.option(|s| s.keep_in_tray = flag),
            _ => {}
        }
    }

    /// A change to the badge's looks, shown for a moment even while live.
    fn look(&mut self, change: impl FnOnce(&mut Settings)) {
        if let Some(overlay) = &self.overlay {
            overlay.preview();
        }
        self.option(change);
    }

    fn option(&mut self, change: impl FnOnce(&mut Settings)) {
        change(&mut self.settings);
        self.save();
        self.show_state();
    }

    fn poll_recording(&mut self) {
        let Some(name) = self.recording.clone() else { return };
        match record() {
            Recorded::Waiting => return,
            Recorded::Cancelled => {}
            Recorded::Done(shortcut) => {
                let used = std::iter::once("main")
                    .chain(EXTRAS.iter().map(|e| e.0))
                    .any(|other| other != name && self.bound(other).as_ref() == Some(&shortcut));
                if used {
                    self.error = "Those keys already do something else here.".into();
                } else if name == "main" {
                    self.settings.shortcut = shortcut.text();
                    self.shortcut = shortcut;
                    self.save();
                } else if EXTRAS.iter().any(|e| e.0 == name) {
                    self.settings.keys.insert(name, shortcut.text());
                    self.save();
                }
            }
        }
        self.recording = None;
        self.register();
    }

    /// Opens or closes the live audio stream as needed.
    fn run_engine(&mut self) {
        let wanted = self.view.is_some();
        let gain = self.settings.monitor_volume / 100.0;
        self.control.gain.store(gain.to_bits(), Relaxed);
        let Some(id) = self.mic.as_ref().map(|m| m.id.clone()).filter(|_| wanted) else {
            self.engine = None;
            return;
        };
        let stale = self.engine.as_ref().is_none_or(|e| {
            e.mic_id != id || (e.finished() && self.engine_started.elapsed() > Duration::from_secs(2))
        });
        if stale {
            self.engine = None;
            self.engine = Some(Engine::start(id, self.control.clone()));
            self.engine_started = Instant::now();
        }
    }

    fn state(&self) -> Value {
        let test = match self.control.test.load(Relaxed) {
            RECORDING => "recording",
            PLAYING => "playing",
            _ => "idle",
        };
        json!({
            "mic": self.mic.as_ref().map(|m| json!({"name": m.name, "volume": m.level().round()})),
            "muted": self.muted,
            "devices": self.devices,
            "settings": self.settings,
            "keys": self.shortcut.parts(),
            "recording": self.recording,
            "extra": EXTRAS.iter().map(|(name, _)| (*name, self.bound(name).map(|s| s.parts()))).collect::<std::collections::BTreeMap<_, _>>(),
            "apps": self.apps,
            "profile": self.active.as_ref().map(|a| &a.profile),
            "mode": self.mode(),
            "arabic": self.arabic,
            "monitor": self.control.monitor.load(Relaxed),
            "test": test,
            "autostart": self.autostart,
            "version": env!("CARGO_PKG_VERSION"),
            "update": {"state": self.update, "version": self.newest, "canInstall": update::installed()},
            "error": self.error,
            "material": self.material,
            "accent": self.accent.as_ref().map(|(light, dark)| json!({"light": light, "dark": dark})),
            "displays": self.displays,
            "movingBadge": self.moving_badge,
        })
    }

    fn tick(&mut self) {
        self.ticks += 1;
        if self.recording.is_some() {
            self.poll_recording();
        } else {
            for (act, down) in self.keys.poll() {
                self.act(act, down);
            }
        }
        if self.release_at.is_some_and(|at| Instant::now() >= at) {
            self.release_at = None;
            self.switch(true, false);
        }
        if self.profiles_checked.elapsed() >= Duration::from_secs(2) {
            self.check_profiles();
        }
        // A long gap in the clock means the PC slept.
        let slept = self.awake.elapsed().is_ok_and(|gap| gap > Duration::from_secs(20));
        self.awake = std::time::SystemTime::now();
        if slept {
            self.scan();
            self.restore_mute();
            self.checked = None;
        }
        if self.settings.check_updates && self.checked.is_none_or(|at| at.elapsed() > DAY) {
            self.check_update();
        }
        if self.scanned.elapsed() >= Duration::from_millis(1500) {
            self.scan();
            // Windows may have switched between light and dark.
            if self.view.is_some() && self.dark != self.wants_dark() {
                self.paint_material();
            }
        }
        if self.ticks.is_multiple_of(6) {
            self.sync();
            if self.settings.lock_volume
                && let Some(mic) = &self.mic
                && (mic.level() - self.settings.locked_level).abs() > 0.6
            {
                mic.set_level(self.settings.locked_level);
            }
        }
        if let Some(overlay) = &self.overlay {
            overlay.tick();
            if self.muted == Some(true) && self.settings.badge_pulse {
                let phase = (self.ticks % 54) as f32 / 54.0;
                overlay.pulse(0.5 + 0.5 * (phase * std::f32::consts::TAU).cos(), self.settings.badge_opacity);
            }
        }
        if self.overlay.as_ref().is_some_and(Overlay::preview_ended) {
            self.show_state();
        }
        if self.ticks.is_multiple_of(30) {
            self.show_tooltip();
        }
        if !self.ticks.is_multiple_of(3) {
            return;
        }
        self.run_engine();
        if !self.ready {
            return;
        }
        let state = self.state().to_string();
        let peak = self.control.take_peak();
        if let Some((view, _)) = &self.view {
            if state != self.sent {
                let _ = view.evaluate_script(&format!("update({state})"));
                self.sent = state;
            }
            let _ = view.evaluate_script(&format!("meter({peak:.4})"));
        }
    }
}

pub fn run(start_hidden: bool, command: Option<usize>) -> Result<(), Box<dyn std::error::Error>> {
    let event_loop = EventLoopBuilder::<Signal>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let p = proxy.clone();
    GlobalHotKeyEvent::set_event_handler(Some(move |e: GlobalHotKeyEvent| {
        if e.state == HotKeyState::Pressed {
            let _ = p.send_event(Signal::Hotkey(e.id));
        }
    }));
    let p = proxy.clone();
    MenuEvent::set_event_handler(Some(Arc::new(move |e: MenuEvent| {
        let _ = p.send_event(Signal::Menu(e.id.0));
    })));
    let p = proxy.clone();
    TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
        if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
            let _ = p.send_event(Signal::Open);
        }
    }));

    let settings = Settings::load();
    let ticks_menu = Ticks {
        open: MenuItem::with_id("open", "Open Leviosa Software", true, None),
        mute: MenuItem::with_id("mute", "Mute / unmute", true, None),
        quit: MenuItem::with_id("quit", "Quit", true, None),
        badge: CheckMenuItem::with_id("badge", "Badge while muted", true, settings.badge, None),
        popup: CheckMenuItem::with_id("popup", "Popup on shortcut", true, settings.popup, None),
        compact: CheckMenuItem::with_id("compact", "Compact window", true, settings.compact, None),
    };
    let menu = Menu::new();
    let kept = menu.clone();
    menu.append_items(&[
        &ticks_menu.open,
        &ticks_menu.mute,
        &PredefinedMenuItem::separator(),
        &ticks_menu.badge,
        &ticks_menu.popup,
        &ticks_menu.compact,
        &PredefinedMenuItem::separator(),
        &ticks_menu.quit,
    ])?;

    let mut app = App {
        shortcut: Shortcut::parse(&settings.shortcut).unwrap_or_default(),
        settings,
        proxy,
        view: None,
        web: WebContext::new(Some(folder("LOCALAPPDATA"))),
        ready: false,
        tray: None,
        overlay: Overlay::new(),
        ticks_menu,
        material: "solid",
        dark: false,
        accent: None,
        displays: Vec::new(),
        moving_badge: false,
        tooltip: String::new(),
        keys: Keys::new(),
        release_at: None,
        active: None,
        profiles_checked: Instant::now(),
        apps: Vec::new(),
        arabic: false,
        mic: None,
        mic_id: None,
        wanted: None,
        scanned: Instant::now(),
        awake: std::time::SystemTime::now(),
        update: "",
        newest: String::new(),
        checked: None,
        menu: kept,
        update_entry: None,
        muted: None,
        control: Arc::default(),
        engine: None,
        engine_started: Instant::now(),
        devices: Value::Null,
        autostart: reg(&["query", RUN_KEY, "/v", RUN_NAME]),
        recording: None,
        error: String::new(),
        sent: String::new(),
        ticks: 0,
        quit: false,
    };
    fonts::load();
    app.language();
    app.scan();
    app.register();
    if app.settings.start_muted || app.settings.mode == "talk" {
        app.set_muted(true);
    }
    app.check_profiles();

    let mut menu = Some(menu);
    let mut next = Instant::now();
    event_loop.run(move |event, target, flow| {
        let mut open = false;
        match event {
            // The tray icon has to be created once the loop is running.
            Event::NewEvents(tao::event::StartCause::Init) => {
                if let Some(menu) = menu.take() {
                    app.tray = TrayIconBuilder::new()
                        .with_menu(Box::new(menu))
                        .with_menu_on_left_click(false)
                        .with_icon(tray_icon([120, 120, 120], false))
                        .build()
                        .ok();
                }
                app.sync();
                app.show_state();
                if let Some(command) = command {
                    app.command_line(command);
                }
                open = !start_hidden || app.tray.is_none();
            }
            Event::UserEvent(Signal::Ui(text)) => app.command(&text),
            Event::UserEvent(Signal::Hotkey(id)) => {
                if app.recording.is_none()
                    && let Some(act) = app.keys.pressed(id)
                {
                    app.act(act, true);
                }
            }
            Event::UserEvent(Signal::Checked(result)) => app.found(result),
            Event::UserEvent(Signal::Downloaded(result)) => app.run_setup(result),
            Event::UserEvent(Signal::Sound(muted, path)) => match sound::adopt(&path, muted) {
                Some(name) => app.option(|s| if muted { s.mute_sound = name } else { s.unmute_sound = name }),
                None => app.error = "That file could not be used. Pick a WAV file under 5 MB.".into(),
            },
            Event::UserEvent(Signal::Menu(id)) => match id.as_str() {
                "open" => open = true,
                "mute" => {
                    app.toggle();
                    app.popup();
                }
                "badge" => app.option(|s| s.badge = !s.badge),
                "popup" => app.option(|s| s.popup = !s.popup),
                "compact" => {
                    app.set_compact(!app.settings.compact);
                    open = app.settings.compact;
                }
                "quit" => app.quit = true,
                "update" => open = true,
                _ => {}
            },
            Event::UserEvent(Signal::Open) => open = true,
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => app.close_window(),
            _ => {}
        }
        let asked: Vec<usize> = COMMANDS.lock().map(|mut list| list.drain(..).collect()).unwrap_or_default();
        for command in asked {
            app.command_line(command);
        }
        if SHOW_REQUESTED.swap(false, Relaxed) {
            open = true;
        }
        if open && let Err(e) = app.open_window(target) {
            app.error = format!("Could not open the window: {e}");
        }
        if Instant::now() >= next {
            app.tick();
            next = Instant::now() + Duration::from_millis(15);
            // Nothing to animate and no keys to watch: wake far less often.
            let popup = app.overlay.as_ref().is_some_and(Overlay::popup_open);
            if app.view.is_none() && app.muted != Some(true) && !app.keys.watching() && app.release_at.is_none() && !popup {
                next += Duration::from_millis(35);
            }
        }
        *flow = ControlFlow::WaitUntil(next);
        if app.quit {
            // Push-to-talk must not leave the mic muted behind it.
            if app.mode() == "talk" {
                app.set_muted(false);
            }
            app.engine = None;
            app.view = None;
            app.tray = None;
            *flow = ControlFlow::Exit;
        }
    })
}
