use super::*;
use std::{
    ffi::OsString,
    io::{Read, Write},
    time::Instant,
};
use tauri::Manager;
use zip::{write::SimpleFileOptions, ZipWriter};

pub struct Session(pub Mutex<Option<Vec<OsString>>>, pub bool);
pub fn diagnostics(root: &Path, local: &Path, code: Option<i32>) -> Result<PathBuf> {
    let to = root.join("logs").join(format!("game-{}.zip", stamp()));
    let mut output = ZipWriter::new(tempfile::NamedTempFile::new_in(root.join("temp"))?);
    let opt = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    output.start_file("session.json", opt)?;
    output.write_all(&serde_json::to_vec_pretty(
        &json!({"version":env!("CARGO_PKG_VERSION"),"exit":code,"time":stamp() as u64}),
    )?)?;
    for (folder, dir, items) in [
        (
            "Game",
            local.to_owned(),
            &["Player.log", "Player-prev.log"][..],
        ),
        (
            "Neo",
            root.join("logs"),
            &[
                "session.json",
                "preload.log",
                "notice.log",
                "update.log",
                "launcher-bundles.log",
                "diagnostics.txt",
            ][..],
        ),
    ] {
        for item in items {
            let path = dir.join(item);
            if plain(&path).is_err() {
                continue;
            }
            if let Ok(src) = fs::File::open(&path) {
                output.start_file(format!("{folder}/{item}"), opt)?;
                std::io::copy(&mut src.take(16 << 20), &mut output)?;
            }
        }
    }
    output.finish()?.persist(&to)?;
    Ok(to)
}
fn log_folder() -> Result<PathBuf> {
    Ok(
        PathBuf::from(std::env::var_os("USERPROFILE").context("用户目录缺失")?)
            .join("AppData/LocalLow/ProjectMoon/LimbusCompany"),
    )
}
pub fn manual(root: &Path) -> Result<Value> {
    let path = diagnostics(root, &log_folder()?, None)?;
    Ok(json!({"message":format!("已导出 {}，仅保存在本机",path.display())}))
}
pub fn spawn() -> Result<Value> {
    let pid = Command::new(std::env::current_exe()?)
        .arg("-launcher")
        .spawn()?
        .id();
    Ok(json!({"message":format!("已打开启动器 · PID {pid}")}))
}
pub fn run(root: &Path, args: &[OsString], j: &Job, smoke: bool) -> Result<Value> {
    let _guard = lock_game(root)?;
    j.set("检查运行环境", 5);
    let c = config(root)?;
    let started = Instant::now();
    let mut game = if smoke {
        let mut cmd = Command::new(std::env::current_exe()?);
        cmd.arg("--launcher-fixture");
        cmd
    } else {
        lang(&c)?;
        let exe = Path::new(&c.game).join("LimbusCompany.exe");
        if let Some(first) = args.first() {
            ensure!(
                Path::new(first).canonicalize()? == exe.canonicalize()?,
                "Steam 传入的游戏路径不一致"
            )
        }
        packages::available()?;
        j.set("准备启动任务", 12);
        prepare(root, &c, j)?;
        let mut cmd = Command::new(exe);
        cmd.args(args.iter().skip(1))
            .current_dir(&c.game)
            .env("SteamAppId", "1973530");
        cmd
    };
    j.check()?;
    j.set("正在启动游戏", 96);
    let mut child = game.spawn()?;
    let pid = child.id();
    j.set(&format!("游戏运行中 · PID {pid}"), 100);
    let session = root.join("logs/session.json");
    let _ = save(
        &session,
        &json!({"pid":pid,"started":stamp() as u64,"preparationMs":started.elapsed().as_millis() as u64}),
    );
    let result = child.wait()?;
    let info = json!({"pid":pid,"exit":result.code(),"success":result.success(),"elapsedMs":started.elapsed().as_millis() as u64});
    save(&session, &info)?;
    if !result.success() {
        let dest = if c.crash_logs {
            Some(diagnostics(root, &log_folder()?, result.code())?)
        } else {
            None
        };
        bail!(
            "游戏异常退出，退出码 {:?}。{}",
            result.code(),
            dest.map(|d| format!("日志已保存到 {}", d.display()))
                .unwrap_or_default()
        )
    }
    Ok(json!({"message":format!("游戏已退出 · 用时 {} 秒",started.elapsed().as_secs())}))
}
#[tauri::command]
pub async fn launch_session(
    app: tauri::AppHandle,
    state: tauri::State<'_, App>,
    session: tauri::State<'_, Session>,
) -> std::result::Result<Value, String> {
    let args = session.0.lock().unwrap().take().ok_or("启动任务已执行")?;
    let smoke = session.1;
    let j = Arc::new(Job::default());
    *state.running.lock().unwrap() = Some(j.clone());
    let root = state.root.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let r = run(&root, &args, &j, smoke).map_err(|e| format!("{e:#}"));
        if let Ok(conn) = db(&root) {
            let _ = conn.execute(
                "INSERT INTO jobs(name,msg,ok) VALUES('launch',?1,?2)",
                rusqlite::params![
                    r.as_ref()
                        .map(|v| v["message"].as_str().unwrap_or("完成"))
                        .unwrap_or_else(|e| e),
                    r.is_ok()
                ],
            );
        }
        r
    })
    .await
    .map_err(|e| e.to_string())?;
    *state.running.lock().unwrap() = None;
    if smoke || result.is_ok() {
        app.exit(if result.is_ok() { 0 } else { 1 })
    } else if let Some(w) = app.get_webview_window("launcher") {
        let _ = w.show();
        let _ = w.set_focus();
    }
    result
}
#[tauri::command]
fn launcher_close(
    window: tauri::WebviewWindow,
    state: tauri::State<App>,
) -> std::result::Result<(), String> {
    let lock = state.running.lock().unwrap();
    if let Some(j) = lock.as_ref() {
        if j.progress.lock().unwrap().1 < 100 {
            j.stop.store(true, Ordering::Relaxed)
        } else {
            window.hide().map_err(|e| e.to_string())?
        }
    } else {
        window.app_handle().exit(0)
    }
    Ok(())
}
pub fn window(root: PathBuf, args: Vec<OsString>, smoke: bool) -> Result<()> {
    let data = root.join("cache/launcher-webview");
    let (background, theme) = window_theme(&root);
    tauri::Builder::default()
        .manage(App {
            revisions: Default::default(),
            dropped: Mutex::new(None),
            root,
            running: Mutex::new(None),
        })
        .manage(Session(Mutex::new(Some(args)), smoke))
        .setup(move |app| {
            let window = tauri::WebviewWindowBuilder::new(
                app,
                "launcher",
                tauri::WebviewUrl::App("index.html".into()),
            )
            .decorations(false)
            .shadow(true)
            .background_color(background)
            .initialization_script(theme)
            .data_directory(data)
            .title("LCTA Neo · 启动器")
            .inner_size(545., 365.)
            .resizable(false)
            .center()
            .visible(!smoke)
            .build()?;
            let handle = app.handle().clone();
            window.on_window_event(move |event| {
                if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                    let state = handle.state::<App>();
                    let guard = state.running.lock().unwrap();
                    if let Some(j) = guard.as_ref() {
                        api.prevent_close();
                        if j.progress.lock().unwrap().1 == 100 {
                            if let Some(w) = handle.get_webview_window("launcher") {
                                let _ = w.hide();
                            }
                        } else {
                            j.stop.store(true, Ordering::Relaxed)
                        }
                    }
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            launch_session,
            launcher_close,
            task
        ])
        .run(tauri::generate_context!())?;
    Ok(())
}
#[test]
fn bounded_archive() -> Result<()> {
    let root = tempfile::tempdir()?;
    for d in ["temp", "logs", "game"] {
        fs::create_dir_all(root.path().join(d))?
    }
    let game = root.path().join("game");
    fs::write(game.join("Player.log"), "test")?;
    fs::write(game.join("save.json"), "private")?;
    let file = diagnostics(root.path(), &game, Some(12))?;
    let mut zip = zip::ZipArchive::new(fs::File::open(file)?)?;
    assert_eq!(zip.len(), 2);
    assert!(zip.by_name("Game/Player.log").is_ok());
    Ok(())
}
