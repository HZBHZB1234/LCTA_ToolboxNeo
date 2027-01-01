//! BattleKeywords references. Source candidates are kept by ID, never by
//! reverse-translating a Chinese display name into a game tag.
use super::*;
use aho_corasick::{AhoCorasick, MatchKind};
use protection::LINKED_STATUS;
use std::collections::BTreeSet;
#[cfg(test)]
mod tests;

pub const FIXED: &str = "已补齐 Buff 名称后的半角空格";
pub const WRAPPED: &str = "已为 Buff 泛称添加 noparse 保护";
pub fn automatic(issue: &str) -> bool {
    matches!(issue, FIXED | WRAPPED)
}

#[derive(Default, Clone, Debug, Serialize)]
pub struct Stats {
    pub source_ids: usize,
    pub names: usize,
    pub spaces: usize,
    pub wraps: usize,
    pub literals: usize,
    pub ambiguous: usize,
    pub mismatches: usize,
    pub repaired: usize,
    pub warnings: usize,
    pub errors: usize,
}

impl Stats {
    pub fn record(&mut self, u: &Unit, final_check: &Checked) {
        let current = &final_check.stats;
        let earlier = &u.buff_stats;
        self.source_ids += current.source_ids;
        self.names += current.names;
        self.spaces += earlier.spaces + current.spaces;
        self.wraps += earlier.wraps + current.wraps;
        self.literals += current.literals;
        self.ambiguous += earlier.ambiguous.max(current.ambiguous);
        self.mismatches += earlier.mismatches.max(current.mismatches);
        self.repaired += earlier.repaired;
        self.warnings += current.warnings;
        self.errors += current.errors;
    }

