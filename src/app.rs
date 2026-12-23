//! The event loop: mute state, shortcut, tray and the window (which exists only while open).
use crate::look::{apply_material, system_accent, system_dark, tray_pixels};
use crate::overlay::{Overlay, SHOW_REQUESTED, display_names};
use crate::settings::{Settings, folder};
use crate::shortcut::{Recorded, Shortcut, record};
use crate::stream::{Control, Engine, IDLE, PLAYING, RECORDING};
use crate::audio;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use serde_json::{Value, json};
use std::os::windows::process::CommandExt;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy, EventLoopWindowTarget};
use tao::platform::windows::{IconExtWindows, WindowBuilderExtWindows};
use tao::window::{Theme, Window, WindowBuilder};
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use windows::Win32::Media::Audio::{eCapture, eRender};
use windows::Win32::System::Diagnostics::Debug::Beep;
use wry::{WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows};

const PAGE: &str = include_str!("ui.html");
const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_NAME: &str = "LeviosaSoftware";
const FULL: LogicalSize<f64> = LogicalSize::new(940.0, 640.0);
const COMPACT: LogicalSize<f64> = LogicalSize::new(320.0, 92.0);

enum Signal {
    Ui(String),
    Hotkey,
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

/// Tray menu entries that show a tick.
struct Ticks {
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
    hotkeys: Option<GlobalHotKeyManager>,
    mic: Option<audio::Endpoint>,
    muted: Option<bool>,
    control: Arc<Control>,
    engine: Option<Engine>,
    engine_started: Instant,
    devices: Value,
    autostart: bool,
    recording: bool,
    held: bool,
    error: String,
    sent: String,
    ticks: u64,
    quit: bool,
}

impl App {
    fn hold_mode(&self) -> bool {
        self.settings.mode != "toggle"
    }

    /// (Re)claims the global shortcut; hold modes watch the keys instead.
    fn register(&mut self) {
        let Some(manager) = &self.hotkeys else { return };
        let Some(key) = self.shortcut.hotkey() else { return };
        let _ = manager.unregister(key);
        if !self.hold_mode() && !self.recording && manager.register(key).is_err() {
            self.error = format!("{} is already used by another program. Pick another shortcut.", self.shortcut.parts().join(" + "));
        }
    }

    fn save(&mut self) {
        if let Err(e) = self.settings.save() {
            self.error = format!("Could not save settings: {e}");
        }
    }

    fn set_muted(&mut self, muted: bool) {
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
        self.beep(!muted);
    }

    fn beep(&self, muted: bool) {
        if self.settings.sound {
            std::thread::spawn(move || unsafe {
                let _ = Beep(if muted { 400 } else { 900 }, 110);
            });
        }
    }

    /// Notices mute changes made here or anywhere else.
    fn sync(&mut self) {
        let mut now = self.mic.as_ref().and_then(audio::Endpoint::muted);
        if now.is_none() {
            self.mic = audio::mic();
            now = self.mic.as_ref().and_then(audio::Endpoint::muted);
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
                let state = if muted { "MUTED" } else { "live" };
                format!("Leviosa Software: {state}, volume {}%", mic.level().round())
            }
            _ => "Leviosa Software: no microphone".into(),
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
        self.mic = audio::mic();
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
            .with_html(PAGE)
            .with_devtools(false)
            .with_browser_accelerator_keys(false)
            .with_ipc_handler(move |request| {
                let _ = proxy.send_event(Signal::Ui(request.into_body()));
            })
            .build(&window)?;
        self.view = Some((view, window));
        self.ready = false;
        self.sent.clear();
        Ok(())
    }

