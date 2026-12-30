use super::*;
use std::{collections::HashSet, io::Read};
use walkdir::WalkDir;

pub fn files(dir: &Path) -> impl Iterator<Item = walkdir::DirEntry> {
    WalkDir::new(dir)
        .follow_links(false)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file())
}
fn allowed(p: &Path) -> bool {
    matches!(
        p.extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_lowercase()
            .as_str(),
        "json" | "ttf" | "otf" | "txt"
    ) || p.ends_with("LICENSE")
}
fn member(raw: &str) -> Result<PathBuf> {
    let mut p = PathBuf::new();
    for part in raw.split(['\\', '/']) {
        p.push(name(part)?)
    }
    ensure!(!p.is_absolute(), "绝对路径不可用");
    Ok(p)
}
pub fn unpack(input: &Path, dst: &Path, j: &Job) -> Result<()> {
    let mut used = HashSet::new();
    let mut total = 0u64;
    let mut copy = |filename: &str, src: &mut dyn Read| -> Result<()> {
        j.check()?;
        let rel = member(filename)?;
        ensure!(
            used.len() < 50000 && used.insert(rel.to_string_lossy().to_lowercase()),
            "压缩包包含重复路径或文件过多"
        );
        if !allowed(&rel) {
            return Ok(());
        }
        let mut data = vec![];
        src.take(128 * 1024 * 1024 + 1).read_to_end(&mut data)?;
        total += data.len() as u64;
        ensure!(
            total <= 1024 * 1024 * 1024 && data.len() <= 128 * 1024 * 1024,
            "文件解压超限"
        );
        let p = dst.join(rel);
        plain(&p)?;
        fs::create_dir_all(p.parent().unwrap())?;
        fs::write(p, data)?;
        Ok(())
    };
    if input.is_dir() {
        for ent in WalkDir::new(input).follow_links(false) {
            let e = ent?;
            ensure!(!e.path_is_symlink(), "不允许符号链接");
            if e.file_type().is_file() {
                copy(
                    &e.path().strip_prefix(input)?.to_string_lossy(),
                    &mut fs::File::open(e.path())?,
                )?
            }
        }
    } else if input
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("7z"))
    {
        let mut archive =
            sevenz_rust2::ArchiveReader::open(input, sevenz_rust2::Password::empty())?;
        archive.for_each_entries(|e, r| {
            if !e.is_directory() {
                copy(e.name(), r)
                    .map_err(|err| sevenz_rust2::Error::Other(err.to_string().into()))?
            }
            Ok(true)
        })?;
    } else {
        let mut archive = zip::ZipArchive::new(fs::File::open(input)?)?;
        ensure!(archive.len() <= 50000, "压缩包文件过多");
        for i in 0..archive.len() {
            let mut f = archive.by_index(i)?;
            if f.is_dir() {
                continue;
            }
            ensure!(!f.is_symlink(), "不允许符号链接");
            let filename = f.name().to_owned();
            copy(&filename, &mut f)?;
        }
    }
    Ok(())
}
pub fn copy_tree(src: &Path, dest: &Path, j: &Job) -> Result<usize> {
    copy_files(src, dest, j, false)
}

