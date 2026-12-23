//! Two small windows that float above everything: the "MIC MUTED" badge and the brief
//! popup shown after a shortcut press. The badge's window also receives the
//! "show yourself" message from a second launch.
use crate::settings::Settings;
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, PCWSTR, w};

const BADGE: (i32, i32) = (190, 40);
const POPUP: (i32, i32) = (250, 60);
const CLASS: PCWSTR = w!("LeviosaBadge");
const POPUP_CLASS: PCWSTR = w!("LeviosaPopup");
const SHOW: u32 = WM_APP + 1;
const POPUP_TIME: Duration = Duration::from_millis(1200);

// What a window paints, kept in its user data.
const KIND_BADGE: isize = 0;
const KIND_MUTED: isize = 1;
const KIND_LIVE: isize = 2;

pub static SHOW_REQUESTED: AtomicBool = AtomicBool::new(false);
/// While true the badge can be dragged instead of letting clicks through.
static MOVABLE: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        match message {
            SHOW => {
                SHOW_REQUESTED.store(true, Relaxed);
                LRESULT(0)
            }
            WM_NCHITTEST if MOVABLE.load(Relaxed) => LRESULT(HTCAPTION as isize),
            WM_PAINT => {
                paint(hwnd);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, message, wparam, lparam),
        }
    }
}

unsafe fn text(dc: HDC, value: &str, mut rect: RECT, height: i32, color: u32) {
    unsafe {
        let font = CreateFontW(
            height, 0, 0, 0, 700, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY, 0, w!("Segoe UI"),
        );
        let previous = SelectObject(dc, font.into());
        SetTextColor(dc, COLORREF(color));
        let mut wide: Vec<u16> = value.encode_utf16().collect();
        DrawTextW(dc, &mut wide, &mut rect, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
        SelectObject(dc, previous);
        let _ = DeleteObject(font.into());
    }
}

unsafe fn paint(hwnd: HWND) {
    unsafe {
        let mut info = PAINTSTRUCT::default();
        let dc = BeginPaint(hwnd, &mut info);
        let mut rect = RECT::default();
        let _ = GetClientRect(hwnd, &mut rect);
        let kind = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
        // COLORREF is 0x00BBGGRR.
        let (background, value) = match kind {
            KIND_MUTED => (0x0024_1F1F, "\u{25CF}  Microphone muted"),
            KIND_LIVE => (0x0024_1F1F, "\u{25CF}  Microphone live"),
            _ => (0x003A_45FF, "\u{25CF}  MIC MUTED"),
        };
        let brush = CreateSolidBrush(COLORREF(background));
        FillRect(dc, &rect, brush);
        let _ = DeleteObject(brush.into());
        SetBkMode(dc, TRANSPARENT);
        let height = if kind == KIND_BADGE { rect.bottom * 11 / 20 } else { rect.bottom * 2 / 5 };
        let color = match kind {
            KIND_MUTED => 0x007A_7AFF,
            KIND_LIVE => 0x0082_DC5A,
            _ => 0x00FF_FFFF,
        };
        text(dc, value, rect, height, color);
        let _ = EndPaint(hwnd, &info);
    }
}

unsafe extern "system" fn collect(monitor: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> BOOL {
    unsafe {
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetMonitorInfoW(monitor, &mut info).as_bool() {
            let list = &mut *(list.0 as *mut Vec<MONITORINFO>);
            list.push(info);
        }
        true.into()
    }
}

/// Every display, the main one first.
fn displays() -> Vec<MONITORINFO> {
    let mut list: Vec<MONITORINFO> = Vec::new();
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(collect), LPARAM(&raw mut list as isize)) };
    list.sort_by_key(|m| (m.dwFlags & MONITORINFOF_PRIMARY == 0, m.rcMonitor.left, m.rcMonitor.top));
    list
}

pub fn display_names() -> Vec<String> {
    displays()
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let r = m.rcMonitor;
            let main = if i == 0 { ", main" } else { "" };
            format!("Display {} ({}\u{00D7}{}{main})", i + 1, r.right - r.left, r.bottom - r.top)
        })
        .collect()
}

fn work_area(index: u32) -> RECT {
    let list = displays();
    list.get(index as usize).or_else(|| list.first()).map_or(RECT { left: 0, top: 0, right: 1920, bottom: 1080 }, |m| m.rcWork)
}

fn scaled(size: (i32, i32), factor: f32) -> (i32, i32) {
    let scale = factor * unsafe { GetDpiForSystem() } as f32 / 96.0;
    ((size.0 as f32 * scale) as i32, (size.1 as f32 * scale) as i32)
}

fn create(class: PCWSTR, title: PCWSTR) -> Option<HWND> {
    unsafe {
        let instance = GetModuleHandleW(None).ok()?;
        let definition = WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: instance.into(),
            lpszClassName: class,
            hCursor: LoadCursorW(None, IDC_SIZEALL).unwrap_or_default(),
            ..Default::default()
        };
        RegisterClassW(&definition);
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class, title, WS_POPUP, 0, 0, 1, 1, None, None, Some(instance.into()), None,
        )
        .ok()
    }
}

