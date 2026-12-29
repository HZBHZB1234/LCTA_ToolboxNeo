//! One managed font preference for current and future installations.
use super::*;
use sha2::{Digest, Sha256};

pub fn system() -> Vec<String> {
    let mut fonts = Vec::new();
    for dir in folders() {
        for e in fs::read_dir(dir).into_iter().flatten().flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if valid_ext(&e.path()) && name(&n).is_ok() {
                fonts.push(n)
            }
        }
    }
    fonts.sort_by_cached_key(|s| s.to_lowercase());
    fonts.dedup();
    fonts
}
// WebView2's local() takes a PostScript name or full face name, not a filename.
// Resolve only visible choices. Never transfer font files to JavaScript.
#[tauri::command]
pub async fn font_faces(ids: Vec<String>) -> std::result::Result<Vec<Value>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        ids.iter()
            .take(32)
            .filter_map(|id| {
                let filename = name(id).ok()?;
                let path = folders()
                    .into_iter()
                    .map(|d| d.join(filename))
                    .find(|p| p.is_file() && valid_ext(p))?;
                plain(&path).ok()?;
                if path.metadata().ok()?.len() > 128 << 20 {
                    return None;
                }
                let raw = fs::read(path).ok()?;
                let face = ttf_parser::Face::parse(&raw, 0).ok()?;
                let lookup = |key| {
                    face.names()
                        .into_iter()
                        .filter(|n| n.name_id == key)
                        .find_map(|n| n.to_string().filter(|s| !s.is_empty()))
                };
                let full = lookup(ttf_parser::name_id::FULL_NAME);
                let ps = lookup(ttf_parser::name_id::POST_SCRIPT_NAME);
                let chinese = face.glyph_index('中').is_some() && face.glyph_index('文').is_some();
                Some(json!({"id":id,"full":full,"postscript":ps,"chinese":chinese}))
            })
            .collect()
    })
    .await
    .map_err(|e| e.to_string())
}

