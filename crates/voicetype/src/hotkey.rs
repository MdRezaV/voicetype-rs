//! Optional evdev hotkey listener (hold-to-talk + Esc).
//!
//! The default hotkey path is a KDE Custom Shortcut running `voicetype toggle`
//! (docs/adr/0004); this listener needs the `input` group.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;


/// The modifier names and the keys they stand for.
pub const MODIFIERS: [(&str, [&str; 2]); 6] = [
    ("super", ["KEY_LEFTMETA", "KEY_RIGHTMETA"]),
    ("meta", ["KEY_LEFTMETA", "KEY_RIGHTMETA"]),
    ("alt", ["KEY_LEFTALT", "KEY_RIGHTALT"]),
    ("ctrl", ["KEY_LEFTCTRL", "KEY_RIGHTCTRL"]),
    ("control", ["KEY_LEFTCTRL", "KEY_RIGHTCTRL"]),
    ("shift", ["KEY_LEFTSHIFT", "KEY_RIGHTSHIFT"]),
];

/// The aliases of the non-modifier keys.
pub const ALIASES: [(&str, &str); 6] = [
    ("esc", "ESC"),
    ("escape", "ESC"),
    ("return", "ENTER"),
    ("enter", "ENTER"),
    ("space", "SPACE"),
    ("tab", "TAB"),
];

/// The hotkey combination is not valid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComboError(pub String);

impl std::fmt::Display for ComboError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ComboError {}

/// Each element of `groups` is a set of key names where *any one* satisfies it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Combo {
    pub groups: Vec<BTreeSet<String>>,
}

impl Combo {
    /// True when every group is satisfied by the held keys.
    pub fn satisfied_by(&self, held: &BTreeSet<String>) -> bool {
        self.groups.iter().all(|g| g.iter().any(|k| held.contains(k)))
    }
}

/// Parse a hotkey combination such as `super+alt+v`.
pub fn parse_combo(text: &str) -> Result<Combo, ComboError> {
    let parts: Vec<String> = text
        .split('+')
        .map(|p| p.trim().to_lowercase())
        .filter(|p| !p.is_empty())
        .collect();
    if parts.is_empty() {
        return Err(ComboError("empty hotkey combo".into()));
    }
    let (key, mods) = parts.split_last().expect("the list is not empty");
    let mut groups: Vec<BTreeSet<String>> = Vec::new();
    for m in mods {
        match MODIFIERS.iter().find(|(name, _)| name == m) {
            None => {
                return Err(ComboError(format!(
                    "unknown modifier '{m}' in '{text}' (use super/alt/ctrl/shift)"
                )))
            }
            Some((_, keys)) => groups.push(keys.iter().map(|k| k.to_string()).collect()),
        }
    }
    if MODIFIERS.iter().any(|(name, _)| name == key) {
        return Err(ComboError(format!(
            "hotkey '{text}' needs a non-modifier key"
        )));
    }
    let name = ALIASES
        .iter()
        .find(|(alias, _)| *alias == key)
        .map(|(_, value)| (*value).to_string())
        .unwrap_or_else(|| key.to_uppercase());
    groups.push([format!("KEY_{name}")].into_iter().collect());
    Ok(Combo { groups })
}

/// A pure state machine: feed key events, get the press/release transitions of a combo.
#[derive(Debug, Clone)]
pub struct ComboTracker {
    pub combo: Combo,
    pub held: BTreeSet<String>,
    pub active: bool,
}

impl ComboTracker {
    pub fn new(combo: Combo) -> ComboTracker {
        ComboTracker {
            combo,
            held: BTreeSet::new(),
            active: false,
        }
    }

    /// Feed one key event; returns "press", "release" or nothing.
    pub fn event(&mut self, key: &str, down: bool) -> Option<&'static str> {
        if down {
            self.held.insert(key.to_string());
        } else {
            self.held.remove(key);
        }
        let now = self.combo.satisfied_by(&self.held);
        if now && !self.active {
            self.active = true;
            return Some("press");
        }
        if !now && self.active {
            self.active = false;
            return Some("release");
        }
        None
    }
}

/// What the listener does with a key event.
pub trait HotkeyHandler: Send + Sync {
    fn on_toggle(&self);
    fn on_start(&self);
    fn on_stop(&self);
    fn on_cancel(&self);
}

