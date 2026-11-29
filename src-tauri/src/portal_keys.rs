//! Global hotkeys on Wayland, through org.freedesktop.portal.GlobalShortcuts.
//! Wayland lets no app grab keys itself. The X11 grab the global-shortcut plugin uses still
//! "succeeds" through XWayland, but only fires while an X11 window has focus, so Settings
//! said "Active" and nothing happened (CachyOS + KDE report). KDE Plasma 6, GNOME 48+ and
//! Hyprland have this portal; the desktop asks the user once to confirm the keys, and they
//! can change them later in its own shortcut settings.

use crate::{capture, state::AppState, Mode};
use std::{
    collections::HashMap,
    sync::{atomic::Ordering, mpsc, Mutex, OnceLock},
};
use tauri::{AppHandle, Emitter, Manager};
use zbus::{
    blocking::{Connection, Proxy},
    zvariant::{OwnedObjectPath, OwnedValue, Value},
};

const DEST: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const IFACE: &str = "org.freedesktop.portal.GlobalShortcuts";

/// Trigger the desktop actually bound, per action ("capture" / "text"). Empty = not bound.
static BOUND: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());
static WORKER: OnceLock<mpsc::Sender<[(String, String); 2]>> = OnceLock::new();

/// The key the desktop bound for this action, e.g. "Alt+S", if any.
pub fn bound(action: &str) -> Option<String> {
    BOUND.lock().unwrap().iter().find(|(a, _)| a == action).map(|(_, t)| t.clone())
}

/// (Re)bind both hotkeys. Runs on a worker thread: binding can wait on a desktop dialog.
pub fn bind(app: &AppHandle, capture_accel: &str, text_accel: &str) {
    let wanted = [("capture".to_string(), capture_accel.to_string()), ("text".to_string(), text_accel.to_string())];
    let tx = WORKER.get_or_init(|| {
        let (tx, rx) = mpsc::channel();
        let app = app.clone();
        std::thread::spawn(move || worker(app, rx));
        tx
    });
    let _ = tx.send(wanted);
}

fn worker(app: AppHandle, rx: mpsc::Receiver<[(String, String); 2]>) {
    let conn = match Connection::session() {
        Ok(c) => c,
        Err(e) => return crate::log!("[hotkeys] no session bus: {e}"),
    };
    // One listener for presses, for every session we create.
    let listener = conn.clone();
    let app2 = app.clone();
    std::thread::spawn(move || {
        let Ok(portal) = Proxy::new(&listener, DEST, PATH, IFACE) else { return };
        let Ok(signals) = portal.receive_signal("Activated") else { return };
        for msg in signals {
            let Ok((_session, id, _ts, _opts)) = msg.body().deserialize::<(OwnedObjectPath, String, u64, HashMap<String, OwnedValue>)>() else {
                continue;
            };
            if app2.state::<AppState>().hotkeys_paused.load(Ordering::SeqCst) {
                continue; // Settings is recording a new shortcut
            }
            let mode = match id.as_str() {
                "capture" => Mode::Capture,
                "text" => Mode::Text,
                _ => continue,
            };
            let h = app2.clone();
            let _ = app2.run_on_main_thread(move || capture::start(&h, mode));
        }
    });

    let mut session: Option<OwnedObjectPath> = None;
    while let Ok(mut wanted) = rx.recv() {
        while let Ok(newer) = rx.try_recv() {
            wanted = newer; // only the latest settings matter
        }
        // A session binds once (GNOME refuses a second BindShortcuts), so start a fresh one.
        if let Some(old) = session.take()
            && let Ok(p) = Proxy::new(&conn, DEST, old, "org.freedesktop.portal.Session")
        {
            let _: Result<(), _> = p.call("Close", &());
        }
        match bind_once(&conn, &wanted) {
            Ok((s, triggers)) => {
                crate::log!("[hotkeys] portal bound {triggers:?}");
                *BOUND.lock().unwrap() = triggers;
                session = Some(s);
            }
            Err(e) => {
                crate::log!("[hotkeys] GlobalShortcuts portal: {e}");
                BOUND.lock().unwrap().clear();
            }
        }
        crate::tray::refresh_labels(&app);
        let _ = app.emit_to("settings", "hotkeys:changed", ());
    }
}