    pub(super) fn classify(&mut self, issues: &[String]) {
        let related =
            self.source_ids + self.names + self.ambiguous + self.mismatches + self.literals > 0
                || issues.iter().any(|s| s == literal::INVALID)
                || issues
                    .iter()
                    .any(|s| s.starts_with("请核对 Buff ") || s.starts_with("中文关键词 "));
        if !related {
            return;
        }
        if issues.iter().any(|s| {
            s == literal::INVALID
                || s == "引擎标签缺失或顺序变化"
                || s.starts_with("额外或错位标签 ")
        }) {
            self.errors = 1;
        } else if self.ambiguous + self.mismatches > 0
            || issues
                .iter()
                .filter(|s| severity(s) == Severity::Warning)
                .any(|s| {
                    s.contains("Buff")
                        || s.starts_with("中文关键词 ")
                        || s.contains("状态标签")
                        || s.starts_with("核对 [")
                        || s.contains("作用对象应为")
                        || s == "强度或层数不一致"
                })
        {
            self.warnings = 1;
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Reference {
    pub word: String,
    pub ids: Vec<String>,
    pub confirmed: bool,
    #[serde(default)]
    pub category: bool,
    #[serde(default)]
    pub literal_hint: bool,
}

pub fn eligible(u: &Unit) -> bool {
    matches!(u.kind.as_str(), "技能" | "状态")
        && matches!(
            u.label.rsplit('/').find(|s| s.parse::<usize>().is_err()),
            Some(
                "" | "desc"
                    | "description"
                    | "shortDesc"
                    | "prevDesc"
                    | "nextDesc"
                    | "descList"
                    | "text"
                    | "content"
                    | "summary"
                    | "detail"
                    | "eventDesc"
                    | "simpleDesc"
            )
        )
}

/// Compiled once per language per job. Keep duplicate names as candidate sets.
pub struct Index {
    matcher: AhoCorasick,
    entries: Vec<(String, Vec<String>)>,
}
impl Index {
    pub fn new(names: Glossary) -> Option<Self> {
        let mut by_word = BTreeMap::<_, Vec<_>>::new();
        for (id, word) in names {
            let word = word.trim();
            if !word.is_empty() && !word.contains(['[', '<', '{', '\n']) {
                by_word
                    .entry(word.to_ascii_lowercase())
                    .or_default()
                    .push(id);
            }
        }
        if by_word.is_empty() {
            return None;
        }
        let matcher = AhoCorasick::builder()
            .match_kind(MatchKind::Standard)
            .build(by_word.keys())
            .ok()?;
        Some(Self {
            matcher,
            entries: by_word.into_iter().collect(),
        })
    }

    fn find(&self, text: &str) -> Vec<Reference> {
        let visible = literal::masked(text);
        let unlinked = LINKED_STATUS.replace_all(&visible, " ");
        let plain = protection::plain(&unlinked);
        let lower = plain.to_ascii_lowercase();
        let mut matches = vec![];
        for hit in self.matcher.find_overlapping_iter(&lower) {
            let (word, ids) = &self.entries[hit.pattern().as_usize()];
            let before = &lower[..hit.start()];
            let after = &lower[hit.end()..];
            if word.is_ascii()
                && (before.ends_with(|c: char| c.is_ascii_alphanumeric())
                    || after.starts_with(|c: char| c.is_ascii_alphanumeric()))
            {
                continue;
            }
            if word.starts_with(korean)
                && (before.ends_with(korean)
                    || (after.starts_with(korean) && !PARTICLE.is_match(after)))
            {
                continue;
            }
            matches.push((hit.start(), std::cmp::Reverse(hit.end()), ids));
        }
        matches.sort_unstable();
        let mut end = 0;
        let mut refs = vec![];
        for (start, std::cmp::Reverse(stop), ids) in matches {
            if start < end {
                continue;
            }
            end = stop;
            let word = &plain[start..end];
            let confirmed =
                SOURCE_BEFORE.is_match(&lower[..start]) || SOURCE_AFTER.is_match(&lower[end..]);
            refs.push(Reference {
                word: word.into(),
                ids: ids.clone(),
                confirmed,
                category: CATEGORY.is_match(&lower[..start]),
                literal_hint: false,
            });
        }
        refs
    }
}
fn korean(c: char) -> bool {
    ('가'..='힣').contains(&c)
}
static PARTICLE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:이|가|을|를|과|와|의|은|는|도|에|으로|로|만큼|당)(?:\s|$|[,.)])").unwrap()
});
static CATEGORY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:특수\s+|特殊(?:な)?\s*|\bunique\s+|(?:공명|해당|무작위)\s+속성의?\s+)$")
        .unwrap()
});
static CN_CATEGORY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:特殊|(?:共鸣数?|随机|该)(?:罪孽|物理)?属性的)$").unwrap());
static SOURCE_BEFORE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r"(?:\b(?:inflict|gain|spend|apply|with|trigger|consume|lose|has)\s+(?:\+?\d+\s+)?|\d+\s+)$").unwrap()
});
static SOURCE_AFTER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r"^\s*(?:[+]?\d|횟수|위력|부여|얻음|상태|만큼|[x×*]\s*\d|(?:이|가|을|를)\s+(?:있|없|부여|얻|소모|보유|\d+\s*(?:이상|이하|미만|초과))|count\b|potency\b|回数|威力|状態|を付与)").unwrap()
});

fn tag_id(s: &str) -> Option<&str> {
    s.strip_prefix('[')?.strip_suffix(']')
}

fn linked_ids(text: &str) -> impl Iterator<Item = &str> {
    LINKED_STATUS
        .captures_iter(text)
        .filter_map(|c| c.get(1).map(|m| m.as_str()))
}

pub fn annotate(u: &mut Unit, languages: &[Option<Index>; 3]) {
    if !eligible(u) {
        return;
    }
    let texts = [&u.kr, &u.en, &u.jp];
    let Some(primary) = texts.iter().position(|s| !s.is_empty()) else {
        return;
    };
    let mut evidence = BTreeSet::new();
    let mut literal_ids = BTreeSet::new();
    let mut refs = vec![];
    for (i, text) in texts.iter().enumerate() {
        if text.is_empty() {
            continue;
        }
        let hits = languages[i]
            .as_ref()
            .map(|idx| idx.find(text))
            .unwrap_or_default();
        if i == primary {
            refs = hits;
        } else {
            if let Some(index) = &languages[i] {
                for label in literal::contents(text) {
                    for hit in index.find(label) {
                        literal_ids.extend(hit.ids);
                    }
                }
            }
            evidence.extend(hits.into_iter().flat_map(|r| r.ids));
            let visible = literal::masked(text);
            evidence.extend(
                codes(&visible)
                    .into_iter()
                    .filter_map(tag_id)
                    .chain(linked_ids(&visible))
                    .map(str::to_owned),
            );
        }
    }
    for r in &mut refs {
        let agreed: Vec<_> = r
            .ids
            .iter()
            .filter(|id| evidence.contains(*id))
            .cloned()
            .collect();
        if !agreed.is_empty() {
            r.ids = agreed;
        }
        r.literal_hint = r.ids.iter().any(|id| literal_ids.contains(id));
    }
    u.buffs = refs;
}

