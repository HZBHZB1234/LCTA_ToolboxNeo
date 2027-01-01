//! Pure, deterministic translation primitives. Never sends files or touches disk.
pub mod buffs;
mod literal;
pub mod mechanics;
pub mod protection;
#[cfg(test)]
mod regression;
pub mod scope;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap},
    sync::LazyLock,
};

#[derive(Default, Clone, Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct Unit {
    pub path: String,
    pub group: String,
    pub label: String,
    pub kind: String,
    pub kr: String,
    pub jp: String,
    pub en: String,
    pub cn: String,
    pub method: String,
    pub issues: Vec<String>,
    /// A matching upstream translation, never sent to the model or saved as memory.
    #[serde(skip)]
    pub fallback: Option<String>,
    pub speaker: String,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub hints: Glossary,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub buffs: Vec<buffs::Reference>,
    #[serde(skip)]
    pub buff_stats: buffs::Stats,
}
impl Unit {
    pub fn trusted(&self) -> bool {
        !self.cn.trim().is_empty() && self.issues.iter().all(|s| buffs::automatic(s))
    }
    pub fn source(&self) -> &str {
        [&self.kr, &self.en, &self.jp]
            .into_iter()
            .find(|s| !s.is_empty())
            .map_or("", String::as_str)
    }
    pub fn memory_key(&self, scope: &str) -> String {
        format!(
            "{:x}",
            Sha256::digest(
                serde_json::to_vec(&(
                    "neo-2",
                    scope,
                    &self.kind,
                    &self.group,
                    &self.speaker,
                    &self.kr,
                    &self.jp,
                    &self.en
                ))
                .unwrap()
            )
        )
    }
}

