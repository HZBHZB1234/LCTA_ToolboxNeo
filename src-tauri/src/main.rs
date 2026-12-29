#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use anyhow::{anyhow, bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::{atomic::Ordering, Arc, Mutex},
};
#[cfg(test)]
mod acceptance;
mod bundles;
mod enhancements;
mod fonts;
mod gaps;
#[cfg(test)]
mod historical;
mod launcher;
mod migration;
mod network;
mod notices;
mod ourplay;
mod packages;
mod presets;
mod providers;
mod repack;
mod settings;
mod steam;
mod storage;
#[cfg(windows)]
mod titlebar;
mod transfer;
mod unity;
mod update;
use neo_engine::{stamp, workbench, Job};
use storage::*;

struct App {
    revisions: Arc<Mutex<workbench::ReviewCache>>,
    root: PathBuf,
    running: Mutex<Option<Arc<Job>>>,
    dropped: Mutex<Option<(String, PathBuf)>>,
}
fn snapshot(root: &Path, include_fonts: bool) -> Result<Value> {
    let (config, service) = providers::snapshot(root, saved_config(root)?)?;
    let c = &config;
    let conn = db(root)?;
    let mut q = conn.prepare("SELECT at,name,msg,ok FROM jobs ORDER BY id DESC LIMIT 60")?;
    let history=q.query_map([],|r|Ok(json!({"at":r.get::<_,i64>(0)?,"name":r.get::<_,String>(1)?,"message":r.get::<_,String>(2)?,"ok":r.get::<_,bool>(3)?})))?.collect::<rusqlite::Result<Vec<_>>>()?;
    let (usage, by_account) = providers::usage(&conn, c)?;
    let mem: i64 = conn.query_row("SELECT count(*) FROM memory", [], |r| r.get(0))?;
    let language = lang(c).ok();
    let active = language
        .as_ref()
        .and_then(|p| read(&p.join("config.json")).ok())
        .and_then(|v| v["lang"].as_str().map(str::to_owned))
        .unwrap_or_default();
    let installed = language
        .as_ref()
        .map(|p| {
            list(p)
                .into_iter()
                .filter(|item| {
                    p.join(item).join("Font").is_dir()
                        || packages::files(&p.join(item))
                            .any(|f| f.path().extension().is_some_and(|e| e == "json"))
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let languages = installed
        .iter()
        .map(|id| packages::describe(root, c, id))
        .collect::<Vec<_>>();
    let gaps = gaps::current_report(root, c);
    let bundles = read(&root.join("logs/bundles.json")).ok();
    let net = read(&root.join("cache/network.json")).unwrap_or(json!([]));
    let current = read(&root.join("cache/localize/current.json")).unwrap_or(Value::Null);
    let draft_valid = gaps::check_draft(root, c).is_ok();
    let mut data = json!({
        "version": env!("CARGO_PKG_VERSION"),
        "stylePending":settings::pending(root,c),
        "steamState":steam::status(root), "generated":gaps::generated(root,c).ok(),
        "config": c, "root": root, "valid": language.is_some(),
        "installed": installed, "active": active, "languages": languages,
        "font": fonts::selected(root), "moved": root.join("database/cache-location.json").exists(),
        "location": migration::cache(root).ok(),
        "canUndo": read(&root.join("database/setup.json")).is_ok_and(|v| v["installed"] == active),
        "memory": mem, "network": net, "cache": current,
        "resumable": gaps::resumable(root,c),
        "project": draft_valid && root.join("translations/current.json").exists(),
        "previous": draft_valid && root.join("translations/previous.json").exists(),
        "canApply": gaps::can_apply(root,c),
        "steam": steam_arg()?
    });
    // Move the existing JSON trees instead of serializing entire catalogs twice.
    data["services"] = service;
    data["history"] = Value::Array(history);
    data["usage"] = usage;
    data["byAccount"] = Value::Array(by_account);
    data["gaps"] = gaps.unwrap_or(Value::Null);
    data["bundles"] = bundles.unwrap_or(Value::Null);
    data["coverage"] = read(&root.join("logs/ourplay.json"))
        .ok()
        .map(|mut v| {
            v["files"] = Value::Null;
            v
        })
        .unwrap_or(Value::Null);
    if include_fonts {
        data["fonts"] = json!(fonts::system());
    }
    Ok(data)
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
    let live = packages::active(c);
    let origin = packages::record(root, c, &live);
    let follows = origin
        .as_ref()
        .and_then(|r| r["channel"].as_str())
        .is_some_and(|k| k == c.source);
    if c.auto_update && c.source != "local" && (live.is_empty() || follows) {
        if let Err(e) = (|| -> Result<()> {
            let r = network::fetch(root, c, j)?;
            let id = r["id"].as_str().context("缺少版本号")?;
            let last = packages::active(c);
            if name(&last).is_err()
                || read(&root.join(format!("database/{last}.json")))
                    .map_or(true, |v| v["source"] != id)
            {
                network::ensure_font(root, c, id, j)?;
                packages::install(root, c, id, j)?;
            }
            Ok(())
        })() {
            j.check()?;
            write(&root.join("logs/update.log"), e.to_string().as_bytes())?;
        }
    }
    if settings::pending(root, c) {
        settings::apply(root, c, j)?;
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
        "mobile" => d.add_filter("OurPlay 手机端 ZIP", &["zip"]).pick_file(),
        "unity" => d.pick_file(),
        _ => d.add_filter("汉化包", &["zip", "7z"]).pick_file(),
    };
    choice.context("已取消选择")
}
fn complete_import(root: &Path, c: &Config, r: Value, j: &Job) -> Result<Value> {
    let mut next = c.clone();
    next.source = "local".into();
    next.auto_update = false;
    next.configured = true;
    let ok = packages::install(root, &next, r["id"].as_str().context("缺少导入编号")?, j)?;
    save(&root.join("config.json"), &next)?;
    Ok(ok)
}
fn select_installed(root: &Path, mut c: Config, r: Value) -> Result<Value> {
    let active = packages::active(&c);
    let record = packages::record(root, &c, &active);
    c.source = record
        .as_ref()
        .and_then(|r| r["channel"].as_str())
        .unwrap_or("local")
        .to_owned();
    c.auto_update = false;
    save(&root.join("config.json"), &c)?;
    Ok(r)
}
fn run(
    root: &Path,
    action: &str,
    a: Value,
    j: &Job,
    dropped: Option<PathBuf>,
    revisions: &Mutex<workbench::ReviewCache>,
) -> Result<Value> {
    if matches!(
        action,
        "demo" | "previous" | "open" | "drop" | "batch" | "translate" | "rules"
    ) {
        revisions.lock().unwrap_or_else(|p| p.into_inner()).clear();
    }
    if action == "snapshot" {
        return snapshot(root, a["fonts"] != false);
    }
    let c = config(root)?;
    let _guard = if matches!(
        action,
        "bundles"
            | "bundle_scan"
            | "install"
            | "clear_cache"
            | "prepare_now"
            | "preload"
            | "fetch"
            | "mobile"
            | "font"
            | "setup"
            | "undo_setup"
            | "generate"
            | "batch"
            | "scan"
            | "migrate"
            | "return_cache"
            | "drop"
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
    if matches!(action, "review" | "rules" | "translate") {
        gaps::check_draft(root, &c)?;
    }
    let id = a["id"].as_str().unwrap_or_default();
    let ok = |s: &str| Ok(json!({"message":s}));
    match action {
        "drop" => {
            let path = dropped.context("拖入的文件已失效，请重新拖入")?;
            match kind(&path) {
                "游戏目录" => {
                    let mut v = c;
                    v.game = path.display().to_string();
                    lang(&v)?;
                    save(&root.join("config.json"), &v)?;
                    ok("已保存游戏目录")
                }
                "替换当前和后续汉化的字体" => fonts::choose(root, &c, "", Some(&path)),
                "打开翻译原文" => {
                    let draft = workbench::from_path(root, &path, &c)?;
                    gaps::remember_draft(root, &c)?;
                    Ok(workbench::present(&draft))
                }
                "导入汉化" => complete_import(
                    root,
                    &c,
                    packages::import(root, &path, "packages", None, j)?,
                    j,
                ),
                "转换手机端汉化" => complete_import(
                    root,
                    &c,
                    ourplay::convert(root, &c, &path, "OurPlay-local", j)?,
                    j,
                ),
                _ => bail!("不支持的文件类型"),
            }
        }
        "provider" => providers::execute(root, &c, &a),
        "skip_update" => update::skip(root, id),
        "apply_update" => update::schedule(root, id),
        "save" => settings::patch(root, &c, &a["config"]),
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
                "packages" => "packages",
                "generated" => {
                    let folder = gaps::generated(root, &c)?;
                    let dir = root.join("translations/bases").join(folder);
                    Command::new("explorer.exe").arg(dir).spawn()?;
                    return ok("已打开完整汉化包目录");
                }
                "notices" => "translations/notices",
                "extract" => "cache/extracted",
                "repacked" => "repacked",
                "logs" => "logs",
                _ => "",
            };
            let p = root.join(dir);
            fs::create_dir_all(&p)?;
            Command::new("explorer.exe").arg(p).spawn()?;
            ok("已打开目录")
        }
        "demo" => {
            let sample = workbench::demo(root)?;
            gaps::remember_draft(root, &c)?;
            Ok(workbench::present(&sample))
        }
        "previous" => {
            gaps::check_draft(root, &c)?;
            let path = root.join("translations/current.json");
            let prev = root.join("translations/previous.json");
            let p: workbench::Project =
                serde_json::from_slice(&fs::read(&prev).context("没有上一份草稿")?)?;
            gaps::swap_draft(root, &c)?;
            if path.is_file() {
                write(&prev, &fs::read(&path)?)?
            }
            save(&path, &p)?;
            Ok(workbench::present(&p))
        }
        "project" => {
            gaps::check_draft(root, &c)?;
            Ok(workbench::present(&workbench::load(root)?))
        }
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
            let draft = workbench::from_path(root, &p, &c)?;
            gaps::remember_draft(root, &c)?;
            Ok(workbench::present(&draft))
        }
        "translate" | "rules" => workbench::translate(
            root,
            &c,
            j,
            action == "translate",
            a["index"].as_u64().map(|i| i as usize),
        ),
        "review" if a.get("edits").is_some() => {
            let mut a = a;
            let edits = serde_json::from_value(a["edits"].take())?;
            revisions.lock().unwrap_or_else(|p| p.into_inner()).save(
                root,
                &c,
                a["file"].as_str().context("没有文件名")?,
                edits,
            )
        }
        "review" => workbench::review(
            root,
            &c,
            a["index"].as_u64().context("无序号")? as usize,
            a["text"].as_str().context("无文本")?,
        ),
        "export" => {
            gaps::check_draft(root, &c)?;
            let v = workbench::export(root)?;
            if !workbench::load(root)?.file.starts_with("noticeDetail_") {
                gaps::bind_export(root, &c)?;
            }
            Ok(v)
        }
        "import" => {
            let input = choose(
                if id == "directory" {
                    "directory"
                } else {
                    "archive"
                },
                &c,
                root,
            )?;
            complete_import(
                root,
                &c,
                packages::import(root, &input, "packages", None, j)?,
                j,
            )
        }
        "font" => fonts::choose(root, &c, id, None),
        "mobile" => complete_import(
            root,
            &c,
            ourplay::convert(root, &c, &choose("mobile", &c, root)?, "OurPlay-local", j)?,
            j,
        ),
        "fetch" | "setup" => {
            packages::available()?;
            lang(&c)?;
            let mut chosen = c.clone();
            if let Some(src) = a["source"].as_str() {
                chosen.source = src.to_owned();
            }
            chosen.configured = true;
            if action == "setup" {
                chosen.source = "au".into();
                chosen.configured = true;
            }
            let result = network::fetch(root, &chosen, j)?;
            let pack = result["id"].as_str().context("缺少版本号")?;
            network::ensure_font(root, &chosen, pack, j)?;
            if action == "fetch" {
                let installed = packages::install(root, &chosen, pack, j)?;
                save(&root.join("config.json"), &chosen)?;
                return Ok(installed);
            }
            save(
                &root.join("database/setup.json"),
                &json!({"previous":c,"game":chosen.game}),
            )?;
            let v = packages::install(root, &chosen, pack, j)?;
            let mut record = read(&root.join("database/setup.json"))?;
            record["installed"] = json!(packages::active(&chosen));
            save(&root.join("database/setup.json"), &record)?;
            save(&root.join("config.json"), &chosen)?;
            Ok(v)
        }
        "undo_setup" => {
            let p = root.join("database/setup.json");
            let v = read(&p)?;
            ensure!(
                v["game"] == c.game && v["installed"] == packages::active(&c),
                "当前配置已经改变，请在汉化管理中恢复"
            );
            packages::restore(root, &c)?;
            let mut c = c;
            c.source = v["previous"]["source"].as_str().unwrap_or("au").into();
            c.configured = false;
            save(&root.join("config.json"), &c)?;
            fs::remove_file(p)?;
            ok("已撤销推荐配置")
        }
        "enhance" => {
            if !settings::pending(root, &c) {
                return Ok(json!({}));
            }
            let Ok(_guard) = lock_game(root) else {
                return Ok(json!({"deferred":true}));
            };
            if packages::game_running()? {
                return Ok(json!({"deferred":true}));
            }
            settings::apply(root, &c, j)
        }
        "migrate" | "return_cache" => migration::run(root, action == "return_cache", j),
        "generate" => gaps::generate(root, &c, j),
        "install" => {
            ensure!(id == "@generated", "请在翻译工作台先生成完整汉化包");
            let r = packages::install(root, &c, id, j)?;
            select_installed(root, c, r)
        }
        "change" => {
            let r = packages::change(root, &c, id, false)?;
            select_installed(root, c, r)
        }
        "remove" => packages::change(root, &c, id, true),
        "restore" => {
            let r = packages::restore(root, &c)?;
            select_installed(root, c, r)
        }
        "steam" | "steam_restore" => steam::edit(root, action == "steam_restore"),
        "notice_sync" => notices::sync(root, j, false),
        "notice_restore" => notices::restore(root),

        "scan" => gaps::scan(root, &c, j),
        "batch" => gaps::batch(root, &c, &a, j),
        "bundles" | "bundle_scan" => bundles::run(root, &c, j, action == "bundles"),
        "prepare_now" => {
            let game = bundles::run(root, &c, j, true);
            j.check()?;
            let originals = network::preload(root, &c, j);
            j.check()?;
            let msg = |r: Result<Value>| match r {
                Ok(v) => v["message"].as_str().unwrap_or("已完成").to_string(),
                Err(e) => format!("未完成 · {e}"),
            };
            let (a, b) = (game.is_ok(), originals.is_ok());
            let line = format!("游戏资源 · {}　原文 · {}", msg(game), msg(originals));
            ensure!(a && b, "{line}");
            ok(&line)
        }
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
                format!("汉化来源 {}", c.source),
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
fn kind(path: &Path) -> &'static str {
    if path.is_dir() {
        return if path.join("LimbusCompany.exe").is_file() {
            "游戏目录"
        } else {
            "导入汉化"
        };
    }
    match path
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase()
        .as_str()
    {
        "ttf" | "otf" => "替换当前和后续汉化的字体",
        "json" => "打开翻译原文",
        "zip"
            if path
                .file_name()
                .unwrap()
                .to_string_lossy()
                .to_lowercase()
                .contains("transfile") =>
        {
            "转换手机端汉化"
        }
        "7z" | "zip" => "导入汉化",
        _ => "不支持的格式",
    }
}
#[tauri::command]
fn dropped(state: tauri::State<App>) -> Value {
    let drop = state.dropped.lock().unwrap();
    if let Some((token, path)) = &*drop {
        json!({"token":token,"kind":kind(path),"path":path})
    } else {
        Value::Null
    }
}
#[tauri::command]
fn task(state: tauri::State<App>, cancel: bool) -> Value {
    let lock = state.running.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(j) = &*lock {
        if cancel {
            j.stop.store(true, Ordering::Relaxed);
            j.wake.notify_one()
        }
        let traffic = j.routing();
        let (stage, percent) = j.progress.lock().unwrap_or_else(|p| p.into_inner()).clone();
        let stage = if let Some(reason) = traffic["last"]["reason"].as_str() {
            format!("已回退 · {reason} · {stage}")
        } else {
            stage
        };
        let stats = j.stats.lock().unwrap_or_else(|p| p.into_inner()).clone();
        json!({"stats":stats,"stage":stage,"percent":percent,"traffic":traffic,"cancel":j.stop.load(Ordering::Relaxed)})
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
    // The release check has its own staging area and never occupies the foreground job slot.
    if action == "ready" {
        if std::env::args_os()
            .nth(1)
            .is_some_and(|s| s == "--ui-smoke")
        {
            save(&root.join("logs/ui-ready.json"), &json!({"ready":true}))
                .map_err(|e| e.to_string())?;
            app.exit(0);
            return Ok(Value::Null);
        }
        return tauri::async_runtime::spawn_blocking(
            move || json!({"updateVersion": update::check(&root)}),
        )
        .await
        .map_err(|e| e.to_string());
    }
    {
        let mut running = state.running.lock().unwrap_or_else(|p| p.into_inner());
        if running.is_some() {
            return Err("另一个任务正在运行".into());
        }
        *running = Some(j.clone());
    }
    let path = if action == "drop" {
        let mut pending = state.dropped.lock().unwrap();
        if pending
            .as_ref()
            .is_some_and(|(token, _)| args["token"] == *token)
        {
            pending.take().map(|v| v.1)
        } else {
            None
        }
    } else {
        None
    };
    let applying = action == "apply_update";
    let revisions = state.revisions.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let mut result =
            run(&root, &action, args, &j, path, &revisions).map_err(|e| format!("{e:#}"));
        if matches!(action.as_str(), "translate" | "batch" | "rules") {
            if let Ok(data) = &mut result {
                data["traffic"] = j.routing();
            }
        }
        if !matches!(
            action.as_str(),
            "snapshot"
                | "skip_update"
                | "provider"
                | "save"
                | "enhance"
                | "folder"
                | "choose"
                | "project"
                | "review"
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
        let s = snapshot(&root, false)?;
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
    let (background, theme) = window_theme(&root);
    let smoke = args.first().is_some_and(|s| s == "--ui-smoke");
    tauri::Builder::default()
        .manage(App {
            revisions: Default::default(),
            root,
            running: Mutex::new(None),
            dropped: Mutex::new(None),
        })
        .setup(move |app| {
            let window = tauri::WebviewWindowBuilder::new(
                app,
                "main",
                tauri::WebviewUrl::App("index.html".into()),
            )
            .decorations(false)
            .shadow(true)
            .background_color(background)
            .initialization_script(theme)
            .visible(!smoke)
            .data_directory(data)
            .title("LCTA Neo")
            .inner_size(1160., 770.)
            .min_inner_size(880., 610.)
            .center()
            .build()?;
            #[cfg(windows)]
            titlebar::install(&window);
            Ok(())
        })
        .on_window_event(|w, e| {
            use tauri::{Emitter, Manager};
            if let tauri::WindowEvent::DragDrop(tauri::DragDropEvent::Drop { paths, .. }) = e {
                if let [p] = paths.as_slice() {
                    *w.state::<App>().dropped.lock().unwrap() =
                        Some((stamp().to_string(), p.clone()));
                    // The token is still checked and consumed by execute("drop").
                    // Do not interpolate paths into script or poll the GUI when idle.
                    let _ = w.emit_to("main", "neo-drop", ());
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            execute,
            task,
            dropped,
            fonts::font_faces
        ])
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
