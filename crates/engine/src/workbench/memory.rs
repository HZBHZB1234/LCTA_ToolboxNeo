//! Stable source context and short-lived translation-memory transactions.
use super::{Config, Project};
use crate::{storage, Job};
use anyhow::Result;
use neo_translation::{Glossary, Unit};
use rusqlite::{params, Connection, OptionalExtension};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
};

const KEY_VERSION: &str = "v4";
const STORY_RADIUS: usize = 2;

/// Derive term IDs from the source languages only. A previous draft, a warning or
/// an unrelated dictionary entry must not change the identity of a translation.
pub(super) fn terms<'a>(
    rows: impl IntoIterator<Item = &'a Unit>,
    dict: &'a Glossary,
) -> BTreeMap<&'a str, &'a str> {
    let mut hits = BTreeMap::new();
    for row in rows {
        for (a, b) in &row.hints {
            hits.insert(a.as_str(), b.as_str());
        }
        for source in [&row.kr, &row.jp, &row.en] {
            for part in source.split('[').skip(1) {
                if let Some((id, _)) = part.split_once(']') {
                    if let Some(name) = dict.get(id) {
                        hits.insert(id, name.as_str());
                    }
                }
            }
        }
    }
    hits
}

fn grouped(u: &Unit) -> bool {
    matches!(u.kind.as_str(), "技能" | "状态") && !u.group.is_empty()
}

fn context_id(u: &Unit) -> &str {
    if grouped(u) {
        &u.group
    } else {
        &u.label
    }
}

/// Store the position separately: insertion elsewhere in the file must never
/// affect the digest. Incremental translation can remove rows after alignment.
#[derive(serde::Serialize, serde::Deserialize, Debug, PartialEq, Eq)]
pub(super) struct SourceContext {
    digest: String,
    position: usize,
}

pub(super) fn nearby(p: &Project, a: usize, b: usize) -> bool {
    let pos = |i: usize| p.contexts.get(context_id(&p.rows[i])).map(|c| c.position);
    pos(a)
        .zip(pos(b))
        .is_some_and(|(x, y)| x.abs_diff(y) <= STORY_RADIUS)
}

pub(super) fn neighbors<'a>(p: &'a Project, selected: &[usize]) -> Vec<&'a Unit> {
    let first = selected[0];
    let u = &p.rows[first];
    // IDs in both the initial and review batches are ordered by source row.
    let (start, end) = if u.kind == "剧情" {
        (
            first.saturating_sub(STORY_RADIUS),
            (selected[selected.len() - 1] + STORY_RADIUS + 1).min(p.rows.len()),
        )
    } else if grouped(u) {
        let mut lo = first;
        while lo > 0 && p.rows[lo - 1].group == u.group {
            lo -= 1;
        }
        let mut hi = first + 1;
        while hi < p.rows.len() && p.rows[hi].group == u.group {
            hi += 1;
        }
        (lo, hi)
    } else {
        return Vec::new();
    };
    (start..end)
        .filter(|i| {
            !selected.contains(i)
                && (u.kind != "剧情" || selected.iter().any(|&ix| nearby(p, ix, *i)))
        })
        .take(24)
        .map(|i| &p.rows[i])
        .collect()
}

fn fingerprint(rows: &[Unit], dict: &Glossary) -> String {
    let context: Vec<_> = rows
        .iter()
        .map(|u| (&u.label, &u.speaker, &u.kr, &u.jp, &u.en))
        .collect();
    let bytes = serde_json::to_vec(&(context, terms(rows, dict))).expect("string-only context");
    format!("{:x}", Sha256::digest(bytes))
}