fn family(file: &str) -> &'static str {
    let n = file.to_lowercase();
    if n.contains("skill") || n.contains("passive") {
        "技能"
    } else if n.contains("keyword")
        || n.contains("buff")
        || n.contains("bufs")
        || n.contains("gift")
    {
        "状态"
    } else if n.contains("story") || n.contains("dlg") || n.contains("voice") {
        "剧情"
    } else {
        "界面"
    }
}
/// Reporting only. This inventory never gates discovery or inheritance.
pub fn classified_field(s: &str) -> bool {
    matches!(
        s,
        "name"
            | "story"
            | "clue"
            | "skinItemTitle"
            | "skinItemDesc"
            | "nameWithTitle"
            | "speaker"
            | "teller"
            | "nickName"
            | "simpleDesc"
            | "flavor"
            | "message"
            | "messageDesc"
            | "result"
            | "successDesc"
            | "failureDesc"
            | "behaveDesc"
            | "statText"
            | "panicName"
            | "panicDescription"
            | "lowMoraleDescription"
            | "shortName"
            | "longName"
            | "openCondition"
            | "relatedChapterText"
            | "chaptertitle"
            | "area"
            | "company"
            | "chapter"
            | "desc"
            | "text"
            | "content"
            | "title"
            | "summary"
            | "abName"
            | "subTitle"
            | "utterance"
            | "choice"
            | "answer"
            | "dialog"
            | "dialogue"
            | "flavorText"
            | "nickname"
            | "place"
            | "modelName"
            | "speakerName"
            | "shortDesc"
            | "skillName"
            | "description"
            | "prevDesc"
            | "nextDesc"
            | "passiveName"
            | "displayName"
            | "detail"
            | "illustDesc"
            | "eventDesc"
            | "eventName"
            | "options"
            | "dlg"
            | "sentence"
            | "formatValue"
            | "sentenceList"
            | "descList"
    ) || s
        .strip_prefix("goalDescription")
        .is_some_and(|n| n.parse::<u32>().is_ok())
}
fn esc(s: &str) -> String {
    s.replace('~', "~0").replace('/', "~1")
}
fn walk(v: &Value, ptr: &str, key: &str, group: &str, sp: &str, kind: &str, out: &mut Vec<Unit>) {
    match v {
        Value::Object(o) => {
            let speaker = ["speaker", "model", "personality", "speakerName"]
                .iter()
                .find_map(|k| o.get(*k)?.as_str())
                .unwrap_or(sp);
            for (k, b) in o {
                walk(
                    b,
                    &format!("{ptr}/{}", esc(k)),
                    &format!("{key}/{}", esc(k)),
                    group,
                    speaker,
                    kind,
                    out,
                );
            }
        }
        Value::Array(a) => {
            let mut seen = HashMap::new();
            for (i, b) in a.iter().enumerate() {
                let id = b
                    .get("id")
                    .or_else(|| b.get("level"))
                    .or_else(|| b.get("key"))
                    .or_else(|| b.get("coinIndex"))
                    .map(|id| format!("={id}"))
                    .unwrap_or_else(|| i.to_string());
                let count = seen.entry(id.clone()).or_insert(0);
                let next = if *count == 0 {
                    format!("{key}/{id}")
                } else {
                    format!("{key}/{id}#{count}")
                };
                *count += 1;
                let g = if group.is_empty() { &next } else { group };
                walk(b, &format!("{ptr}/{i}"), &next, g, sp, kind, out)
            }
        }
        Value::String(s) if !s.trim().is_empty() => {
            out.push(Unit {
                path: ptr.into(),
                label: key.into(),
                group: group.into(),
                kind: kind.into(),
                kr: s.clone(),
                speaker: sp.into(),
                ..Unit::default()
            });
        }
        _ => {}
    }
}
pub fn align(file: &str, primary: &Value, lang: &str, others: &[(String, Value)]) -> Vec<Unit> {
    align_with(&scope::DEFAULT, file, primary, lang, others)
}
pub fn references(doc: &Value) -> HashMap<String, String> {
    let mut values = vec![];
    walk(doc, "", "", "", "", "", &mut values);
    values.into_iter().map(|u| (u.label, u.kr)).collect()
}
pub fn align_with(
    rules: &scope::Rules,
    file: &str,
    primary: &Value,
    lang: &str,
    others: &[(String, Value)],
) -> Vec<Unit> {
    let policy = rules.for_file(file);
    if policy.excluded {
        return Vec::new();
    }
    let mut rows = vec![];
    walk(primary, "", "", "", "", family(file), &mut rows);
    rows.retain(|u| policy.exclusion(primary, &u.path, &u.kr).is_none());
    let dialogue = file.to_ascii_lowercase().contains("rpg-loc-dialogue");
    for u in &mut rows {
        if u.label.ends_with("/story") || dialogue {
            u.kind = "剧情".into();
        }
        if lang == "en" {
            u.en = std::mem::take(&mut u.kr)
        }
        if lang == "jp" {
            u.jp = std::mem::take(&mut u.kr)
        }
    }
    for (language, v) in others {
        let map = references(v);
        for u in &mut rows {
            if let Some(text) = map.get(&u.label) {
                match language.as_str() {
                    "kr" => u.kr = text.clone(),
                    "jp" => u.jp = text.clone(),
                    "en" => u.en = text.clone(),
                    "cn" => u.cn = text.clone(),
                    _ => {}
                }
            }
        }
    }
    rows
}
pub type Glossary = BTreeMap<String, String>;
pub fn terms(doc: &Value, dict: &mut Glossary) {
    for row in doc["dataList"].as_array().into_iter().flatten() {
        if let (Some(id), Some(name)) = (row["id"].as_str(), row["name"].as_str()) {
            if !name.is_empty() {
                dict.insert(id.to_owned(), name.to_owned());
            }
        }
    }
}
static CODES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\[[A-Za-z0-9_:.-]+\]|<(?:/?[A-Za-z][A-Za-z0-9_-]*(?:=[^<>\n]+| [a-zA-Z][\w-]*=[^<>\n]+)?\s*/?|/?[0-9]+|#[a-fA-F0-9]{3,8})>|\{\{?[^{}\n]+\}?\}|\\n").unwrap()
});
static NUM: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[+\-]?(?:\d{1,3}(?:,\d{3})+|\d+)(?:\.\d+)?%?").unwrap());
static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\[[A-Za-z0-9_]+\]\s*)*").unwrap());
static STATUS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(inflict|gain) (\+?)(\d+) (\[?[a-zA-Z]+\]?)( Count| Potency)?(?: and \+?(\d+) (\[?[a-zA-Z]+\]?) Count)?( next turn)?[.]?$").unwrap()
});
static POWER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:(?:at|if at) (\d+)\+ (Speed|Charge Count|Poise), )?(Clash|Skill|Coin|Final) Power ([+\-]\d+)[.]?$").unwrap()
});
fn nums(t: &str) -> Vec<String> {
    let raw = CODES.replace_all(t, " ");
    // A positive cap in Korean is often unsigned. Only neutralize the cap's
    // explicit positive sign, never the sign on a power or damage change.
    let raw = raw
        .replace("最多+", "最多")
        .replace("最大+", "最大")
        .replace("최대 +", "최대 ")
        .replace("max +", "max ");
    let mut v = NUM
        .find_iter(&raw)
        .map(|m| m.as_str().replace(',', ""))
        .collect::<Vec<_>>();
    v.sort();
    v
}
fn codes(s: &str) -> Vec<&str> {
    CODES.find_iter(s).map(|m| m.as_str()).collect()
}
pub fn rule(u: &Unit) -> Option<String> {
    let src = u.source();
    if u.kind == "剧情" && matches!(src, "???" | "……" | "…") {
        return Some(if src == "???" { "？？？" } else { "……" }.to_string());
    }
    if !src.is_empty() && scope::literal_only(src) {
        return Some(src.into());
    }
    if literal::present(src) || u.buffs.iter().any(|r| r.literal_hint || r.category) {
        return None;
    }
    if let Some(n) = mechanics::known_name(u) {
        return Some(n.to_owned());
    }
    if matches!(u.kind.as_str(), "技能" | "状态") && !src.contains('\n') {
        if let Some(cn) = mechanics::line(u) {
            return Some(cn);
        }
    }
    if u.en.contains('\n') {
        let mut parts = vec![];
        let primary = src.split('\n').collect::<Vec<_>>();
        if primary.len() != u.en.split('\n').count() {
            return None;
        }
        for (i, line) in u.en.split('\n').enumerate() {
            if line.trim().is_empty() {
                parts.push(line.to_owned());
                continue;
            }
            let clause = Unit {
                kr: if u.kr.is_empty() {
                    String::new()
                } else {
                    primary[i].into()
                },
                en: line.into(),
                kind: u.kind.clone(),
                label: u.label.clone(),
                ..Default::default()
            };
            parts.push(rule(&clause)?);
        }
        return Some(parts.join("\n"));
    }
    single(u)
}
fn single(u: &Unit) -> Option<String> {
    if !matches!(u.kind.as_str(), "技能" | "状态") || u.en.is_empty() {
        return None;
    }
    let source = u.en.as_str();
    let prefix = TAG.find(source)?.as_str();
    let body = &source[prefix.len()..];
    let mut out = prefix.to_string();
    if body.is_empty() {
        return Some(out);
    }
    let body = if let Some(rest) = body.strip_prefix("If this Skill is Discarded, ") {
        out.push_str("若本技能被丢弃，则");
        rest
    } else {
        body
    };
    if body == "Trigger [VibrationExplosion]; then, reduce target's [Vibration] Count by 1" {
        return Some(format!(
            "{out}触发[VibrationExplosion]，随后使目标的[Vibration]层数减少1层"
        ));
    }
    if let Some(c) = POWER.captures(body) {
        if let Some(n) = c.get(1) {
            let prop = match &c[2].to_lowercase()[..] {
                "speed" => "速度值",
                "charge count" => "[Charge]层数",
                _ => "[Breath]强度",
            };
            let unit = match prop {
                "速度值" => "",
                "[Charge]层数" => "层",
                _ => "级",
            };
            out.push_str(&format!("若自身的{prop}不低于{}{unit}，则", n.as_str()));
        }
        let k = match &c[3].to_lowercase()[..] {
            "clash" => "的拼点",
            "coin" => "的硬币",
            "final" => "的最终",
            _ => "",
        };
        out.push_str(&format!("使本技能{k}威力{}", &c[4]));
        return Some(out);
    }
    let c = STATUS.captures(body)?;
    let status = &c[4];
    if c.get(7).is_some_and(|m| m.as_str() != status) {
        return None;
    }
    let (tag, positive) = match status.to_lowercase().as_str() {
        "tremor" | "[vibration]" => ("[Vibration]", false),
        "rupture" | "[burst]" => ("[Burst]", false),
        "poise" | "[breath]" => ("[Breath]", true),
        "charge" | "[charge]" => ("[Charge]", true),
        "bleed" => ("[Laceration]", false),
        "sinking" | "[sinking]" => ("[Sinking]", false),
        "burn" | "[combustion]" => ("[Combustion]", false),
        "[laceration]" => ("[Laceration]", false),
        _ => return None,
    };
    let myself = c[1].eq_ignore_ascii_case("gain");
    let who = if myself { "自身" } else { "目标" };
    if c.get(8).is_some() {
        out.push_str("下回合")
    }
    let count = |n: &str| {
        if positive {
            format!("使{who}获得{n}层{tag}")
        } else {
            format!("对{who}施加{n}层{tag}")
        }
    };
    let quantity = c.get(5).map_or("", |m| m.as_str()).to_lowercase();
    if quantity == " count" || (quantity.is_empty() && tag == "[Charge]") {
        if c.get(6).is_some() {
            return None;
        }
        out.push_str(&count(&c[3]));
    } else {
        out.push_str(&format!("使{who}增加{}级{tag}强度", &c[3]));
        if let Some(n) = c.get(6) {
            out.push_str("并");
            out.push_str(&count(n.as_str()))
        }
    }
    Some(out)
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Info,
    Warning,
    Error,
}