pub fn expected(u: &Unit, dict: &Glossary) -> Vec<Value> {
    let mut rows = vec![];
    for r in &u.buffs {
        let names = r
            .ids
            .iter()
            .filter_map(|id| dict.get(id))
            .collect::<BTreeSet<_>>();
        rows.push(serde_json::json!({"source_form":"name","source":r.word,"ids":r.ids,"names":names,"confirmed":r.confirmed,"category":r.category,"literal_hint":r.literal_hint}));
    }
    for label in literal::contents(u.source()) {
        rows.push(serde_json::json!({"source_form":"literal","source":label}));
    }
    let visible = literal::masked(u.source());
    for id in codes(&visible)
        .into_iter()
        .filter_map(tag_id)
        .chain(linked_ids(&visible))
    {
        if let Some(name) = dict.get(id) {
            rows.push(serde_json::json!({"source_form":"id","id":id,"name":name}));
        }
    }
    rows
}

static CN_BEFORE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?:[0-9}](?:级|层)|带有|处于|施加|获得|触发|消耗|移除|附加|引爆|层数相同的|层数的)$",
    )
    .unwrap()
});
static CN_AFTER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^ *(?:强度|层数|状态|效果|次数|不低于|不高于|达到|减少[0-9]|增加[0-9])").unwrap()
});
static ROUND: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\d+发$").unwrap());
static BRACKETS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[[^\[\]\n]*\]|⟦[^⟧\n]*⟧").unwrap());

/// Select the longest name at each position before consulting the source.
/// Exclude tags and placeholders without joining the text on their two sides.
fn occurrences<'a>(
    cn: &str,
    dict: &'a Glossary,
    issues: &mut Vec<String>,
) -> Vec<(usize, usize, &'a str)> {
    let mut blocked: Vec<_> = CODES.find_iter(cn).map(|m| m.range()).collect();
    blocked.extend(literal::spans(cn));
    blocked.extend(LINKED_STATUS.find_iter(cn).map(|m| m.range()));
    for m in BRACKETS.find_iter(cn) {
        if blocked.iter().any(|b| b.contains(&m.start())) {
            continue;
        }
        if let Some(name) = tag_id(m.as_str()) {
            if name.chars().any(|c| ('\u{3400}'..='\u{9fff}').contains(&c))
                && dict.values().any(|n| n == name)
            {
                issues.push(format!("中文关键词 {name} 不能倒推 ID"));
            }
        }
        blocked.push(m.range());
    }
    let mut all = vec![];
    for name in dict.values() {
        let name = name.trim();
        if name.is_empty() || !name.chars().any(|c| ('\u{3400}'..='\u{9fff}').contains(&c)) {
            continue;
        }
        for (pos, _) in cn.match_indices(name) {
            let end = pos + name.len();
            if !blocked.iter().any(|b| pos < b.end && end > b.start) {
                all.push((pos, std::cmp::Reverse(end), name));
            }
        }
    }
    all.sort_unstable();
    let mut cursor = 0;
    all.into_iter()
        .filter_map(|(start, std::cmp::Reverse(end), name)| {
            if start < cursor {
                return None;
            }
            cursor = end;
            Some((start, end, name))
        })
        .collect()
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Intent {
    Link,
    Literal,
    Keep,
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Decision {
    index: usize,
    name: String,
    intent: Intent,
}

/// Review decisions are scoped to exact occurrences in the existing draft.
/// The model never supplies byte offsets or markup.
#[derive(Serialize)]
pub struct Choice<'a> {
    index: usize,
    name: &'a str,
    before: String,
    after: String,
    #[serde(skip)]
    start: usize,
    #[serde(skip)]
    end: usize,
}

pub fn choices<'a>(u: &Unit, dict: &'a Glossary) -> Vec<Choice<'a>> {
    if !eligible(u) || u.cn.is_empty() || highest(&u.issues) == Some(Severity::Error) {
        return vec![];
    }
    occurrences(&u.cn, dict, &mut Vec::new())
        .into_iter()
        .filter(|(_, _, name)| literal::can_wrap(u, name, dict))
        .enumerate()
        .map(|(index, (start, end, name))| {
            let before = u.cn[..start]
                .chars()
                .rev()
                .take(12)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            let after = u.cn[end..].chars().take(12).collect();
            Choice {
                index,
                name,
                before,
                after,
                start,
                end,
            }
        })
        .collect()
}

