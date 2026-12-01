//! Double-tap one key (Right Ctrl, Right Alt/Option, Right Shift or Right Cmd) to capture:
//! a single-key trigger, like Raycast's. Normal hotkeys can't do this: a hotkey API fires on
//! a key press, but a modifier alone never "presses" anything.
//!
//! How: a thread reads the key's up/down state every 15 ms and feeds a small detector. Reading
//! state needs no keyboard hook (a slow hook gets removed by Windows, and Silent Voice's hook
//! missed keys), and the detector is plain code, so it is unit-tested.
//! macOS needs Input Monitoring to read key state. Wayland desktops don't let apps read keys
//! at all, so it is off there.

use crate::{capture, state::AppState, Mode};
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};

/// The right-hand key of each kind, as stored in settings ("RightCtrl"…; "" = off).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    Ctrl = 1,
    Alt = 2,
    Shift = 3,
    /// Mac only: on Windows a Win tap opens Start, on Linux it opens the launcher.
    Cmd = 4,
}

impl Key {
    pub fn parse(s: &str) -> Option<Key> {
        match s {
            "RightCtrl" => Some(Key::Ctrl),
            "RightAlt" => Some(Key::Alt),
            "RightShift" => Some(Key::Shift),
            "RightCmd" if cfg!(target_os = "macos") => Some(Key::Cmd),
            _ => None,
        }
    }
    fn from_u8(n: u8) -> Option<Key> {
        [Key::Ctrl, Key::Alt, Key::Shift, Key::Cmd].into_iter().find(|k| *k as u8 == n)
    }
}

/// Longest a tap may be held, and longest pause between the two taps.
const HOLD_MAX: u64 = 300;
const GAP_MAX: u64 = 400;
const POLL: Duration = Duration::from_millis(15);

/// Turns key samples into "double-tapped". A tap is a short press with no other key pressed
/// during it, so Right Ctrl+C twice (copy, copy) is not a double tap; another key between the
/// taps cancels too.
#[derive(Default)]
pub struct Detector {
    down: bool,
    dirty: bool,
    down_at: u64,
    last_tap_end: Option<u64>,
}

impl Detector {
    /// One sample: time in ms, the tap key down, any other key down. True on the second tap.
    pub fn feed(&mut self, now: u64, target: bool, other: bool) -> bool {
        if other {
            self.dirty = true;
            self.last_tap_end = None;
        }
        match (self.down, target) {
            (false, true) => {
                self.down = true;
                self.down_at = now;
                self.dirty = other;
                false
            }
            (true, false) => {
                self.down = false;
                let tap = !self.dirty && now - self.down_at <= HOLD_MAX;
                match self.last_tap_end {
                    Some(end) if tap && self.down_at - end <= GAP_MAX => {
                        self.last_tap_end = None;
                        true
                    }
                    _ => {
                        self.last_tap_end = tap.then_some(now);
                        false
                    }
                }
            }
            _ => false,
        }
    }

    /// Mid-gesture, so other keys matter (scanning them all is skipped otherwise).
    pub fn busy(&self) -> bool {
        self.down || self.last_tap_end.is_some()
    }
}

/// The chosen key (0 = off), read by the polling thread.
static KEY: AtomicU8 = AtomicU8::new(0);

pub fn supported() -> bool {
    !crate::hotkeys::wayland()
}

/// Apply the saved choice. The thread starts the first time a key is chosen.
pub fn set(app: &AppHandle, key: &str) {
    let k = if supported() { Key::parse(key) } else { None };
    let was = KEY.swap(k.map_or(0, |k| k as u8), Ordering::SeqCst);
    #[cfg(target_os = "macos")]
    if k.is_some() {
        os::request_access();
    }
    static STARTED: std::sync::Once = std::sync::Once::new();
    if k.is_some() {
        let app = app.clone();
        STARTED.call_once(move || {
            std::thread::Builder::new().name("tap-key".into()).spawn(move || run(app)).ok();
        });
    }
    if was != KEY.load(Ordering::SeqCst) {
        crate::log!("[tap] key: {key:?}");
    }
}

/// macOS: Input Monitoring granted (or not needed elsewhere).
pub fn allowed() -> bool {
    #[cfg(target_os = "macos")]
    return os::has_access();
    #[cfg(not(target_os = "macos"))]
    true
}

