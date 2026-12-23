//! A small click-through "MIC MUTED" pill that floats above everything.
//! Its hidden window also receives the "show yourself" message from a second launch.
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

const SIZE: (i32, i32) = (190, 40);
const CLASS: PCWSTR = w!("LeviosaBadge");
const SHOW: u32 = WM_APP + 1;

pub static SHOW_REQUESTED: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        if message == SHOW {
            SHOW_REQUESTED.store(true, Relaxed);
            return LRESULT(0);
        }
        if message != WM_PAINT {
            return DefWindowProcW(hwnd, message, wparam, lparam);
        }
        let mut paint = PAINTSTRUCT::default();
        let dc = BeginPaint(hwnd, &mut paint);
        let mut rect = RECT { left: 0, top: 0, right: SIZE.0, bottom: SIZE.1 };
        // COLORREF is 0x00BBGGRR.
        let brush = CreateSolidBrush(COLORREF(0x003A_45FF));
        FillRect(dc, &rect, brush);
        let _ = DeleteObject(brush.into());
        let font = CreateFontW(
            22, 0, 0, 0, 700, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY, 0, w!("Segoe UI"),
        );
        let previous = SelectObject(dc, font.into());
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, COLORREF(0x00FF_FFFF));
        let mut text: Vec<u16> = "\u{25CF}  MIC MUTED".encode_utf16().collect();
        DrawTextW(dc, &mut text, &mut rect, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
        SelectObject(dc, previous);
        let _ = DeleteObject(font.into());
        let _ = EndPaint(hwnd, &paint);
        LRESULT(0)
    }
}

/// Asks the copy that is already running to open its window.
pub fn ask_running_copy_to_show() {
    if let Ok(hwnd) = unsafe { FindWindowW(CLASS, None) } {
        let _ = unsafe { PostMessageW(Some(hwnd), SHOW, WPARAM(0), LPARAM(0)) };
    }
}

pub struct Badge(HWND);

impl Badge {
    pub fn new() -> Option<Self> {
        unsafe {
            let instance = GetModuleHandleW(None).ok()?;
            let class = WNDCLASSW {
                lpfnWndProc: Some(proc),
                hInstance: instance.into(),
                lpszClassName: CLASS,
                ..Default::default()
            };
            RegisterClassW(&class);
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                CLASS, w!("Mic muted"), WS_POPUP,
                0, 0, SIZE.0, SIZE.1, None, None, Some(instance.into()), None,
            )
            .ok()?;
            SetWindowRgn(hwnd, Some(CreateRoundRectRgn(0, 0, SIZE.0 + 1, SIZE.1 + 1, 40, 40)), false);
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
            Some(Self(hwnd))
        }
    }

    pub fn show(&self, visible: bool, position: &str) {
        unsafe {
            if !visible {
                let _ = ShowWindow(self.0, SW_HIDE);
                return;
            }
            let (width, height) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
            let (x, y) = match position {
                "top-left" => (16, 12),
                "top-right" => (width - SIZE.0 - 16, 12),
                "bottom" => ((width - SIZE.0) / 2, height - SIZE.1 - 70),
                _ => ((width - SIZE.0) / 2, 12),
            };
            let _ = SetWindowPos(self.0, Some(HWND_TOPMOST), x, y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
        }
    }

    pub fn fade(&self, alpha: u8) {
        let _ = unsafe { SetLayeredWindowAttributes(self.0, COLORREF(0), alpha, LWA_ALPHA) };
    }
}
