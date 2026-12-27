use super::*;
use std::io::Read;
fn validate(doc: &Value, id: u64) -> Result<()> {
    ensure!(
        doc["id"].as_u64() == Some(id)
            && doc["title"].is_string()
            && doc["content"]["list"].is_array(),
        "公告结构或 ID 错误"
    );
    Ok(())
}
fn folder() -> Result<PathBuf> {
    let base = PathBuf::from(std::env::var_os("USERPROFILE").context("个人目录不存在")?)
        .join("AppData/LocalLow/ProjectMoon/LimbusCompany/notice");
    plain(&base)?;
    Ok(base)
}
pub fn sync(root: &Path, j: &Job, at_launch: bool) -> Result<Value> {
    let dir = folder()?;
    let metadata = read(&dir.join("noticeMeta.json")).context("请先在游戏中打开一次公告")?;
    let details = dir.join("noticeDetails");
    plain(&details)?;
    let files = metadata["noticeDetailList"]
        .as_array()
        .context("公告清单格式不正确")?;
    let regex = regex::Regex::new(r"^noticeDetail_(\d+)_(KR|EN|JP)_\d+\.json$")?;
    let client = network::client(12)?;
    let mut changed = 0;
    let mut failed = 0;
    let started = std::time::Instant::now();
    for (idx, row) in files.iter().enumerate() {
        if at_launch && started.elapsed().as_secs() > 10 {
            break;
        }
        j.check()?;
        j.set("正在同步公告", (idx * 100 / files.len()) as u32);
        for key in ["fileName_EN", "fileName_KR", "fileName_JP"] {
            let Some(f) = row[key].as_str() else { continue };
            let Some(caps) = regex.captures(f) else {
                continue;
            };
            let id = caps[1].parse::<u64>()?;
            ensure!(row["id"] == id, "公告文件名和清单 ID 不匹配");
            let path = details.join(f);
            let original = root.join("backups/notices").join(f);
            let cached = root.join("cache/notices").join(f);
            if !path.is_file() {
                continue;
            }
            plain(&path)?;
            let before = read(&path)?;
            validate(&before, id)?;
            if cached.exists() && read(&cached)? == before {
                continue;
            }
            if original.exists() && read(&original)? != before {
                failed += 1;
                continue;
            }
            let result = (|| -> Result<()> {
                let r = client
                    .get(format!("https://notice.lcta.top/noticeDetails/{f}"))
                    .send()?
                    .error_for_status()?;
                let reply: Value = serde_json::from_reader(r.take(4_194_304))?;
                ensure!(reply["status"] == "ok", "服务尚未准备好");
                let data = if let Some(s) = reply["data"].as_str() {
                    serde_json::from_str(s)?
                } else {
                    reply["data"].clone()
                };
                validate(&data, id)?;
                let mut translated = before.clone();
                translated["title"] = data["title"].clone();
                let new = data["content"]["list"].as_array().unwrap();
                let old = translated["content"]["list"].as_array_mut().unwrap();
                ensure!(new.len() == old.len(), "公告结构有变化");
                for (src, dst) in new.iter().zip(old.iter_mut()) {
                    ensure!(src["formatKey"] == dst["formatKey"], "公告格式已变化");
                    if src["formatKey"] == "Text" && src["formatValue"].is_string() {
                        dst["formatValue"] = src["formatValue"].clone()
                    }
                }
                j.check()?;
                if !original.exists() {
                    write(&original, &fs::read(&path)?)?
                }
                save(&cached, &translated)?;
                save(&path, &translated)
            })();
            if result.is_ok() {
                changed += 1
            } else {
                failed += 1
            }
        }
    }
    j.check()?;
    Ok(json!({"message":format!("已更新 {changed} 篇本地公告，{failed} 篇未就绪或已变化")}))
}
pub fn restore(root: &Path) -> Result<Value> {
    let dir = folder()?.join("noticeDetails");
    let mut n = 0;
    let mut skipped = 0;
    for file in packages::files(&root.join("backups/notices")).filter(|e| e.depth() == 1) {
        let name = file.file_name().to_string_lossy();
        if !name.starts_with("noticeDetail_") || !name.ends_with(".json") {
            continue;
        }
        let target = dir.join(name.as_ref());
        plain(&target)?;
        let cached = root.join("cache/notices").join(name.as_ref());
        if target.is_file() && cached.is_file() && read(&cached)? == read(&target)? {
            write(&target, &fs::read(file.path())?)?;
            n += 1
        } else {
            skipped += 1
        }
    }
    Ok(json!({"message":format!("已恢复 {n} 篇公告，跳过 {skipped} 篇已变动的公告")}))
}
#[test]
fn invalid_notice() {
    assert!(validate(&json!({"id":5,"title":"xx","content":{"list":[]}}), 6).is_err())
}