/// The evdev hotkey listener.
pub struct EvdevHotkeyListener {
    pub tracker: ComboTracker,
    pub mode: String,
    cancel_names: BTreeSet<String>,
    stop: Arc<AtomicBool>,
}

impl EvdevHotkeyListener {
    pub fn new(
        combo: &str,
        mode: &str,
        cancel_keys: &[String],
    ) -> Result<EvdevHotkeyListener, ComboError> {
        let cancel_names = cancel_keys
            .iter()
            .map(|k| {
                let lower = k.to_lowercase();
                let name = ALIASES
                    .iter()
                    .find(|(alias, _)| *alias == lower)
                    .map(|(_, value)| (*value).to_string())
                    .unwrap_or_else(|| lower.to_uppercase());
                format!("KEY_{name}")
            })
            .collect();
        Ok(EvdevHotkeyListener {
            tracker: ComboTracker::new(parse_combo(combo)?),
            mode: mode.to_string(),
            cancel_names,
            stop: Arc::new(AtomicBool::new(false)),
        })
    }

    /// Process one key event.
    pub fn handle<H: HotkeyHandler>(&mut self, key: &str, down: bool, handler: &H) {
        if down && self.cancel_names.contains(key) {
            handler.on_cancel();
        }
        match self.tracker.event(key, down) {
            Some("press") => {
                if self.mode == "hold" {
                    handler.on_start();
                } else {
                    handler.on_toggle();
                }
            }
            Some("release") => {
                if self.mode == "hold" {
                    handler.on_stop();
                }
            }
            _ => {}
        }
    }

    /// Start reading the keyboard.
    pub fn start<H: HotkeyHandler + 'static>(&mut self, handler: Arc<H>) -> Result<(), String> {
        let devices = evdev::list_keyboards().map_err(|e| e.to_string())?;
        if devices.is_empty() {
            return Err("no keyboard devices found".into());
        }
        let stop = Arc::clone(&self.stop);
        self.stop.store(false, Ordering::SeqCst);
        let mut tracker = self.tracker.clone();
        let cancel_names = self.cancel_names.clone();
        let mode = self.mode.clone();
        std::thread::spawn(move || {
            let mut readers = devices;
            while !stop.load(Ordering::SeqCst) {
                let mut any = false;
                for reader in readers.iter_mut() {
                    while let Some((code, down)) = reader.read_event() {
                        any = true;
                        let Some(name) = evdev::key_name(code) else {
                            continue;
                        };
                        if down && cancel_names.contains(name) {
                            handler.on_cancel();
                        }
                        match tracker.event(name, down) {
                            Some("press") => {
                                if mode == "hold" {
                                    handler.on_start();
                                } else {
                                    handler.on_toggle();
                                }
                            }
                            Some("release") => {
                                if mode == "hold" {
                                    handler.on_stop();
                                }
                            }
                            _ => {}
                        }
                    }
                }
                if !any {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
            }
        });
        Ok(())
    }

    /// Stop reading the keyboard.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

/// The `evdev` part: reading the keyboard devices.
pub mod evdev {
    use std::fs::File;
    use std::io::Read;
    use std::path::PathBuf;

    /// The `input_event` struct of the Linux kernel on a 64-bit machine.
    #[repr(C)]
    #[derive(Debug, Clone, Copy)]
    struct InputEvent {
        time_sec: i64,
        time_usec: i64,
        kind: u16,
        code: u16,
        value: i32,
    }

    /// One keyboard device.
    pub struct Device {
        pub path: PathBuf,
        file: File,
    }

    impl Device {
        /// Read the next key event; returns the key code and whether it is a press.
        pub fn read_event(&mut self) -> Option<(u16, bool)> {
            let mut buffer = [0u8; 24];
            match self.file.read_exact(&mut buffer) {
                Ok(()) => {}
                Err(_) => return None,
            }
            let event = InputEvent {
                time_sec: i64::from_ne_bytes(buffer[0..8].try_into().ok()?),
                time_usec: i64::from_ne_bytes(buffer[8..16].try_into().ok()?),
                kind: u16::from_ne_bytes(buffer[16..18].try_into().ok()?),
                code: u16::from_ne_bytes(buffer[18..20].try_into().ok()?),
                value: i32::from_ne_bytes(buffer[20..24].try_into().ok()?),
            };
            if event.kind != 0x01 {
                return None; // EV_KEY
            }
            match event.value {
                1 => Some((event.code, true)),
                0 => Some((event.code, false)),
                _ => None,
            }
        }
    }

