//! How the app looks to Windows: the window material, the system accent color and the tray icon.
use tao::platform::windows::WindowExtWindows;
use tao::window::Window;
use window_vibrancy::{apply_acrylic, apply_mica, apply_tabbed, clear_acrylic, clear_mica, clear_tabbed};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::DwmExtendFrameIntoClientArea;
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_BINARY, RRF_RT_REG_DWORD, RegGetValueW};
use windows::core::w;

/// Puts the chosen material behind the window and returns the one Windows accepted.
/// Mica needs Windows 11, so older systems get acrylic, or a solid window.
pub fn apply_material(window: &Window, wanted: &str, dark: bool) -> &'static str {
    let _ = clear_mica(window);
    let _ = clear_tabbed(window);
    let _ = clear_acrylic(window);
    // Without this Windows paints the material only behind a title bar, which this window lacks.
    let all = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
    let _ = unsafe { DwmExtendFrameIntoClientArea(HWND(window.hwnd() as *mut _), &all) };
    let applied = match wanted {
        "mica" => apply_mica(window, Some(dark)).is_ok().then_some("mica"),
        "mica-alt" => apply_tabbed(window, Some(dark)).is_ok().then_some("mica-alt"),
        "solid" => return "solid",
        _ => None,
    };
    applied
        .or_else(|| apply_acrylic(window, None).is_ok().then_some("acrylic"))
        .unwrap_or("solid")
}

/// Whether apps are set to dark in Windows.
pub fn system_dark() -> bool {
    let mut light = 1u32;
    let mut length = size_of::<u32>() as u32;
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut light).cast()),
            Some(&mut length),
        )
    };
    read.is_ok() && light == 0
}

/// The Windows accent color as CSS, for light and for dark mode.
pub fn system_accent() -> Option<(String, String)> {
    // Eight RGBA shades: three lighter, the accent itself, then darker ones.
    let mut palette = [0u8; 32];
    let mut length = palette.len() as u32;
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent"),
            w!("AccentPalette"),
            RRF_RT_REG_BINARY,
            None,
            Some(palette.as_mut_ptr().cast()),
            Some(&mut length),
        )
    }
    .ok()
    .ok()?;
    let shade = |i: usize| format!("#{:02x}{:02x}{:02x}", palette[i * 4], palette[i * 4 + 1], palette[i * 4 + 2]);
    // The same shades Windows uses for its own buttons.
    Some((shade(4), shade(1)))
}

/// Distance from a point to a line segment.
fn segment(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    (p.0 - a.0 - t * dx).hypot(p.1 - a.1 - t * dy)
}

/// Whether a point of a 32 by 32 icon is part of the microphone, struck through or not.
pub fn mic_covers(p: (f32, f32), crossed: bool) -> bool {
    let body = segment(p, (16.0, 9.0), (16.0, 15.0)) <= 3.6;
    let cradle = p.1 >= 15.0 && ((p.0 - 16.0).hypot(p.1 - 15.0) - 7.0).abs() <= 1.2;
    let stand = segment(p, (16.0, 22.0), (16.0, 25.5)) <= 1.2 || segment(p, (12.0, 26.0), (20.0, 26.0)) <= 1.2;
    let mic = body || cradle || stand;
    if !crossed {
        return mic;
    }
    // A gap around the line keeps it readable where it crosses the microphone.
    let line = segment(p, (7.0, 7.0), (25.0, 25.0));
    line <= 1.4 || (mic && line > 3.0)
}

/// A round tray icon with a white microphone, struck through when muted.
pub fn tray_pixels(color: [u8; 3], crossed: bool) -> Vec<u8> {
    const SIZE: usize = 32;
    let mut rgba = Vec::with_capacity(SIZE * SIZE * 4);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let (mut inside, mut white) = (0u32, 0u32);
            // 4x4 samples per pixel keep the edges smooth.
            for s in 0..16 {
                let p = (x as f32 + (s % 4) as f32 / 4.0 + 0.125, y as f32 + (s / 4) as f32 / 4.0 + 0.125);
                if (p.0 - 16.0).hypot(p.1 - 16.0) > 15.5 {
                    continue;
                }
                inside += 1;
                white += u32::from(mic_covers(p, crossed));
            }
            let share = if inside == 0 { 0.0 } else { white as f32 / inside as f32 };
            for channel in color {
                rgba.push((f32::from(channel) + (255.0 - f32::from(channel)) * share) as u8);
            }
            rgba.push((inside * 255 / 16) as u8);
        }
    }
    rgba
}

#[cfg(test)]
mod tests {
    #[test]
    fn tray_icon_is_round_and_crossed_only_when_asked() {
        let live = super::tray_pixels([0, 128, 0], false);
        let muted = super::tray_pixels([0, 128, 0], true);
        assert_eq!(live.len(), 32 * 32 * 4);
        assert_eq!(live[3], 0, "corner is see-through");
        assert_ne!(live, muted);
    }
}
