//! A translation job gets a deterministic name pass before file-level work starts.
//! Source-only chapter excerpts and speaker names stay bounded and are shared by every batch.
use super::dictionary::{domain, Domain, Index, Words};
use super::*;
use neo_translation::{
    mechanics::{is_name, known_name},
    protection::plain as unmarked,
};
use std::collections::{BTreeMap, BTreeSet};
#[derive(Default)]
pub struct Planner {
    keyword_sources: Glossary,
    candidates: BTreeMap<(Domain, String), Unit>,
    existing: Words,
    chapters: BTreeMap<String, String>,
}
pub struct Plan {
    keywords: Glossary,
    index: Index,
    briefs: BTreeMap<String, String>,
}
fn eligible(u: &Unit) -> bool {
    is_name(u)
        && u.source().chars().count() <= 56
        && unmarked(u.source()) == u.source()
        && !u.source().contains('\n')
        && u.source().chars().any(|c| c.is_alphabetic())
}
impl Planner {
    pub fn collect(&mut self, p: &Project) {
        let mut scene = Vec::new();
        let mut roles = BTreeSet::new();
        for u in &p.rows {
            if eligible(u) {
                if p.file.starts_with("BattleKeywords") && u.path.ends_with("/name") {
                    if let Some(id) = p
                        .doc
                        .pointer(u.path.trim_end_matches("/name"))
                        .and_then(|v| v["id"].as_str())
                    {
                        self.keyword_sources
                            .insert(id.to_owned(), u.source().to_owned());
                    }
                }
                let d = domain(&p.file, u);
                if let Some(n) = known_name(u) {
                    self.existing.add(d, u.source(), n);
                } else {
                    let key = (d, u.source().trim().to_string());
                    self.candidates.entry(key).or_insert_with(|| u.clone());
                }
            }
            if u.kind == "剧情" {
                if !u.speaker.is_empty() {
                    roles.insert(u.speaker.as_str());
                }
                if u.label.ends_with("/title") {
                    roles.insert(u.source());
                }
                if u.label.ends_with("/content") || u.label.ends_with("/dlg") {
                    scene.push(u)
                }
            }
        }
        if scene.len() >= 6 && p.rows.iter().any(|u| u.label.ends_with("/content")) {
            let mut excerpts = Vec::new();
            for i in 0..6 {
                let u = scene[i * (scene.len() - 1) / 5];
                excerpts.push(format!(
                    "{} {}",
                    u.speaker,
                    unmarked(u.source()).chars().take(80).collect::<String>()
                ));
            }
            let roles = roles
                .into_iter()
                .take(14)
                .map(|s| s.chars().take(40).collect::<String>())
                .collect::<Vec<_>>();
            let brief = format!(
                "出场称谓 {}。按剧情顺序的原文摘录 {}",
                roles.join("、"),
                excerpts.join(" … ")
            );
            self.chapters.insert(p.relative.clone(), brief);
        }
    }
    pub fn resolve(
        mut self,
        root: &Path,
        c: &Config,
        j: &Job,
        pool: &mut scheduler::Pool,
    ) -> Result<Plan> {
        let mut rows = vec![];
        let mut scopes = vec![];
        for ((d, src), mut u) in self.candidates {
            if u.method == "人工" && !u.cn.is_empty() && u.issues.is_empty() {
                self.existing.add(d, &src, &u.cn);
                continue;
            }
            let key = format!("{d:?}/{:x}", Sha256::digest(src.as_bytes()));
            u.kind = "术语".into();
            u.group = key.clone();
            u.label = key;
            u.path = String::new();
            u.cn.clear();
            u.method.clear();
            u.issues.clear();
            scopes.push(d);
            rows.push(u);
        }
        if !rows.is_empty() {
            j.set(&format!("统一 {} 个专名", rows.len()), 1);
            let contexts = memory::contexts(&rows, &Glossary::new());
            let terms = Project {
                relative: "@names".into(),
                file: "@names".into(),
                rows,
                doc: Value::Null,
                dict: Glossary::new(),
                version: String::new(),
                contexts,
                chapter: String::new(),
            };
            let p = scheduler::process(root, c, j, vec![terms], true, None, pool)?
                .pop()
                .unwrap();
            for (u, d) in p.rows.iter().zip(scopes) {
                if !u.issues.is_empty()
                    || u.cn.trim().is_empty()
                    || u.cn.contains('\n')
                    || u.cn.chars().count() > 60
                {
                    continue;
                }
                for src in [&u.kr, &u.en, &u.jp] {
                    self.existing.add(d, src, u.cn.trim())
                }
            }
        }
        // Only accepted, unambiguous name translations may supply a new ID.
        let keywords = self
            .keyword_sources
            .into_iter()
            .filter_map(|(id, source)| {
                self.existing
                    .get(Domain::Status, &source)
                    .map(|name| (id, name.clone()))
            })
            .collect();
        Ok(Plan {
            keywords,
            index: self.existing.compile(),
            briefs: self.chapters,
        })
    }
}
impl Plan {
    pub fn apply(&self, p: &mut Project) {
        for (id, name) in &self.keywords {
            p.dict.entry(id.clone()).or_insert_with(|| name.clone());
        }
        p.chapter = self.briefs.get(&p.relative).cloned().unwrap_or_default();
        for row in &mut p.rows {
            self.index.apply(&p.file, row);
        }
        // Preserve original adjacency hashes even when known rows have been filtered out.
    }
}

#[test]
fn chapter_and_canonical_titles() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let c = Config {
        game: String::new(),
        ..Config::default()
    };
    let f = tmp.path().join("KR_Story.json");
    let rows = (0..12)
        .map(|i| json!({"id":i,"title":"인물 명칭","content":format!("장면 {i}"),"model":"Faust"}))
        .collect::<Vec<_>>();
    save(&f, &json!({"dataList":rows}))?;
    let mut p = parse(tmp.path(), &f, &c, &Dictionary::new(&c))?;
    let mut prep = Planner::default();
    prep.collect(&p);
    assert_eq!(prep.candidates.len(), 1);
    let mut words = Words::default();
    words.add(Domain::Entity, "인물 명칭", "人物称谓");
    let plan = Plan {
        keywords: Glossary::new(),
        index: words.compile(),
        briefs: prep.chapters,
    };
    plan.apply(&mut p);
    assert!(
        p.chapter.contains("장면 0")
            && p.chapter.contains("장면 11")
            && p.chapter.contains("Faust")
    );
    assert_eq!(
        p.rows
            .iter()
            .filter(|u| rule(u).as_deref() == Some("人物称谓"))
            .count(),
        12
    );
    Ok(())
}
