//! Two small windows that float above everything: the muted-microphone badge and the brief
//! popup shown after a shortcut press. The badge's window also receives the
//! "show yourself" message from a second launch.
use crate::lang::tr;
use crate::look::mic_covers;
use crate::settings::Settings;
use std::cell::Cell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, PCWSTR, w};

/// Height of the icon alone, and the size with words.
const ICON: i32 = 44;
const BADGE: (i32, i32) = (190, 40);
const POPUP: (i32, i32) = (250, 60);
const CLASS: PCWSTR = w!("LeviosaBadge");
const POPUP_CLASS: PCWSTR = w!("LeviosaPopup");
const SHOW: u32 = WM_APP + 1;
const COMMAND: u32 = WM_APP + 2;
const POPUP_TIME: Duration = Duration::from_millis(1200);

// What the popup paints, kept in its user data.
const KIND_MUTED: isize = 1;
const KIND_LIVE: isize = 2;
const KIND_UPDATE: isize = 3;

pub static SHOW_REQUESTED: AtomicBool = AtomicBool::new(false);
/// Commands sent by other launches, such as `--toggle`.
pub static COMMANDS: Mutex<Vec<usize>> = Mutex::new(Vec::new());
/// Which language the badge and popup are written in.
pub static ARABIC: AtomicBool = AtomicBool::new(false);
/// While true the badge can be dragged instead of letting clicks through.
static MOVABLE: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        match message {
            SHOW => {
                SHOW_REQUESTED.store(true, Relaxed);
                LRESULT(0)
            }
            COMMAND => {
                if let Ok(mut list) = COMMANDS.lock() {
                    list.push(wparam.0);
                }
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
        let arabic = ARABIC.load(Relaxed);
        let (face, weight) = if arabic { (w!("Cairo SemiBold"), 600) } else { (w!("Rubik"), 600) };
        let font = CreateFontW(
            height, 0, 0, 0, weight, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY, 0, face,
        );
        let previous = SelectObject(dc, font.into());
        SetTextColor(dc, COLORREF(color));
        let mut wide: Vec<u16> = value.encode_utf16().collect();
        let direction = if arabic { DT_RTLREADING } else { DRAW_TEXT_FORMAT(0) };
        DrawTextW(dc, &mut wide, &mut rect, DT_CENTER | DT_VCENTER | DT_SINGLELINE | direction);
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
            KIND_MUTED => (0x0024_1F1F, "Microphone muted"),
            KIND_LIVE => (0x0024_1F1F, "Microphone live"),
            KIND_UPDATE => (0x0024_1F1F, "Update available"),
            _ => (0x0024_1F1F, "Microphone muted"),
        };
        let value = &format!("\u{25CF}  {}", tr(ARABIC.load(Relaxed), value));
        let brush = CreateSolidBrush(COLORREF(background));
        FillRect(dc, &rect, brush);
        let _ = DeleteObject(brush.into());
        SetBkMode(dc, TRANSPARENT);
        let color = match kind {
            KIND_LIVE => 0x0082_DC5A,
            KIND_UPDATE => 0x00FF_FFFF,
            _ => 0x007A_7AFF,
        };
        text(dc, value, rect, rect.bottom * 2 / 5, color);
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

/// "#rrggbb" as red, green and blue; anything else is the usual red.
fn color(text: &str) -> [u8; 3] {
    let parsed = text
        .strip_prefix('#')
        .filter(|hex| hex.len() == 6)
        .and_then(|hex| u32::from_str_radix(hex, 16).ok());
    let value = parsed.unwrap_or(0x00E0_3131);
    [(value >> 16) as u8, (value >> 8) as u8, value as u8]
}

/// Draws the badge into premultiplied BGRA pixels. `words` is the text's coverage, one
/// byte a pixel, and `icon` the middle of the microphone, if there is one.
fn render(pixels: &mut [u8], size: (i32, i32), background: [u8; 3], radius: f32, icon: Option<f32>, words: &[u8]) {
    let (width, height) = (size.0 as f32, size.1 as f32);
    // Dark ink on a light badge, white on the rest.
    let light = 299 * u32::from(background[0]) + 587 * u32::from(background[1]) + 114 * u32::from(background[2]) > 165_000;
    let ink = if light { [24.0, 24.0, 28.0] } else { [255.0f32; 3] };
    // Screen pixels per unit of the 32 by 32 microphone drawing.
    let unit = height * 0.86 / 32.0;
    for (i, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = ((i as i32 % size.0) as f32, (i as i32 / size.0) as f32);
        let (mut inside, mut marked) = (0u32, 0u32);
        for s in 0..16 {
            let p = (x + (s % 4) as f32 / 4.0 + 0.125, y + (s / 4) as f32 / 4.0 + 0.125);
            // Distance to the rectangle left after taking the corners' radius off every side.
            let dx = (radius - p.0).max(p.0 - (width - radius)).max(0.0);
            let dy = (radius - p.1).max(p.1 - (height - radius)).max(0.0);
            if dx.hypot(dy) > radius {
                continue;
            }
            inside += 1;
            if let Some(middle) = icon {
                let at = (16.0 + (p.0 - middle) / unit, 16.0 + (p.1 - height / 2.0) / unit);
                marked += u32::from(mic_covers(at, true));
            }
        }
        let alpha = inside as f32 / 16.0;
        let mut share = if inside == 0 { 0.0 } else { marked as f32 / inside as f32 };
        share = share.max(f32::from(words.get(i).copied().unwrap_or(0)) / 255.0);
        for c in 0..3 {
            let mixed = f32::from(background[c]) + (ink[c] - f32::from(background[c])) * share;
            pixel[2 - c] = (mixed * alpha) as u8;
        }
        pixel[3] = (alpha * 255.0) as u8;
    }
}

fn bitmap(dc: HDC, size: (i32, i32)) -> Option<(HBITMAP, &'static mut [u8])> {
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size.0,
            // Negative: the first row is the top one.
            biHeight: -size.1,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits = std::ptr::null_mut();
    let handle = unsafe { CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) }.ok()?;
    let length = (size.0 * size.1 * 4) as usize;
    (!bits.is_null()).then(|| (handle, unsafe { std::slice::from_raw_parts_mut(bits.cast(), length) }))
}

