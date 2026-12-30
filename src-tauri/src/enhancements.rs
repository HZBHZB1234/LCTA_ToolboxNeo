//! All inputs are local. Only write the staged language directory.
use super::*;
use regex::Regex;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::LazyLock;
mod description;
mod event_text;
mod events;
mod style;
static COLOR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)</?color(?:=[^<>]+)?>").unwrap());
pub fn validate(c: &Config) -> Result<()> {
    let a = &c.style;
    ensure!(
        matches!(
            a.bubble.as_str(),
            "original" | "plain" | "color" | "gradient"
        ) && (1..=10).contains(&a.skill_rate)
            && (1..=10).contains(&a.bubble_rate),
        "请检查气泡样式和渐变强度"
    );
    Ok(())
}
#[derive(Default)]
struct Index {
    events: HashMap<i64, Value>,
    conflicts: HashSet<i64>,
    skills: HashMap<i64, BTreeMap<i64, String>>,
    people: HashMap<i64, usize>,
    labels: event_text::Language,
    gift_keys: HashMap<i64, i64>,
    voices: BTreeMap<String, String>,
    ambiguous: HashSet<String>,
    bubbles: HashSet<String>,
}
fn rows(v: &Value) -> &[Value] {
    v["dataList"].as_array().map_or(&[], Vec::as_slice)
}
fn text<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("")
}
fn table(n: &str) -> bool {
    n.contains("choice-event")
        || n.starts_with("personality-skill-")
        || n.starts_with("personality-")
        || n.starts_with("ego-gift")
        || n.starts_with("ego-skill")
        || n.starts_with("skill-ego")
}
impl Index {
    fn ingest(&mut self, n: &str, v: Value) {
        for row in v["list"].as_array().into_iter().flatten() {
            let Some(id) = row["id"].as_i64() else {
                continue;
            };
            if n.contains("choice-event") {
                // Battle tables can omit eventType but still provide the actual roll.
                if row.get("eventType").is_none()
                    && !row["personalityEvent"]["judgement"].is_object()
                {
                    continue;
                }
                if self
                    .events
                    .insert(id, row.clone())
                    .is_some_and(|r| r != *row)
                {
                    self.conflicts.insert(id);
                }
            } else if let Some(levels) = row["skillData"].as_array() {
                for level in levels {
                    if let Some(a) = level["attributeType"].as_str() {
                        self.skills
                            .entry(id)
                            .or_default()
                            .insert(level["gaksungLevel"].as_i64().unwrap_or(1), a.to_owned());
                    }
                }
            } else if let Some(ch) = row["characterId"].as_u64() {
                self.people.insert(id, ch as usize);
            } else if n.starts_with("ego-gift") {
                let local = row["upgradeDataList"]
                    .as_array()
                    .and_then(|ls| ls.iter().find(|x| x["upgradeLevel"] == 0))
                    .and_then(|x| x["localizeID"].as_i64())
                    .unwrap_or(id);
                if n.contains("mirror") || !self.gift_keys.contains_key(&id) {
                    self.gift_keys.insert(id, local);
                }
            }
        }
    }
    fn static_data(&mut self, root: &Path, c: &Config, j: &Job) -> Result<String> {
        j.set("读取游戏静态表", 64);
        if let Ok(bundle) = bundles::static_bundle(root, c) {
            let files = unity::read(&bundle)?;
            ensure!(
                files.iter().any(|(n, _)| n == "static-data-info"),
                "无法验证游戏静态表"
            );
            for (n, bytes) in files {
                j.check()?;
                if table(&n) {
                    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
                    self.ingest(&n, serde_json::from_slice(bytes)?);
                }
            }
            return Ok("Unity 缓存".into());
        }
        let dir = lang(c)?
            .parent()
            .unwrap()
            .join("Assets/Resources_moved/StaticData");
        plain(&dir)?;
        ensure!(dir.is_dir(), "未找到游戏静态表");
        for e in packages::files(&dir) {
            j.check()?;
            let p = e.path();
            if p.extension().is_some_and(|x| x == "json") {
                if let Some(n) = p.file_stem().and_then(|x| x.to_str()).filter(|n| table(n)) {
                    self.ingest(n, read(p)?)
                }
            }
        }
        ensure!(
            !self.skills.is_empty() || !self.events.is_empty(),
            "未找到可用静态表"
        );
        Ok("本地解包目录".into())
    }
    fn language(&mut self, dir: &Path, j: &Job, a: &LocalStyle) -> Result<()> {
        for e in packages::files(dir) {
            j.check()?;
            let p = e.path();
            let n = e.file_name().to_string_lossy();
            if !n.ends_with(".json") {
                continue;
            }
            if a.events && self.labels.load(&n, p)? {
                continue;
            }
            if !a.voices {
                continue;
            }
            let voice = p
                .parent()
                .and_then(Path::file_name)
                .is_some_and(|s| s.eq_ignore_ascii_case("PersonalityVoiceDlg"));
            if !voice && !n.starts_with("BattleSpeechBubbleDlg") {
                continue;
            }
            for r in rows(&read(p)?) {
                if let Some(id) = r["id"].as_str() {
                    if voice {
                        let dlg = text(r, "dlg");
                        if !dlg.trim().is_empty()
                            && (id.starts_with("battle_") || id.starts_with("choice_"))
                            && self
                                .voices
                                .insert(id.to_owned(), dlg.to_owned())
                                .is_some_and(|old| old != dlg)
                        {
                            self.ambiguous.insert(id.to_owned());
                        }
                    } else {
                        self.bubbles.insert(id.to_owned());
                    }
                }
            }
        }
        Ok(())
    }
}
fn needs_static_data(a: &LocalStyle) -> bool {
    a.skills || a.ego || a.events || matches!(a.bubble.as_str(), "color" | "gradient")
}