    fn close_window(&mut self) {
        self.move_badge(false);
        // Dropping the webview gives its memory back while the app waits in the tray.
        self.view = None;
        self.ready = false;
        self.control.monitor.store(false, Relaxed);
        self.control.test.store(IDLE, Relaxed);
        if self.recording {
            self.recording = false;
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
            "volume" => {
                if let Some(mic) = &self.mic {
                    mic.set_level(number);
                }
                if self.settings.lock_volume {
                    self.settings.locked_level = number;
                    self.save();
                }
            }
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
                self.recording = true;
                // Released so the current shortcut can be captured again.
                self.register();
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
                self.held = false;
                self.save();
                self.register();
                // Push-to-talk starts muted; leaving a hold mode never leaves you stuck muted.
                self.set_muted(self.settings.mode == "talk");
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
            "badgeSize" => self.option(|s| s.badge_size = word),
            "badgeOpacity" => self.option(|s| s.badge_opacity = number),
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

    fn option(&mut self, change: impl FnOnce(&mut Settings)) {
        change(&mut self.settings);
        self.save();
        self.show_state();
    }

    fn poll_recording(&mut self) {
        match record() {
            Recorded::Waiting => return,
            Recorded::Cancelled => {}
            Recorded::Done(shortcut) => {
                if let (Some(m), Some(old)) = (&self.hotkeys, self.shortcut.hotkey()) {
                    let _ = m.unregister(old);
                }
                self.shortcut = shortcut;
                self.settings.shortcut = self.shortcut.text();
                self.save();
                // In hold modes the keys are already down: wait for a fresh press.
                self.held = true;
            }
        }
        self.recording = false;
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
            "monitor": self.control.monitor.load(Relaxed),
            "test": test,
            "autostart": self.autostart,
            "version": env!("CARGO_PKG_VERSION"),
            "error": self.error,
            "material": self.material,
            "accent": self.accent.as_ref().map(|(light, dark)| json!({"light": light, "dark": dark})),
            "displays": self.displays,
            "movingBadge": self.moving_badge,
        })
    }

    fn tick(&mut self) {
        self.ticks += 1;
        if self.recording {
            self.poll_recording();
        } else if self.hold_mode() {
            let held = self.shortcut.held();
            if held != self.held {
                self.held = held;
                let muted = (self.settings.mode == "mute") == held;
                self.set_muted(muted);
                self.beep(muted);
            }
        }
        if self.ticks.is_multiple_of(100) {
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
            if self.muted == Some(true) {
                let phase = (self.ticks % 54) as f32 / 54.0;
                overlay.pulse(0.5 + 0.5 * (phase * std::f32::consts::TAU).cos(), self.settings.badge_opacity);
            }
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

pub fn run(start_hidden: bool) -> Result<(), Box<dyn std::error::Error>> {
    let event_loop = EventLoopBuilder::<Signal>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let p = proxy.clone();
    GlobalHotKeyEvent::set_event_handler(Some(move |e: GlobalHotKeyEvent| {
        if e.state == HotKeyState::Pressed {
            let _ = p.send_event(Signal::Hotkey);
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
        badge: CheckMenuItem::with_id("badge", "Red badge while muted", true, settings.badge, None),
        popup: CheckMenuItem::with_id("popup", "Popup on shortcut", true, settings.popup, None),
        compact: CheckMenuItem::with_id("compact", "Compact window", true, settings.compact, None),
    };
    let menu = Menu::new();
    menu.append_items(&[
        &MenuItem::with_id("open", "Open Leviosa Software", true, None),
        &MenuItem::with_id("mute", "Mute / unmute", true, None),
        &PredefinedMenuItem::separator(),
        &ticks_menu.badge,
        &ticks_menu.popup,
        &ticks_menu.compact,
        &PredefinedMenuItem::separator(),
        &MenuItem::with_id("quit", "Quit", true, None),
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
        hotkeys: GlobalHotKeyManager::new().ok(),
        mic: None,
        muted: None,
        control: Arc::default(),
        engine: None,
        engine_started: Instant::now(),
        devices: Value::Null,
        autostart: reg(&["query", RUN_KEY, "/v", RUN_NAME]),
        recording: false,
        held: false,
        error: String::new(),
        sent: String::new(),
        ticks: 0,
        quit: false,
    };
    app.scan();
    app.register();
    if app.settings.start_muted || app.settings.mode == "talk" {
        app.set_muted(true);
    }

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
                open = !start_hidden || app.tray.is_none();
            }
            Event::UserEvent(Signal::Ui(text)) => app.command(&text),
            Event::UserEvent(Signal::Hotkey) => {
                if !app.hold_mode() && !app.recording {
                    app.toggle();
                    app.popup();
                }
            }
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
                _ => {}
            },
            Event::UserEvent(Signal::Open) => open = true,
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => app.close_window(),
            _ => {}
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
            if app.view.is_none() && app.muted != Some(true) && !app.hold_mode() && !popup {
                next += Duration::from_millis(35);
            }
        }
        *flow = ControlFlow::WaitUntil(next);
        if app.quit {
            // Push-to-talk must not leave the mic muted behind it.
            if app.settings.mode == "talk" {
                app.set_muted(false);
            }
            app.engine = None;
            app.view = None;
            app.tray = None;
            *flow = ControlFlow::Exit;
        }
    })
}
