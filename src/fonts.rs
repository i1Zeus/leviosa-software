//! Rubik for Latin text and Cairo for Arabic, built into the app (both SIL Open Font License,
//! see the fonts folder).
use windows::Win32::Graphics::Gdi::AddFontMemResourceEx;

const RUBIK: &[u8] = include_bytes!("fonts/Rubik.ttf");
const CAIRO: &[u8] = include_bytes!("fonts/Cairo-Regular.ttf");
const CAIRO_BOLD: &[u8] = include_bytes!("fonts/Cairo-SemiBold.ttf");
/// The scripts Cairo is used for. Everything else falls to Rubik.
const ARABIC: &str = "U+0600-06FF,U+0750-077F,U+08A0-08FF,U+FB50-FDFF,U+FE70-FEFF";

/// Makes the fonts usable by the badge and popup, for this process only.
pub fn load() {
    for font in [RUBIK, CAIRO, CAIRO_BOLD] {
        let count = 0u32;
        unsafe { AddFontMemResourceEx(font.as_ptr().cast(), font.len() as u32, None, &count) };
    }
}

fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let mut group = [0u8; 3];
        group[..chunk.len()].copy_from_slice(chunk);
        let n = u32::from_be_bytes([0, group[0], group[1], group[2]]);
        for i in 0..4 {
            let used = i <= chunk.len();
            out.push(if used { TABLE[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

/// The page with the fonts written into it, so nothing is fetched from the internet.
pub fn page(html: &str) -> String {
    let face = |family: &str, weight: &str, range: &str, font: &[u8]| {
        format!("@font-face {{ font-family: '{family}'; font-weight: {weight};{range} src: url(data:font/ttf;base64,{}) format('truetype'); }}\n", base64(font))
    };
    let arabic = format!(" unicode-range: {ARABIC};");
    let faces = face("App Arabic", "100 500", &arabic, CAIRO)
        + &face("App Arabic", "600 900", &arabic, CAIRO_BOLD)
        + &face("App Latin", "300 900", "", RUBIK);
    html.replace("/*FONTS*/", &faces)
}

#[cfg(test)]
mod tests {
    #[test]
    fn base64_pads_short_endings() {
        assert_eq!(super::base64(b"Man"), "TWFu");
        assert_eq!(super::base64(b"Ma"), "TWE=");
        assert_eq!(super::base64(b"M"), "TQ==");
    }
}
