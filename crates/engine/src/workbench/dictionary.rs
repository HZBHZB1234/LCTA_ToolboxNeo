//! Separate engine IDs, names and plain words. Conflicting translations in a
//! domain are discarded, and terms are never extracted from inside a tag.
use super::*;
use aho_corasick::{AhoCorasick, MatchKind};
use neo_translation::{mechanics::is_name, protection::plain as unmarked};
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(super) enum Domain {
    Entity,
    Status,
    Skill,
    Interface,
}
pub(super) fn domain(file: &str, u: &Unit) -> Domain {
    let lower = file.to_ascii_lowercase();
    if lower.contains("personalities")
        || lower.contains("scenariomodelcodes")
        || lower.contains("character")
        || lower.contains("associationname")
        || lower.contains("unitkeyword")
        || lower.contains("abnormalityname")
        || u.kind == "剧情"
        || u.label.ends_with("/abName")
    {
        return Domain::Entity;
    }
    match u.kind.as_str() {
        "技能" => Domain::Skill,
        "状态" => Domain::Status,
        _ => Domain::Interface,
    }
}
#[derive(Default)]
pub(super) struct Words(std::collections::BTreeMap<(Domain, String), String>);
impl Words {
    pub fn get(&self, domain: Domain, source: &str) -> Option<&String> {
        self.0
            .get(&(domain, source.trim().to_owned()))
            .filter(|s| !s.is_empty())
    }
    pub fn add(&mut self, d: Domain, from: &str, to: &str) {
        let (from, to) = (from.trim(), to.trim());
        if !acceptable(from, to) {
            return;
        }
        self.0
            .entry((d, from.to_owned()))
            .and_modify(|s| {
                if s != to {
                    s.clear()
                }
            })
            .or_insert_with(|| to.to_owned());
    }
    pub fn compile(self) -> Index {
        let words: Vec<_> = self.0.into_iter().filter(|(_, v)| !v.is_empty()).collect();
        let matcher = if words.is_empty() {
            None
        } else {
            AhoCorasick::builder()
                .match_kind(MatchKind::Standard)
                .build(words.iter().map(|v| &v.0 .1))
                .ok()
        };
        Index { matcher, words }
    }
}
fn acceptable(from: &str, to: &str) -> bool {
    (2..=60).contains(&from.chars().count())
        && from != to
        && !from.contains(['[', '<', '{', '\n', '⟦'])
        && !to.contains(['[', '<', '{', '\n', '⟦'])
        && to.chars().any(|c| ('\u{3400}'..='\u{9fff}').contains(&c))
}
pub(super) struct Index {
    matcher: Option<AhoCorasick>,
    words: Vec<((Domain, String), String)>,
}
impl Index {
    pub fn apply(&self, file: &str, u: &mut Unit) {
        let d = domain(file, u);
        let named = is_name(u);
        if let Some(m) = &self.matcher {
            for s in [&u.kr, &u.en, &u.jp] {
                let raw = unmarked(s);
                let mut matches = Vec::new();
                for hit in m.find_overlapping_iter(raw.as_ref()) {
                    let ((cat, word), to) = &self.words[hit.pattern().as_usize()];
                    let exact = s.trim() == word;
                    if *cat != d
                        && *cat != Domain::Entity
                        && !(*cat == Domain::Status && d == Domain::Skill)
                    {
                        continue;
                    }
                    if *cat == Domain::Skill && !exact && word.chars().count() < 4 {
                        continue;
                    }
                    if *cat == Domain::Interface && !exact && word.chars().count() < 5 {
                        continue;
                    }
                    if word == "이상" && (!exact || !named) {
                        continue;
                    }
                    if word.is_ascii()
                        && (raw[..hit.start()].ends_with(|c: char| c.is_ascii_alphanumeric())
                            || raw[hit.end()..].starts_with(|c: char| c.is_ascii_alphanumeric()))
                    {
                        continue;
                    }
                    if (word.len() <= 3 && word.is_ascii() && !exact)
                        || (!named && word.ends_with('.'))
                    {
                        continue;
                    }
                    if matches!(
                        word.as_str(),
                        "Coin" | "Breath" | "Extraction" | "Count" | "Power" | "Skill"
                    ) && !named
                    {
                        continue;
                    }
                    matches.push((
                        hit.start(),
                        std::cmp::Reverse(hit.end()),
                        *cat != d,
                        word,
                        to,
                    ));
                }
                matches.sort_unstable();
                let mut end = 0;
                for (start, std::cmp::Reverse(stop), _, word, to) in matches {
                    if start < end || u.hints.len() >= 24 {
                        continue;
                    }
                    u.hints.insert(word.clone(), to.clone());
                    end = stop;
                }
            }
        }
        if matches!(d, Domain::Skill | Domain::Status) && !named {
            let en = unmarked(&u.en);
            for (a, t) in [
                ("Coin", "硬币"),
                ("Clash Power", "拼点威力"),
                ("Coin Power", "硬币威力"),
                ("Base Power", "基础威力"),
                ("Count", "层数"),
                ("Potency", "强度"),
                ("Poise", "呼吸法"),
            ] {
                if en.split(|c: char| !c.is_alphanumeric()).any(|s| s == a)
                    || (a.contains(' ') && en.contains(a))
                {
                    u.hints.insert(a.into(), t.into());
                }
            }
        }
        if file.to_ascii_lowercase().contains("gacha")
            || file.to_ascii_lowercase().contains("iapproduct")
        {
            for (a, t) in [
                ("Extraction", "提取"),
                ("Target Extraction", "定向提取"),
                ("특정 추출", "定向提取"),
                ("特定抽出", "定向提取"),
            ] {
                if [&u.kr, &u.en, &u.jp].iter().any(|s| s.contains(a)) {
                    u.hints.insert(a.into(), t.into());
                }
            }
        }
    }
}
pub struct Dictionary {
    pub rules: scope::Rules,
    tags: Glossary,
    index: Index,
    buffs: [Option<buffs::Index>; 3],
}
impl Dictionary {
    pub fn new(c: &Config) -> Self {
        Self::with_rules(c, scope::DEFAULT.clone())
    }
    pub fn with_rules(c: &Config, rules: scope::Rules) -> Self {
        let tags = glossary(c, &rules);
        let mut words = Words::default();
        let mut names = [Glossary::new(), Glossary::new(), Glossary::new()];
        if let Ok((original, l)) = paths(c) {
            // Include newly added keyword files even when LLC has no counterpart yet.
            for (locale, map) in ["kr", "en", "jp"].into_iter().zip(&mut names) {
                let prefix = format!("{}_BattleKeywords", locale.to_uppercase());
                let mut files: Vec<_> = fs::read_dir(original.join(locale))
                    .into_iter()
                    .flatten()
                    .flatten()
                    .filter(|e| {
                        let file = e.file_name();
                        let file = file.to_string_lossy();
                        (file.starts_with(&prefix) || file.starts_with("BattleKeywords"))
                            && file.ends_with(".json")
                    })
                    .map(|e| e.path())
                    .collect();
                files.sort();
                for file in files {
                    if rules
                        .for_file(&file.file_name().unwrap().to_string_lossy())
                        .excluded
                    {
                        continue;
                    }
                    if let Ok(doc) = read(&file) {
                        terms(&doc, map);
                    }
                }
            }
            for e in fs::read_dir(l).into_iter().flatten().flatten() {
                let file = e.file_name().to_string_lossy().into_owned();
                if !file.ends_with(".json")
                    || rules.for_file(&file).excluded
                    || ![
                        "BattleKeywords",
                        "ScenarioModelCodes",
                        "AssociationName",
                        "Personality",
                        "Personalities",
                        "Character",
                        "Buf",
                        "Abnormality",
                        "EGOgift",
                        "Item",
                        "Skills",
                        "Passive",
                        "UnitKeyword",
                        "GachaTitle",
                    ]
                    .iter()
                    .any(|p| file.starts_with(p))
                {
                    continue;
                }
                let Ok(cn) = read(&e.path()) else { continue };
                let cn = align_with(&rules, &file, &cn, "kr", &[])
                    .into_iter()
                    .filter(|u| {
                        is_name(u)
                            || ((file.starts_with("AssociationName")
                                || file.starts_with("UnitKeyword"))
                                && u.label.ends_with("/content"))
                            || (file.starts_with("Personalities") && u.label.ends_with("/title"))
                    })
                    .map(|u| (u.label, u.kr))
                    .collect::<HashMap<_, _>>();
                if cn.is_empty() {
                    continue;
                }
                for locale in ["kr", "jp", "en"] {
                    let path =
                        original
                            .join(locale)
                            .join(format!("{}_{}", locale.to_uppercase(), file));
                    let Ok(raw) = read(&path) else { continue };
                    for row in align_with(&rules, &file, &raw, "kr", &[]) {
                        if let Some(t) = cn.get(&row.label) {
                            words.add(domain(&file, &row), &row.kr, t)
                        }
                    }
                }
            }
        }
        Self {
            rules,
            tags,
            index: words.compile(),
            buffs: names.map(buffs::Index::new),
        }
    }
    pub fn annotate(&self, file: &str, rows: &mut [Unit]) -> Glossary {
        for u in rows {
            buffs::annotate(u, &self.buffs);
            self.index.apply(file, u);
            if is_name(u) || file.starts_with("Personalities") {
                // Existing association names are translated independently from the branch number.
                static BRANCH: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
                    regex::Regex::new(r"^([동서남북])부\s+(.+?\s*협회)\s*(\d+)과$").unwrap()
                });
                if let Some(c) = BRANCH.captures(u.source().trim()) {
                    if let Some(org) = u.hints.get(&c[2]) {
                        let dir = match &c[1] {
                            "동" => "东",
                            "서" => "西",
                            "남" => "南",
                            _ => "北",
                        };
                        u.hints.insert(
                            u.source().trim().to_string(),
                            format!("{org} {dir}部{}科", &c[3]),
                        );
                    }
                }
            }
        }
        self.tags.clone()
    }
}
#[test]
fn isolate_terms() {
    let mut w = Words::default();
    for (d, k, v) in [
        (Domain::Interface, "Coin", "铜钱"),
        (Domain::Skill, "Breath", "息"),
        (Domain::Entity, "이상", "李箱"),
        (Domain::Skill, "Extraction", "截除"),
        (Domain::Entity, "Yi Sang", "李箱"),
        (Domain::Entity, "Cold", "冷"),
        (Domain::Entity, "Cold", "寒冷"),
    ] {
        w.add(d, k, v)
    }
    let index = w.compile();
    let mut u = Unit {
        kind: "技能".into(),
        kr: "5 이상".into(),
        en: "Yi Sang: Gain [Breath] Coin Power Cold".into(),
        ..Default::default()
    };
    index.apply("Skills", &mut u);
    assert!(
        !u.hints.contains_key("Breath")
            && !u.hints.contains_key("이상")
            && !u.hints.contains_key("Cold")
    );
    assert_eq!(u.hints["Coin"], "硬币");
    assert_eq!(u.hints["Yi Sang"], "李箱");
    u.en = "Target Extraction: Sinclair".into();
    u.kind = "界面".into();
    index.apply("GachaTitle.json", &mut u);
    assert_eq!(u.hints["Target Extraction"], "定向提取");
}
