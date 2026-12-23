//! All shortcuts together. Key presses are registered with Windows; mouse buttons and
//! held keys are watched.
use crate::shortcut::Shortcut;
use global_hotkey::GlobalHotKeyManager;
use global_hotkey::hotkey::HotKey;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Act {
    Toggle,
    Mute,
    Unmute,
    /// Live while held
    Talk,
    /// Muted while held
    HoldMute,
    VolumeUp,
    VolumeDown,
}

struct Watched {
    shortcut: Shortcut,
    act: Act,
    /// None while keys held at the start have not been let go yet.
    down: Option<bool>,
}

#[derive(Default)]
pub struct Keys {
    manager: Option<GlobalHotKeyManager>,
    registered: Vec<(HotKey, Act)>,
    watched: Vec<Watched>,
}

impl Keys {
    pub fn new() -> Self {
        Self { manager: GlobalHotKeyManager::new().ok(), ..Self::default() }
    }

    /// Replaces every shortcut. Returns one that another program already holds.
    pub fn set(&mut self, list: Vec<(Shortcut, Act)>) -> Option<Shortcut> {
        let old = std::mem::take(&mut self.watched);
        self.release();
        let mut taken = None;
        for (shortcut, act) in list {
            if matches!(act, Act::Talk | Act::HoldMute) || shortcut.is_mouse() {
                // A key that stays bound keeps its state, so letting go is still noticed.
                let down = old
                    .iter()
                    .find(|w| w.act == act && w.shortcut == shortcut)
                    .map_or_else(|| (!shortcut.held()).then_some(false), |w| w.down);
                self.watched.push(Watched { shortcut, act, down });
            } else if let (Some(manager), Some(key)) = (&self.manager, shortcut.hotkey()) {
                match manager.register(key) {
                    Ok(()) => self.registered.push((key, act)),
                    Err(_) => taken = Some(shortcut),
                }
            }
        }
        taken
    }

    fn release(&mut self) {
        for (key, _) in self.registered.drain(..) {
            if let Some(manager) = &self.manager {
                let _ = manager.unregister(key);
            }
        }
    }

    /// Lets every key go, so that a new one can be recorded.
    pub fn clear(&mut self) {
        self.release();
        self.watched.clear();
    }

    /// What a registered shortcut does.
    pub fn pressed(&self, id: u32) -> Option<Act> {
        self.registered.iter().find(|(key, _)| key.id() == id).map(|(_, act)| *act)
    }

    /// The watched shortcuts that changed since the last call.
    pub fn poll(&mut self) -> Vec<(Act, bool)> {
        let mut changes = Vec::new();
        for w in &mut self.watched {
            let held = w.shortcut.held();
            match w.down {
                None if !held => w.down = Some(false),
                Some(down) if down != held => {
                    w.down = Some(held);
                    changes.push((w.act, held));
                }
                _ => {}
            }
        }
        changes
    }

    pub fn watching(&self) -> bool {
        !self.watched.is_empty()
    }
}
