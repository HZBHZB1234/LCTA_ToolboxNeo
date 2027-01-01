//! Scan missing and changed fields against the last source snapshot. Never copy
//! untranslated original text into the active translation without review.
use super::*;
use neo_translation::{align_with, references, scope::useful_reference};
use std::collections::HashMap;

fn scope(root: &Path, c: &Config) -> Value {
    let active = packages::active(c);
    let build = lang(c)
        .ok()
        .and_then(|dir| {
            dir.parent()
                .map(|p| p.join("StreamingAssets/aa/catalog.hash"))
        })
        .and_then(|p| fs::read_to_string(p).ok());
    let exclusions = workbench::exclusions(root).map(|r| r.revision).ok();
    json!({"game":c.game,"active":active,"build":build,"exclusions":exclusions})
}
fn scoped(root: &Path, c: &Config, file: &str) -> Option<Value> {
    let v = read(&root.join("translations").join(file)).ok()?;
    (v["scope"] == scope(root, c)).then_some(v)
}
pub fn current_report(root: &Path, c: &Config) -> Option<Value> {
    scoped(root, c, "gaps.json")
}
pub fn resumable(root: &Path, c: &Config) -> bool {
    scoped(root, c, "queue.json").is_some()
}
pub fn remember_draft(root: &Path, c: &Config) -> Result<()> {
    let file = root.join("translations/draft-scope.json");
    let prev = read(&file).unwrap_or_default();
    save(
        &file,
        &json!({"scope":scope(root,c),"previous":prev["scope"]}),
    )
}
pub fn swap_draft(root: &Path, c: &Config) -> Result<()> {
    let file = root.join("translations/draft-scope.json");
    let old = read(&file)?;
    ensure!(
        old["previous"] == scope(root, c),
        "上一份草稿属于其他游戏或汉化包"
    );
    save(
        &file,
        &json!({"scope":old["previous"],"previous":old["scope"]}),
    )
}
pub fn bind_export(root: &Path, c: &Config) -> Result<()> {
    let manifest = root.join("translations/selection.json");
    ensure!(manifest.is_file(), "没有可合并的译文");
    save(
        &root.join("translations/export-scope.json"),
        &json!({"scope":scope(root,c),"selection":read(&manifest)?}),
    )
}
pub fn can_apply(root: &Path, c: &Config) -> bool {
    scoped(root, c, "export-scope.json").is_some_and(|v| {
        read(&root.join("translations/selection.json")).is_ok_and(|a| a == v["selection"])
    })
}
pub fn generated(root: &Path, c: &Config) -> Result<String> {
    let meta = scoped(root, c, "generated.json").context("语言包或游戏版本已改变，请重新补译")?;
    ensure!(
        scoped(root, c, "export-scope.json").is_some_and(|v| v["selection"] == meta["selection"]),
        "导出的译文已更新，请重新生成"
    );
    let id = name(meta["id"].as_str().context("缺少生成记录")?)?;
    ensure!(
        root.join("translations/bases").join(id).is_dir(),
        "未找到生成的语言包"
    );
    Ok(id.to_owned())
}
pub fn generate(root: &Path, c: &Config, j: &Job) -> Result<Value> {
    ensure!(can_apply(root, c), "当前导出与活跃汉化不匹配，请重新补译");
    let before = scope(root, c);
    let src = packages::original(root, c)?;
    let bases = root.join("translations/bases");
    fs::create_dir_all(&bases)?;
    let temp = tempfile::tempdir_in(&bases)?;
    j.set("合并到当前汉化副本", 94);
    packages::copy_tree(&src, temp.path(), j)?;
    let count = workbench::deploy_output(root, temp.path(), j)?;
    j.check()?;
    ensure!(before == scope(root, c), "当前汉化已改变，请重新补译");
    let id = format!("Patch_{}", stamp());
    fs::rename(temp.path(), bases.join(&id))?;
    save(
        &root.join("translations/generated.json"),
        &json!({"scope":before,"id":id,"selection":read(&root.join("translations/selection.json"))?}),
    )?;
    Ok(json!({"message":format!("已合并 {count} 份译文并生成完整汉化包，可直接启用")}))
}
pub fn check_draft(root: &Path, c: &Config) -> Result<()> {
    ensure!(
        scoped(root, c, "draft-scope.json").is_some(),
        "草稿与当前汉化不匹配，请重新打开原文"
    );
    Ok(())
}
fn sources(root: &Path, c: &Config) -> Result<(PathBuf, PathBuf)> {
    let originals = game_originals(c)?.join("kr");
    let active = packages::active(c);
    ensure!(!active.is_empty(), "请先启用汉化包");
    let local = packages::original(root, c)?;
    ensure!(local.is_dir(), "先在汉化管理选择已安装的中文语言包");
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
    Ok(references(&chinese))
}
pub fn scan(root: &Path, c: &Config, j: &Job) -> Result<Value> {
    let rules = workbench::exclusions(root)?;
    let (originals, local) = sources(root, c)?;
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
    use sha2::{Digest, Sha256};
    let start = scope(root, c);
    let baseline = root.join("translations/baselines").join(format!(
        "{:x}.json",
        Sha256::digest(format!("{}\n{}", c.game, packages::active(c)).as_bytes())
    ));
    fs::create_dir_all(baseline.parent().unwrap())?;
    ensure!(!paths.is_empty(), "未找到可用的游戏原文");
    let previous: HashMap<String, (String, String)> = if baseline.exists() {
        serde_json::from_slice(&fs::read(&baseline)?)?
    } else {
        HashMap::new()
    };
    let mut next = HashMap::new();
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
        if rules.for_file(&rel.to_string_lossy()).excluded {
            continue;
        }
        let Ok(data) = read(path) else {
            skipped += 1;
            continue;
        };
        let rows = align_with(&rules, &rel.to_string_lossy(), &data, "kr", &[]);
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
            let target = cn
                .get(&u.label)
                .filter(|s| useful_reference(s))
                .map(|s| hash(s))
                .unwrap_or_default();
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
            files.push(json!({"name":src,"count":labels.len(),"labels":labels,"stamp":file_stamp(path,&local.join(&rel))?}))
        }
    }
    ensure!(start == scope(root, c), "汉化包已切换，请重新扫描");
    write(&baseline, &serde_json::to_vec(&next)?)?;
    let mut out = json!({"scope":start,"files":files,"count":total,"changed":changed,"skipped":skipped,"active":packages::active(c),"message":format!("发现 {total} 项待处理，其中原文更新 {changed} 项，跳过 {skipped} 份异常文件")});
    save(&root.join("translations/details.json"), &out)?;
    for file in out["files"].as_array_mut().unwrap() {
        file.as_object_mut().unwrap().remove("stamp");
        file.as_object_mut().unwrap().remove("labels");
    }
    save(&root.join("translations/gaps.json"), &out)?;
    Ok(out)
}
// Start with the new game's shape. Preserve pack-only fields and rows (for
// instance extra speech IDs), without changing any JSON pointer used by the
// translator. Only pair records with unique IDs, never zip by row number.
fn keep_extras(fresh: &mut Value, local: &Value) {
    match (fresh, local) {
        (Value::Object(to), Value::Object(from)) => {
            for (key, value) in from {
                if let Some(child) = to.get_mut(key) {
                    keep_extras(child, value);
                } else {
                    to.insert(key.clone(), value.clone());
                }
            }
        }
        (Value::Array(to), Value::Array(from)) => {
            let Some(key) = ["id", "level"].into_iter().find(|k| {
                from.iter()
                    .chain(to.iter())
                    .all(|v| v[*k].is_string() || v[*k].is_number())
            }) else {
                return;
            };
            let mut index: HashMap<String, Option<usize>> = HashMap::new();
            for (i, row) in to.iter().enumerate() {
                index
                    .entry(row[key].to_string())
                    .and_modify(|v| *v = None)
                    .or_insert(Some(i));
            }
            let mut counts = HashMap::new();
            for row in from {
                *counts.entry(row[key].to_string()).or_insert(0usize) += 1;
            }
            for row in from {
                let id = row[key].to_string();
                match index.get(&id) {
                    Some(Some(i)) if counts[&id] == 1 => keep_extras(&mut to[*i], row),
                    None => to.push(row.clone()),
                    _ => {}
                }
            }
        }
        _ => {}
    }
}
fn prepare_with(
    root: &Path,
    c: &Config,
    id: &str,
    dict: &workbench::Dictionary,
    legacy: bool,
    labels: &[String],
) -> Result<workbench::Project> {
    let (originals, local) = sources(root, c)?;
    ensure!(id.split(['\\', '/']).all(|s| name(s).is_ok()), "路径无效");
    let path = originals.join(id);
    plain(&path)?;
    let relative = identify(Path::new(id))?;
    let existing = local.join(&relative);
    let original_doc = if existing.is_file() {
        plain(&existing)?;
        Some(read(&existing)?)
    } else {
        None
    };
    let known = original_doc.as_ref().map(references).unwrap_or_default();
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
    if let Some(old) = original_doc {
        keep_extras(&mut p.doc, &old);
    }
    Ok(p)
}
fn file_stamp(src: &Path, local: &Path) -> Result<String> {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    hash.update(Sha256::digest(fs::read(src)?));
    if local.exists() {
        plain(local)?;
        hash.update(Sha256::digest(fs::read(local)?));
    }
    Ok(format!("{:x}", hash.finalize()))
}
#[derive(Serialize, Deserialize)]
struct Item {
    #[serde(default)]
    stamp: String,
    name: String,
    #[serde(default)]
    labels: Vec<String>,
}
#[derive(Serialize, Deserialize)]
struct Plan {
    scope: Value,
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
            queue.game == game && queue.active == active && queue.scope == scope(root, c),
            "游戏或汉化已改变，请重新选择翻译范围"
        );
        return Ok(queue);
    }
    if a["id"] == "directory" || a["id"] == "full" {
        let rules = workbench::exclusions(root)?;
        let base = if a["id"] == "directory" {
            choose("original_directory", c)?
        } else {
            localize::language_dir(c)?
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
            if rules.for_file(&rel.to_string_lossy()).excluded {
                continue;
            }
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
                stamp: String::new(),
                name: rel.display().to_string(),
                labels: vec![],
            })
        }
        items.sort_by(|a, b| a.name.cmp(&b.name));
        return Ok(Plan {
            scope: scope(root, c),
            base,
            game,
            active,
            items,
            gap: false,
        });
    }
    let report = read(&root.join("translations/details.json"))?;
    ensure!(
        report["scope"] == scope(root, c) && report["active"] == active,
        "当前汉化已改变，请重新扫描"
    );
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
        scope: scope(root, c),
        base: sources(root, c)?.0,
        game,
        active,
        items,
        gap: true,
    })
}
pub fn batch(root: &Path, c: &Config, a: &Value, j: &Job) -> Result<Value> {
    let queue = plan(root, c, a)?;
    if queue.gap {
        let (source, local) = sources(root, c)?;
        for item in &queue.items {
            j.check()?;
            ensure!(
                item.name.split(['\\', '/']).all(|s| name(s).is_ok()),
                "文件路径无效"
            );
            let src = source.join(&item.name);
            plain(&src)?;
            let original = local.join(identify(Path::new(&item.name))?);
            ensure!(
                file_stamp(&src, &original)? == item.stamp,
                "原文或汉化已更新，请重新扫描"
            );
        }
    }
    ensure!(!queue.items.is_empty(), "未选择可用的原文文件");
    j.set("提取多语术语", 0);
    let dict = workbench::Dictionary::with_rules(c, workbench::exclusions(root)?);
    j.check()?;
    let legacy = workbench::legacy(root)?;
    let prepare = |i: usize| -> Result<Option<workbench::Project>> {
        let item = &queue.items[i];
        if dict.rules.for_file(&item.name).excluded {
            return Ok(None);
        }
        if queue.gap {
            return Ok(Some(prepare_with(
                root,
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
        let p =
            match workbench::parse_relative(&path, c, &dict, legacy, Some(Path::new(&item.name))) {
                Ok(p) => p,
                Err(e) if e.to_string() == "没有识别到可翻译的字段" => return Ok(None),
                Err(e) => return Err(e),
            };
        Ok(Some(p))
    };
    if a["online"] != true {
        let p = (0..queue.items.len())
            .find_map(|i| prepare(i).transpose())
            .transpose()?
            .context("没有可翻译条目")?;
        workbench::remember(root, &p)?;
        remember_draft(root, c)?;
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
    let (outputs, issues, warnings, project) = workbench::scheduler::stream_with_pool(
        &mut pool,
        root,
        c,
        j,
        queue.items.len(),
        prepared,
        |rx| {
            let mut outputs = Vec::new();
            let mut issues = 0;
            let mut warnings = 0;
            let mut current: Option<(usize, workbench::Project)> = None;
            for (i, p) in rx {
                #[cfg(test)]
                if root.join("trace").is_dir() {
                    save(
                        &root.join("trace").join(&p.relative),
                        &workbench::present(&p),
                    )?;
                }
                warnings += p
                    .rows
                    .iter()
                    .filter(|u| {
                        neo_translation::highest(&u.issues)
                            == Some(neo_translation::Severity::Warning)
                    })
                    .count();
                let invalid = p.rows.iter().any(|u| {
                    neo_translation::highest(&u.issues) == Some(neo_translation::Severity::Error)
                        || u.cn.is_empty()
                });
                if invalid {
                    issues += 1
                } else {
                    let result = workbench::export_project(root, &p)?;
                    if let Some(extra) = result["audit"].as_array() {
                        warnings += extra
                            .iter()
                            .filter(|finding| {
                                !p.rows.iter().any(|u| {
                                    finding["field"] == u.label
                                        && neo_translation::highest(&u.issues)
                                            == Some(neo_translation::Severity::Warning)
                                })
                            })
                            .count();
                    }
                    outputs.push(p.relative.clone())
                }
                if (issues == 0 && current.as_ref().is_none_or(|(k, _)| i > *k))
                    || (invalid && (issues == 1 || i < current.as_ref().unwrap().0))
                {
                    current = Some((i, p))
                }
            }
            Ok((outputs, issues, warnings, current))
        },
    )?;
    j.check()?;
    let finished = outputs.len();
    ensure!(
        scope(root, c) == queue.scope,
        "游戏或活跃包已改变，未合并译文"
    );
    workbench::publish(root, &outputs)?;
    if finished > 0 {
        bind_export(root, c)?;
    }
    let auto = queue.gap && issues == 0 && finished == queue.items.len();
    if auto {
        generate(root, c, j)?;
    }
    if issues == 0 {
        fs::remove_file(checkpoint)?
    }
    let (_, p) = project.context("没有识别到可翻译的字段")?;
    workbench::remember(root, &p)?;
    remember_draft(root, c)?;
    let mut v = workbench::present(&p);
    v["message"] = json!(format!(
        "已导出 {finished} 份，{issues} 份待复核。修订后可继续任务"
    ));
    if auto {
        v["message"] = json!("补译完成，已生成完整汉化包，可直接启用");
    }
    v["batchResult"] =
        json!({"finished":finished,"issues":issues,"warnings":warnings,"generated":auto});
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
    assert!(batch(
        root,
        &c,
        &json!({"files":["KR_Skills.json"]}),
        &Job::default()
    )
    .is_err());
    for _ in 0..2 {
        let new = scan(root, &c, &Job::default())?;
        assert_eq!(new["changed"], 1);
        assert_eq!(new["count"], 2);
    }
    Ok(())
}

#[test]
fn generated_is_separate_and_bound_to_its_base() -> Result<()> {
    let t = tempfile::tempdir()?;
    let root = t.path();
    let c = Config {
        game: root.display().to_string(),
        ..Default::default()
    };
    let j = Job::default();
    fs::write(root.join("LimbusCompany.exe"), [])?;
    let lang = root.join("LimbusCompany_Data/lang");
    let base = lang.join("Current");
    save(
        &lang.join("config.json"),
        &json!({"lang":"Current","fontSize":30}),
    )?;
    save(
        &base.join("Other.json"),
        &json!({"dataList":[{"id":5,"name":"保留"}]}),
    )?;
    save(
        &base.join("Skills.json"),
        &json!({"dataList":[{"id":1,"name":"旧译"}]}),
    )?;
    save(
        &root.join("translations/output/Skills.json"),
        &json!({"dataList":[{"id":1,"name":"新译"}]}),
    )?;
    workbench::publish(root, &["Skills.json".to_owned()])?;
    bind_export(root, &c)?;
    generate(root, &c, &j)?;
    let dir = root.join("translations/bases").join(generated(root, &c)?);
    assert_eq!(
        read(&dir.join("Skills.json"))?["dataList"][0]["name"],
        "新译"
    );
    assert_eq!(
        read(&dir.join("Other.json"))?["dataList"][0]["name"],
        "保留"
    );
    assert_eq!(
        read(&base.join("Skills.json"))?["dataList"][0]["name"],
        "旧译"
    );
    assert_eq!(packages::active(&c), "Current");
    save(&lang.join("config.json"), &json!({"lang":"Changed"}))?;
    assert!(!can_apply(root, &c));
    assert!(generated(root, &c).is_err());
    assert!(generate(root, &c, &j).is_err());
    Ok(())
}
