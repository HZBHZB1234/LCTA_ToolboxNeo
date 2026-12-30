//! Global emergency-stop hotkey (S07). Registered with `RegisterHotKey` on a
//! dedicated message-loop thread so it works without page focus, Tauri task
//! queue or the game window. Every trigger executes the same synchronous
//! emergency stop used by the title-bar button, ahead of any queued command.
#![cfg(windows)]
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::thread;
use std::time::Duration;
use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, VK_BACK,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetMessageW, PeekMessageW, PostThreadMessageW, MSG, PM_NOREMOVE, WM_APP, WM_HOTKEY,
};

pub const COMBO: &str = "Ctrl+Alt+Backspace";
const HOTKEY_ID: i32 = 0x4E45;
const CTRL_MSG: u32 = WM_APP + 0x41;
const MODIFIERS: u32 = MOD_CONTROL | MOD_ALT | MOD_NOREPEAT;
const VK: u32 = VK_BACK as u32;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct HotkeyConfig {
    pub schema: u32,
    pub enabled: bool,
}
impl Default for HotkeyConfig {
    fn default() -> Self {
        Self {
            schema: 1,
            enabled: true,
        }
    }
}

pub fn config_path(root: &Path) -> PathBuf {
    root.join("database/game-enhancement/hotkey.json")
}

/// Absent or damaged file falls back to the conservative default (enabled).
/// The config is a user-level switch; the hotkey itself never sends game input.
pub fn read_config(root: &Path) -> HotkeyConfig {
    let path = config_path(root);
    let Ok(bytes) = std::fs::read(path) else {
        return HotkeyConfig::default();
    };
    let parsed: Option<HotkeyConfig> = serde_json::from_slice(&bytes).ok();
    match parsed {
        Some(cfg) if cfg.schema == 1 => cfg,
        _ => HotkeyConfig::default(),
    }
}

pub fn write_config(root: &Path, enabled: bool) -> Result<HotkeyConfig, String> {
    let cfg = HotkeyConfig {
        schema: 1,
        enabled,
    };
    neo_engine::storage::save(&config_path(root), &cfg)
        .map_err(|_| "无法保存急停热键设置".to_string())?;
    Ok(cfg)
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HotkeyStatus {
    pub enabled: bool,
    pub registered: bool,
    pub conflict: bool,
    pub combo: String,
    pub presses: u64,
    pub last_error: Option<String>,
}
impl Default for HotkeyStatus {
    fn default() -> Self {
        Self {
            enabled: true,
            registered: false,
            conflict: false,
            combo: COMBO.to_string(),
            presses: 0,
            last_error: None,
        }
    }
}

/// Maps a `RegisterHotKey` error to a stable token shown in the panel.
pub fn register_error_code(code: u32) -> &'static str {
    match code {
        1409 => "hotkey_conflict",
        1400 => "hotkey_invalid",
        _ => "hotkey_register_failed",
    }
}

struct Runtime {
    thread_id: u32,
    desired: Arc<AtomicBool>,
}

static STATUS: OnceLock<Arc<Mutex<HotkeyStatus>>> = OnceLock::new();
static RUNTIME: OnceLock<Mutex<Option<Runtime>>> = OnceLock::new();

fn status_cell() -> Arc<Mutex<HotkeyStatus>> {
    STATUS
        .get_or_init(|| Arc::new(Mutex::new(HotkeyStatus::default())))
        .clone()
}

pub fn status() -> HotkeyStatus {
    STATUS
        .get()
        .and_then(|s| s.lock().ok().map(|g| g.clone()))
        .unwrap_or_default()
}

fn update_status(f: impl FnOnce(&mut HotkeyStatus)) {
    if let Ok(mut s) = status_cell().lock() {
        f(&mut s);
    }
}