fn run(app: AppHandle) {
    let start = Instant::now();
    let mut det = Detector::default();
    let mut reader = os::Reader::new();
    loop {
        let Some(key) = Key::from_u8(KEY.load(Ordering::SeqCst)) else {
            det = Detector::default();
            std::thread::sleep(Duration::from_millis(250));
            continue;
        };
        std::thread::sleep(POLL);
        if app.state::<AppState>().hotkeys_paused.load(Ordering::SeqCst) {
            det = Detector::default(); // the Settings recorder is listening
            continue;
        }
        let target = reader.down(key);
        let other = (target || det.busy()) && reader.other_down(key);
        if det.feed(start.elapsed().as_millis() as u64, target, other) {
            crate::log!("[tap] double-tap");
            let a = app.clone();
            let _ = app.run_on_main_thread(move || capture::start(&a, Mode::Capture));
        }
    }
}

#[cfg(windows)]
mod os {
    use super::Key;
    use windows::Win32::UI::Input::KeyboardAndMouse::*;

    pub struct Reader;

    fn vk(key: Key) -> VIRTUAL_KEY {
        match key {
            Key::Ctrl => VK_RCONTROL,
            Key::Alt => VK_RMENU,
            Key::Shift => VK_RSHIFT,
            Key::Cmd => VK_RWIN,
        }
    }

    fn pressed(vk: u16) -> bool {
        unsafe { GetAsyncKeyState(vk as i32) as u16 & 0x8000 != 0 }
    }

    impl Reader {
        pub fn new() -> Self {
            Reader
        }
        pub fn down(&mut self, key: Key) -> bool {
            pressed(vk(key).0)
        }
        pub fn other_down(&mut self, key: Key) -> bool {
            let me = vk(key).0;
            (0x08u16..=0xFE).any(|v| {
                // VK_SHIFT/CONTROL/MENU mirror the left/right keys. AltGr (Right Alt on many
                // layouts) also sends a fake Left Ctrl.
                let mirror = matches!(v, 0x10..=0x12) || (me == VK_RMENU.0 && v == VK_LCONTROL.0);
                v != me && !mirror && pressed(v)
            })
        }
    }
}

#[cfg(target_os = "linux")]
mod os {
    use super::Key;
    use x11rb::{connection::Connection, protocol::xproto::ConnectionExt, rust_connection::RustConnection};

    /// X11 key state (QueryKeymap: one bit per keycode). Keycodes are evdev + 8.
    pub struct Reader {
        conn: Option<RustConnection>,
        keys: [u8; 32],
    }

    fn code(key: Key) -> usize {
        match key {
            Key::Ctrl => 105,
            Key::Alt => 108,
            Key::Shift => 62,
            Key::Cmd => 134,
        }
    }

    impl Reader {
        pub fn new() -> Self {
            let conn = x11rb::connect(None).ok().map(|(c, _)| c);
            if conn.is_none() {
                crate::log!("[tap] no X display");
            }
            Reader { conn, keys: [0; 32] }
        }
        fn sample(&mut self) {
            self.keys = self
                .conn
                .as_ref()
                .and_then(|c| c.query_keymap().ok()?.reply().ok())
                .map_or([0; 32], |r| r.keys);
            let _ = self.conn.as_ref().map(|c| c.flush());
        }
        pub fn down(&mut self, key: Key) -> bool {
            self.sample();
            let c = code(key);
            self.keys[c / 8] & (1 << (c % 8)) != 0
        }
        /// Uses the sample `down` just took.
        pub fn other_down(&mut self, key: Key) -> bool {
            let c = code(key);
            let mut k = self.keys;
            k[c / 8] &= !(1 << (c % 8));
            k.iter().any(|b| *b != 0)
        }
    }
}

