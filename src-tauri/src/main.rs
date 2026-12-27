#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use anyhow::{anyhow, bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};
#[cfg(test)]
mod acceptance;
mod bundles;
mod gaps;
mod launcher;
mod network;
mod notices;
mod packages;
mod presets;
mod repack;
mod steam;
mod storage;
mod transfer;
mod unity;
mod update;
mod workbench;
use storage::*;

#[derive(Default)]
struct Job {
    stop: AtomicBool,
    progress: Mutex<(String, u32)>,
}
impl Job {
    fn set(&self, text: &str, pct: u32) {
        *self.progress.lock().unwrap_or_else(|p| p.into_inner()) = (text.to_owned(), pct)
    }
    fn check(&self) -> Result<()> {
        ensure!(!self.stop.load(Ordering::Relaxed), "已取消操作");
        Ok(())
    }
}
fn stamp() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
}
struct App {
    root: PathBuf,
    running: Mutex<Option<Arc<Job>>>,
}
fn snapshot(root: &Path, c: &Config) -> Result<Value> {
    let conn = db(root)?;
    let mut q = conn.prepare("SELECT at,name,msg,ok FROM jobs ORDER BY id DESC LIMIT 60")?;
    let history=q.query_map([],|r|Ok(json!({"at":r.get::<_,i64>(0)?,"name":r.get::<_,String>(1)?,"message":r.get::<_,String>(2)?,"ok":r.get::<_,bool>(3)?})))?.collect::<rusqlite::Result<Vec<_>>>()?;
    let usage=conn.query_row("SELECT COUNT(*), SUM(prompt), SUM(completion), SUM(estimate), COUNT(estimate), COUNT(prompt) FROM usage_log WHERE model=?1",[&c.model],|r|Ok(json!({"calls":r.get::<_,u64>(0)?,"input":r.get::<_,Option<u64>>(1)?,"output":r.get::<_,Option<u64>>(2)?,"cost":r.get::<_,Option<f64>>(3)?,"priced":r.get::<_,u64>(4)?,"reported":r.get::<_,u64>(5)?})))?;
    let mem: i64 = conn.query_row("SELECT count(*) FROM memory", [], |r| r.get(0))?;
    let installed = lang(c)
        .map(|p| {
            list(&p)
                .into_iter()
                .filter(|item| {
                    p.join(item).join("Font").is_dir()
                        || packages::files(&p.join(item))
                            .any(|f| f.path().extension().is_some_and(|e| e == "json"))
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let mut packages = list(&root.join("packages"));
    packages.reverse();
    let gaps = read(&root.join("translations/gaps.json")).ok();
    let has_key = key(root, c).is_ok_and(|s| !s.is_empty());
    let bundles = read(&root.join("logs/bundles.json")).ok();
    let net = read(&root.join("cache/network.json")).unwrap_or(json!([]));
    let current = read(&root.join("cache/localize/current.json")).unwrap_or(Value::Null);
    Ok(
        json!({"version":env!("CARGO_PKG_VERSION"),"pendingVersion":update::pending(root),"bundles":bundles,"gaps":gaps,"config":c,"root":root,"hasKey":has_key,"valid":lang(c).is_ok(),"installed":installed,"active":packages::active(c),"packages":packages,"mods":list(&root.join("mods")),"enabled":packages::enabled(root)?,"usage":usage,"memory":mem,"history":history,"network":net,"cache":current,"project":root.join("translations/current.json").exists(),"previous":root.join("translations/previous.json").exists(),"canApply":root.join("translations/output").exists(),"steam":steam_arg()?}),
    )
}
fn steam_arg() -> Result<String> {
    Ok(format!(
        "\"{}\" -launcher %command%",
        std::env::current_exe()?.display()
    ))
}
fn prepare(root: &Path, c: &Config, j: &Job) -> Result<()> {
    if c.notice {
        if let Err(e) = notices::sync(root, j, true) {
            let _ = write(&root.join("logs/notice.log"), e.to_string().as_bytes());
        }
        j.check()?;
    }
    if c.bundles {
        if let Err(err) = bundles::run(root, c, j, true) {
            j.check()?;
            let _ = write(
                &root.join("logs/launcher-bundles.log"),
                err.to_string().as_bytes(),
            );
        }
    }
    if c.preload {
        if let Err(e) = network::preload(root, c, j) {
            j.check()?;
            let _ = write(&root.join("logs/preload.log"), e.to_string().as_bytes());
        }
    }
    if c.auto_update {
        let r = match network::llc(root, j) {
            Ok(v) => v,
            Err(e) => {
                j.check()?;
                let _ = write(&root.join("logs/update.log"), e.to_string().as_bytes());
                return Ok(());
            }
        };
        let id = r["id"].as_str().context("缺少版本号")?;
        let last = packages::active(c);
        let previous = if name(&last).is_ok() {
            read(&root.join(format!("database/{last}.json"))).ok()
        } else {
            None
        };
        if previous.as_ref().is_none_or(|v| v["source"] != id) {
            packages::install(root, c, id, j)?;
        }
    }
    j.check()
}
fn choose(kind: &str, c: &Config, root: &Path) -> Result<PathBuf> {
    let d = rfd::FileDialog::new();
    let choice = match kind {
        "game" | "directory" => d.pick_folder(),
        "json" | "cache" | "notice" => {
            let mut d = d.add_filter("JSON", &["json"]);
            if kind == "notice" {
                if let Some(home) = std::env::var_os("USERPROFILE") {
                    d =
                        d.set_directory(PathBuf::from(home).join(
                            "AppData/LocalLow/ProjectMoon/LimbusCompany/notice/noticeDetails",
                        ))
                }
            } else if kind == "cache" {
                let ver = read(&root.join("cache/localize/current.json"))
                    .context("请先预下载三语原文")?;
                d = d.set_directory(
                    root.join("cache/localize")
                        .join(name(ver.as_str().context("版本号错误")?)?)
                        .join(name(&c.lang)?),
                )
            } else if let Ok(p) = lang(c) {
                d = d.set_directory(
                    p.parent()
                        .unwrap()
                        .join("Assets/Resources_moved/Localize")
                        .join(name(&c.lang)?),
                )
            }
            d.pick_file()
        }
        "unity" => d.pick_file(),
        _ => d
            .add_filter("汉化包 / 文本模组", &["zip", "7z"])
            .pick_file(),
    };
    choice.context("已取消选择")
}
fn run(root: &Path, action: &str, a: Value, j: &Job) -> Result<Value> {
    let c = config(root)?;
    let _guard = if matches!(
        action,
        "bundles"
            | "bundle_scan"
            | "install"
            | "clear_cache"
            | "preload"
            | "llc"
            | "change"
            | "remove"
            | "restore"
            | "notice_sync"
            | "notice_restore"
            | "steam"
            | "steam_restore"
    ) {
        Some(lock_game(root)?)
    } else {
        None
    };
    let id = a["id"].as_str().unwrap_or_default();
    let ok = |s: &str| Ok(json!({"message":s}));
    match action {
        "ready" => Ok(Value::Null),
        "snapshot" => snapshot(root, &c),
        "check_update" | "local_update" => update::fetch(root, &c, j, action == "local_update"),
        "apply_update" => update::schedule(root),
        "save" => {
            let v: Config = serde_json::from_value(a["config"].clone())?;
            ensure!(
                (0.0..1_000_000.0).contains(&v.input_rate)
                    && (0.0..1_000_000.0).contains(&v.output_rate),
                "请检查每百万 Token 的单价"
            );
            ensure!(
                matches!(v.lang.as_str(), "kr" | "en" | "jp"),
                "默认语言无效"
            );
            if let Some(secret) = a["secret"].as_str().filter(|s| !s.is_empty()) {
                write(
                    &root.join("database/key.bin"),
                    &crypt(
                        &serde_json::to_vec(&json!({"key":secret,"endpoint":v.endpoint}))?,
                        true,
                    )?,
                )?;
            }
            if a["clear"] == true && root.join("database/key.bin").exists() {
                fs::remove_file(root.join("database/key.bin"))?
            }
            save(&root.join("config.json"), &v)?;
            ok("设置已保存")
        }
        "choose" => Ok(json!({"path":choose("game",&c,root)?})),
        "clear_cache" => {
            let mut bytes = 0;
            for sub in [
                "cache/downloads",
                "cache/localize",
                "cache/extracted",
                "cache/bundles",
                "cache/partial",
            ] {
                let path = root.join(sub);
                plain(&path)?;
                if path.is_dir() {
                    for f in packages::files(&path) {
                        bytes += f.metadata()?.len();
                    }
                    let stage = root.join("temp").join(format!("expired-{}", stamp()));
                    fs::rename(path, &stage)?;
                    fs::remove_dir_all(stage)?;
                }
            }
            Ok(json!({"message":format!("已清理 {:.1} MiB",bytes as f64/1048576.)}))
        }
        "folder" => {
            let dir = match id {
                "output" => "translations/output",
                "notices" => "translations/notices",
                "extract" => "cache/extracted",
                "repacked" => "repacked",
                "packages" => "packages",
                "logs" => "logs",
                _ => "",
            };
            let p = root.join(dir);
            fs::create_dir_all(&p)?;
            Command::new("explorer.exe").arg(p).spawn()?;
            ok("已打开目录")
        }
        "demo" => Ok(workbench::present(&workbench::demo(root)?)),
        "previous" => {
            let path = root.join("translations/current.json");
            let prev = root.join("translations/previous.json");
            let p: workbench::Project =
                serde_json::from_slice(&fs::read(&prev).context("没有上一份草稿")?)?;
            if path.is_file() {
                write(&prev, &fs::read(&path)?)?
            }
            save(&path, &p)?;
            Ok(workbench::present(&p))
        }
        "project" => Ok(workbench::present(&workbench::load(root)?)),
        "open" => {
            let p = choose(
                if matches!(id, "cache" | "notice") {
                    id
                } else {
                    "json"
                },
                &c,
                root,
            )?;
            Ok(workbench::present(&workbench::from_path(root, &p, &c)?))
        }
        "translate" | "rules" => workbench::translate(
            root,
            &c,
            j,
            action == "translate",
            a["index"].as_u64().map(|i| i as usize),
        ),
        "review" => workbench::review(
            root,
            &c,
            a["index"].as_u64().context("无序号")? as usize,
            a["text"].as_str().context("无文本")?,
        ),
        "export" => workbench::export(root),
        "import" | "mod" => {
            let input = choose(
                if id == "directory" {
                    "directory"
                } else {
                    "archive"
                },
                &c,
                root,
            )?;
            packages::import(
                root,
                &input,
                if action == "mod" { "mods" } else { "packages" },
                None,
                j,
            )
        }
        "toggle" => {
            ensure!(root.join("mods").join(name(id)?).is_dir(), "模组不存在");
            let mut enabled = packages::enabled(root)?;
            if enabled.iter().any(|m| m == id) {
                enabled.retain(|m| m != id)
            } else {
                enabled.push(id.into())
            }
            save(&root.join("mods/enabled.json"), &enabled)?;
            ok("选择已更新，下次部署生效")
        }
        "install" => packages::install(root, &c, id, j),
        "change" | "remove" => packages::change(root, &c, id, action == "remove"),
        "restore" => packages::restore(root, &c),
        "steam" | "steam_restore" => steam::edit(root, action == "steam_restore"),
        "notice_sync" => notices::sync(root, j, false),
        "notice_restore" => notices::restore(root),
        "llc" => network::llc(root, j),
        "scan" => gaps::scan(root, &c, j),
        "batch" => gaps::batch(root, &c, &a, j),
        "bundles" | "bundle_scan" => bundles::run(root, &c, j, action == "bundles"),
        "preload" => network::preload(root, &c, j),
        "network" => network::check(root, j),
        "extract" | "repack" => {
            let p = if action == "extract" {
                choose("unity", &c, root)?
            } else {
                rfd::FileDialog::new()
                    .set_directory(root.join("cache/extracted"))
                    .pick_folder()
                    .context("已取消选择")?
            };
            std::panic::catch_unwind(||if action=="extract"{
       let out=repack::extract(root,&p,j)?;
       Ok(json!({"message":"已提取 TextAsset，请编辑副本后选择该文件夹重打包","directory":out}))
     }else{repack::build(root,&p,j)}).map_err(|_|anyhow!("Unity 文件无法安全解析"))?
        }
        "launch" => {
            lang(&c)?;
            launcher::spawn()
        }
        "crash_export" => launcher::manual(root),
        "diagnose" => {
            let mut facts = vec![
                format!("Neo {} · Windows x64", env!("CARGO_PKG_VERSION")),
                format!("游戏目录有效 {}", lang(&c).is_ok()),
                format!(
                    "已安装语言包 {}",
                    lang(&c).map(|p| list(&p).len()).unwrap_or(0)
                ),
                format!("已启用文本模组 {}", packages::enabled(root)?.len()),
            ];
            facts.push(format!(
                "数据目录可写 {}",
                tempfile::tempfile_in(root.join("temp")).is_ok()
            ));
            write(
                &root.join("logs/diagnostics.txt"),
                facts.join("\n").as_bytes(),
            )?;
            ok(&facts.join(" · "))
        }
        _ => bail!("未知操作"),
    }
}
#[tauri::command]
fn task(state: tauri::State<App>, cancel: bool) -> Value {
    let lock = state.running.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(j) = &*lock {
        if cancel {
            j.stop.store(true, Ordering::Relaxed)
        }
        let p = j.progress.lock().unwrap_or_else(|p| p.into_inner());
        json!({"stage":p.0,"percent":p.1,"cancel":j.stop.load(Ordering::Relaxed)})
    } else {
        Value::Null
    }
}
#[tauri::command]
async fn execute(
    app: tauri::AppHandle,
    state: tauri::State<'_, App>,
    action: String,
    args: Value,
) -> std::result::Result<Value, String> {
    let j = Arc::new(Job::default());
    let root = state.root.clone();
    {
        let mut running = state.running.lock().unwrap_or_else(|p| p.into_inner());
        if running.is_some() {
            return Err("另一个任务正在运行".into());
        }
        *running = Some(j.clone());
    }
    let test_ready = action == "ready"
        && std::env::args_os()
            .nth(1)
            .is_some_and(|s| s == "--ui-smoke");
    if test_ready {
        save(&root.join("logs/ui-ready.json"), &json!({"ready":true}))
            .map_err(|e| e.to_string())?;
        app.exit(0);
    }
    let applying = action == "apply_update";
    let result = tauri::async_runtime::spawn_blocking(move || {
        let result = run(&root, &action, args, &j).map_err(|e| format!("{e:#}"));
        if !matches!(
            action.as_str(),
            "snapshot" | "ready" | "save" | "folder" | "choose" | "project" | "review"
        ) {
            let msg = match &result {
                Ok(v) => v["message"].as_str().unwrap_or("完成"),
                Err(s) => s,
            };
            if let Ok(conn) = db(&root) {
                let _ = conn.execute(
                    "INSERT INTO jobs(name,msg,ok) VALUES(?1,?2,?3)",
                    rusqlite::params![action, msg, result.is_ok()],
                );
            }
        }
        result
    })
    .await
    .map_err(|e| format!("任务异常 {e}"));
    *state.running.lock().unwrap_or_else(|p| p.into_inner()) = None;
    if applying && matches!(&result, Ok(Ok(_))) {
        app.exit(0)
    }
    result?
}
fn lock_game(root: &Path) -> Result<fs::File> {
    let f = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(root.join("database/game.lock"))?;
    f.try_lock().context("其他窗口正在准备游戏")?;
    Ok(f)
}
fn start() -> Result<()> {
    let root = user_root()?;
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.first().is_some_and(|s| s == "--apply-signed-release") {
        return update::apply(&root);
    }
    if args.first().is_some_and(|s| s == "--launcher-fixture") {
        return Ok(());
    }
    if args.first().is_some_and(|s| s == "--launcher-smoke") {
        return launcher::window(root, vec![], true);
    }
    if args.first().is_some_and(|s| s == "-launcher") {
        if config(&root)?.progress_window {
            return launcher::window(root, args[1..].to_vec(), false);
        }
        launcher::run(&root, &args[1..], &Job::default(), false)?;
        return Ok(());
    }
    if args.first().is_some_and(|s| s == "--self-test") {
        let s = snapshot(&root, &config(&root)?)?;
        save(
            &root.join("logs/self-test.json"),
            &json!({"ok":true,"valid":s["valid"],"version":env!("CARGO_PKG_VERSION")}),
        )?;
        return Ok(());
    }
    let _instance = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join("database/gui.lock"))?;
    _instance.try_lock().context("LCTA Neo 主窗口已在运行")?;
    let data = root.join("cache/webview");
    let smoke = args.first().is_some_and(|s| s == "--ui-smoke");
    tauri::Builder::default()
        .manage(App {
            root,
            running: Mutex::new(None),
        })
        .setup(move |app| {
            tauri::WebviewWindowBuilder::new(
                app,
                "main",
                tauri::WebviewUrl::App("index.html".into()),
            )
            .visible(!smoke)
            .data_directory(data)
            .title("LCTA Neo")
            .inner_size(1160., 770.)
            .min_inner_size(880., 610.)
            .center()
            .build()?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![execute, task])
        .run(tauri::generate_context!())?;
    Ok(())
}
fn main() {
    if let Err(e) = start() {
        if std::env::args_os()
            .nth(1)
            .is_some_and(|s| s == "--launcher-smoke" || s == "--ui-smoke" || s == "--self-test")
        {
            if let Ok(r) = user_root() {
                let _ = write(&r.join("logs/test-error.txt"), format!("{e:#}").as_bytes());
            }
            std::process::exit(1);
        }
        rfd::MessageDialog::new()
            .set_title("LCTA Neo")
            .set_description(format!("{e:#}"))
            .set_level(rfd::MessageLevel::Error)
            .show();
    }
}