/// Starts the hotkey thread once. `on_press` runs on the hotkey thread and
/// must perform the synchronous emergency stop itself.
pub fn start<F>(root: PathBuf, enabled: bool, on_press: F)
where
    F: Fn() + Send + 'static,
{
    let cell = status_cell();
    if let Ok(mut s) = cell.lock() {
        s.enabled = enabled;
        s.combo = COMBO.to_string();
    }
    let desired = Arc::new(AtomicBool::new(enabled));
    let (tx, rx) = mpsc::channel::<Option<u32>>();
    let desired_thread = desired.clone();
    let pressed = on_press;
    let spawn = thread::Builder::new()
        .name("neo-panel-hotkey".into())
        .spawn(move || {
            // Force message-queue creation before publishing the thread id so
            // the very first PostThreadMessage cannot be lost.
            let mut msg: MSG = unsafe { std::mem::zeroed() };
            unsafe {
                PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_NOREMOVE);
            }
            let tid = unsafe { GetCurrentThreadId() };
            let mut registered = false;
            let apply = |want: bool, registered: &mut bool| {
                if want && !*registered {
                    let ok = unsafe {
                        RegisterHotKey(std::ptr::null_mut(), HOTKEY_ID, MODIFIERS, VK)
                    };
                    if ok != 0 {
                        *registered = true;
                        update_status(|s| {
                            s.registered = true;
                            s.conflict = false;
                            s.last_error = None;
                        });
                    } else {
                        let code = register_error_code(unsafe { GetLastError() });
                        update_status(|s| {
                            s.registered = false;
                            s.conflict = code == "hotkey_conflict";
                            s.last_error = Some(code.to_string());
                        });
                        crate::game_enhancement::audit_security(&root, code);
                    }
                } else if !want && *registered {
                    unsafe {
                        UnregisterHotKey(std::ptr::null_mut(), HOTKEY_ID);
                    }
                    *registered = false;
                    update_status(|s| {
                        s.registered = false;
                        s.conflict = false;
                        s.last_error = None;
                    });
                    crate::game_enhancement::audit_security(&root, "hotkey_disabled");
                }
            };
            apply(desired_thread.load(Ordering::Acquire), &mut registered);
            let _ = tx.send(Some(tid));
            loop {
                let mut msg: MSG = unsafe { std::mem::zeroed() };
                let r = unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) };
                if r <= 0 {
                    break;
                }
                if msg.message == CTRL_MSG {
                    apply(desired_thread.load(Ordering::Acquire), &mut registered);
                } else if msg.message == WM_HOTKEY && msg.wParam == HOTKEY_ID as usize {
                    update_status(|s| s.presses = s.presses.saturating_add(1));
                    pressed();
                }
            }
            if registered {
                unsafe {
                    UnregisterHotKey(std::ptr::null_mut(), HOTKEY_ID);
                }
            }
        });
    match spawn {
        Ok(_) => {}
        Err(_) => {
            update_status(|s| {
                s.registered = false;
                s.last_error = Some("hotkey_thread_failed".into());
            });
            return;
        }
    }
    let tid = rx.recv_timeout(Duration::from_millis(1500)).ok().flatten();
    if let Some(tid) = tid {
        if let Ok(mut slot) = RUNTIME
            .get_or_init(|| Mutex::new(None))
            .lock()
        {
            *slot = Some(Runtime {
                thread_id: tid,
                desired,
            });
        }
    }
}

/// Enables or disables the global hotkey at runtime (config is written by the
/// caller). Returns the updated status; registration result arrives on the
/// hotkey thread within a few milliseconds.
pub fn set_enabled(enabled: bool) {
    update_status(|s| s.enabled = enabled);
    let Some(slot) = RUNTIME.get() else { return };
    let Ok(slot) = slot.lock() else { return };
    let Some(rt) = slot.as_ref() else { return };
    rt.desired.store(enabled, Ordering::Release);
    unsafe {
        PostThreadMessageW(rt.thread_id, CTRL_MSG, 0, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_defaults_enabled_and_roundtrips() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        assert!(read_config(root).enabled);
        let saved = write_config(root, false).unwrap();
        assert!(!saved.enabled);
        assert!(!read_config(root).enabled);
        // Damaged config falls back to the enabled default.
        std::fs::write(config_path(root), b"not json").unwrap();
        assert!(read_config(root).enabled);
        std::fs::write(config_path(root), br#"{"schema":9,"enabled":false}"#).unwrap();
        assert!(read_config(root).enabled);
        assert!(serde_json::from_str::<HotkeyConfig>(r#"{"enabled":true,"extra":1}"#).is_err());
    }

    #[test]
    fn errors_and_tokens_are_stable() {
        assert_eq!(register_error_code(1409), "hotkey_conflict");
        assert_eq!(register_error_code(1400), "hotkey_invalid");
        assert_eq!(register_error_code(5), "hotkey_register_failed");
        assert_eq!(
            neo_game_enhancement::security::audit_token("hotkey_conflict"),
            Some("hotkey_conflict")
        );
        assert_eq!(
            neo_game_enhancement::security::audit_token("raw_key=65"),
            None
        );
        let default = HotkeyStatus::default();
        assert!(default.enabled);
        assert_eq!(default.combo, COMBO);
    }
}
