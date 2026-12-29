use super::*;
const COLORS: [&str; 12] = [
    "d4dfe8", "ffefb4", "ffef23", "cf0000", "293b95", "5bffde", "6e44a6", "ff9500", "a60000",
    "f1cb8a", "8b9c15", "b38c65",
];
fn sin(key: &str) -> Option<&'static str> {
    Some(match key {
        "CRIMSON" => "f35b50",
        "SCARLET" => "ff954c",
        "AMBER" => "f9ca49",
        "SHAMROCK" => "86cf64",
        "AZURE" => "60c9ea",
        "INDIGO" => "748bff",
        "VIOLET" => "be84ed",
        _ => return None,
    })
}
static COLOR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)</?color(?:=[^<>]+)?>").unwrap());
static ID: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:^|[^0-9])([0-9]{5,6})(?:$|[^0-9])").unwrap());
static TERMS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new("硬币威力|技能威力|基础威力|最终威力|拼点威力|攻击等级|防御等级|弱点分析|呼吸法|破裂|震颤|下回合|本回合|每回合|己方|敌方|自身|目标|重复使用|行动槽|混乱|沉沦|烧伤|振动|流血|充能|体力|理智值|不低于|不高于|大于等于|小于等于").unwrap()
});
fn tint(s: &str, hex: &str, rate: u8) -> String {
    if s.is_empty() || s.contains(['<', '{', '[']) || s.chars().count() > 160 {
        return s.to_owned();
    }
    if rate == 0 {
        return format!("<color=#{hex}>{s}</color>");
    }
    let color = u32::from_str_radix(hex, 16).unwrap_or(0xcccccc);
    let len = s.chars().count().max(2) as f64;
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if c.is_whitespace() {
            out.push(c);
            continue;
        }
        let t = (((i + 1) as f64 / len) * (rate as f64 / 4.)).min(1.);
        let rgb = [16, 8, 0].map(|shift| {
            let end = (color >> shift) & 255u32;
            (255. - (255 - end) as f64 * t).round() as u8
        });
        out.push_str(&format!(
            "<color=#{:02X}{:02X}{:02X}>{c}</color>",
            rgb[0], rgb[1], rgb[2]
        ));
    }
    out
}
fn change(v: &mut Value, new: String) -> usize {
    if v.as_str().is_none_or(|s| s == new) {
        return 0;
    }
    *v = json!(new);
    1
}
pub(super) fn bubble(r: &mut Value, a: &LocalStyle, idx: &Index) -> usize {
    let old = text(r, "dlg");
    if old.is_empty() || a.bubble == "original" {
        return 0;
    }
    let raw = COLOR.replace_all(old, "");
    let actor = ID
        .captures(text(r, "id"))
        .and_then(|cap| cap[1].parse::<i64>().ok())
        .and_then(|id| idx.people.get(&id).copied());
    let existing = COLOR
        .find(old)
        .and_then(|m| m.as_str().strip_prefix("<color=#"))
        .and_then(|s| s.strip_suffix('>'))
        .filter(|s| s.len() == 6 && s.bytes().all(|c| c.is_ascii_hexdigit()));
    let color = actor
        .and_then(|i| i.checked_sub(1))
        .and_then(|i| COLORS.get(i))
        .copied()
        .or(existing);
    let new = if a.bubble == "plain" {
        raw.into_owned()
    } else if let Some(color) = color {
        if raw.contains(['<', '[', '{']) {
            return 0;
        }
        tint(
            &raw,
            color,
            if a.bubble == "gradient" {
                a.bubble_rate
            } else {
                0
            },
        )
    } else {
        return 0;
    };
    change(&mut r["dlg"], new)
}
fn detail(s: &str, highlight: bool, normalize: bool) -> String {
    // Never insert marks inside an existing tag, reference token or placeholder.
    if s.contains(['<', '{']) || s.contains(']') != s.contains('[') {
        return s.to_owned();
    }
    let mut out = String::new();
    for segment in s.split_inclusive(']') {
        let (plain, code) = segment.split_at(segment.find('[').unwrap_or(segment.len()));
        let mut last = 0;
        for m in TERMS.find_iter(plain) {
            out.push_str(&plain[last..m.start()]);
            let word = m.as_str();
            let new = match word {
                "不低于" | "大于等于" if normalize => "≥",
                "不高于" | "小于等于" if normalize => "≤",
                _ => word,
            };
            if highlight && new == word {
                let hex = match word {
                    "烧伤" | "流血" => "f48364",
                    "沉沦" | "充能" => "63c6ef",
                    "破裂" | "呼吸法" => "92cf7f",
                    "震颤" | "振动" => "eac364",
                    "自身" | "目标" | "敌方" | "己方" => "f4eee6",
                    _ => "f4ce93",
                };
                out.push_str(&format!("<u><color=#{hex}>{new}</color></u>"))
            } else {
                out.push_str(new)
            }
            last = m.end();
        }
        out.push_str(&plain[last..]);
        out.push_str(code);
    }
    out
}
fn descriptions(v: &mut Value, style: bool, normalize: bool) -> usize {
    match v {
        Value::Array(a) => a
            .iter_mut()
            .map(|r| descriptions(r, style, normalize))
            .sum(),
        Value::Object(o) => o
            .iter_mut()
            .map(|(k, v)| {
                if matches!(
                    k.as_str(),
                    "desc" | "summary" | "simpleDesc" | "abilityDesc"
                ) && v.is_string()
                {
                    let next = detail(v.as_str().unwrap(), style, normalize);
                    change(v, next)
                } else {
                    descriptions(v, style, normalize)
                }
            })
            .sum(),
        _ => 0,
    }
}
pub(super) fn decorate(
    n: &str,
    row: &mut Value,
    a: &LocalStyle,
    idx: &Index,
    missing: &mut HashSet<i64>,
) -> usize {
    let n = n.to_ascii_lowercase();
    let mut changes = 0;
    let ego = n.starts_with("egos") || n.starts_with("skills_ego");
    let skill = n.starts_with("skills_personality");
    let styled = if n.starts_with("egogift") {
        a.gifts
    } else if n.starts_with("bufs") || n.starts_with("battlekeywords") {
        a.buffs
    } else {
        a.details
    };
    if styled || a.replacements {
        changes += descriptions(row, styled, a.replacements);
    }
    if let Some(id) = row["id"].as_i64() {
        if ego && a.ego && row["name"].is_string() {
            let new = tint(text(row, "name"), "e7c18c", a.skill_rate);
            changes += change(&mut row["name"], new);
        }
        if (skill && a.skills) || (ego && a.ego) {
            if let Some(levels) = row.get_mut("levelList").and_then(Value::as_array_mut) {
                for lv in levels {
                    let tier = lv["level"].as_i64().unwrap_or(1);
                    let ty = idx
                        .skills
                        .get(&id)
                        .and_then(|s| s.range(..=tier).next_back())
                        .map(|(_, s)| s.as_str());
                    if ty == Some("NEUTRAL") {
                        continue;
                    }
                    if let Some(hex) = ty.and_then(sin).or(ego.then_some("e7c18c")) {
                        let name = tint(text(lv, "name"), hex, a.skill_rate);
                        if lv["name"].is_string() {
                            changes += change(&mut lv["name"], name);
                        }
                    } else if skill {
                        missing.insert(id);
                    }
                }
            }
        }
    }
    changes
}
pub(super) fn tips(items: &mut Vec<Value>) -> Result<usize> {
    // Preserve IDs and original hints; each build assigns a new rotation locally.
    let data: Value = serde_json::from_str(
        include_str!("../../resources/llc/loadingText.json").trim_start_matches('\u{feff}'),
    )?;
    let lines = data["loadingTexts"]
        .as_array()
        .context("缺少零协会加载文本")?;
    ensure!(!lines.is_empty(), "零协会加载文本为空");
    let start = stamp() as usize % lines.len();
    let mut n = 0;
    for (i, row) in items.iter_mut().enumerate() {
        if let (Some(tip), Some(v)) = (
            lines[(start + i * 37) % lines.len()].as_str(),
            row.get_mut("content"),
        ) {
            if let Some(s) = v.as_str() {
                let msg = format!("{s}\n\n<size=85%><color=#ECCCA3>{tip}</color></size>");
                n += change(v, msg)
            }
        }
    }
    Ok(n)
}
#[test]
fn protected() {
    assert_eq!(detail("自身[目标]", false, true), "自身[目标]");
    assert!(detail("自身[目标]", true, false).ends_with("[目标]"));
    assert_eq!(tint("{0}", "ffffff", 4), "{0}");
}
