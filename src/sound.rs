//! The mute and unmute sounds: a built-in beep, or a WAV file of your own.
use crate::settings::folder;
use std::path::{Path, PathBuf};
use windows::Win32::Media::Audio::{PlaySoundW, SND_MEMORY, SND_NODEFAULT};
use windows::Win32::UI::Controls::Dialogs::*;
use windows::Win32::Foundation::HWND;
use windows::core::{PCWSTR, PWSTR, w};

const RATE: u32 = 44_100;
const LARGEST: u64 = 5 * 1024 * 1024;

/// Where the chosen file is kept, so moving the original does not break it.
pub fn file(muted: bool) -> PathBuf {
    folder("APPDATA").join(if muted { "mute.wav" } else { "unmute.wav" })
}

fn wave(channels: u16, rate: u32, samples: &[i16]) -> Vec<u8> {
    let data = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * u32::from(channels) * 2).to_le_bytes());
    out.extend_from_slice(&(channels * 2).to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    for s in samples {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

/// A short beep, softened at both ends so it does not click.
fn tone(hz: f32, volume: f32) -> Vec<u8> {
    let length = RATE as usize * 11 / 100;
    let fade = RATE as f32 * 0.008;
    let samples: Vec<i16> = (0..length)
        .map(|i| {
            let edge = (i.min(length - i) as f32 / fade).min(1.0);
            let angle = i as f32 * hz * std::f32::consts::TAU / RATE as f32;
            (angle.sin() * edge * volume * 14_000.0) as i16
        })
        .collect();
    wave(1, RATE, &samples)
}

/// Reads PCM or float WAV data and returns it as 16-bit at the wanted volume.
fn convert(bytes: &[u8], volume: f32) -> Option<Vec<u8>> {
    if bytes.get(0..4)? != b"RIFF" || bytes.get(8..12)? != b"WAVE" {
        return None;
    }
    let u16_at = |b: &[u8], at: usize| Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?));
    let u32_at = |b: &[u8], at: usize| Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?));
    let (mut format, mut at) = (None, 12);
    while at + 8 <= bytes.len() {
        let size = u32_at(bytes, at + 4)? as usize;
        let body = &bytes[at + 8..(at + 8).saturating_add(size).min(bytes.len())];
        match &bytes[at..at + 4] {
            b"fmt " => {
                let mut kind = u16_at(body, 0)?;
                if kind == 0xFFFE {
                    kind = u16_at(body, 24)?;
                }
                format = Some((kind, u16_at(body, 2)?, u32_at(body, 4)?, u16_at(body, 14)?));
            }
            b"data" => {
                let (kind, channels, rate, bits) = format?;
                if !(1..=8).contains(&channels) || !(4_000..=192_000).contains(&rate) {
                    return None;
                }
                let width = usize::from(bits / 8);
                let read: fn(&[u8]) -> f32 = match (kind, bits) {
                    (1, 8) => |s| (f32::from(s[0]) - 128.0) / 128.0,
                    (1, 16) => |s| f32::from(i16::from_le_bytes([s[0], s[1]])) / 32_768.0,
                    (1, 24) => |s| i32::from_le_bytes([0, s[0], s[1], s[2]]) as f32 / 2_147_483_648.0,
                    (1, 32) => |s| i32::from_le_bytes([s[0], s[1], s[2], s[3]]) as f32 / 2_147_483_648.0,
                    (3, 32) => |s| f32::from_le_bytes([s[0], s[1], s[2], s[3]]),
                    _ => return None,
                };
                // Ten seconds is plenty for a notification.
                let most = rate as usize * usize::from(channels) * 10;
                let samples: Vec<i16> = body
                    .chunks_exact(width)
                    .take(most)
                    .map(|s| ((read(s) * volume).clamp(-1.0, 1.0) * 32_767.0) as i16)
                    .collect();
                return Some(wave(channels, rate, &samples));
            }
            _ => {}
        }
        at = at.saturating_add(8 + size + (size & 1));
    }
    None
}

fn read(path: &Path, volume: f32) -> Option<Vec<u8>> {
    if std::fs::metadata(path).ok()?.len() > LARGEST {
        return None;
    }
    convert(&std::fs::read(path).ok()?, volume)
}

/// Plays without holding up the app. `custom` uses the chosen file.
pub fn play(muted: bool, custom: bool, volume: f32) {
    let volume = (volume / 100.0).clamp(0.0, 1.0);
    std::thread::spawn(move || {
        let sound = custom
            .then(|| read(&file(muted), volume))
            .flatten()
            .unwrap_or_else(|| tone(if muted { 400.0 } else { 900.0 }, volume));
        unsafe {
            // With SND_MEMORY the "name" is the sound itself.
            let _ = PlaySoundW(PCWSTR(sound.as_ptr().cast()), None, SND_MEMORY | SND_NODEFAULT);
        }
    });
}

/// Keeps a copy of a chosen file. Returns its name, or None if it cannot be played.
pub fn adopt(source: &Path, muted: bool) -> Option<String> {
    read(source, 1.0)?;
    std::fs::create_dir_all(folder("APPDATA")).ok()?;
    std::fs::copy(source, file(muted)).ok()?;
    Some(source.file_name()?.to_string_lossy().into_owned())
}

/// The Windows "open file" box. Blocks until it is closed.
pub fn ask_for_file(owner: isize) -> Option<PathBuf> {
    let mut name = [0u16; 1024];
    let mut request = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: HWND(owner as *mut _),
        lpstrFilter: w!("WAV sound (*.wav)\0*.wav\0"),
        lpstrFile: PWSTR(name.as_mut_ptr()),
        nMaxFile: name.len() as u32,
        Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    if !unsafe { GetOpenFileNameW(&mut request) }.as_bool() {
        return None;
    }
    let end = name.iter().position(|&c| c == 0)?;
    Some(PathBuf::from(String::from_utf16_lossy(&name[..end])))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wave_file_is_read_back_at_the_chosen_volume() {
        let half = convert(&wave(1, RATE, &[20_000, -20_000]), 0.5).unwrap();
        let samples: Vec<i16> = half[44..].chunks_exact(2).map(|s| i16::from_le_bytes([s[0], s[1]])).collect();
        assert!((samples[0] - 10_000).abs() < 3 && (samples[1] + 10_000).abs() < 3, "{samples:?}");
    }

    #[test]
    fn anything_else_is_refused() {
        assert_eq!(convert(b"ID3 not a wave file", 1.0), None);
        assert_eq!(convert(b"RIFF\x04\0\0\0WAVE", 1.0), None);
        let mut broken = wave(1, RATE, &[1, 2]);
        broken[40..44].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(convert(&broken, 1.0).is_some(), "a wrong length must not crash");
    }
}
