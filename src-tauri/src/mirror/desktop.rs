use super::*;
use std::sync::{
    atomic::{AtomicBool, Ordering::*},
    mpsc, Arc,
};
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    Manager,
};

type Response = Result<Value, String>;
type Message = (Request, tokio::sync::oneshot::Sender<Response>);
#[derive(Default)]
struct Flags {
    close: AtomicBool,
    minimize: AtomicBool,
    exit: AtomicBool,
}
struct Bridge {
    send: mpsc::Sender<Message>,
    flags: Arc<Flags>,
}
fn show(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}
fn tray(app: &tauri::AppHandle) -> Result<()> {
    if app.tray_by_id("mirror").is_some() {
        return Ok(());
    }
    let open = MenuItem::with_id(app, "mirror-open", "显示 LCTA Neo", true, None::<&str>)?;
    let exit = MenuItem::with_id(
        app,
        "mirror-exit",
        "退出工具箱并停止托管",
        true,
        None::<&str>,
    )?;
    let menu = Menu::with_items(app, &[&open, &exit])?;
    TrayIconBuilder::with_id("mirror")
        .icon(app.default_window_icon().context("未找到托盘图标")?.clone())
        .menu(&menu)
        .tooltip("LCTA Neo · 镜之种")
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "mirror-open" => show(app),
            "mirror-exit" => {
                app.state::<Bridge>().flags.exit.store(true, Release);
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.close();
                }
            }
            _ => {}
        })
        .on_tray_icon_event(|icon, event| {
            if matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
            ) {
                show(icon.app_handle())
            }
        })
        .build(app)?;
    Ok(())
}
fn run(receiver: mpsc::Receiver<Message>, flags: Arc<Flags>, app: tauri::AppHandle) {
    let mut session: Option<Client> = None;
    let mut tick = Instant::now();
    loop {
        if tick.elapsed() >= Duration::from_secs(5) {
            if let Some(c) = session.as_mut() {
                if let Err(err) = c.tick() {
                    c.note = err.to_string();
                }
                flags.close.store(c.signed() && c.hosting(), Release);
            }
            tick = Instant::now();
        }
        let (request, reply) =
            match receiver.recv_timeout(Duration::from_secs(5).saturating_sub(tick.elapsed())) {
                Ok(msg) => msg,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(_) => break,
            };
        let result = (|| -> Result<Value> {
            if matches!(request, Request::Disconnect) {
                session = None;
                flags.close.store(false, Release);
                flags.minimize.store(false, Release);
                if let Some(icon) = app.tray_by_id("mirror") {
                    icon.set_visible(false)?;
                }
                return Ok(Value::Null);
            }
            if session.is_none() {
                ensure!(matches!(request, Request::Init), "请重新连接镜之种");
                session = Some(Client::new(store::Store::acquire()?)?);
            }
            let c = session.as_mut().unwrap();
            if !matches!(request, Request::State) {
                c.error.clear();
                if let Err(err) = c.act(request) {
                    c.error = err.to_string();
                }
                let close = c.signed() && c.hosting();
                let minimize = c.prefs["minimize_to_tray"] == true;
                let active = close || minimize;
                if active {
                    tray(&app)?;
                }
                if let Some(icon) = app.tray_by_id("mirror") {
                    icon.set_visible(active)?;
                }
                flags.close.store(close, Release);
                flags.minimize.store(minimize, Release);
                if !active
                    && app
                        .get_webview_window("main")
                        .is_some_and(|w| !w.is_visible().unwrap_or(true))
                {
                    show(&app);
                }
            }
            Ok(c.state())
        })();
        let _ = reply.send(result.map_err(|e| e.to_string()));
    }
}

pub fn setup(app: &tauri::App, background: bool) -> Result<()> {
    let (send, rx) = mpsc::channel();
    let flags = Arc::new(Flags::default());
    app.manage(Bridge {
        send: send.clone(),
        flags: flags.clone(),
    });
    let handle = app.handle().clone();
    if std::env::args_os()
        .nth(1)
        .is_some_and(|s| s == "--ui-smoke")
    {
        // Exercise the real platform tray without touching any credentials.
        tray(&handle)?;
        handle
            .tray_by_id("mirror")
            .context("系统托盘不可用")?
            .set_visible(false)?;
    }
    std::thread::Builder::new()
        .name("mirror".into())
        .spawn(move || run(rx, flags, handle))?;
    if background {
        let (reply, received) = tokio::sync::oneshot::channel();
        let handle = app.handle().clone();
        send.send((Request::Init, reply))
            .map_err(|_| anyhow!("无法启动镜之种"))?;
        tauri::async_runtime::spawn(async move {
            if !matches!(received.await, Ok(Ok(_)))
                || !handle.state::<Bridge>().flags.close.load(Acquire)
            {
                show(&handle);
            }
        });
    }
    Ok(())
}

#[tauri::command]
pub async fn mirror(window: tauri::WebviewWindow, request: Request) -> Response {
    if window.label() != "main" {
        return Err("仅主窗口可操作镜之种".into());
    }
    if matches!(request, Request::Workbench) {
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        let url: Vec<u16> = "https://som.lcta.top/\0".encode_utf16().collect();
        let code = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                std::ptr::null(),
                url.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                1,
            )
        };
        return if code as isize > 32 {
            Ok(Value::Null)
        } else {
            Err("无法打开系统浏览器".into())
        };
    }
    let (reply, received) = tokio::sync::oneshot::channel();
    window
        .state::<Bridge>()
        .send
        .send((request, reply))
        .map_err(|_| "镜之种线程已退出")?;
    received.await.map_err(|_| "镜之种操作中断")?
}
#[tauri::command]
pub fn mirror_hide(window: tauri::WebviewWindow) -> bool {
    let bridge = window.state::<Bridge>();
    !bridge.flags.exit.swap(false, AcqRel)
        && bridge.flags.close.load(Acquire)
        && window.app_handle().tray_by_id("mirror").is_some()
        && window.hide().is_ok()
}
pub fn minimized(w: &tauri::Window) {
    if w.try_state::<Bridge>()
        .is_some_and(|b| b.flags.minimize.load(Acquire))
        && w.is_minimized().unwrap_or(false)
    {
        let _ = w.hide();
    }
}