/// The words as coverage: white on black, then read back.
fn coverage(dc: HDC, size: (i32, i32), area: RECT) -> Vec<u8> {
    let Some((surface, pixels)) = bitmap(dc, size) else { return Vec::new() };
    pixels.fill(0);
    unsafe {
        let previous = SelectObject(dc, surface.into());
        SetBkMode(dc, TRANSPARENT);
        text(dc, tr(ARABIC.load(Relaxed), "MIC MUTED"), area, size.1 * 11 / 20, 0x00FF_FFFF);
        let _ = GdiFlush();
        let words = pixels.as_chunks::<4>().0.iter().map(|p| p[1]).collect();
        SelectObject(dc, previous);
        let _ = DeleteObject(surface.into());
        words
    }
}

fn blend(alpha: u8) -> BLENDFUNCTION {
    BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: alpha, AlphaFormat: AC_SRC_ALPHA as u8 }
}

/// Fades the badge without drawing it again.
fn fade(hwnd: HWND, alpha: u8) {
    let _ = unsafe { UpdateLayeredWindow(hwnd, None, None, None, None, None, COLORREF(0), Some(&blend(alpha)), ULW_ALPHA) };
}

/// Draws the badge and shows it at a point without taking focus.
fn draw_badge(hwnd: HWND, origin: (i32, i32), size: (i32, i32), settings: &Settings, alpha: u8) {
    let radius = size.1 as f32
        * match settings.badge_shape.as_str() {
            "rounded" => 0.28,
            "square" => 0.08,
            _ => 0.5,
        };
    let right_to_left = ARABIC.load(Relaxed);
    let square = size.1;
    let (icon, words_area) = match settings.badge_style.as_str() {
        "text" => (None, Some(RECT { left: 0, top: 0, right: size.0, bottom: size.1 })),
        "both" if right_to_left => (Some(size.0 - square / 2 - 4), Some(RECT { left: 8, top: 0, right: size.0 - square, bottom: size.1 })),
        "both" => (Some(square / 2 + 4), Some(RECT { left: square, top: 0, right: size.0 - 8, bottom: size.1 })),
        _ => (Some(size.0 / 2), None),
    };
    unsafe {
        let dc = CreateCompatibleDC(None);
        let words = words_area.map_or_else(Vec::new, |area| coverage(dc, size, area));
        if let Some((surface, pixels)) = bitmap(dc, size) {
            render(pixels, size, color(&settings.badge_color), radius, icon.map(|x| x as f32), &words);
            let previous = SelectObject(dc, surface.into());
            let at = POINT { x: origin.0, y: origin.1 };
            let extent = SIZE { cx: size.0, cy: size.1 };
            let _ = UpdateLayeredWindow(hwnd, None, Some(&at), Some(&extent), Some(dc), Some(&POINT::default()), COLORREF(0), Some(&blend(alpha)), ULW_ALPHA);
            SelectObject(dc, previous);
            let _ = DeleteObject(surface.into());
        }
        let _ = DeleteDC(dc);
        let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW);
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
    post(SHOW, 0);
}

/// Hands a command to the copy that is already running.
pub fn send_to_running_copy(command: usize) {
    post(COMMAND, command);
}

fn post(message: u32, value: usize) {
    if let Ok(hwnd) = unsafe { FindWindowW(CLASS, None) } {
        let _ = unsafe { PostMessageW(Some(hwnd), message, WPARAM(value), LPARAM(0)) };
    }
}

pub struct Overlay {
    badge: HWND,
    popup: HWND,
    popup_shown: Cell<Option<Instant>>,
    preview_until: Cell<Option<Instant>>,
}

