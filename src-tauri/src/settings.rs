use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf};
use tauri::{AppHandle, Manager};

/// Persisted user settings (stored as JSON in the app config dir).
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// Accelerators use KeyboardEvent.code names, e.g. "Ctrl+PrintScreen", "Alt+KeyS".
    pub hotkey_capture: String,
    pub hotkey_text: String,
    /// Empty = default folder (Pictures\Screenshots).
    pub save_dir: String,
    /// How long history keeps unstarred shots, in days. 0 = forever.
    pub history_days: u32,
    /// AI re-read provider: "claude" or "gemini". Its key is in Credential Manager (ai.rs).
    pub ai_provider: String,
    /// Pinning: also put every finished shot on the shelf (shelf.rs). Off by default.
    pub pinning: bool,
    /// Which screen edge the shelf sits on; it follows where the user last dropped it.
    pub shelf_side: crate::shelf::Side,
}

/// Default hotkeys. Windows/Linux: PrtSc (not Shift+PrtSc: Lightshot owns it, so it fails to
/// register while Lightshot runs). Macs have no PrtSc key, so there the defaults registered
/// as "Active" but could never be pressed: Cmd+Shift+2 / 1 instead, next to macOS's own
/// Cmd+Shift+3/4/5 and free system-wide.
pub fn default_hotkeys(mac: bool) -> (&'static str, &'static str) {
    if mac { ("Super+Shift+Digit2", "Super+Shift+Digit1") } else { ("Ctrl+PrintScreen", "Ctrl+Shift+PrintScreen") }
}

/// Saved hotkeys a Mac can't press (PrtSc, from before 1.1.1) go back to the Mac defaults.
/// Returns whether anything changed.
pub fn fix_for_mac(s: &mut Settings, mac: bool) -> bool {
    if !mac {
        return false;
    }
    let (capture, text) = default_hotkeys(true);
    let mut changed = false;
    for (accel, default) in [(&mut s.hotkey_capture, capture), (&mut s.hotkey_text, text)] {
        if accel.contains("PrintScreen") {
            *accel = default.into();
            changed = true;
        }
    }
    changed
}

impl Default for Settings {
    fn default() -> Self {
        let (capture, text) = default_hotkeys(cfg!(target_os = "macos"));
        Self {
            hotkey_capture: capture.into(),
            hotkey_text: text.into(),
            save_dir: String::new(),
            history_days: 30,
            ai_provider: "claude".into(),
            pinning: false,
            shelf_side: crate::shelf::Side::Left,
        }
    }
}

fn file(app: &AppHandle) -> PathBuf {
    app.path()
        .app_config_dir()
        .expect("no app config dir")
        .join("settings.json")
}

pub fn exists(app: &AppHandle) -> bool {
    file(app).exists()
}

pub fn load(app: &AppHandle) -> Settings {
    let mut s: Settings = fs::read_to_string(file(app))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    if fix_for_mac(&mut s, cfg!(target_os = "macos")) {
        let _ = save(app, &s);
    }
    s
}

pub fn save(app: &AppHandle, settings: &Settings) -> Result<(), String> {
    let path = file(app);
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let json = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())?;
    fs::write(path, json).map_err(|e| e.to_string())
}

/// Folder screenshots are saved to, resolving the default when unset.
pub fn save_dir(app: &AppHandle, settings: &Settings) -> PathBuf {
    if settings.save_dir.is_empty() {
        app.path()
            .picture_dir()
            .unwrap_or_else(|_| app.path().home_dir().unwrap_or_default())
            .join("Screenshots")
    } else {
        PathBuf::from(&settings.save_dir)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macs_get_pressable_hotkeys() {
        let mut s = Settings { hotkey_capture: "Ctrl+PrintScreen".into(), hotkey_text: "Ctrl+Shift+PrintScreen".into(), ..Settings::default() };
        assert!(!fix_for_mac(&mut s.clone(), false)); // Windows/Linux keep PrtSc
        assert!(fix_for_mac(&mut s, true));
        assert_eq!((s.hotkey_capture.as_str(), s.hotkey_text.as_str()), default_hotkeys(true));
        // A key the user picked on the Mac stays.
        s.hotkey_capture = "Alt+KeyS".into();
        assert!(!fix_for_mac(&mut s, true));
        assert_eq!(s.hotkey_capture, "Alt+KeyS");
        for k in [default_hotkeys(true).0, default_hotkeys(true).1] {
            assert!(crate::hotkeys::validate(k).is_ok(), "{k}");
        }
    }
}
