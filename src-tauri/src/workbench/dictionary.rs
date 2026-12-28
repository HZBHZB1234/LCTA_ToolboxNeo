use super::*;
use aho_corasick::{AhoCorasick, MatchKind};
pub struct Dictionary {
    tags: Glossary,
    pairs: Vec<(String, String)>,
    index: Option<AhoCorasick>,
}
impl Dictionary {
    pub fn new(c: &Config) -> Self {
        let tags = glossary(c);
        let mut words = HashMap::new();
        if let Ok(l) = lang(c) {
            let active = packages::active(c);
            if name(&active).is_ok() {
                let original = l.parent().unwrap().join("Assets/Resources_moved/Localize");
                for e in fs::read_dir(l.join(active)).into_iter().flatten().flatten() {
                    let file = e.file_name().to_string_lossy().into_owned();
                    if !file.ends_with(".json")
                        || ![
                            "BattleKeywords",
                            "AssociationName",
                            "Personality",
                            "Character",
                            "Buf",
                            "Buff",
                            "Abnormality",
                            "EGOgift",
                            "Item",
                            "Skills",
                            "Passive",
                        ]
                        .iter()
                        .any(|p| file.starts_with(p))
                    {
                        continue;
                    }
                    let Ok(cn) = read(&e.path()) else { continue };
                    let cn = align(&file, &cn, "kr", &[])
                        .into_iter()
                        .filter(|u| u.path.ends_with("/name") || u.path.ends_with("/displayName"))
                        .map(|u| (u.label, u.kr))
                        .collect::<HashMap<_, _>>();
                    if cn.is_empty() {
                        continue;
                    }
                    for locale in ["kr", "jp", "en"] {
                        let path = original.join(locale).join(format!(
                            "{}_{}",
                            locale.to_uppercase(),
                            file
                        ));
                        let Ok(raw) = read(&path) else { continue };
                        for row in align(&file, &raw, "kr", &[]) {
                            if let Some(t) = cn.get(&row.label) {
                                let from = row.kr.trim();
                                let to = t.trim();
                                if from == to
                                    || !(2..=40).contains(&from.chars().count())
                                    || from.contains(['[', '<', '{', '\n'])
                                    || to.is_empty()
                                    || !to.chars().any(|v| ('\u{3400}'..='\u{9fff}').contains(&v))
                                {
                                    continue;
                                }
                                words
                                    .entry(from.to_string())
                                    .and_modify(|old: &mut String| {
                                        if old != to {
                                            old.clear()
                                        }
                                    })
                                    .or_insert_with(|| to.to_owned());
                            }
                        }
                    }
                }
            }
        }
        let mut pairs = words
            .into_iter()
            .filter(|e| !e.1.is_empty())
            .collect::<Vec<_>>();
        pairs.sort_unstable();
        let index = (!pairs.is_empty())
            .then(|| {
                AhoCorasick::builder()
                    .match_kind(MatchKind::LeftmostLongest)
                    .build(pairs.iter().map(|e| &e.0))
                    .ok()
            })
            .flatten();
        Self { tags, pairs, index }
    }
    pub fn annotate(&self, rows: &mut [Unit]) -> Glossary {
        if let Some(index) = &self.index {
            for u in rows.iter_mut() {
                for s in [&u.kr, &u.en, &u.jp] {
                    for m in index.find_iter(s) {
                        let (a, b) = &self.pairs[m.pattern().as_usize()];
                        if a.is_ascii()
                            && (s[..m.start()].ends_with(|v: char| v.is_ascii_alphanumeric())
                                || s[m.end()..].starts_with(|v: char| v.is_ascii_alphanumeric()))
                        {
                            continue;
                        }
                        u.hints.insert(a.clone(), b.clone());
                        if u.hints.len() >= 24 {
                            break;
                        }
                    }
                }
            }
        }
        let mut terms = self.tags.clone();
        for row in rows {
            terms.extend(row.hints.clone())
        }
        terms
    }
}
