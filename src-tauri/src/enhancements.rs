//! All inputs are local. Only write the staged language directory.
use super::*;
use regex::Regex;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::LazyLock;
mod events;
pub(crate) mod rules;
mod style;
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
    names: HashMap<i64, String>,
    gift_keys: HashMap<i64, (i64, String)>,
    gifts: HashMap<i64, String>,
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
                if row.get("eventType").is_none() {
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
                    self.gift_keys
                        .insert(id, (local, text(row, "attributeType").to_owned()));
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
    fn language(&mut self, dir: &Path, j: &Job) -> Result<()> {
        for e in packages::files(dir) {
            j.check()?;
            let p = e.path();
            let n = e.file_name().to_string_lossy();
            let voice = p
                .parent()
                .and_then(Path::file_name)
                .is_some_and(|s| s.eq_ignore_ascii_case("PersonalityVoiceDlg"));
            if !n.ends_with(".json")
                || !(voice
                    || n.starts_with("BattleSpeechBubbleDlg")
                    || n.starts_with("Personalities")
                    || n.to_lowercase().starts_with("egogift"))
            {
                continue;
            }
            for r in rows(&read(p)?) {
                if let Some(id) = r["id"].as_i64() {
                    if n.starts_with("Personalities") {
                        self.names.insert(
                            id,
                            format!("{} {}", text(r, "title"), text(r, "name"))
                                .trim()
                                .to_string(),
                        );
                    } else if !text(r, "name").is_empty() {
                        self.gifts.insert(id, text(r, "name").to_string());
                    }
                } else if let Some(id) = r["id"].as_str() {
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
pub fn apply(root: &Path, dir: &Path, c: &Config, j: &Job) -> Result<Value> {
    validate(c)?;
    let a = &c.style;
    let mut idx = Index::default();
    let mut warnings = vec![];
    let mut source = String::new();
    if a.skills || a.events || matches!(a.bubble.as_str(), "color" | "gradient") {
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
        idx.language(dir, j)?;
    }
    let mut count = 0usize;
    let mut added = 0;
    let mut skipped = 0;
    let mut checks = 0;
    let mut missing = HashSet::new();

    let mut main_bubbles = false;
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
        || a.replacements)
    {
        return Ok(json!({"changed":0}));
    }
    for e in packages::files(dir) {
        let n = e.file_name().to_string_lossy().to_string();
        if !n.ends_with(".json") {
            continue;
        }
        let lower = n.to_ascii_lowercase();
        if (a.events && n.starts_with("ActionEvents"))
            || ((a.voices || a.bubble != "original") && n.starts_with("BattleSpeechBubbleDlg"))
            || (a.tips && matches!(n.as_str(), "BattleHint.json" | "LoginUIText.json"))
            || ((a.skills || a.details || a.ego || a.gifts || a.buffs || a.replacements)
                && [
                    "skills",
                    "passive",
                    "egogift",
                    "bufs",
                    "battlekeywords",
                    "egos",
                    "ego-",
                    "ego.",
                    "ego_",
                ]
                .iter()
                .any(|k| lower.starts_with(k)))
        {
            plan.push((n, e.into_path()))
        }
    }
    let total = plan.len().max(1);
    for (i, (n, path)) in plan.into_iter().enumerate() {
        j.check()?;
        j.set(
            &format!("应用本地增强 · {}/{total}", i + 1),
            70 + (i * 24 / total) as u32,
        );
        let mut v = read(&path)?;
        let Some(items) = v["dataList"].as_array_mut() else {
            continue;
        };
        let before = count;
        if n.starts_with("BattleSpeechBubbleDlg") {
            if n == "BattleSpeechBubbleDlg.json" {
                main_bubbles = true;
                if a.voices {
                    for (id, dlg) in &idx.voices {
                        if !idx.bubbles.contains(id) && !idx.ambiguous.contains(id) {
                            items.push(json!({"id":id,"dlg":dlg}));
                            count += 1;
                            added += 1;
                        }
                    }
                }
            }
            for r in items {
                count += style::bubble(r, a, &idx);
            }
        } else if n.starts_with("ActionEvents") {
            for r in items {
                let (done, pass) = events::annotate(r, &idx);
                count += done;
                checks += done;
                skipped += pass;
            }
        } else if n == "BattleHint.json" {
            count += style::tips(items)?;
        } else if n == "LoginUIText.json" {
            for r in items {
                if r["id"] == "loginui_loading_battlehint" {
                    r["content"] = json!("你知道吗？");
                    count += 1;
                }
            }
        } else {
            for r in items {
                count += style::decorate(&n, r, a, &idx, &mut missing);
            }
        }
        if count != before {
            save(&path, &v)?;
        }
    }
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
    if skipped > 0 {
        warnings.push(format!("{skipped} 个选项保留原说明"))
    }
    if !missing.is_empty() {
        warnings.push(format!("{} 个技能缺少属性", missing.len()))
    }
    let report = json!({"changed":count,"source":source,"options":checks,"skipped":skipped,"voices":added,"missingSkills":missing.len(),"warning":warnings.join(" · ")});
    Ok(report)
}
#[cfg(test)]
mod tests;