type Results = HashMap<String, OwnedValue>;

fn bind_once(conn: &Connection, wanted: &[(String, String); 2]) -> Result<(OwnedObjectPath, Vec<(String, String)>), String> {
    let err = |e: zbus::Error| e.to_string();
    let portal = Proxy::new(conn, DEST, PATH, IFACE).map_err(err)?;

    let session_token = new_token();
    let res = request(conn, "CreateSession", |t| {
        let mut opts: HashMap<&str, Value> = HashMap::new();
        opts.insert("session_handle_token", Value::from(session_token.as_str()));
        opts.insert("handle_token", Value::from(t));
        portal.call_method("CreateSession", &(opts,)).map(drop).map_err(err)
    })?;
    let session: String = res
        .get("session_handle")
        .and_then(|v| v.try_clone().ok())
        .and_then(|v| String::try_from(v).ok())
        .ok_or("no session handle")?;
    let session = OwnedObjectPath::try_from(session).map_err(|e| e.to_string())?;

    let names = [("capture", "Capture an area"), ("text", "Grab text only")];
    let shortcuts: Vec<(&str, HashMap<&str, Value>)> = wanted
        .iter()
        .map(|(id, accel)| {
            let mut m: HashMap<&str, Value> = HashMap::new();
            let desc = names.iter().find(|(n, _)| n == id).map_or(id.as_str(), |(_, d)| d);
            m.insert("description", Value::from(desc));
            if let Some(t) = crate::hotkeys::xdg_trigger(accel) {
                m.insert("preferred_trigger", Value::from(t));
            }
            (id.as_str(), m)
        })
        .collect();
    let res = request(conn, "BindShortcuts", |t| {
        let mut o: HashMap<&str, Value> = HashMap::new();
        o.insert("handle_token", Value::from(t));
        portal.call_method("BindShortcuts", &(&session, shortcuts, "", o)).map(drop).map_err(err)
    })?;
    let bound: Vec<(String, HashMap<String, OwnedValue>)> = res
        .get("shortcuts")
        .and_then(|v| v.try_clone().ok())
        .and_then(|v| v.try_into().ok())
        .unwrap_or_default();
    let triggers = bound
        .into_iter()
        .map(|(id, m)| {
            let t = m
                .get("trigger_description")
                .and_then(|v| v.try_clone().ok())
                .and_then(|v| String::try_from(v).ok())
                .unwrap_or_default();
            (id, t)
        })
        .collect();
    Ok((session, triggers))
}

fn new_token() -> String {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    format!("skyshot{}_{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed))
}

/// Portal calls answer through a Request object's Response signal. Subscribe on the path the
/// portal will use before calling, then wait for the answer.
fn request(
    conn: &Connection,
    what: &str,
    call: impl FnOnce(&str) -> Result<(), String>,
) -> Result<Results, String> {
    let token = new_token();
    let sender = conn.unique_name().ok_or("no bus name")?.trim_start_matches(':').replace('.', "_");
    let path = format!("{PATH}/request/{sender}/{token}");
    let req = Proxy::new(conn, DEST, path, "org.freedesktop.portal.Request").map_err(|e| e.to_string())?;
    let mut replies = req.receive_signal("Response").map_err(|e| e.to_string())?;
    call(&token)?;
    let reply = replies.next().ok_or_else(|| format!("{what}: no answer"))?;
    let (code, results): (u32, Results) = reply.body().deserialize().map_err(|e| e.to_string())?;
    match code {
        0 => Ok(results),
        1 => Err(format!("{what}: cancelled by the user")),
        _ => Err(format!("{what}: failed")),
    }
}