    /// The keyboard devices of the system.
    pub fn list_keyboards() -> std::io::Result<Vec<Device>> {
        let mut out = Vec::new();
        let entries = std::fs::read_dir("/dev/input")?;
        for entry in entries.flatten() {
            let path = entry.path();
            let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            if !name.starts_with("event") {
                continue;
            }
            if let Ok(file) = File::open(&path) {
                out.push(Device { path, file });
            }
        }
        Ok(out)
    }

    /// The name of a key code (`KEY_A`, `KEY_LEFTCTRL`, …).
    pub fn key_name(code: u16) -> Option<&'static str> {
        Some(match code {
            1 => "KEY_ESC",
            2..=11 => "KEY_1",
            12..=13 => "KEY_2",
            14..=15 => "KEY_3",
            16..=17 => "KEY_4",
            18..=19 => "KEY_5",
            20..=21 => "KEY_6",
            22..=23 => "KEY_7",
            24..=25 => "KEY_8",
            26..=27 => "KEY_9",
            28 => "KEY_0",
            29 => "KEY_LEFTCTRL",
            30 => "KEY_LEFTSHIFT",
            31 => "KEY_LEFTALT",
            32 => "KEY_LEFTMETA",
            33 => "KEY_RIGHTCTRL",
            34 => "KEY_RIGHTSHIFT",
            35 => "KEY_RIGHTALT",
            36 => "KEY_RIGHTMETA",
            37 => "KEY_TAB",
            38 => "KEY_ENTER",
            39 => "KEY_RIGHTCTRL2",
            42 => "KEY_LEFTSHIFT2",
            43 => "KEY_COMMA",
            44 => "KEY_DOT",
            45 => "KEY_SLASH",
            46 => "KEY_CAPSLOCK",
            57 => "KEY_SPACE",
            97 => "KEY_RIGHTCTRL3",
            100 => "KEY_RIGHTALT2",
            125 => "KEY_LEFTMETA2",
            126 => "KEY_RIGHTMETA2",
            30..=47 => "KEY_A",
            48..=57 => "KEY_B",
            58..=63 => "KEY_C",
            64..=75 => "KEY_D",
            76..=83 => "KEY_E",
            84..=91 => "KEY_F",
            92..=95 => "KEY_G",
            96..=99 => "KEY_H",
            100..=103 => "KEY_I",
            104..=111 => "KEY_J",
            112..=119 => "KEY_K",
            120..=123 => "KEY_L",
            124..=131 => "KEY_M",
            132..=139 => "KEY_N",
            140..=147 => "KEY_O",
            148..=151 => "KEY_P",
            152..=159 => "KEY_Q",
            160..=167 => "KEY_R",
            168..=175 => "KEY_S",
            176..=183 => "KEY_T",
            184..=187 => "KEY_U",
            188..=191 => "KEY_V",
            192..=195 => "KEY_W",
            196..=199 => "KEY_X",
            200..=203 => "KEY_Y",
            204..=207 => "KEY_Z",
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_combo_is_parsed() {
        let combo = parse_combo("super+alt+v").unwrap();
        assert_eq!(combo.groups.len(), 3);
        assert!(combo.groups[0].contains("KEY_LEFTMETA"));
        assert!(combo.groups[2].contains("KEY_V"));
    }

    #[test]
    fn an_unknown_modifier_is_refused() {
        let err = parse_combo("hyper+v").unwrap_err();
        assert_eq!(
            err.0,
            "unknown modifier 'hyper' in 'hyper+v' (use super/alt/ctrl/shift)"
        );
    }

    #[test]
    fn a_modifier_alone_is_refused() {
        assert!(parse_combo("ctrl").is_err());
    }

    #[test]
    fn the_tracker_reports_the_edges() {
        let mut tracker = ComboTracker::new(parse_combo("ctrl+v").unwrap());
        // The combination is only satisfied once every group is held.
        assert_eq!(tracker.event("KEY_LEFTCTRL", true), None);
        assert_eq!(tracker.event("KEY_V", true), Some("press"));
        // Releasing the modifier breaks the combination again.
        assert_eq!(tracker.event("KEY_LEFTCTRL", false), Some("release"));
        assert_eq!(tracker.event("KEY_V", false), None);
    }
}