impl Overlay {
    pub fn new() -> Option<Self> {
        let badge = create(CLASS, w!("Mic muted"))?;
        let popup = create(POPUP_CLASS, w!("Mic state"))?;
        Some(Self { badge, popup, popup_shown: Cell::new(None), preview_until: Cell::new(None) })
    }

    pub fn show_badge(&self, muted: bool, settings: &Settings) {
        let moving = MOVABLE.load(Relaxed);
        if !(moving || self.preview_until.get().is_some() || muted && settings.badge) {
            let _ = unsafe { ShowWindow(self.badge, SW_HIDE) };
            return;
        }
        let factor = match settings.badge_size.as_str() {
            "small" => 0.8,
            "large" => 1.45,
            _ => 1.0,
        };
        let shape = if settings.badge_style == "icon" { (ICON, ICON) } else { BADGE };
        let size = scaled(shape, factor);
        let area = work_area(settings.badge_monitor);
        let middle = area.left + (area.right - area.left - size.0) / 2;
        let origin = match settings.badge_position.as_str() {
            // A saved spot on a display that is gone falls back to the default.
            "custom" if on_screen(settings.badge_x, settings.badge_y) => keep_inside((settings.badge_x, settings.badge_y), size),
            "top-left" => (area.left + 16, area.top + 12),
            "top-right" => (area.right - size.0 - 16, area.top + 12),
            "bottom" => (middle, area.bottom - size.1 - 22),
            _ => (middle, area.top + 12),
        };
        // While it is being dragged, leave it where the pointer put it.
        let origin = if moving && self.visible() { self.badge_origin() } else { origin };
        draw_badge(self.badge, origin, size, settings, (settings.badge_opacity.clamp(30.0, 100.0) * 2.55) as u8);
    }

    /// Shows the badge for a moment so that a change to its looks can be seen.
    pub fn preview(&self) {
        self.preview_until.set(Some(Instant::now() + Duration::from_millis(2000)));
    }

    /// True once, when a preview has run out.
    pub fn preview_ended(&self) -> bool {
        let ended = self.preview_until.get().is_some_and(|until| Instant::now() >= until);
        if ended {
            self.preview_until.set(None);
        }
        ended
    }

    fn visible(&self) -> bool {
        unsafe { IsWindowVisible(self.badge) }.as_bool()
    }

    /// The pulse while muted: `level` goes from 0 to 1.
    pub fn pulse(&self, level: f32, opacity: f32) {
        if !MOVABLE.load(Relaxed) {
            fade(self.badge, ((0.6 + 0.4 * level) * opacity.clamp(30.0, 100.0) * 2.55) as u8);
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
        self.card(if muted { KIND_MUTED } else { KIND_LIVE }, settings);
    }

    pub fn announce_update(&self, settings: &Settings) {
        self.card(KIND_UPDATE, settings);
    }

    fn card(&self, kind: isize, settings: &Settings) {
        let size = scaled(POPUP, 1.0);
        let area = work_area(settings.badge_monitor);
        let origin = (area.left + (area.right - area.left - size.0) / 2, area.bottom - size.1 - 140);
        unsafe { SetWindowLongPtrW(self.popup, GWLP_USERDATA, kind) };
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

/// A saved spot, nudged so that a badge that grew is not cut off by the screen's edge.
fn keep_inside(spot: (i32, i32), size: (i32, i32)) -> (i32, i32) {
    let point = POINT { x: spot.0 + 20, y: spot.1 + 10 };
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    if !unsafe { GetMonitorInfoW(MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST), &mut info) }.as_bool() {
        return spot;
    }
    let r = info.rcMonitor;
    (spot.0.min(r.right - size.0).max(r.left), spot.1.min(r.bottom - size.1).max(r.top))
}

fn on_screen(x: i32, y: i32) -> bool {
    !unsafe { MonitorFromPoint(POINT { x: x + 20, y: y + 10 }, MONITOR_DEFAULTTONULL) }.is_invalid()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bad_color_falls_back_to_red() {
        assert_eq!(color("#1c7ed6"), [0x1c, 0x7e, 0xd6]);
        for bad in ["", "red", "#12", "#gggggg", "#ééé"] {
            assert_eq!(color(bad), [0xe0, 0x31, 0x31], "{bad}");
        }
    }

    #[test]
    fn the_round_badge_has_clear_corners_and_a_white_microphone() {
        let mut pixels = vec![0; 44 * 44 * 4];
        render(&mut pixels, (44, 44), [200, 0, 0], 22.0, Some(22.0), &[]);
        assert_eq!(pixels[3], 0, "corner is see-through");
        assert!(pixels.as_chunks::<4>().0.contains(&[255, 255, 255, 255]), "no white ink");
        assert!(pixels.as_chunks::<4>().0.contains(&[0, 0, 200, 255]), "no background");
    }
}
