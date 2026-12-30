//! Read localized names and effect templates from the staged package and its chapter files.
use super::*;

#[derive(Default)]
struct Words(HashMap<String, String>);

impl Words {
    fn insert(&mut self, key: String, value: &str) {
        // The result popup's color tags can be unbalanced. Never carry them into the option.
        let plain = COLOR.replace_all(value, "");
        let plain = plain.trim();
        if key.is_empty() || plain.is_empty() || plain.contains(['<', '>']) {
            return;
        }
        let entry = self.0.entry(key).or_insert_with(|| plain.to_owned());
        // Do not let directory traversal order select between conflicting translations.
        if entry != plain {
            entry.clear();
        }
    }

    fn get(&self, key: &str) -> Option<&str> {
        self.0
            .get(key)
            .map(String::as_str)
            .filter(|v| !v.is_empty())
    }
}

#[derive(Default)]
pub(super) struct Language {
    attributes: Words,
    characters: Words,
    personalities: Words,
    units: Words,
    gifts: Words,
    effects: Words,
    targets: Words,
    keywords: Words,
    battle: Words,
}

impl Language {
    pub(super) fn load(&mut self, filename: &str, path: &Path) -> Result<bool> {
        let stem = filename.trim_end_matches(".json").to_ascii_lowercase();
        let table = stem.split(['-', '_']).next().unwrap_or_default();
        let (dict, field) = match table {
            "attributetext" => (&mut self.attributes, "name"),
            "characters" => (&mut self.characters, "name"),
            "personalities" => (&mut self.personalities, "name"),
            "unitkeyword" => (&mut self.units, "content"),
            "egogift" => (&mut self.gifts, "name"),
            "choiceeventeffect" => (&mut self.effects, "content"),
            "choiceeventtarget" => (&mut self.targets, "content"),
            "choiceeventkeyword" => (&mut self.keywords, "content"),
            "battleuitext" => (&mut self.battle, "content"),
            _ => return Ok(false),
        };
        for r in rows(&read(path)?) {
            let key = match &r["id"] {
                Value::String(s) => s.clone(),
                Value::Number(n) => n.to_string(),
                _ => continue,
            };
            if table == "battleuitext"
                && !matches!(
                    key.as_str(),
                    "choice_result_success"
                        | "choice_result_fail"
                        | "crime_state_judgment"
                        | "battle_mp"
                )
            {
                continue;
            }
            let value = text(r, field);
            if table == "personalities" && !value.is_empty() {
                let title = text(r, "title").replace(['\r', '\n'], " ");
                dict.insert(key, &format!("{title} {value}"));
            } else {
                dict.insert(key, value);
            }
        }
        Ok(true)
    }

    pub(super) fn attribute(&self, key: &str) -> Option<&str> {
        self.attributes.get(key)
    }

    pub(super) fn character(&self, key: &str) -> Option<&str> {
        // The static enum and Characters.json use different identifiers.
        const SINNERS: [&str; 12] = [
            "Yisang",
            "Faust",
            "Donquixote",
            "Ryosyu",
            "Meursault",
            "Honglu",
            "Heathcliff",
            "Ishmael",
            "Rodion",
            "Sinclair",
            "Outis",
            "Gregor",
        ];
        let id = SINNERS.iter().position(|&name| name == key)? + 1;
        self.characters.get(&id.to_string())
    }

    pub(super) fn modifier(&self, kind: &str, key: &str) -> Option<&str> {
        match kind {
            "SpecificPersonality" => self.personalities.get(key),
            "SpecificUnit" => self.character(key),
            "SpecificAssociation" | "SpecificKeyword" => {
                let alias = match key {
                    "MIDDLE" => "MIDDLE_FINGER",
                    "PEQUOD" => "PEQUOD_CREW",
                    "HEISHOU" => "BLACK_BEAST",
                    other => other.strip_suffix("_ASSOCIATION").unwrap_or(other),
                };
                self.units
                    .get(&format!("UnitKeyword_{key}"))
                    .or_else(|| self.units.get(&format!("UnitKeyword_{alias}")))
            }
            _ => None,
        }
    }

    pub(super) fn target(&self, key: &str) -> Option<String> {
        if let Some(name) = self.targets.get(key).or_else(|| self.character(key)) {
            return Some(name.into());
        }
        let (base, n) = key.rsplit_once('_')?;
        let count = n.parse::<std::num::NonZeroU32>().ok()?;
        Some(format!("{} ×{count}", self.targets.get(base)?))
    }

    pub(super) fn battle(&self, key: &str) -> Option<&str> {
        self.battle.get(key)
    }
}

impl Index {
    pub(super) fn gift(&self, id: i64) -> Option<String> {
        let local = self.gift_keys.get(&id)?;
        let name = self.labels.gifts.get(&local.to_string())?;
        Some(format!("「{name}」"))
    }
}