fn folders() -> Vec<PathBuf> {
    [
        ("WINDIR", "Fonts"),
        ("LOCALAPPDATA", "Microsoft/Windows/Fonts"),
    ]
    .into_iter()
    .filter_map(|(k, s)| std::env::var_os(k).map(|p| PathBuf::from(p).join(s)))
    .collect()
}
fn valid_ext(p: &Path) -> bool {
    p.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("ttf") || e.eq_ignore_ascii_case("otf"))
}
pub fn selected(root: &Path) -> Option<Value> {
    read(&root.join("fonts/selected.json")).ok()
}
fn validate(path: &Path) -> Result<Vec<u8>> {
    ensure!(
        valid_ext(path) && path.is_file() && path.metadata()?.len() <= 128 << 20,
        "请选择独立的 TTF 或 OTF 字体"
    );
    let data = fs::read(path)?;
    let face = ttf_parser::Face::parse(&data, 0).map_err(|_| anyhow!("无法解析字体文件"))?;
    ensure!(
        face.glyph_index('中').is_some() && face.glyph_index('文').is_some(),
        "字体缺少常用中文字形"
    );
    Ok(data)
}
fn replace(root: &Path, lang_dir: &Path, font: &Value, persist: bool) -> Result<()> {
    plain(lang_dir)?;
    ensure!(lang_dir.is_dir(), "当前语言包目录不存在");
    let src = root
        .join("fonts")
        .join(name(font["file"].as_str().context("字体设置无效")?)?);
    plain(&src)?;
    let bytes = validate(&src)?;
    ensure!(
        font["digest"] == format!("{:x}", Sha256::digest(&bytes)),
        "所选字体副本已变化，请重新选择"
    );
    let target = lang_dir.join("Font");
    plain(&target)?;
    let temp = tempfile::Builder::new()
        .prefix(".font-")
        .tempdir_in(lang_dir)?;
    let stage = temp.path().join("Font");
    if target.exists() {
        for entry in walkdir::WalkDir::new(&target).follow_links(false) {
            let entry = entry?;
            let p = entry.path();
            plain(p)?;
            if !entry.file_type().is_file() {
                continue;
            }
            let rel = p.strip_prefix(&target)?;
            let dest = stage.join(rel);
            fs::create_dir_all(dest.parent().unwrap())?;
            if persist {
                let backup = root
                    .join("backups/fonts")
                    .join(temp.path().file_name().unwrap())
                    .join(rel);
                fs::create_dir_all(backup.parent().unwrap())?;
                fs::copy(p, backup)?;
            }
            if !valid_ext(p) && !p.extension().is_some_and(|e| e.eq_ignore_ascii_case("ttc")) {
                fs::copy(p, dest)?;
            }
        }
    }
    let ext = if bytes.starts_with(b"OTTO") {
        "otf"
    } else {
        "ttf"
    };
    let context = stage.join(format!("Context/ChineseFont.{ext}"));
    write(&context, &bytes)?;
    let title = stage.join(format!("Title/ChineseFont.{ext}"));
    fs::create_dir_all(title.parent().unwrap())?;
    if fs::hard_link(&context, &title).is_err() {
        fs::copy(&context, &title)?;
    }
    let old = temp.path().join("original");
    if target.exists() {
        fs::rename(&target, &old)?
    }
    let result = (|| -> Result<()> {
        fs::rename(&stage, &target)?;
        if persist {
            save(&root.join("fonts/selected.json"), font)?;
        }
        Ok(())
    })();
    if let Err(e) = result {
        if target.exists() {
            fs::rename(&target, &stage)?
        }
        if old.exists() {
            fs::rename(&old, &target)?
        }
        return Err(e);
    }
    Ok(())
}
pub fn apply(root: &Path, dir: &Path) -> Result<()> {
    let p = root.join("fonts/selected.json");
    if p.exists() {
        replace(root, dir, &read(&p)?, false)?
    }
    Ok(())
}
pub fn choose(root: &Path, c: &Config, id: &str, drop: Option<&Path>) -> Result<Value> {
    let file = if let Some(p) = drop {
        p.to_owned()
    } else if id.is_empty() {
        rfd::FileDialog::new()
            .add_filter("中文字体", &["ttf", "otf"])
            .pick_file()
            .context("已取消选择")?
    } else {
        let n = name(id)?;
        folders()
            .into_iter()
            .map(|d| d.join(n))
            .find(|p| p.is_file())
            .context("系统字体不存在")?
    };
    let bytes = validate(&file)?;
    let digest = format!("{:x}", Sha256::digest(&bytes));
    let ext = file.extension().unwrap().to_string_lossy();
    let n = format!("{digest}.{ext}");
    write(&root.join("fonts").join(&n), &bytes)?;
    let meta = json!({"name":file.file_name().unwrap().to_string_lossy(),"file":n,"digest":digest});
    let current = packages::active(c);
    if !current.is_empty() {
        packages::available()?;
        replace(root, &lang(c)?.join(name(&current)?), &meta, true)?;
    } else {
        save(&root.join("fonts/selected.json"), &meta)?;
    }
    Ok(
        json!({"message":if current.is_empty(){"字体已保存，将用于后续安装"}else{"已替换当前字体，后续安装自动沿用"},"font":meta["name"]}),
    )
}
#[test]
#[ignore = "uses local Chinese font, sandbox language packs"]
fn active_and_future() -> Result<()> {
    let t = tempfile::tempdir()?;
    let root = t.path();
    let c = Config {
        game: root.display().to_string(),
        ..Default::default()
    };
    fs::write(root.join("LimbusCompany.exe"), [])?;
    let base = root.join("LimbusCompany_Data/lang");
    save(&base.join("config.json"), &json!({"lang":"test"}))?;
    write(&base.join("test/Font/Context/old.ttf"), b"old")?;
    let font = PathBuf::from(std::env::var_os("NEO_FONT").context("NEO_FONT")?);
    let local = root.join("my.ttf");
    fs::copy(font, &local)?;
    choose(root, &c, "", Some(&local))?;
    fs::remove_file(local)?;
    let next = base.join("next");
    fs::create_dir_all(&next)?;
    apply(root, &next)?;
    for p in [&base.join("test"), &next] {
        assert!(p.join("Font/Context/ChineseFont.ttf").is_file());
        assert!(p.join("Font/Title/ChineseFont.ttf").is_file())
    }
    assert!(!base.join("test/Font/Context/old.ttf").exists());
    Ok(())
}
