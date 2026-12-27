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
    plain(src)?;
    if dest.exists() {
        ensure!(
            !dest.canonicalize()?.starts_with(src.canonicalize()?),
            "目录不能嵌套复制"
        );
    }
    plain(dest)?;
    let mut n = 0;
    for ent in WalkDir::new(src) {
        j.check()?;
        let f = ent?;
        ensure!(!f.path_is_symlink(), "目录中包含符号链接");
        if !f.file_type().is_file() || !allowed(f.path()) {
            continue;
        }
        let p = dest.join(f.path().strip_prefix(src)?);
        plain(&p)?;
        fs::create_dir_all(p.parent().unwrap())?;
        fs::copy(f.path(), &p)?;
        n += 1;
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
    ensure!(matches!(kind, "mods" | "packages"), "类型错误");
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
    let dir = if kind == "mods" {
        temp.path().to_owned()
    } else {
        base(temp.path())?
    };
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
        } else if kind == "mods" {
            bail!("仅支持以游戏语言目录为根、含 dataList 的 JSON 文本模组")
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
pub fn enabled(root: &Path) -> Result<Vec<String>> {
    let p = root.join("mods/enabled.json");
    if !p.exists() {
        return Ok(vec![]);
    }
    Ok(serde_json::from_value(read(&p)?)?)
}
pub fn available() -> Result<()> {
    use std::os::windows::process::CommandExt;
    let out = std::process::Command::new(
        PathBuf::from(std::env::var_os("SystemRoot").context("SystemRoot")?)
            .join("System32/tasklist.exe"),
    )
    .args(["/FI", "IMAGENAME eq LimbusCompany.exe", "/NH"])
    .creation_flags(0x08000000)
    .output()?;
    ensure!(
        out.status.success()
            && !String::from_utf8_lossy(&out.stdout)
                .to_ascii_lowercase()
                .contains("limbuscompany.exe"),
        "游戏运行期间无法切换语言包"
    );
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
pub fn install(root: &Path, c: &Config, id: &str, j: &Job) -> Result<Value> {
    available()?;
    let dir = lang(c)?;
    plain(&dir)?;
    fs::create_dir_all(&dir)?;
    let src = if id == "@translation" {
        root.join("translations/output")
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
            let p = dir.join(name(&current)?);
            if p.is_dir() {
                sources.push(p)
            }
        }
    }
    sources.push(src);
    if c.mods {
        for m in enabled(root)? {
            sources.push(root.join("mods").join(name(&m)?));
        }
    }
    let mut changed = HashSet::new();
    let mut n = 0;
    for (i, s) in sources.iter().enumerate() {
        if i > 0 && s.starts_with(root.join("mods")) {
            for e in files(s).filter(|e| allowed(e.path())) {
                let rel = e.path().strip_prefix(s)?.to_string_lossy().to_lowercase();
                ensure!(changed.insert(rel.clone()), "多个模组覆盖同一文件 {rel}")
            }
        }
        n += copy_tree(s, tmp.path(), j)?;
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
    let changed = presets::apply(tmp.path(), c, j)?;
    j.check()?;
    let folder = format!("Neo_{}", stamp());
    let final_path = dir.join(&folder);
    let receipt = root.join("database").join(format!("{folder}.json"));
    save(&receipt, &json!({"path":final_path,"source":id}))?;
    fs::rename(tmp.path(), &final_path)?;
    if let Err(e) = switch(root, c, &folder) {
        let _ = fs::remove_dir_all(&final_path);
        return Err(e);
    }
    Ok(json!({"message":format!("已启用 {folder}，共 {n} 个文件，增强 {changed} 条")}))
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
            ensure!(lang(c)?.join(name(old)?).is_dir(), "原语言包已不在游戏目录");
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
            &json!({"dataList":[{"id":1,"name":"示例"}]}),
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