#[cfg(target_os = "macos")]
mod os {
    use super::Key;

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGEventSourceFlagsState(state: i32) -> u64;
        fn CGEventSourceKeyState(state: i32, key: u16) -> bool;
    }
    #[link(name = "IOKit", kind = "framework")]
    unsafe extern "C" {
        fn IOHIDCheckAccess(request: u32) -> u32;
        fn IOHIDRequestAccess(request: u32) -> bool;
    }
    const HID_SYSTEM_STATE: i32 = 1; // kCGEventSourceStateHIDSystemState
    const LISTEN_EVENT: u32 = 1; // kIOHIDRequestTypeListenEvent
    const GRANTED: u32 = 0; // kIOHIDAccessTypeGranted

    pub fn has_access() -> bool {
        unsafe { IOHIDCheckAccess(LISTEN_EVENT) == GRANTED }
    }

    /// Shows macOS's prompt the first time and adds Sky Shot to the Input Monitoring list.
    pub fn request_access() {
        if !has_access() {
            unsafe { IOHIDRequestAccess(LISTEN_EVENT) };
        }
    }

    /// Modifier state comes from the flags, which macOS gives without any permission; their
    /// device bits (NX_DEVICE*KEYMASK) tell left from right. Per-key state (for "another key
    /// is down") needs Input Monitoring; without it those reads are just false, so the tap
    /// still works but Right Control+C twice would also count.
    pub struct Reader {
        flags: u64,
    }

    const LEFT_AND_RIGHT: u64 = 0x01 | 0x02 | 0x04 | 0x08 | 0x10 | 0x20 | 0x40 | 0x2000;

    fn bit(key: Key) -> u64 {
        match key {
            Key::Ctrl => 0x2000,
            Key::Shift => 0x04,
            Key::Cmd => 0x10,
            Key::Alt => 0x40,
        }
    }

    impl Reader {
        pub fn new() -> Self {
            Reader { flags: 0 }
        }
        pub fn down(&mut self, key: Key) -> bool {
            self.flags = unsafe { CGEventSourceFlagsState(HID_SYSTEM_STATE) };
            self.flags & bit(key) != 0
        }
        /// Uses the flags `down` just read, plus every non-modifier key.
        pub fn other_down(&mut self, key: Key) -> bool {
            if self.flags & LEFT_AND_RIGHT & !bit(key) != 0 {
                return true;
            }
            // 54-63 are the modifiers and fn (already covered by the flags).
            (0u16..=127).any(|c| !(54..=63).contains(&c) && unsafe { CGEventSourceKeyState(HID_SYSTEM_STATE, c) })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Plays (ms, tap key down, other key down) samples; returns the times it fired.
    fn play(samples: &[(u64, bool, bool)]) -> Vec<u64> {
        let mut d = Detector::default();
        samples.iter().filter(|(t, k, o)| d.feed(*t, *k, *o)).map(|s| s.0).collect()
    }

    #[test]
    fn two_quick_taps_fire_once() {
        let s = [(0, true, false), (80, false, false), (200, true, false), (260, false, false)];
        assert_eq!(play(&s), vec![260]);
        // A third tap starts over rather than firing again.
        let s = [(0, true, false), (80, false, false), (200, true, false), (260, false, false), (400, true, false), (450, false, false)];
        assert_eq!(play(&s), vec![260]);
    }

    #[test]
    fn slow_taps_long_holds_and_other_keys_do_not_fire() {
        // Gap too long.
        assert!(play(&[(0, true, false), (80, false, false), (600, true, false), (650, false, false)]).is_empty());
        // Held too long (Ctrl held while thinking).
        assert!(play(&[(0, true, false), (500, false, false), (600, true, false), (650, false, false)]).is_empty());
        // Right Ctrl+C twice: copy, copy.
        let s = [(0, true, false), (30, true, true), (60, true, false), (90, false, false), (200, true, false), (230, true, true), (260, false, false)];
        assert!(play(&s).is_empty());
        // A key typed between the taps.
        let s = [(0, true, false), (80, false, false), (150, false, true), (170, false, false), (250, true, false), (300, false, false)];
        assert!(play(&s).is_empty());
        // Another key already held when the tap key goes down (Shift then Ctrl).
        let s = [(0, true, true), (80, false, true), (150, true, true), (200, false, true)];
        assert!(play(&s).is_empty());
    }

    #[test]
    fn keys_parse() {
        assert_eq!(Key::parse("RightCtrl"), Some(Key::Ctrl));
        assert_eq!(Key::parse(""), None);
        assert_eq!(Key::parse("RightCmd").is_some(), cfg!(target_os = "macos"));
        assert_eq!(Key::from_u8(Key::Shift as u8), Some(Key::Shift));
    }
}