fn copy_files(src: &Path, dest: &Path, j: &Job, staged: bool) -> Result<usize> {
    plain(src)?;
    if dest.exists() {
        ensure!(
            !dest.canonicalize()?.starts_with(src.canonicalize()?),
            "目录不能嵌套复制"
        );
    }
    plain(dest)?;
    let copy = |from: &Path| -> Result<()> {
        let p = dest.join(from.strip_prefix(src)?);
        plain(&p)?;
        fs::create_dir_all(p.parent().unwrap())?;
        fs::copy(from, &p)?;
        Ok(())
    };
    let mut plan = Vec::new();
    let mut targets = HashSet::new();
    let mut n = 0;
    for ent in WalkDir::new(src) {
        j.check()?;
        let f = ent?;
        ensure!(!f.path_is_symlink(), "目录中包含符号链接");
        if !f.file_type().is_file() || !allowed(f.path()) {
            continue;
        }
        if staged {
            // A case-sensitive source may alias two paths on the target volume.
            let rel = f.path().strip_prefix(src)?;
            ensure!(
                targets.insert(rel.to_string_lossy().to_lowercase()),
                "语言包中包含重复路径 {}",
                rel.display()
            );
            plan.push(f.into_path());
        } else {
            copy(f.path())?;
        }
        n += 1;
    }
    if staged {
        staging::for_each(&plan, j, |p| copy(p))?;
    }
    Ok(n)
}
fn is_json(p: &Path) -> bool {
    p.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("json"))
}
pub fn base(dir: &Path) -> Result<PathBuf> {
    let mut best = std::collections::BTreeMap::new();
    for f in files(dir).filter(|e| is_json(e.path())) {
        let path = f.path().parent().unwrap().to_path_buf();
        let file = f.file_name().to_string_lossy();
        let weight = if file.starts_with("BattleKeywords") || file.contains("_BattleKeywords") {
            10000
        } else {
            1
        };
        *best.entry(path).or_insert(0usize) += weight
    }
    best.into_iter()
        .max_by_key(|(_, count)| *count)
        .map(|(p, _)| p)
        .context("未找到语言 JSON")
}
pub fn import(
    root: &Path,
    input: &Path,
    kind: &str,
    font: Option<&Path>,
    j: &Job,
) -> Result<Value> {
    ensure!(kind == "packages", "类型错误");
    let temp = tempfile::tempdir_in(root.join("temp"))?;
    ensure!(
        !temp
            .path()
            .canonicalize()?
            .starts_with(input.canonicalize()?),
        "不能导入应用数据的上级目录"
    );
    j.set("检查并解压文件", 20);
    unpack(input, temp.path(), j)?;
    let dir = base(temp.path())?;
    if let Some(fp) = font {
        let stage = tempfile::tempdir_in(root.join("temp"))?;
        unpack(fp, stage.path(), j)?;
        let font_dir = WalkDir::new(stage.path())
            .into_iter()
            .flatten()
            .find(|e| e.file_type().is_dir() && e.file_name().eq_ignore_ascii_case("font"))
            .context("字体包缺少 Font")?;
        copy_tree(font_dir.path(), &dir.join("Font"), j)?;
    }
    let mut count = 0;
    for file in files(&dir).filter(|e| is_json(e.path())) {
        j.check()?;
        let doc = read(file.path())?;
        if doc["dataList"].is_array() {
            count += 1
        }
    }
    ensure!(count > 0, "没有发现有效的 dataList");
    let stem = input
        .file_stem()
        .context("缺少包名")?
        .to_string_lossy()
        .to_string();
    let id = format!("{}-{}", name(&stem)?, stamp());
    let dest = root.join(kind).join(&id);
    ensure!(!dest.exists(), "同名包已存在");
    fs::rename(&dir, dest)?;
    Ok(json!({"message":format!("已导入 {count} 个文本文件"),"id":id}))
}
pub fn active(c: &Config) -> String {
    lang(c)
        .and_then(|p| read(&p.join("config.json")))
        .ok()
        .and_then(|v| v["lang"].as_str().map(str::to_owned))
        .unwrap_or_default()
}
pub fn cached(root: &Path, identity: &str) -> Option<String> {
    let file = root
        .join("database/sources")
        .join(format!("{}.json", name(identity).ok()?));
    let record = read(&file).ok()?;
    let id = name(record["id"].as_str()?).ok()?;
    root.join("packages")
        .join(id)
        .is_dir()
        .then(|| id.to_string())
}
pub fn remember(root: &Path, identity: &str, result: &Value) -> Result<()> {
    save(
        &root
            .join("database/sources")
            .join(format!("{}.json", name(identity)?)),
        result,
    )
}
pub fn game_running() -> Result<bool> {
    Ok(running::snapshot()?.game)
}
pub fn available() -> Result<()> {
    ensure!(!game_running()?, "游戏运行期间无法切换语言包");
    Ok(())
}
fn switch(root: &Path, c: &Config, new: &str) -> Result<()> {
    let folder = lang(c)?;
    let cfg = folder.join("config.json");
    plain(&cfg)?;
    let mut settings = if cfg.exists() {
        read(&cfg)?
    } else {
        json!({"titleFont":"","contextFont":"","samplingPointSize":78,"padding":5})
    };
    ensure!(settings.is_object(), "游戏语言配置格式异常");
    let backup = root.join("backups").join(format!("lang-{}.json", stamp()));
    save(
        &backup,
        &json!({"path":cfg,"previous":settings,"existed":cfg.exists()}),
    )?;
    settings["lang"] = json!(new);
    save(&cfg, &settings)
}
pub fn record(root: &Path, c: &Config, id: &str) -> Option<Value> {
    let v = read(
        &root
            .join("database")
            .join(format!("{}.json", name(id).ok()?)),
    )
    .ok()?;
    (v["path"] == json!(lang(c).ok()?.join(id))).then_some(v)
}
pub fn original(root: &Path, c: &Config) -> Result<PathBuf> {
    let id = active(c);
    let dir = lang(c)?;
    let receipt = record(root, c, &id);
    let base = receipt
        .as_ref()
        .and_then(|r| r["base"].as_str())
        .unwrap_or(&id);
    let path = if let Some(pack) = base.strip_prefix("package:") {
        root.join("packages").join(name(pack)?)
    } else if let Some(pack) = base.strip_prefix("translated:") {
        root.join("translations/bases").join(name(pack)?)
    } else {
        dir.join(name(base)?)
    };
    plain(&path)?;
    ensure!(path.is_dir(), "原始汉化不存在，请重新安装");
    Ok(path)
}
pub fn describe(root: &Path, c: &Config, id: &str) -> Value {
    let r = record(root, c, id).unwrap_or_default();
    let label = r["label"]
        .as_str()
        .or_else(|| r["source"].as_str().filter(|n| !n.starts_with('@')))
        .unwrap_or(id);
    json!({"id":id,"label":label,"channel":r["channel"],"enhanced":r["enhanced"],"managed":r.is_object(),"report":r["report"]})
}
pub fn install(root: &Path, c: &Config, id: &str, j: &Job) -> Result<Value> {
    available()?;
    let dir = lang(c)?;
    plain(&dir)?;
    fs::create_dir_all(&dir)?;
    let current = active(c);
    let record = record(root, c, &current);
    let origin = record
        .as_ref()
        .and_then(|v| v["base"].as_str())
        .unwrap_or(&current);
    let prior = || original(root, c);
    let generated = if id == "@generated" {
        Some(gaps::generated(root, c)?)
    } else {
        None
    };
    let src = if let Some(ref pack) = generated {
        root.join("translations/bases").join(name(pack)?)
    } else if matches!(id, "@translation" | "@enhance") {
        if id == "@enhance" {
            prior()?
        } else {
            root.join("translations/output")
        }
    } else {
        root.join("packages").join(name(id)?)
    };
    ensure!(src.is_dir(), "尚无可以部署的输出");
    ensure!(
        !dir.canonicalize()?.starts_with(src.canonicalize()?),
        "不可部署到源文件夹内"
    );
    let tmp = tempfile::Builder::new().prefix(".neo-").tempdir_in(&dir)?;
    j.set("准备独立语言包", 45);
    let mut sources = vec![];
    if id == "@translation" {
        let current = active(c);
        if !current.is_empty() {
            let p = prior()?;
            ensure!(p.is_dir(), "缺少原始语言包");
            sources.push(p)
        }
    }
    if id != "@translation" {
        sources.push(src);
    }
    let mut n = 0;
    for s in &sources {
        n += copy_files(s, tmp.path(), j, true)?;
    }
    if id == "@translation" {
        n += workbench::deploy_output(root, tmp.path(), j)?;
    }
    ensure!(
        n > 0 && files(tmp.path()).any(|f| is_json(f.path())),
        "没有可用文件"
    );
    if !tmp.path().join("Font").exists() {
        let old = active(c);
        if !old.is_empty() {
            let f = dir.join(name(&old)?).join("Font");
            if f.is_dir() {
                copy_tree(&f, &tmp.path().join("Font"), j)?;
            }
        }
    }
    j.check()?;
    if !tmp.path().join("Font").is_dir() && fonts::selected(root).is_none() {
        let default_font = root.join("cache/default-font");
        if default_font.is_dir() {
            copy_tree(&default_font, &tmp.path().join("Font"), j)?;
        }
    }
    let reuse = id == "@enhance"
        && current.starts_with("Neo_")
        && origin != current
        && record.as_ref().is_some_and(|r| r["autoStyle"] == true);
    let folder = if reuse {
        current.clone()
    } else {
        format!("Neo_{}", stamp())
    };
    let base = match id {
        "@generated" => format!("translated:{}", generated.as_deref().unwrap()),
        "@enhance" => origin.to_owned(),
        "@translation" => {
            let base = root.join("translations/bases").join(&folder);
            copy_tree(tmp.path(), &base, j)?;
            format!("translated:{folder}")
        }
        _ => format!("package:{id}"),
    };
    fonts::apply(root, tmp.path())?;
    let report = enhancements::apply(root, tmp.path(), c, j)?;
    let changed = report["changed"].as_u64().unwrap_or_default() as usize;
    j.check()?;

    let final_path = dir.join(&folder);
    let receipt = root.join("database").join(format!("{folder}.json"));
    let source = if id == "@enhance" {
        record
            .as_ref()
            .and_then(|v| v["source"].as_str())
            .unwrap_or(id)
    } else {
        id
    };
    let prev = record.as_ref();
    let old = prev.and_then(|r| r["label"].as_str()).unwrap_or(&current);
    let (label, channel) = match id {
        "@enhance" => (
            old.to_owned(),
            prev.and_then(|r| r["channel"].as_str()).unwrap_or("local"),
        ),
        "@translation" | "@generated" => (
            format!(
                "{} · 补译 {}",
                old.split(" · 补译 ").next().unwrap_or(old),
                folder.trim_start_matches("Neo_")
            ),
            "local",
        ),
        _ => (
            id.rsplit_once('-')
                .filter(|(_, n)| n.len() >= 12 && n.bytes().all(|c| c.is_ascii_digit()))
                .map_or(id, |v| v.0)
                .to_owned(),
            c.source.as_str(),
        ),
    };
    j.set("启用语言包", 97);
    let updated = json!({"path":final_path,"source":source,"base":base,"label":label,
        "channel":channel,"enhanced":changed>0,"report":report,"autoStyle":id=="@enhance"});
    if id == "@enhance" {
        available()?;
        ensure!(active(c) == current, "当前汉化已变更");
    }
    if reuse {
        replace_style(&final_path, tmp.path(), &receipt, &updated)?;
    } else {
        save(&receipt, &updated)?;
        if let Err(e) = fs::rename(tmp.path(), &final_path) {
            let _ = fs::remove_file(&receipt);
            return Err(e.into());
        }
        if let Err(e) = switch(root, c, &folder) {
            let _ = fs::remove_dir_all(&final_path);
            let _ = fs::remove_file(&receipt);
            return Err(e);
        }
    }
    let note = report["warning"].as_str().unwrap_or("");
    Ok(json!({"message":format!("已启用 {label}，共 {n} 个文件，增强 {changed} 条 {note}")}))
}
// Refresh only a generated enhancement copy. Keep its ID so repeated slider
// changes do not add language packages, switches or backup history.
fn replace_style(live: &Path, staged: &Path, receipt: &Path, updated: &Value) -> Result<()> {
    plain(live)?;
    for entry in WalkDir::new(live) {
        let e = entry?;
        ensure!(
            e.file_type().is_dir() || (e.file_type().is_file() && allowed(e.path())),
            "增强副本含外部文件，已保留原目录"
        );
    }
    let prior = live.with_file_name(format!(".neo-previous-{}", stamp()));
    fs::rename(live, &prior)?;
    if let Err(e) = fs::rename(staged, live) {
        fs::rename(&prior, live)?;
        return Err(e.into());
    }
    if let Err(e) = save(receipt, updated) {
        fs::rename(live, staged)?;
        fs::rename(&prior, live)?;
        return Err(e);
    }
    fs::remove_dir_all(prior)?;
    Ok(())
}