// A Choice_* entry can contain a literal amount from an older build. For numeric
// HP/MP effects use the parameterized template if that amount does not agree.
fn matches_amounts(template: &str, amounts: &[u32]) -> bool {
    if matches!(amounts, [_]) && template.contains("{amount}")
        || matches!(amounts, [_, _])
            && template.contains("{hpAmount}")
            && template.contains("{mpAmount}")
    {
        return true;
    }
    let numbers: Vec<_> = template
        .split(|ch: char| !ch.is_ascii_digit())
        .filter(|s| !s.is_empty())
        .collect();
    numbers.len() == amounts.len()
        && numbers
            .iter()
            .zip(amounts)
            .all(|(n, a)| n.parse::<u32>() == Ok(*a))
}

fn effect_condition(key: &str, labels: &Language) -> Option<String> {
    match key {
        "" | "None" => Some(String::new()),
        "SUCCESS" | "FAILURE" => Some(labels.keywords.get(key)?.into()),
        _ => {
            let (kind, keys) = key.split_once('_')?;
            let template = labels.keywords.get(kind)?;
            if !template.contains("[ATTRIBUTES]") {
                return None;
            }
            let names = keys
                .split(',')
                .map(|k| labels.attribute(k))
                .collect::<Option<Vec<_>>>()?;
            Some(template.replace("[ATTRIBUTES]", &names.join("、")))
        }
    }
}

pub(super) fn effect(f: &Value, idx: &Index) -> Option<String> {
    let labels = &idx.labels;
    let form = text(f, "resultEffect");
    let desc = text(f, "resultDescId");
    let item = &f["itemReward"];
    if !matches!(text(f, "resultEffectCondition2"), "" | "None")
        || item.get("prob").is_some_and(|p| p.as_f64() != Some(1.0))
    {
        return None;
    }

    // Only split numeric parameters. StartBattle_Abnormality is itself a key.
    let (base, args) = form
        .split_once('_')
        .filter(|(_, tail)| tail.starts_with(|c: char| c.is_ascii_digit()))
        .unwrap_or((form, ""));
    let amounts = if args.is_empty() {
        Vec::new()
    } else {
        args.split('_')
            .map(|n| n.parse::<u32>().ok())
            .collect::<Option<Vec<_>>>()?
    };
    let numeric = (base.starts_with("Lose") || base.starts_with("Recover")) && !amounts.is_empty();
    let mut key = if desc.is_empty() { base } else { desc };
    let mut template = labels.effects.get(key)?;
    if numeric && !matches_amounts(template, &amounts) {
        key = base;
        template = labels.effects.get(base)?;
        if !matches_amounts(template, &amounts) {
            return None;
        }
    }
    let condition = text(f, "resultEffectCondition1");
    // A generic template must not silently drop an effect's qualifying condition.
    if key == base && !matches!(condition, "" | "None") && !template.contains("{conditions}") {
        return None;
    }

    // Do not fall back to a gain when a loss has the same resultEffect.
    let num = item.get("num").map_or(Some(1), Value::as_i64)?;
    let loss = matches!(key, "LoseConfirmedCoin" | "LoseConfirmedStackableEgogift");
    if num == 0 || (num < 0) != loss {
        return None;
    }
    if matches!(key, "GetConfirmedCoin" | "LoseConfirmedCoin")
        && !(template.contains("{reward}") && template.contains("{stack}"))
    {
        return None;
    }
    let mut value = template.to_owned();
    if template.contains("{reward}") {
        let mut reward = idx.gift(item["rewardId"].as_i64()?)?;
        if num > 1 && !template.contains("{stack}") {
            reward.push_str(&format!(" ×{num}"));
        }
        value = value.replace("{reward}", &reward);
    }
    if template.contains("{stack}") {
        value = value.replace("{stack}", &item["num"].as_i64()?.unsigned_abs().to_string());
    }
    if template.contains("{targets}") {
        let target = labels.target(text(f, "resultEffectTarget"))?;
        value = value.replace("{targets}", &target);
    }
    if template.contains("{conditions}") {
        value = value.replace("{conditions}", &effect_condition(condition, labels)?);
    }
    match (base, amounts.as_slice()) {
        ("MirrorDungeonAcquireCost" | "MirrorDungeonLossCost", []) => {
            value = value.replace("{amount}", &item["num"].as_u64()?.to_string());
        }
        ("ReduceEnemyWave", [wave]) => value = value.replace("{waveNum}", &wave.to_string()),
        ("UnlockHiddenRoute", [_]) | (_, []) => {}
        (_, [hp, mp]) if numeric && base.ends_with("HpMpDifferentAmount") => {
            value = value
                .replace("{hpAmount}", &hp.to_string())
                .replace("{mpAmount}", &mp.to_string());
        }
        (_, [amount]) if numeric && !base.ends_with("HpMpDifferentAmount") => {
            value = value.replace("{amount}", &amount.to_string());
        }
        _ => return None,
    }
    // A malformed package must not leak unresolved placeholders into the UI.
    if value.contains(['{', '}', '[', ']']) {
        return None;
    }
    let clean = value.trim_end_matches(['！', '。', '!', '.']).trim();
    (!clean.is_empty()).then(|| clean.to_owned())
}
