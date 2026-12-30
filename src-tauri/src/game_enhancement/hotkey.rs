use super::Error;
use serde::Serialize;
use std::{
    ptr::null_mut,
    sync::mpsc,
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::sync::{oneshot, watch};
use windows_sys::Win32::UI::{
    Input::KeyboardAndMouse::{
        RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, VK_BACK,
    },
    WindowsAndMessaging::{PeekMessageW, MSG, PM_REMOVE, WM_HOTKEY},
};

const ID: i32 = 1;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Status {
    enabled: bool,
    registered: bool,
    combination: &'static str,
    reason: Option<String>,
    last_triggered_at: Option<u64>,
}

fn reason(code: i32) -> String {
    if code == 1409 {
        "急停热键已被其他程序占用（1409）".into()
    } else {
        format!("无法注册急停热键（Windows 错误 {code}）")
    }
}

impl Status {
    fn register(&mut self, enabled: bool) {
        self.enabled = enabled;
        self.reason = None;
        if enabled == self.registered {
            return;
        }
        // SAFETY: A null HWND associates the fixed ID with this thread. Both
        // registration and unregistration run on that same message thread.
        let ok = unsafe {
            if enabled {
                RegisterHotKey(
                    null_mut(),
                    ID,
                    MOD_ALT | MOD_CONTROL | MOD_NOREPEAT,
                    u32::from(VK_BACK),
                )
            } else {
                UnregisterHotKey(null_mut(), ID)
            }
        };
        if ok == 0 {
            self.reason = Some(reason(
                std::io::Error::last_os_error()
                    .raw_os_error()
                    .unwrap_or_default(),
            ));
        } else {
            self.registered = enabled;
        }
    }
}

pub(super) struct Hotkey {
    status: watch::Receiver<Status>,
    commands: mpsc::Sender<(bool, oneshot::Sender<()>)>,
}

impl Hotkey {
    pub fn start(enabled: bool, on_stop: impl Fn() + Send + 'static) -> Self {
        let initial = Status {
            enabled,
            registered: false,
            combination: "Ctrl+Alt+Backspace",
            reason: None,
            last_triggered_at: None,
        };
        let (tx, status) = watch::channel(initial.clone());
        let (commands, rx) = mpsc::channel::<(bool, oneshot::Sender<()>)>();
        let updates = tx.clone();
        let result = thread::Builder::new()
            .name("game-emergency-hotkey".into())
            .spawn(move || {
                let mut current = initial;
                current.register(enabled);
                updates.send_replace(current.clone());
                loop {
                    let mut msg = MSG::default();
                    // SAFETY: msg is writable and this thread owns the queue. Only
                    // consume WM_HOTKEY messages, never dispatch window callbacks.
                    while unsafe {
                        PeekMessageW(&mut msg, null_mut(), WM_HOTKEY, WM_HOTKEY, PM_REMOVE)
                    } != 0
                    {
                        if current.enabled && current.registered && msg.wParam == ID as usize {
                            current.last_triggered_at = SystemTime::now()
                                .duration_since(UNIX_EPOCH)
                                .ok()
                                .map(|d| d.as_millis() as u64);
                            updates.send_replace(current.clone());
                            on_stop();
                        }
                    }
                    match rx.recv_timeout(Duration::from_millis(25)) {
                        Ok((enabled, done)) => {
                            current.register(enabled);
                            updates.send_replace(current.clone());
                            let _ = done.send(());
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                }
                current.register(false);
            });
        if let Err(e) = result {
            tx.send_modify(|s| s.reason = Some(format!("急停热键线程启动失败：{e}")));
        }
        Self { status, commands }
    }

    pub fn status(&self) -> Status {
        self.status.borrow().clone()
    }

    pub async fn set(&self, enabled: bool) -> Result<(), Error> {
        let (done, reply) = oneshot::channel();
        let failure = || Error::new("hotkey_thread", "急停热键线程未响应");
        self.commands.send((enabled, done)).map_err(|_| failure())?;
        tokio::time::timeout(Duration::from_secs(1), reply)
            .await
            .map_err(|_| failure())?
            .map_err(|_| failure())
    }
}

#[test]
fn explains_conflict() {
    assert!(reason(1409).contains("占用"));
    assert!(reason(5).contains('5'));
}
