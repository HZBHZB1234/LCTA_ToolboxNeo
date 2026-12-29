//! Scan missing and changed fields against the last source snapshot. Never copy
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
    paths.sort_by_cached_key(|p| {
        (
            !p.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("KR_Skills"),
            p.to_owned(),
        )
    });
    let baseline = root.join("translations/baseline.json");
    let previous: HashMap<String, (String, String)> = if baseline.exists() {
        serde_json::from_slice(&fs::read(&baseline)?)?
    } else {
        HashMap::new()
    };
    let mut next = HashMap::with_capacity(previous.len());
    let mut changed = 0;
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
        let mut labels = vec![];
        for u in &rows {
            use sha2::{Digest, Sha256};
            let hash = |s: &str| format!("{:x}", Sha256::digest(s.as_bytes()));
            let key = hash(&format!("{}\n{}\n{}", c.game, rel.display(), u.label));
            let source = hash(&u.kr);
            let target = cn.get(&u.label).map(|s| hash(s)).unwrap_or_default();
            let old = previous.get(&key);
            let stale =
                !target.is_empty() && old.is_some_and(|(a, b)| a != &source && b == &target);
            if stale {
                changed += 1
            }
            if target.is_empty() || stale {
                labels.push(u.label.clone())
            }
            next.insert(
                key,
                if stale {
                    old.unwrap().clone()
                } else {
                    (source, target)
                },
            );
        }
        if !labels.is_empty() {
            total += labels.len();
            files.push(json!({"name":src,"count":labels.len(),"labels":labels}))
        }
    }
    write(&baseline, &serde_json::to_vec(&next)?)?;
    let mut out = json!({"files":files,"count":total,"changed":changed,"skipped":skipped,"active":packages::active(c),"message":format!("发现 {total} 项待处理，其中原文更新 {changed} 项，跳过 {skipped} 份异常文件")});
    save(&root.join("translations/details.json"), &out)?;
    for file in out["files"].as_array_mut().unwrap() {
        file.as_object_mut().unwrap().remove("labels");
    }
    save(&root.join("translations/gaps.json"), &out)?;
    Ok(out)
}
fn prepare_with(
    c: &Config,
    id: &str,
    dict: &workbench::Dictionary,
    legacy: bool,
    labels: &[String],
) -> Result<workbench::Project> {
    let (originals, local) = sources(c)?;
    ensure!(id.split(['\\', '/']).all(|s| name(s).is_ok()), "路径无效");
    let path = originals.join(id);
    plain(&path)?;
    let known = reference(&identify(Path::new(id))?, &local)?;
    let mut p = workbench::parse_with(&path, c, dict, legacy)?;
    let labels = labels.iter().collect::<std::collections::HashSet<_>>();
    p.rows.retain(|u| {
        if labels.contains(&u.label) {
            return true;
        }
        if let (Some(cn), Some(cell)) = (known.get(&u.label), p.doc.pointer_mut(&u.path)) {
            *cell = json!(cn);
        }
        false
    });
    ensure!(!p.rows.is_empty(), "该文件已经补齐，请重新扫描");
    Ok(p)
}
#[derive(Serialize, Deserialize)]
struct Item {
    name: String,
    #[serde(default)]
    labels: Vec<String>,
}
#[derive(Serialize, Deserialize)]
struct Plan {
    base: PathBuf,
    active: String,
    game: String,
    items: Vec<Item>,
    gap: bool,
}
fn plan(root: &Path, c: &Config, a: &Value) -> Result<Plan> {
    let active = packages::active(c);
    let game = c.game.clone();
    if a["id"] == "resume" {
        let queue: Plan = serde_json::from_slice(&fs::read(root.join("translations/queue.json"))?)?;
        ensure!(
            queue.game == game && queue.active == active,
            "游戏或汉化已改变，请重新选择翻译范围"
        );
        return Ok(queue);
    }
    if a["id"] == "directory" || a["id"] == "full" {
        let base = if a["id"] == "directory" {
            choose("directory", c, root)?
        } else {
            lang(c)?
                .parent()
                .unwrap()
                .join("Assets/Resources_moved/Localize")
                .join(name(&c.lang)?)
        };
        plain(&base)?;
        let mut items = vec![];
        let mut paths = std::collections::HashSet::new();
        for e in packages::files(&base).filter(|e| {
            e.path()
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("json"))
        }) {
            let rel = e.path().strip_prefix(&base)?;
            let file = e.file_name().to_string_lossy();
            if ["kr", "jp", "en"]
                .iter()
                .any(|l| *l != c.lang && file.starts_with(&format!("{}_", l.to_uppercase())))
            {
                continue;
            }
            let raw = file
                .strip_prefix(&format!("{}_", c.lang.to_uppercase()))
                .unwrap_or(&file);
            ensure!(
                paths.insert(rel.with_file_name(raw).to_string_lossy().to_lowercase()),
                "输出路径重复，请只选择一个原文语种目录"
            );
            items.push(Item {
                name: rel.display().to_string(),
                labels: vec![],
            })
        }
        items.sort_by(|a, b| a.name.cmp(&b.name));
        return Ok(Plan {
            base,
            game,
            active,
            items,
            gap: false,
        });
    }
    let report = read(&root.join("translations/details.json"))?;
    ensure!(report["active"] == active, "当前汉化已改变，请重新扫描");
    let ids = a["files"]
        .as_array()
        .context("请选择待翻译文件")?
        .iter()
        .filter_map(Value::as_str)
        .collect::<std::collections::HashSet<_>>();
    let mut items: Vec<Item> = serde_json::from_value(report["files"].clone())?;
    items.retain(|e| ids.contains(e.name.as_str()));
    ensure!(items.len() == ids.len(), "请重新扫描");
    Ok(Plan {
        base: sources(c)?.0,
        game,
        active,
        items,
        gap: true,
    })
}
pub fn batch(root: &Path, c: &Config, a: &Value, j: &Job) -> Result<Value> {
    let queue = plan(root, c, a)?;
    ensure!(!queue.items.is_empty(), "未选择可用的原文文件");
    j.set("提取多语术语", 0);
    let dict = workbench::Dictionary::new(c);
    j.check()?;
    let legacy = workbench::legacy(root)?;
    let prepare = |i: usize| -> Result<Option<workbench::Project>> {
        let item = &queue.items[i];
        if queue.gap {
            return Ok(Some(prepare_with(
                c,
                &item.name,
                &dict,
                legacy,
                &item.labels,
            )?));
        }
        ensure!(
            item.name.split(['\\', '/']).all(|s| name(s).is_ok()),
            "文件路径无效"
        );
        let path = queue.base.join(&item.name);
        plain(&path)?;
        let mut p = match workbench::parse_with(&path, c, &dict, legacy) {
            Ok(p) => p,
            Err(e) if e.to_string() == "没有识别到可翻译的字段" => return Ok(None),
            Err(e) => return Err(e),
        };
        if !p.relative.contains(['\\', '/']) {
            p.relative = Path::new(&item.name)
                .with_file_name(&p.file)
                .display()
                .to_string()
        }
        Ok(Some(p))
    };
    if a["online"] != true {
        let p = prepare(0)?.context("没有可翻译条目")?;
        workbench::remember(root, &p)?;
        return Ok(workbench::present(&p));
    }
    let checkpoint = root.join("translations/queue.json");
    save(&checkpoint, &queue)?;
    let mut pool = workbench::scheduler::Pool::new(c)?;
    let mut planner = workbench::planning::Planner::default();
    for i in 0..queue.items.len() {
        j.check()?;
        j.set(
            &format!("整理专名与章节上下文 {}/{}", i + 1, queue.items.len()),
            0,
        );
        if let Some(p) = prepare(i)? {
            planner.collect(&p)
        }
    }
    let names = planner.resolve(root, c, j, &mut pool)?;
    let prepared = |i| -> Result<_> {
        let mut project = prepare(i)?;
        if let Some(p) = &mut project {
            names.apply(p)
        }
        Ok(project)
    };
    let (outputs, issues, project) = workbench::scheduler::stream_with_pool(
        &mut pool,
        root,
        c,
        j,
        queue.items.len(),
        prepared,
        |rx| {
            let mut outputs = Vec::new();
            let mut issues = 0;
            let mut current: Option<(usize, workbench::Project)> = None;
            for (i, p) in rx {
                #[cfg(test)]
                if root.join("trace").is_dir() {
                    save(
                        &root.join("trace").join(&p.relative),
                        &workbench::present(&p),
                    )?;
                }
                let invalid = p
                    .rows
                    .iter()
                    .any(|u| !u.issues.is_empty() || u.cn.is_empty());
                if invalid {
                    issues += 1
                } else {
                    workbench::export_project(root, &p)?;
                    outputs.push(p.relative.clone())
                }
                if (issues == 0 && current.as_ref().is_none_or(|(k, _)| i > *k))
                    || (invalid && (issues == 1 || i < current.as_ref().unwrap().0))
                {
                    current = Some((i, p))
                }
            }
            Ok((outputs, issues, current))
        },
    )?;
    j.check()?;
    let finished = outputs.len();
    workbench::publish(root, &outputs)?;
    if issues == 0 {
        fs::remove_file(checkpoint)?
    }
    let (_, p) = project.context("没有识别到可翻译的字段")?;
    workbench::remember(root, &p)?;
    let mut v = workbench::present(&p);
    v["message"] = json!(format!(
        "已导出 {finished} 份，{issues} 份待复核。修订后可继续任务"
    ));
    Ok(v)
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
    batch(
        root,
        &c,
        &json!({"files":["KR_Skills.json"]}),
        &Job::default(),
    )?;
    let p = workbench::load(root)?;
    assert_eq!(p.rows.len(), 1);
    assert_eq!(p.doc["dataList"][0]["name"], "保留名称");
    save(
        &root.join("LimbusCompany_Data/Assets/Resources_moved/Localize/kr/KR_Skills.json"),
        &json!({"dataList":[{"id":1,"name":"변경","desc":"[SuperCoin]"}]}),
    )?;
    for _ in 0..2 {
        let new = scan(root, &c, &Job::default())?;
        assert_eq!(new["changed"], 1);
        assert_eq!(new["count"], 2);
    }
    Ok(())
}
