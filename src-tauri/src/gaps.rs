//! Scan only records absent in the selected Chinese language. Never copy
//! untranslated original text into the active translation without review.
use super::*;
use neo_translation::align;
use std::collections::HashMap;

fn sources(c: &Config) -> Result<(PathBuf, PathBuf)> {
    let l = lang(c)?;
    let active = packages::active(c);
    let local = l.join(name(&active)?);
    ensure!(local.is_dir(), "先在汉化管理选择已安装的中文语言包");
    let originals = l
        .parent()
        .unwrap()
        .join("Assets/Resources_moved/Localize/kr");
    ensure!(originals.is_dir(), "游戏目录中缺少韩文原文");
    plain(&local)?;
    plain(&originals)?;
    Ok((originals, local))
}
fn identify(path: &Path) -> Result<PathBuf> {
    let raw = path.file_name().context("缺少文件名")?.to_string_lossy();
    let filename = name(raw.strip_prefix("KR_").context("文件需要 KR_ 前缀")?)?;
    Ok(path.with_file_name(filename))
}
fn reference(relative: &Path, local: &Path) -> Result<HashMap<String, String>> {
    let compare = local.join(relative);
    if !compare.exists() {
        return Ok(HashMap::new());
    }
    plain(&compare)?;
    let chinese = read(&compare)?;
    let units = align(&relative.to_string_lossy(), &chinese, "kr", &[]);
    Ok(units.into_iter().map(|u| (u.label, u.kr)).collect())
}
pub fn scan(root: &Path, c: &Config, j: &Job) -> Result<Value> {
    let (originals, local) = sources(c)?;
    let mut paths = packages::files(&originals)
        .filter(|f| {
            f.file_name().to_string_lossy().starts_with("KR_")
                && f.path().extension().is_some_and(|s| s == "json")
        })
        .map(|e| e.into_path())
        .collect::<Vec<_>>();
    paths.sort_by_key(|p| {
        (
            !p.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("KR_Skills"),
            p.to_owned(),
        )
    });
    let mut files = vec![];
    let mut skipped = 0;
    let mut total = 0;
    for (i, path) in paths.iter().enumerate() {
        j.check()?;
        j.set(
            &format!("扫描 {i} / {}", paths.len()),
            (i * 100 / paths.len()) as u32,
        );
        let src = path.strip_prefix(&originals)?;
        let rel = identify(src)?;
        let Ok(data) = read(path) else {
            skipped += 1;
            continue;
        };
        if !data["dataList"].is_array() {
            continue;
        }
        let rows = align(&rel.to_string_lossy(), &data, "kr", &[]);
        let Ok(cn) = reference(&rel, &local) else {
            skipped += 1;
            continue;
        };
        let count = rows.iter().filter(|u| !cn.contains_key(&u.label)).count();
        if count > 0 {
            total += count;
            files.push(json!({"name":src,"count":count}))
        }
    }
    let out = json!({"files":files,"count":total,"skipped":skipped,"active":packages::active(c),"message":format!("发现 {total} 项缺失，跳过 {skipped} 个异常文件")});
    save(&root.join("translations/gaps.json"), &out)?;
    Ok(out)
}
fn prepare(root: &Path, c: &Config, id: &str) -> Result<workbench::Project> {
    let (originals, local) = sources(c)?;
    let report = read(&root.join("translations/gaps.json"))?;
    ensure!(
        report["active"] == packages::active(c),
        "语言已改变，请重新扫描"
    );
    ensure!(
        report["files"]
            .as_array()
            .is_some_and(|a| a.iter().any(|v| v["name"] == id))
            && id.split(['\\', '/']).all(|s| name(s).is_ok()),
        "请重新扫描并选择原文"
    );
    let path = originals.join(id);
    plain(&path)?;
    let rel = identify(Path::new(id))?;
    let known = reference(&rel, &local)?;
    let mut p = workbench::from_path(root, &path, c)?;
    // Retain reviewed fields in the output tree. These records never enter an API request.
    p.rows.retain(|u| {
        if let Some(cn) = known.get(&u.label) {
            if let Some(cell) = p.doc.pointer_mut(&u.path) {
                *cell = json!(cn);
                return false;
            }
        }
        true
    });
    ensure!(!p.rows.is_empty(), "该文件已经补齐，请重新扫描");
    save(&root.join("translations/current.json"), &p)?;
    Ok(p)
}
pub fn batch(root: &Path, c: &Config, a: &Value, j: &Job) -> Result<Value> {
    let ids = a["files"].as_array().context("请选择待翻译文件")?;
    ensure!(
        !ids.is_empty() && ids.len() <= 32,
        "每批请选择 1 到 32 个文件"
    );
    let mut finished = 0;
    for id in ids {
        j.check()?;
        let id = id.as_str().context("文件名错误")?;
        let p = prepare(root, c, id)?;
        if a["online"] != true {
            return Ok(workbench::present(&p));
        }
        let mut value = workbench::translate(root, c, j, true, None)?;
        let has_errors = value["rows"]
            .as_array()
            .context("没有翻译结果")?
            .iter()
            .any(|r| r["issues"].as_array().is_some_and(|v| !v.is_empty()));
        if has_errors {
            value["message"] = json!(format!("已导出 {finished} 份，当前文件需要复核"));
            return Ok(value);
        }
        workbench::export(root)?;
        finished += 1;
    }
    let mut value = workbench::present(&workbench::load(root)?);
    value["message"] = json!(format!(
        "补译并导出 {finished} 份文件，请在汉化管理合并并启用"
    ));
    Ok(value)
}
#[test]
fn offline_gap_keeps_existing() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let c = Config {
        game: root.to_string_lossy().to_string(),
        ..Default::default()
    };
    fs::write(root.join("LimbusCompany.exe"), [])?;
    save(
        &root.join("LimbusCompany_Data/Assets/Resources_moved/Localize/kr/KR_Skills.json"),
        &json!({"dataList":[{"id":1,"name":"이름","desc":"[SuperCoin]"}]}),
    )?;
    save(
        &root.join("LimbusCompany_Data/lang/config.json"),
        &json!({"lang":"Chinese"}),
    )?;
    save(
        &root.join("LimbusCompany_Data/lang/Chinese/Skills.json"),
        &json!({"dataList":[{"id":1,"name":"保留名称"}]}),
    )?;
    let report = scan(root, &c, &Job::default())?;
    assert_eq!(report["count"], 1);
    let p = prepare(root, &c, "KR_Skills.json")?;
    assert_eq!(p.rows.len(), 1);
    assert_eq!(p.doc["dataList"][0]["name"], "保留名称");
    Ok(())
}