pub fn severity(issue: &str) -> Severity {
    match issue {
        "缺少译文"
        | "保护标记损坏"
        | "占位符不匹配"
        | "引擎标签缺失或顺序变化"
        | "高亮标签数量不一致"
        | "待审校"
        | literal::INVALID => Severity::Error,
        "韩英数值不同，请复核" | buffs::FIXED | buffs::WRAPPED => Severity::Info,
        s if s.starts_with("额外或错位标签 ") => Severity::Error,
        _ => Severity::Warning,
    }
}

pub fn highest(issues: &[String]) -> Option<Severity> {
    issues.iter().map(|s| severity(s)).max()
}

pub fn untranslated(text: &str) -> bool {
    // LLC uses this mixed-script spelling as a proper noun.
    text.split("하나协会")
        .any(|part| part.chars().any(|c| ('가'..='힣').contains(&c)))
}

pub fn validate(u: &Unit, cn: &str, dict: &Glossary) -> Vec<String> {
    let mut checked = check(u, cn, dict);
    if checked.stats.spaces > 0 {
        checked.issues.retain(|s| s != buffs::FIXED);
        checked.issues.push("Buff 名称后缺少半角空格".into());
    }
    if checked.stats.wraps > 0 {
        checked.issues.retain(|s| s != buffs::WRAPPED);
        checked.issues.push("Buff 泛称需要纯文本保护".into());
    }
    checked.issues
}