#[derive(Default)]
struct Changes {
    count: usize,
    added: usize,
    main_bubbles: bool,
    events: events::Counts,
    missing: HashSet<i64>,
}

impl Changes {
    fn merge(&mut self, file: Self) {
        self.count += file.count;
        self.added += file.added;
        self.main_bubbles |= file.main_bubbles;
        self.events.descriptions += file.events.descriptions;
        self.events.labels_only += file.events.labels_only;
        self.events.skipped += file.events.skipped;
        self.missing.extend(file.missing);
    }
}

fn apply_file(
    n: &str,
    path: &Path,
    battle: Option<&style::BattleText>,
    a: &LocalStyle,
    idx: &Index,
    j: &Job,
) -> Result<Changes> {
    let mut changes = Changes::default();
    let mut v = read(path)?;
    ensure!(v.is_object(), "语言 JSON 顶层应为对象 {}", path.display());
    let Some(items) = v.get_mut("dataList").and_then(Value::as_array_mut) else {
        return Ok(changes);
    };
    if n.starts_with("BattleSpeechBubbleDlg") {
        if n == "BattleSpeechBubbleDlg.json" {
            changes.main_bubbles = true;
            if a.voices {
                for (id, dlg) in &idx.voices {
                    if !idx.bubbles.contains(id) && !idx.ambiguous.contains(id) {
                        items.push(json!({"id":id,"dlg":dlg}));
                        changes.count += 1;
                        changes.added += 1;
                    }
                }
            }
        }
        for r in items {
            changes.count += style::bubble(r, a, idx);
        }
    } else if n.starts_with("ActionEvents") {
        for r in items {
            changes.count += events::annotate(r, idx, &mut changes.events);
        }
    } else if n == "BattleHint.json" {
        changes.count += style::tips(items)?;
    } else if n == "LoginUIText.json" {
        for r in items {
            if r["id"] == "loginui_loading_battlehint" {
                r["content"] = json!("你知道吗？");
                changes.count += 1;
            }
        }
    } else if let Some(style) = battle {
        for r in items {
            changes.count += style.decorate(r, idx, &mut changes.missing);
        }
    }
    if changes.count > 0 {
        j.check()?;
        save(path, &v)?;
    }
    Ok(changes)
}

pub fn apply(root: &Path, dir: &Path, c: &Config, j: &Job) -> Result<Value> {
    validate(c)?;
    let a = &c.style;
    let mut idx = Index::default();
    let mut warnings = vec![];
    let mut source = String::new();
    if needs_static_data(a) {
        match idx.static_data(root, c, j) {
            Ok(v) => source = v,
            Err(e) => {
                j.check()?;
                idx = Index::default();
                warnings.push(format!("{e}，已保留缺少依据的文本"))
            }
        }
    }
    if a.events || a.voices {
        idx.language(dir, j, a)?;
    }
    let mut plan = Vec::new();
    if !(a.events
        || a.voices
        || a.tips
        || a.bubble != "original"
        || a.details
        || a.skills
        || a.gifts
        || a.buffs
        || a.ego
        || a.replacements
        || c.highlight
        || c.spacing)
    {
        return Ok(json!({"changed":0}));
    }
    for e in packages::files(dir) {
        j.check()?;
        let n = e.file_name().to_string_lossy().to_string();
        let lower = n.to_ascii_lowercase();
        if !lower.ends_with(".json") {
            continue;
        }
        let battle = style::BattleText::for_file(&lower, c);
        if (a.events && n.starts_with("ActionEvents"))
            || ((a.voices || a.bubble != "original") && n.starts_with("BattleSpeechBubbleDlg"))
            || (a.tips && matches!(n.as_str(), "BattleHint.json" | "LoginUIText.json"))
            || battle.is_some()
        {
            plan.push((n, e.into_path(), battle))
        }
    }
    // Finish indexing before any file changes. Workers only share the
    // immutable index and merge counters after saving their own file.
    let results = Mutex::new((Changes::default(), 0usize));
    staging::for_each(&plan, j, |(name, path, battle)| {
        let file = apply_file(name, path, battle.as_ref(), a, &idx, j)?;
        let mut state = results.lock().unwrap();
        let (changes, done) = &mut *state;
        changes.merge(file);
        *done += 1;
        j.set(
            &format!("应用本地增强 · {done}/{}", plan.len()),
            70 + (*done * 24 / plan.len()) as u32,
        );
        Ok(())
    })?;
    let Changes {
        mut count,
        mut added,
        main_bubbles,
        events: event_counts,
        missing,
    } = results.into_inner().unwrap().0;
    j.check()?;
    if a.voices && !main_bubbles && !idx.voices.is_empty() {
        let mut items = vec![];
        for (id, dlg) in &idx.voices {
            if !idx.bubbles.contains(id) && !idx.ambiguous.contains(id) {
                let mut row = json!({"id":id,"dlg":dlg});
                style::bubble(&mut row, a, &idx);
                items.push(row);
                added += 1;
                count += 1;
            }
        }
        if !items.is_empty() {
            save(
                &dir.join("BattleSpeechBubbleDlg.json"),
                &json!({"dataList":items}),
            )?;
        }
    }
    let events::Counts {
        descriptions,
        labels_only,
        skipped,
    } = event_counts;
    if !missing.is_empty() {
        warnings.push(format!("{} 个技能缺少属性", missing.len()))
    }
    let report = json!({
        "changed": count, "source": source, "options": descriptions,
        "labelsOnly": labels_only, "skipped": skipped, "voices": added,
        "missingSkills": missing.len(), "warning": warnings.join(" · ")
    });
    Ok(report)
}
#[cfg(test)]
mod tests;