/// Sizes, rounds and shows a window at a point without taking focus.
fn place(hwnd: HWND, origin: (i32, i32), size: (i32, i32)) {
    unsafe {
        let round = size.1;
        SetWindowRgn(hwnd, Some(CreateRoundRectRgn(0, 0, size.0 + 1, size.1 + 1, round, round)), true);
        let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), origin.0, origin.1, size.0, size.1, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        let _ = InvalidateRect(Some(hwnd), None, true);
    }
}

fn alpha(hwnd: HWND, value: u8) {
    let _ = unsafe { SetLayeredWindowAttributes(hwnd, COLORREF(0), value, LWA_ALPHA) };
}

/// Asks the copy that is already running to open its window.
pub fn ask_running_copy_to_show() {
    if let Ok(hwnd) = unsafe { FindWindowW(CLASS, None) } {
        let _ = unsafe { PostMessageW(Some(hwnd), SHOW, WPARAM(0), LPARAM(0)) };
    }
}

pub struct Overlay {
    badge: HWND,
    popup: HWND,
    popup_shown: Cell<Option<Instant>>,
}

impl Overlay {
    pub fn new() -> Option<Self> {
        let badge = create(CLASS, w!("Mic muted"))?;
        let popup = create(POPUP_CLASS, w!("Mic state"))?;
        Some(Self { badge, popup, popup_shown: Cell::new(None) })
    }

    pub fn show_badge(&self, muted: bool, settings: &Settings) {
        let moving = MOVABLE.load(Relaxed);
        if !(moving || muted && settings.badge) {
            let _ = unsafe { ShowWindow(self.badge, SW_HIDE) };
            return;
        }
        let factor = match settings.badge_size.as_str() {
            "small" => 0.8,
            "large" => 1.45,
            _ => 1.0,
        };
        let size = scaled(BADGE, factor);
        let area = work_area(settings.badge_monitor);
        let middle = area.left + (area.right - area.left - size.0) / 2;
        let origin = match settings.badge_position.as_str() {
            // A saved spot on a display that is gone falls back to the default.
            "custom" if on_screen(settings.badge_x, settings.badge_y) => (settings.badge_x, settings.badge_y),
            "top-left" => (area.left + 16, area.top + 12),
            "top-right" => (area.right - size.0 - 16, area.top + 12),
            "bottom" => (middle, area.bottom - size.1 - 22),
            _ => (middle, area.top + 12),
        };
        // While it is being dragged, leave it where the pointer put it.
        let origin = if moving && self.visible() { self.badge_origin() } else { origin };
        place(self.badge, origin, size);
        alpha(self.badge, (settings.badge_opacity.clamp(30.0, 100.0) * 2.55) as u8);
    }

    fn visible(&self) -> bool {
        unsafe { IsWindowVisible(self.badge) }.as_bool()
    }

    /// The pulse while muted: `level` goes from 0 to 1.
    pub fn pulse(&self, level: f32, opacity: f32) {
        if !MOVABLE.load(Relaxed) {
            alpha(self.badge, ((0.6 + 0.4 * level) * opacity.clamp(30.0, 100.0) * 2.55) as u8);
        }
    }

    pub fn set_movable(&self, movable: bool) {
        MOVABLE.store(movable, Relaxed);
        unsafe {
            let style = GetWindowLongPtrW(self.badge, GWL_EXSTYLE);
            let through = WS_EX_TRANSPARENT.0 as isize;
            SetWindowLongPtrW(self.badge, GWL_EXSTYLE, if movable { style & !through } else { style | through });
        }
    }

    pub fn badge_origin(&self) -> (i32, i32) {
        let mut rect = RECT::default();
        let _ = unsafe { GetWindowRect(self.badge, &mut rect) };
        (rect.left, rect.top)
    }

    pub fn popup(&self, muted: bool, settings: &Settings) {
        let size = scaled(POPUP, 1.0);
        let area = work_area(settings.badge_monitor);
        let origin = (area.left + (area.right - area.left - size.0) / 2, area.bottom - size.1 - 140);
        unsafe { SetWindowLongPtrW(self.popup, GWLP_USERDATA, if muted { KIND_MUTED } else { KIND_LIVE }) };
        alpha(self.popup, 240);
        place(self.popup, origin, size);
        self.popup_shown.set(Some(Instant::now()));
    }

    /// Fades the popup out and hides it when its time is up.
    pub fn tick(&self) {
        let Some(shown) = self.popup_shown.get() else { return };
        let left = POPUP_TIME.saturating_sub(shown.elapsed());
        if left.is_zero() {
            let _ = unsafe { ShowWindow(self.popup, SW_HIDE) };
            self.popup_shown.set(None);
        } else if left < Duration::from_millis(300) {
            alpha(self.popup, (left.as_millis() * 240 / 300) as u8);
        }
    }

    pub fn popup_open(&self) -> bool {
        self.popup_shown.get().is_some()
    }
}

fn on_screen(x: i32, y: i32) -> bool {
    !unsafe { MonitorFromPoint(POINT { x: x + 20, y: y + 10 }, MONITOR_DEFAULTTONULL) }.is_invalid()
}