pub fn change(root: &Path, c: &Config, id: &str, remove: bool) -> Result<Value> {
    available()?;
    let path = lang(c)?.join(name(id)?);
    plain(&path)?;
    ensure!(path.is_dir(), "语言目录不存在");
    if remove {
        ensure!(
            id.starts_with("Neo_") && !active(c).eq_ignore_ascii_case(id),
            "只能卸载未启用的 Neo 包"
        );
        let receipt = root.join("database").join(format!("{id}.json"));
        ensure!(read(&receipt)?["path"] == json!(path), "没有匹配的安装记录");
        let dest = root.join("backups").join(id);
        ensure!(!dest.exists(), "已存在备份");
        copy_tree(&path, &dest, &Job::default())?;
        ensure!(
            files(&path).all(|e| allowed(e.path())),
            "包含外部文件，已取消卸载"
        );
        fs::remove_dir_all(path)?;
        fs::remove_file(receipt)?;
    } else {
        fonts::apply(root, &path)?;
        switch(root, c, id)?
    }
    Ok(json!({"message":if remove{"已备份并卸载"}else{"已切换语言包"}}))
}
pub fn restore(root: &Path, c: &Config) -> Result<Value> {
    available()?;
    let cfg = lang(c)?.join("config.json");
    plain(&cfg)?;
    let mut history = files(&root.join("backups"))
        .filter(|e| e.depth() == 1 && e.file_name().to_string_lossy().starts_with("lang-"))
        .map(|e| e.into_path())
        .collect::<Vec<_>>();
    history.sort();
    for p in history.iter().rev() {
        let d = read(p)?;
        if d["path"] != json!(cfg) {
            continue;
        }
        if let Some(old) = d["previous"]["lang"].as_str().filter(|s| !s.is_empty()) {
            let dst = lang(c)?.join(name(old)?);
            ensure!(dst.is_dir(), "原语言包已不在游戏目录");
            fonts::apply(root, &dst)?;
        }
        if d["existed"] == true {
            save(&cfg, &d["previous"])?
        } else if cfg.exists() {
            fs::remove_file(&cfg)?
        }
        fs::rename(p, p.with_file_name(format!("restored-{}.json", stamp())))?;
        return Ok(json!({"message":"已恢复上一次语言配置"}));
    }
    bail!("没有可恢复的配置")
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn staging_copies_only_allowed_files_and_honors_cancellation() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let src = tmp.path().join("source");
        let dest = tmp.path().join("stage");
        fs::create_dir_all(src.join("nested"))?;
        fs::create_dir(&dest)?;
        for i in 0..16 {
            fs::write(src.join(format!("nested/{i}.json")), i.to_string())?;
        }
        fs::write(src.join("ignore.bin"), [])?;
        let j = Job::default();
        assert_eq!(copy_files(&src, &dest, &j, true)?, 16);
        assert!(!dest.join("ignore.bin").exists());
        for i in 0..16 {
            assert_eq!(read(&dest.join(format!("nested/{i}.json")))?, i);
        }
        fs::write(dest.join("nested/0.json"), "42")?;
        assert_eq!(read(&src.join("nested/0.json"))?, 0);
        j.stop.store(true, Ordering::Relaxed);
        assert!(copy_files(&src, &dest, &j, true).is_err());
        assert_eq!(read(&dest.join("nested/0.json"))?, 42);
        Ok(())
    }

    #[test]
    fn failed_staged_enhancement_preserves_live_copy_and_pending_request() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let c = Config {
            game: root.join("game").display().to_string(),
            ..Default::default()
        };
        fs::create_dir_all(root.join("game/LimbusCompany_Data"))?;
        fs::write(root.join("game/LimbusCompany.exe"), [])?;
        let dir = lang(&c)?;
        let src = root.join("packages/test");
        let live = dir.join("Neo_test");
        let receipt = root.join("database/Neo_test.json");
        fs::create_dir_all(&src)?;
        fs::create_dir_all(&live)?;
        save(&dir.join("config.json"), &json!({"lang":"Neo_test"}))?;
        save(
            &receipt,
            &json!({"path":live,"base":"package:test","autoStyle":true}),
        )?;
        let previous = fs::read(&receipt)?;
        assert_eq!(original(root, &c)?, src);
        fs::write(live.join("Skills.json"), "[]")?;
        for i in 0..10 {
            save(
                &src.join(format!("Skills-{i}.json")),
                &json!({"dataList":[{"desc":"体力+5"}]}),
            )?;
        }
        let saved = settings::patch(root, &c, &json!({"highlight":true}))?;
        let c: Config = serde_json::from_value(saved["config"].clone())?;
        for malformed in ["{", "[]"] {
            fs::write(src.join("Skills-broken.json"), malformed)?;
            let error = settings::apply(root, &c, &Job::default()).unwrap_err();
            assert!(error.to_string().contains("Skills-broken.json"), "{error}");
            assert_eq!(active(&c), "Neo_test");
            assert_eq!(fs::read(&receipt)?, previous);
            assert_eq!(fs::read(live.join("Skills.json"))?, b"[]");
            assert_eq!(files(&live).count(), 1);
            assert_eq!(fs::read_dir(&dir)?.count(), 2);
            assert!(settings::pending(root, &c));
        }
        Ok(())
    }

    #[test]
    fn traversal() {
        for t in [
            "../file.json",
            "D:/file",
            "a\\..\\a",
            "/foo",
            "file:stream",
            "AUX.zip",
        ] {
            assert!(member(t).is_err())
        }
    }
    #[test]
    fn fixture() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        for d in [
            "temp",
            "packages",
            "database",
            "backups",
            "game/LimbusCompany_Data/lang/Original",
            "input",
        ] {
            fs::create_dir_all(root.join(d))?
        }
        fs::write(root.join("game/LimbusCompany.exe"), [])?;
        save(
            &root.join("input/Skills.json"),
            &json!({"dataList":[{"id":1,"name":"示例","desc":"体力+3"}]}),
        )?;
        let c = Config {
            game: root.join("game").display().to_string(),
            ..Default::default()
        };
        save(
            &lang(&c)?.join("config.json"),
            &json!({"lang":"Original","other":42}),
        )?;
        let j = Job::default();
        let id = import(root, &root.join("input"), "packages", None, &j)?;
        install(root, &c, id["id"].as_str().unwrap(), &j)?;
        let installed = active(&c);
        assert!(installed.starts_with("Neo_"));
        settings::patch(root, &c, &json!({"highlight":true}))?;
        let mut adjusted: Config = serde_json::from_value(read(&root.join("config.json"))?)?;
        assert!(settings::pending(root, &adjusted));
        settings::apply(root, &adjusted, &j)?;
        let enhanced = active(&adjusted);
        assert_ne!(enhanced, installed);
        let deployed = lang(&adjusted)?.join(&enhanced).join("Skills.json");
        assert_eq!(
            read(&deployed)?["dataList"][0]["desc"],
            "体力<b><color=#ffffb2>+3</color></b>"
        );
        assert_eq!(
            record(root, &adjusted, &enhanced).unwrap()["report"]["changed"],
            1
        );
        assert!(!settings::pending(root, &adjusted));
        settings::patch(root, &adjusted, &json!({"highlight":false}))?;
        adjusted.highlight = false;
        settings::apply(root, &adjusted, &j)?;
        assert_eq!(active(&adjusted), enhanced);
        assert_eq!(read(&deployed)?["dataList"][0]["desc"], "体力+3");
        restore(root, &c)?;
        assert_eq!(active(&c), installed);
        restore(root, &c)?;
        assert_eq!(active(&c), "Original");
        change(root, &c, &installed, true)?;
        assert!(root
            .join("backups")
            .join(installed)
            .join("Skills.json")
            .exists());
        Ok(())
    }
}
