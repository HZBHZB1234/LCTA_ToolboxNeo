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
static ID: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:^|[^0-9])([0-9]{5,6})(?:$|[^0-9])").unwrap());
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
pub(super) struct BattleText {
    format: description::Format,
    coins: bool,
    ego: bool,
    skill: bool,
    rate: u8,
}

impl BattleText {
    pub fn for_file(n: &str, c: &Config) -> Option<Self> {
        let a = &c.style;
        let skills = n.starts_with("skills");
        let terms = if n.starts_with("egogift") {
            a.gifts
        } else if n.starts_with("bufs") || n.starts_with("battlekeywords") {
            a.buffs
        } else if skills
            || ["passive", "egos", "ego-", "ego.", "ego_"]
                .iter()
                .any(|k| n.starts_with(k))
        {
            a.details
        } else {
            return None;
        };
        let format = description::Format {
            terms,
            comparisons: a.replacements,
            numbers: c.highlight,
            spacing: c.spacing
                && (skills || n.starts_with("passive") || n.starts_with("battlekeywords")),
        };
        let ego = a.ego && (n.starts_with("egos") || n.starts_with("skills_ego"));
        let skill = a.skills && n.starts_with("skills_personality");
        (format.enabled() || ego || skill).then_some(Self {
            format,
            coins: skills && a.details,
            ego,
            skill,
            rate: a.skill_rate,
        })
    }

    pub fn decorate(&self, row: &mut Value, idx: &Index, missing: &mut HashSet<i64>) -> usize {
        let mut changes = 0;
        if self.format.enabled() {
            changes += self.format.apply(row);
        }
        if !self.ego && !self.skill && !self.coins {
            return changes;
        }
        let id = row["id"].as_i64();
        let attrs = id.and_then(|id| idx.skills.get(&id));
        if self.ego {
            changes += names(row, Some("e7c18c"), self.rate, true);
        }
        if let Some(levels) = row.get_mut("levelList").and_then(Value::as_array_mut) {
            for lv in levels.iter_mut().filter(|lv| lv.is_object()) {
                if self.coins {
                    changes += empty_coins(lv);
                }
                if !self.ego && !self.skill {
                    continue;
                }
                let tier = lv["level"].as_i64().unwrap_or(1);
                let ty = attrs
                    .and_then(|s| s.range(..=tier).next_back())
                    .map(|(_, s)| s.as_str());
                let hex = match ty {
                    Some("NEUTRAL") => None,
                    _ => ty.and_then(sin).or(self.ego.then_some("e7c18c")),
                };
                if self.skill && hex.is_none() && ty != Some("NEUTRAL") {
                    if let Some(id) = id {
                        missing.insert(id);
                    }
                }
                changes += names(lv, hex, self.rate, self.ego);
            }
        }
        changes
    }
}

// FL gives targeted E.G.O a red-to-white warning instead of its ordinary sin tint.
fn warning(s: &str) -> String {
    use std::fmt::Write;
    let text = format!("! {s} !");
    let len = text.chars().count() as f64;
    let mut i = 0;
    description::segments(&text, |out, run| {
        for ch in run.chars() {
            let shade = (255. * (1. - (1. - i as f64 / len).sqrt())) as u8;
            if ch.is_whitespace() {
                out.push(ch);
            } else {
                write!(out, "<color=#ff{shade:02x}{shade:02x}>{ch}</color>").unwrap();
            }
            i += 1;
        }
    })
}

fn names(row: &mut Value, hex: Option<&str>, rate: u8, ego: bool) -> usize {
    let specified = ego && text(row, "desc").contains("指定");
    let keys: &[&str] = if ego { &["name", "abName"] } else { &["name"] };
    let mut changes = 0;
    for &key in keys {
        let Some(Value::String(name)) = row.get_mut(key) else {
            continue;
        };
        if name.trim().is_empty() || name.chars().count() > 160 || name.starts_with("<b><i>") {
            continue;
        }
        let rendered = if specified {
            warning(name)
        } else if let Some(color) = hex {
            description::segments(name, |out, run| out.push_str(&tint(run, color, rate)))
        } else if ego {
            name.clone()
        } else {
            continue;
        };
        let new = if ego {
            format!("<b><i>{rendered}</i></b>")
        } else {
            rendered
        };
        if new != *name {
            *name = new;
            changes += 1;
        }
    }
    changes
}

fn empty_coins(level: &mut Value) -> usize {
    const EMPTY: &str = "<i><color=#7C5738>无效果的硬币</color></i>";
    if level["coinlist"].is_null() || level["coinlist"].as_array().is_some_and(Vec::is_empty) {
        level["coinlist"] = json!([{"coindescs":[{"desc":EMPTY}]}]);
        return 1;
    }
    let Some(coins) = level["coinlist"].as_array_mut() else {
        return 0;
    };
    let empty = |coin: &Value| {
        coin.as_object().is_some_and(|o| o.is_empty())
            || coin["coindescs"].as_array().is_some_and(Vec::is_empty)
    };
    // The game truncates long sequences of empty coins when each gets a label.
    let count = coins.iter().filter(|c| empty(c)).count();
    if count >= 8 {
        return 0;
    }
    for coin in coins.iter_mut().filter(|c| empty(c)) {
        coin["coindescs"] = json!([{"desc":EMPTY}]);
    }
    count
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
    assert_eq!(tint("{0}", "ffffff", 4), "{0}");
}