pub fn resolve(u: &Unit, dict: &Glossary, decisions: &[Decision]) -> Option<String> {
    let options = choices(u, dict);
    let mut selected = BTreeMap::new();
    for d in decisions {
        let opt = options.get(d.index)?;
        if opt.name != d.name || selected.insert(d.index, &d.intent).is_some() {
            return None;
        }
    }
    let mut text = u.cn.clone();
    for (i, intent) in selected.into_iter().rev() {
        let c = &options[i];
        match intent {
            Intent::Keep => (),
            Intent::Literal => text.replace_range(
                c.start..c.end,
                &format!("{}{}{}", literal::OPEN, c.name, literal::CLOSE),
            ),
            Intent::Link => {
                if !text[c.end..].starts_with(' ') {
                    text.insert(c.end, ' ')
                }
            }
        }
    }
    Some(text)
}

/// Match each original name once. Explicit source IDs are accounted for by
/// structural validation and never satisfy an additional name reference.
pub(super) fn analyze(
    u: &Unit,
    cn: &str,
    dict: &Glossary,
    generated: Option<&str>,
    out: &mut Checked,
) -> Option<String> {
    if !eligible(u) || dict.is_empty() {
        return None;
    }
    let source = literal::masked(u.source());
    let original: Vec<_> = codes(&source).into_iter().filter_map(tag_id).collect();
    out.stats.source_ids = original
        .iter()
        .copied()
        .chain(linked_ids(&source))
        .filter(|id| dict.contains_key(*id))
        .count();
    let extra_ids = |s: &str| {
        let mut required = original.clone();
        codes(s)
            .into_iter()
            .filter_map(tag_id)
            .filter_map(|id| {
                if let Some(i) = required.iter().position(|v| *v == id) {
                    required.remove(i);
                    None
                } else if dict.contains_key(id) {
                    Some(id.to_owned())
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
    };
    let suggested = extra_ids(generated.unwrap_or_default());
    let mut refs = u.buffs.clone();
    // Older saved projects and standalone inputs can lack localized source
    // dictionaries. An exact rule may still establish an expected effect.
    if refs.is_empty() {
        for id in &suggested {
            refs.push(Reference {
                word: id.clone(),
                ids: vec![id.clone()],
                confirmed: true,
                category: false,
                literal_hint: false,
            });
        }
    }
    let mut used = vec![false; refs.len()];
    for id in extra_ids(&literal::masked(cn)) {
        if let Some(i) = refs
            .iter()
            .enumerate()
            .position(|(i, r)| !used[i] && r.ids.contains(&id))
        {
            used[i] = true;
        }
    }
    // An optional Chinese literal may disambiguate an ordinary name, but
    // cannot satisfy a confirmed mechanical effect by hiding it.
    out.stats.literals = literal::contents(cn).count();
    for label in literal::added_names(u, cn, dict) {
        if let Some((i, _)) = refs
            .iter()
            .enumerate()
            .filter(|(i, r)| {
                !used[*i]
                    && (r.literal_hint || r.category || !r.confirmed)
                    && r.ids
                        .iter()
                        .any(|id| dict.get(id).is_some_and(|n| n.trim() == label))
            })
            .min_by_key(|(_, r)| (!r.category, !r.literal_hint))
        {
            used[i] = true;
        }
    }
    let mut edits = vec![];
    let mut semantic = String::new();
    let mut cursor = 0;
    let mut effects = None;
    for (start, end, name) in occurrences(cn, dict, &mut out.issues) {
        let before = &cn[..start];
        let after = &cn[end..];
        let cue = CN_BEFORE.is_match(before) || CN_AFTER.is_match(after);
        let generic = CN_CATEGORY.is_match(before);
        let agrees = |id: &String| dict.get(id).is_some_and(|n| n.trim() == name);
        let matched = refs
            .iter()
            .enumerate()
            .filter(|(i, r)| !used[*i] && r.ids.iter().any(agrees))
            .min_by_key(|(_, r)| r.category != generic);
        let Some((i, r)) = matched else {
            if (cue || generic) && name.chars().count() > 1 {
                out.issues
                    .push(format!("请核对 Buff 引用「{name}」，原文缺少对应依据"));
                out.stats.ambiguous += 1;
            }
            continue;
        };
        if generic && r.category && r.ids.iter().all(agrees) && literal::can_wrap(u, name, dict) {
            used[i] = true;
            edits.push((
                start..end,
                format!("{}{}{}", literal::OPEN, name, literal::CLOSE),
            ));
            out.stats.wraps += 1;
            out.stats.literals += 1;
            continue;
        }
        if (generic || r.category || r.literal_hint) && !after.starts_with(' ') {
            used[i] = true;
            out.stats.ambiguous += 1;
            out.issues
                .push(format!("请核对 Buff「{name}」是具体引用还是纯文本"));
            continue;
        }
        // LLC uses both plain ammunition and linked Bullet. A physical round
        // count alone does not establish a status link. Preserve either spelling.
        if !cue && ROUND.is_match(before) && r.ids.iter().any(|id| id == "Bullet") {
            used[i] = true;
            continue;
        }
        let quantity = after.trim_start().starts_with("数量");
        if !cue
            && (!r.confirmed && !quantity && !after.starts_with(' ') || name.chars().count() == 1)
        {
            continue;
        }
        if r.ids.iter().any(|id| !agrees(id)) {
            out.issues.push(format!(
                "Buff「{}」存在多个候选译名，请核对「{name}」",
                r.word
            ));
            out.stats.ambiguous += 1;
            used[i] = true;
            continue;
        }
        used[i] = true;
        out.stats.names += 1;
        let spaces = after
            .chars()
            .take_while(|c| matches!(c, '\u{3000}' | '\u{a0}' | '\t'))
            .map(char::len_utf8)
            .sum::<usize>();
        if !after.starts_with(' ') {
            edits.push((end..end + spaces, " ".to_owned()));
            out.stats.spaces += 1;
        }
        // This substitution is internal to mechanics checks. A shared display
        // name needs no unique ID for spacing. Never emit a guessed tag.
        let id = if r.ids.len() == 1 {
            Some(r.ids[0].as_str())
        } else {
            let effects = effects.get_or_insert_with(|| mechanics::parse(u).effects);
            let candidates: BTreeSet<_> = suggested
                .iter()
                .map(String::as_str)
                .chain(effects.iter().filter_map(|e| tag_id(&e.status)))
                .filter(|id| r.ids.iter().any(|v| v == id))
                .collect();
            if candidates.len() == 1 {
                candidates.first().copied()
            } else {
                None
            }
        };
        if let Some(id) = id {
            semantic.push_str(&cn[cursor..start]);
            semantic.push('[');
            semantic.push_str(id);
            semantic.push(']');
            cursor = end + spaces;
        }
    }
    for (r, used) in refs.iter().zip(used) {
        if !used && r.confirmed {
            let names = r
                .ids
                .iter()
                .filter_map(|id| dict.get(id).map(String::as_str))
                .collect::<BTreeSet<_>>();
            if !names.is_empty() {
                out.issues.push(format!(
                    "疑似遗漏或误译 Buff「{}」",
                    names.into_iter().collect::<Vec<_>>().join(" / ")
                ));
                out.stats.mismatches += 1;
            }
        }
    }
    for (range, replacement) in edits.into_iter().rev() {
        out.text.replace_range(range, &replacement);
    }
    if out.stats.wraps > 0 {
        out.issues.push(WRAPPED.into());
    }
    if out.stats.spaces > 0 {
        out.issues.push(FIXED.into());
    }
    if cursor == 0 {
        None
    } else {
        semantic.push_str(&cn[cursor..]);
        Some(semantic)
    }
}