/// Build once, before the incremental-translation path removes known fields.
/// align() walks each top-level record contiguously. Never key on physical
/// array offsets when the input supplies a stable record ID.
pub(super) fn contexts(rows: &[Unit], dict: &Glossary) -> HashMap<String, SourceContext> {
    let mut out = HashMap::new();
    let mut i = 0;
    while i < rows.len() {
        let u = &rows[i];
        let mut end = i + 1;
        let range = if grouped(u) {
            while end < rows.len() && rows[end].group == u.group {
                end += 1;
            }
            i..end
        } else if u.kind == "剧情" {
            i.saturating_sub(STORY_RADIUS)..(end + STORY_RADIUS).min(rows.len())
        } else {
            i..end
        };
        out.insert(
            context_id(u).to_owned(),
            SourceContext {
                digest: fingerprint(&rows[range], dict),
                position: i,
            },
        );
        i = end;
    }
    out
}

fn key(p: &Project, c: &Config, u: &Unit) -> Result<String> {
    scoped_key(&p.relative, &p.contexts, &p.chapter, c, u)
}
pub(super) fn scoped_key(
    relative: &str,
    contexts: &std::collections::HashMap<String, SourceContext>,
    chapter: &str,
    c: &Config,
    u: &Unit,
) -> Result<String> {
    let context = contexts
        .get(context_id(u))
        .ok_or_else(|| anyhow::anyhow!("原文上下文缺失，请重新打开文件"))?;
    let scope = serde_json::to_string(&(
        KEY_VERSION,
        relative,
        &context.digest,
        chapter,
        &u.hints,
        &c.model,
        &c.mode,
        &c.endpoint,
        c.spacing,
        c.short,
    ))?;
    let scope = if c.provider_id.is_empty()
        || (c.provider_id == "legacy"
            && c.reasoning == "auto"
            && c.workspace.is_empty()
            && c.protocol == "openai")
    {
        scope
    } else {
        serde_json::to_string(&(
            &scope,
            &c.provider_id,
            &c.protocol,
            &c.workspace,
            &c.reasoning,
        ))?
    };
    Ok(format!("{KEY_VERSION}:{}", u.memory_key(&scope)))
}

/// Old keys are 64 lowercase hexadecimal characters. Use the existing PK
/// range to avoid computing the former whole-file digest on fresh installs.
pub(super) fn has_legacy(root: &Path) -> Result<bool> {
    if !root.join("database/neo.db").is_file() {
        return Ok(false);
    }
    Ok(storage::db(root)?.query_row(
        "SELECT EXISTS(SELECT 1 FROM memory WHERE k >= '0' AND k < 'g' AND length(k)=64)",
        [],
        |r| r.get(0),
    )?)
}

pub(super) fn review(db: &Connection, p: &Project, c: &Config, i: usize) -> Result<()> {
    let row = &p.rows[i];
    db.prepare_cached("INSERT OR REPLACE INTO memory(k,cn,manual) VALUES(?1,?2,1)")?
        .execute(params![key(p, c, row)?, row.cn])?;
    Ok(())
}