pub struct Checked {
    pub text: String,
    pub issues: Vec<String>,
    pub stats: buffs::Stats,
}
impl Checked {
    pub fn apply(self, u: &mut Unit) {
        u.cn = self.text;
        u.issues = self.issues;
        u.buff_stats = self.stats;
    }
}

/// Only the mechanical checks may see semantic IDs. Structural checks always
/// inspect the literal candidate so no name can stand in for a lost source tag.
pub fn check(u: &Unit, cn: &str, dict: &Glossary) -> Checked {
    let mut checked = Checked {
        text: cn.to_owned(),
        issues: vec![],
        stats: Default::default(),
    };
    if cn.trim().is_empty() {
        checked.issues.push("缺少译文".into());
        return checked;
    }
    let generated = rule(u);
    let semantic = buffs::analyze(u, cn, dict, generated.as_deref(), &mut checked);
    let cn = checked.text.as_str();
    let semantic = semantic.as_deref().unwrap_or(cn);
    let src = u.source();
    let errors = &mut checked.issues;
    let structural = literal::structural_view(u, cn, dict).unwrap_or_else(|| {
        errors.push(literal::INVALID.into());
        std::borrow::Cow::Borrowed(cn)
    });
    if untranslated(cn) {
        errors.push("残留韩文".into())
    }
    let mut d = nums(cn);
    let mut expected = nums(src);
    // In additive status phrases the verb carries the positive sign.
    if (cn.contains("增加") || cn.contains("施加") || cn.contains("获得")) && !cn.contains("威力")
    {
        for v in [&mut d, &mut expected] {
            for s in v.iter_mut() {
                *s = s.trim_start_matches('+').to_owned()
            }
            v.sort()
        }
    }
    if cn.contains("⟦T") || cn.contains('⟧') {
        errors.push("保护标记损坏".into())
    }
    if let Some(n) = mechanics::known_name(u) {
        if cn.trim() != n.trim() {
            errors.push(format!("名称应统一为 {n}"))
        }
    }
    if d != expected && !mechanics::numeric_source(u, cn) {
        errors.push("数值、符号或百分比变化".into())
    }
    let mut params = vec![];
    let mut target_params = vec![];
    let mut tags = vec![];
    let mut original = vec![];
    for (text, pp, tt) in [
        (src, &mut params, &mut original),
        (structural.as_ref(), &mut target_params, &mut tags),
    ] {
        for t in protection::signature(text).0 {
            if t.starts_with('{')
                || t.chars().nth(1).is_some_and(|c| c.is_ascii_digit()) && t.starts_with('<')
            {
                pp.push(t)
            } else {
                tt.push(t)
            }
        }
        pp.sort()
    }
    let highlights = protection::signature(src).1;
    let translated_highlights = protection::signature(cn).1;
    if highlights.len() != translated_highlights.len() {
        errors.push("高亮标签数量不一致".into())
    } else if highlights != translated_highlights {
        errors.push("高亮数字与原文不一致".into())
    }
    if u.kind == "剧情"
        && src.chars().count() >= 24
        && cn.chars().count() > src.chars().count() * 3 / 2 + 8
    {
        errors.push("译文异常偏长，检查是否混入相邻台词".into())
    }
    if params != target_params {
        errors.push("占位符不匹配".into())
    }
    // New keywords must be justified by a known deterministic rule or glossary.
    let allowed = generated
        .as_deref()
        .map(|s| protection::signature(s).0)
        .unwrap_or_default();
    let mut cursor = 0;
    let mut extras = allowed.clone();
    for t in &original {
        if let Some(i) = extras.iter().position(|a| a == t) {
            extras.remove(i);
        }
    }
    for t in tags {
        if original.get(cursor) == Some(&t) {
            cursor += 1
        } else if let Some(i) = extras.iter().position(|a| *a == t) {
            extras.remove(i);
        } else {
            errors.push(format!("额外或错位标签 {t}"))
        }
    }
    if let Some(ref suggested) = generated {
        if allowed
            .iter()
            .filter(|s| s.starts_with('['))
            .any(|s| semantic.matches(*s).count() != suggested.matches(*s).count())
        {
            errors.push("状态标签数量不一致".into())
        }
        if (suggested.contains("强度") && !cn.contains("强度"))
            || (suggested.contains("层") && !cn.contains("层"))
        {
            errors.push("强度或层数不一致".into())
        }
    }
    if cursor != original.len() {
        errors.push("引擎标签缺失或顺序变化".into())
    }
    if matches!(u.kind.as_str(), "技能" | "状态") {
        let semantic = literal::masked(semantic);
        mechanics::check(u, &semantic, errors);
        let en = literal::masked(&u.en).to_lowercase();
        for (key, word) in [
            ("clash power", "拼点威力"),
            ("coin power", "硬币威力"),
            ("final power", "最终威力"),
            (" count", "层"),
            (" potency", "强度"),
        ] {
            if en.contains(key) && !cn.contains(word) {
                errors.push(format!("请核对 {word}"))
            }
        }
        if literal::masked(&u.kr).contains("횟수") && !cn.contains("层") && !cn.contains("次数")
        {
            errors.push("核对层数".into())
        }
        let comparable = |s: &str| {
            let normalized = s
                .replace("once per turn", "1 per turn")
                .replace("once per encounter", "1 per encounter")
                .replace("once per battle", "1 per battle")
                .replace("for every [", "for every 1 [");
            let mut values = nums(&normalized);
            if s.contains(" Count") || s.contains("횟수") || u.kr.contains("증가") {
                for n in &mut values {
                    *n = n.trim_start_matches('+').to_owned()
                }
                values.sort();
            }
            values
        };
        if !u.en.is_empty()
            && !u.kr.is_empty()
            && !mechanics::is_name(u)
            && comparable(&u.kr) != comparable(&u.en)
            && !mechanics::numeric_source(u, &u.en)
        {
            errors.push("韩英数值不同，请复核".into())
        }
    }
    errors.sort();
    errors.dedup();
    checked.stats.classify(errors);
    checked
}
pub fn normalize(kind: &str, text: &str) -> String {
    let convert = |s: &str| {
        let s = s.replace('～', "~").replace("...", "…");
        if kind == "剧情" {
            s.replace("……", "…")
                .replace('…', "……")
                .replace('(', "（")
                .replace(')', "）")
        } else {
            s.replace("……", "…").replace('（', "(").replace('）', ")")
        }
    };
    let mut result = String::new();
    let mut pos = 0;
    let mut verbatim = false;
    for m in CODES.find_iter(text) {
        if verbatim {
            result += &text[pos..m.start()];
        } else {
            result += &convert(&text[pos..m.start()]);
        }
        if m.as_str().eq_ignore_ascii_case(literal::OPEN) {
            verbatim = true;
        }
        if m.as_str().eq_ignore_ascii_case(literal::CLOSE) {
            verbatim = false;
        }
        result += m.as_str();
        pos = m.end()
    }
    result + &convert(&text[pos..])
}
/// Hints are scoped to the identified speaker and never override the actual scene.
pub fn voice(name: &str) -> Option<&'static str> {
    let key = name.to_lowercase();
    let hints: [(&[&str], &str); 13] = [
        (
            &["이상", "yi sang", "李箱", "イサン"],
            "李箱用文雅白话，敬称他人，避免强行古文化。",
        ),
        (
            &["파우스트", "faust", "浮士德", "ファウスト"],
            "浮士德多以姓名自称，陈述准确、冷静，按对象使用敬称。",
        ),
        (
            &["돈키호테", "don quixote", "堂吉诃德", "ドンキホーテ"],
            "堂吉诃德在骑士式语境中可用汝，切换身份或严肃场景时跟随原句。",
        ),
        (
            &["료슈", "ryōshū", "ryoshu", "良秀", "りょうしゅう"],
            "良秀多用短句，保留缩略语及其后文解释的呼应。",
        ),
        (
            &["뫼르소", "meursault", "默尔索", "ムルソー"],
            "默尔索简洁、直接，区分事实陈述与命令。",
        ),
        (
            &["홍루", "hong lu", "鸿璐", "ホンル"],
            "鸿璐的疑问保留轻快与好奇，避免把客气话写成讽刺。",
        ),
        (
            &["히스클리프", "heathcliff", "希斯克利夫", "ヒースクリフ"],
            "希斯克利夫口语直接，按原文控制粗话和情绪强度。",
        ),
        (
            &["이스마엘", "ishmael", "以实玛利", "イシュメール"],
            "以实玛利重视逻辑和解释，保留语境中的反讽与急切。",
        ),
        (
            &["로쟈", "rodion", "罗佳", "ロージャ"],
            "罗佳采用随意亲近的口语，区分玩笑与认真时的语气。",
        ),
        (
            &["싱클레어", "sinclair", "辛克莱", "シンクレア"],
            "辛克莱保留犹豫、停顿和称呼，坚定时不要额外添加口吃。",
        ),
        (
            &["오티스", "outis", "奥提斯", "ウーティス"],
            "奥提斯对管理者用敬称，军事指令简洁有力。",
        ),
        (
            &["그레고르", "gregor", "格里高尔", "グレゴール"],
            "格里高尔口语自然，适度保留自嘲和缓和气氛的语调。",
        ),
        (
            &["단테", "dante", "但丁", "ダンテ"],
            "区分但丁的思考与对白，尊重原文的特殊括号。",
        ),
    ];
    hints
        .iter()
        .find(|(names, _)| names.iter().any(|n| key == *n))
        .map(|(_, v)| *v)
}
pub fn instruction(kind: &str) -> &'static str {
    match kind{
 "技能"|"状态"=>"遵照边狱公司技能文本格式。触发标签和效果 ID 原样保留。expected_effects 中 name 类型的具体效果优先用中文效果名，后留半角空格，标点前和行末也要保留。literal 类型和 noparse 范围内原文照常翻译，保留两端标记，内部不添加关键词空格。category 表示泛称，literal_hint 表示对照语言中存在纯文本用法，结合上下文判断。候选 ID 仅供参考，禁止反推或新增标签。强度用增加N级，层数用N层，正面效果获得、负面效果施加。区分自身、目标、主目标、本硬币、上回合、下回合。区分拼点/最终/硬币威力，明确包含边界或严格边界。保留最大值、消耗、额外、次数。简练，半角括号。",
 "术语"=>"翻译角色、组织、状态或技能专名，仅输出一个简短的简体中文名。韩文附带的汉字是命名依据，不要输出重复汉字或译注。优先采用命中的规范名称。",
 "剧情"=>"尊重韩文原文的省略和刻意重复的自我指涉，不借英语补出性别、主语、强调格式或隐含动机。根据说话人、对象和上下文保持角色口吻与人称。李箱偏文雅白话，浮士德常以姓名自称且语气理性，堂吉诃德按场合用汝。保留典故和情绪，不添加设定。全角中文标点及六点省略号。",
 _=>"界面文字简短自然，保留变量含义、顺序关系和必要空格。"
 }
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn speakers() {
        assert!(voice("이스마엘").unwrap().contains("以实玛利"));
        assert_eq!(voice("Faust"), voice("浮士德"));
        assert!(voice("普通市民").is_none());
    }
    fn sample(en: &str) -> Unit {
        Unit {
            kind: "技能".into(),
            en: en.into(),
            ..Default::default()
        }
    }
    #[test]
    fn align_by_id_not_position() {
        let k = json!({"dataList":[{"id":1,"levelList":[{"level":4,"coinlist":[{"coindescs":[{"desc":"가"}]}]}]}]});
        let e = json!({"dataList":[{"id":2},{"id":1,"levelList":[{"level":1},{"level":4,"coinlist":[{"coindescs":[{"desc":"English"}]}]}]}]});
        let a = align("Skills", &k, "kr", &[("en".into(), e)]);
        assert_eq!(a[0].en, "English");
        assert_eq!(k.pointer(&a[0].path).unwrap(), "가")
    }
    #[test]
    fn count() {
        let a = sample("[OnSucceedAttack] Inflict 3 Tremor and +2 Tremor Count next turn");
        let t = rule(&a).unwrap();
        assert_eq!(
            t,
            "[OnSucceedAttack] 下回合使目标增加3级[Vibration]强度并对目标施加2层[Vibration]"
        );
        assert!(validate(&a, &t, &Glossary::new()).is_empty())
    }
    #[test]
    fn protect() {
        let a = sample("[WhenUse] <0> [Bleeding] -9%");
        for s in [
            "[WhenUse] <0> [Laceration] -9%",
            "[WhenUse] [Bleeding] -9%",
            "[WhenUse] <0> [Bleeding] +9%",
        ] {
            assert!(!validate(&a, s, &Glossary::new()).is_empty())
        }
    }
    #[test]
    fn sign() {
        let a = sample("At 10+ Speed, Coin Power +3");
        assert!(validate(&a, &rule(&a).unwrap(), &Glossary::new()).is_empty())
    }
    #[test]
    fn punctuation() {
        assert_eq!(normalize("技能", "获得1层呼吸法 "), "获得1层呼吸法 ");
        assert_eq!(normalize("剧情", "(啊...)"), "（啊……）")
    }
    #[test]
    fn ambiguity() {
        let mut d = Glossary::new();
        terms(
            &json!({"dataList":[{"id":"a","name":"流血"},{"id":"b","name":"流血"}]}),
            &mut d,
        );
        assert_eq!(d.len(), 2);
        assert!(!validate(&sample("[a]"), "[流血]", &d).is_empty())
    }
}
