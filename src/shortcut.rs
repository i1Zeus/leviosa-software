//! Any key or mouse button combination, recorded from the keyboard and mouse.
use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;

#[derive(Clone, PartialEq, Debug)]
pub struct Shortcut {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
    /// Key name in the web "code" style, such as KeyM or F12.
    pub key: String,
}

impl Default for Shortcut {
    fn default() -> Self {
        Self { ctrl: true, alt: true, shift: false, win: false, key: "F12".into() }
    }
}

impl Shortcut {
    /// Mouse buttons cannot be registered with Windows, so they are watched instead.
    pub fn is_mouse(&self) -> bool {
        matches!(self.key.as_str(), "MouseMiddle" | "Mouse4" | "Mouse5")
    }

    fn valid(&self) -> bool {
        self.is_mouse() || self.hotkey().is_some()
    }

    pub fn hotkey(&self) -> Option<HotKey> {
        let code: Code = self.key.parse().ok()?;
        let mut mods = Modifiers::empty();
        mods.set(Modifiers::CONTROL, self.ctrl);
        mods.set(Modifiers::ALT, self.alt);
        mods.set(Modifiers::SHIFT, self.shift);
        mods.set(Modifiers::META, self.win);
        Some(HotKey::new(Some(mods), code))
    }

    /// True while every key of the combination is physically down.
    pub fn held(&self) -> bool {
        let key = (0x04..=0xDE).find(|&vk| key_name(vk).as_deref() == Some(self.key.as_str()));
        key.is_some_and(down)
            && (!self.ctrl || down(0x11))
            && (!self.alt || down(0x12))
            && (!self.shift || down(0x10))
            && (!self.win || down(0x5B) || down(0x5C))
    }

    /// The parts to show as key caps.
    pub fn parts(&self) -> Vec<String> {
        let mut parts: Vec<String> = [(self.ctrl, "Ctrl"), (self.alt, "Alt"), (self.shift, "Shift"), (self.win, "Win")]
            .iter()
            .filter(|(on, _)| *on)
            .map(|(_, name)| (*name).to_string())
            .collect();
        let key = self.key.strip_prefix("Key").or_else(|| self.key.strip_prefix("Digit")).unwrap_or(&self.key);
        parts.push(match key {
            "MouseMiddle" => "Middle button".to_string(),
            "Mouse4" => "Mouse 4".to_string(),
            "Mouse5" => "Mouse 5".to_string(),
            _ => key.to_string(),
        });
        parts
    }

    pub fn text(&self) -> String {
        format!("{}{}{}{}:{}", u8::from(self.ctrl), u8::from(self.alt), u8::from(self.shift), u8::from(self.win), self.key)
    }

    pub fn parse(text: &str) -> Option<Self> {
        let (mods, key) = text.split_once(':')?;
        let on: Vec<bool> = mods.chars().map(|c| c == '1').collect();
        let [ctrl, alt, shift, win] = on.try_into().ok()?;
        let s = Self { ctrl, alt, shift, win, key: key.to_string() };
        s.valid().then_some(s)
    }
}

fn down(vk: i32) -> bool {
    unsafe { GetAsyncKeyState(vk) < 0 }
}

fn key_name(vk: i32) -> Option<String> {
    let fixed = match vk {
        0x04 => "MouseMiddle",
        0x05 => "Mouse4",
        0x06 => "Mouse5",
        0x08 => "Backspace",
        0x09 => "Tab",
        0x0D => "Enter",
        0x13 => "Pause",
        0x14 => "CapsLock",
        0x20 => "Space",
        0x21 => "PageUp",
        0x22 => "PageDown",
        0x23 => "End",
        0x24 => "Home",
        0x25 => "ArrowLeft",
        0x26 => "ArrowUp",
        0x27 => "ArrowRight",
        0x28 => "ArrowDown",
        0x2C => "PrintScreen",
        0x2D => "Insert",
        0x2E => "Delete",
        0x6A => "NumpadMultiply",
        0x6B => "NumpadAdd",
        0x6D => "NumpadSubtract",
        0x6E => "NumpadDecimal",
        0x6F => "NumpadDivide",
        0x90 => "NumLock",
        0x91 => "ScrollLock",
        0xBA => "Semicolon",
        0xBB => "Equal",
        0xBC => "Comma",
        0xBD => "Minus",
        0xBE => "Period",
        0xBF => "Slash",
        0xC0 => "Backquote",
        0xDB => "BracketLeft",
        0xDC => "Backslash",
        0xDD => "BracketRight",
        0xDE => "Quote",
        _ => "",
    };
    match vk {
        0x30..=0x39 => Some(format!("Digit{}", vk - 0x30)),
        0x41..=0x5A => Some(format!("Key{}", char::from(vk as u8))),
        0x60..=0x69 => Some(format!("Numpad{}", vk - 0x60)),
        0x70..=0x87 => Some(format!("F{}", vk - 0x6F)),
        _ => (!fixed.is_empty()).then(|| fixed.to_string()),
    }
}

pub enum Recorded {
    Waiting,
    Cancelled,
    Done(Shortcut),
}

/// Call every frame while recording. The first non-modifier key completes the shortcut.
pub fn record() -> Recorded {
    if down(0x1B) {
        return Recorded::Cancelled;
    }
    match (0x04..=0xDE).filter(|&vk| down(vk)).find_map(key_name) {
        Some(key) => Recorded::Done(Shortcut {
            ctrl: down(0x11),
            alt: down(0x12),
            shift: down(0x10),
            win: down(0x5B) || down(0x5C),
            key,
        }),
        None => Recorded::Waiting,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_recordable_key_is_a_valid_shortcut() {
        for vk in 0x04..=0xDE {
            if let Some(key) = key_name(vk) {
                let s = Shortcut { key: key.clone(), ..Shortcut::default() };
                assert!(s.valid(), "{key} is not accepted");
                assert_eq!(Shortcut::parse(&s.text()), Some(s));
            }
        }
    }
}