// A single-row retranslation keeps its original index (also used for context)
// without hashing, looking up or migrating the other rows of the document.
pub(super) struct Keys {
    pub range: std::ops::Range<usize>,
    values: Vec<String>,
}
impl std::ops::Index<usize> for Keys {
    type Output = String;
    fn index(&self, index: usize) -> &Self::Output {
        &self.values[index - self.range.start]
    }
}
pub(super) fn keys(
    db: &mut Connection,
    p: &Project,
    c: &Config,
    j: &Job,
    only: Option<usize>,
) -> Result<Keys> {
    j.check()?;
    let range = if let Some(i) = only {
        anyhow::ensure!(i < p.rows.len(), "记录不存在");
        i..i + 1
    } else {
        0..p.rows.len()
    };
    let mut keys = Vec::with_capacity(range.len());
    let mut moves = vec![];
    let old_scope = (!p.version.is_empty()
        && (c.provider_id.is_empty() || c.provider_id == "legacy"))
        .then(|| {
            format!(
                "{}|{}|{}|{}|{}|{}|{}|2",
                p.relative, p.version, c.model, c.mode, c.endpoint, c.spacing, c.short
            )
        });
    {
        let mut exists = db.prepare_cached("SELECT 1 FROM memory WHERE k=?1")?;
        for u in &p.rows[range.clone()] {
            j.check()?;
            if old_scope.is_none() && only.is_none() && !u.cn.is_empty() && u.issues.is_empty() {
                keys.push(String::new());
                continue;
            }
            let new = key(p, c, u)?;
            if let Some(scope) = &old_scope {
                let old = u.memory_key(scope);
                if exists.exists([&old])? {
                    moves.push((old, new.clone()));
                }
            }
            keys.push(new);
        }
    }
    if !moves.is_empty() {
        let tx = db.transaction()?;
        {
            // An exact old human edit takes precedence over an automatic hit
            // imported from a newer file. A new human edit always wins.
            let mut promote = tx.prepare_cached(
                "INSERT INTO memory(k,cn,manual)
                 SELECT ?1,cn,manual FROM memory WHERE k=?2
                 ON CONFLICT(k) DO UPDATE SET cn=excluded.cn,manual=1
                 WHERE excluded.manual=1 AND memory.manual=0",
            )?;
            let mut retire = tx.prepare_cached("DELETE FROM memory WHERE k=?1")?;
            for (old, new) in moves {
                j.check()?;
                promote.execute(params![new, old])?;
                retire.execute([old])?;
            }
            j.check()?;
        }
        tx.commit()?;
    }
    Ok(Keys {
        range,
        values: keys,
    })
}

/// Reuse one prepared query for all rows in the document. Empty databases
/// need neither key lookups nor extra fingerprints for secondary routes.
pub(super) struct Reader<'a>(Option<rusqlite::CachedStatement<'a>>);
impl<'a> Reader<'a> {
    pub(super) fn new(db: &'a Connection) -> Result<Self> {
        let nonempty = db
            .prepare_cached("SELECT 1 FROM memory LIMIT 1")?
            .exists([])?;
        Ok(Self(if nonempty {
            Some(db.prepare_cached("SELECT cn FROM memory WHERE k=?1")?)
        } else {
            None
        }))
    }
    pub(super) fn empty(&self) -> bool {
        self.0.is_none()
    }
    pub(super) fn lookup(&mut self, key: &str) -> Result<Option<String>> {
        let Some(stmt) = self.0.as_mut() else {
            return Ok(None);
        };
        Ok(stmt.query_row([key], |r| r.get(0)).optional()?)
    }
}
#[cfg(test)]
fn lookup(db: &Connection, key: &str) -> Result<Option<String>> {
    Reader::new(db)?.lookup(key)
}

/// No network requests, validation, draft serialization or UI callbacks while
/// SQLite holds the write lock. Dropping the transaction rolls back the batch.
pub(super) fn insert<'a>(
    tx: &Connection,
    values: impl IntoIterator<Item = (&'a str, &'a str)>,
    j: &Job,
) -> Result<()> {
    let mut stmt = tx.prepare_cached(
        "INSERT INTO memory(k,cn) VALUES(?1,?2)
             ON CONFLICT(k) DO UPDATE SET cn=excluded.cn WHERE memory.manual=0",
    )?;
    for (key, text) in values {
        j.check()?;
        if !text.trim().is_empty() {
            stmt.execute(params![key, text])?;
        }
    }
    j.check()
}
#[cfg(test)]
pub(super) fn commit_batch(
    db: &mut Connection,
    keys: &[String],
    rows: &[Unit],
    ids: &[usize],
    j: &Job,
) -> Result<()> {
    j.check()?;
    let mut valid = ids
        .iter()
        .copied()
        .filter(|&i| rows[i].issues.is_empty() && !rows[i].cn.trim().is_empty())
        .peekable();
    if valid.peek().is_none() {
        return Ok(());
    }
    let tx = db.transaction()?;
    {
        insert(
            &tx,
            valid.map(|i| (keys[i].as_str(), rows[i].cn.as_str())),
            j,
        )?;
    }
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests;
