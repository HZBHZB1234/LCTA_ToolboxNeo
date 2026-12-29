//! Validate a group of edits against one draft and return just the changed fields.
//! Source coordinates and the old translation detect stale WebView selections.
use super::*;

#[derive(Deserialize)]
pub struct Revision {
    index: usize,
    path: String,
    label: String,
    before: String,
    source: String,
    text: String,
}

fn apply(p: &mut Project, index: usize, text: String) -> Result<()> {
    let row = p.rows.get_mut(index).context("记录失效")?;
    row.cn = text;
    row.issues = validate(row, &row.cn, &p.dict);
    row.method = "人工".into();
    Ok(())
}

// Keep the original engine API available to non-interactive callers.
pub fn review(root: &Path, c: &Config, i: usize, cn: &str) -> Result<Value> {
    let mut p = load(root)?;
    apply(&mut p, i, cn.to_owned())?;
    let valid = p.rows[i].issues.is_empty().then_some(i);
    publish(root, c, &p, &serde_json::to_vec(&p)?, valid)?;
    Ok(present(&p))
}

/// Sync the staged bytes before acquiring SQLite's write lock. Leave the
/// transaction open through the atomic replacement so a locked or read-only
/// draft never publishes edits to translation memory.
fn publish(
    root: &Path,
    c: &Config,
    p: &Project,
    bytes: &[u8],
    valid: impl IntoIterator<Item = usize>,
) -> Result<i64> {
    let path = project_path(root);
    let tmp = crate::storage::stage_write(&path, bytes)?;
    let mut conn = db(root)?;
    let tx = conn.transaction()?;
    for i in valid {
        memory::review(&tx, p, c, i)?;
    }
    let count = tx.query_row("SELECT count(*) FROM memory", [], |r| r.get(0))?;
    tmp.persist(&path)
        .context("保存草稿失败，请检查文件占用和写入权限")?;
    tx.commit()
        .context("草稿已保存，翻译记忆写入失败，请重新载入草稿")?;
    Ok(count)
}

/// One warm draft per desktop window. Validate the complete on-disk bytes:
/// timestamps alone cannot detect same-size replacements on every filesystem.
/// Bypass large files, and drop the cache on any rejected revision.
#[derive(Default)]
pub struct ReviewCache(Option<(Vec<u8>, Project)>);

impl ReviewCache {
    pub fn clear(&mut self) {
        self.0 = None;
    }
    pub fn save(
        &mut self,
        root: &Path,
        c: &Config,
        file: &str,
        edits: Vec<Revision>,
    ) -> Result<Value> {
        let path = project_path(root);
        let mut bytes = fs::read(&path).context("请先打开原文")?;
        let mut p = match self.0.take() {
            Some((saved, project)) if saved == bytes => project,
            _ => parse_draft(&bytes)?,
        };
        ensure!(file == p.relative, "当前文件已改变，请重新打开草稿");
        ensure!(
            !edits.is_empty() && edits.len() <= p.rows.len(),
            "修订数量无效"
        );
        let mut seen = std::collections::HashSet::with_capacity(edits.len());
        let mut changes = Vec::with_capacity(edits.len());
        let mut valid = Vec::new();
        for edit in edits {
            let i = edit.index;
            ensure!(seen.insert(i), "同一条目不能重复修订");
            let row = p.rows.get(i).context("记录失效")?;
            ensure!(
                row.label == edit.label
                    && row.path == edit.path
                    && row.cn == edit.before
                    && row.source() == edit.source,
                "第 {} 条原文或译文已改变，请先核对草稿",
                i + 1
            );
            apply(&mut p, i, edit.text)?;
            let u = &p.rows[i];
            if u.issues.is_empty() {
                valid.push(i);
            }
            changes.push(json!({"index":i,"cn":u.cn,"method":u.method,"issues":u.issues}));
        }
        bytes.clear();
        serde_json::to_writer(&mut bytes, &p)?;
        let count = publish(root, c, &p, &bytes, valid)?;
        if bytes.capacity() <= 12 * 1024 * 1024 && p.rows.len() <= 24_000 {
            self.0 = Some((bytes, p));
        }
        Ok(json!({"changes":changes,"memory":count}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(n: usize) -> Result<(tempfile::TempDir, Project)> {
        let t = tempfile::tempdir()?;
        fs::create_dir(t.path().join("database"))?;
        let path = t.path().join("EN_UI.json");
        let items: Vec<_> = (0..n)
            .map(|id| json!({"id":id,"text":"Open {0}"}))
            .collect();
        save(&path, &json!({"dataList":items}))?;
        let p = from_path(t.path(), &path, &Config::default())?;
        Ok((t, p))
    }

    fn edit(p: &Project, index: usize, text: &str) -> Revision {
        let u = &p.rows[index];
        Revision {
            index,
            label: u.label.clone(),
            path: u.path.clone(),
            before: u.cn.clone(),
            source: u.source().to_owned(),
            text: text.to_owned(),
        }
    }

    #[test]
    fn revisions_are_sparse_and_only_valid_edits_enter_memory() -> Result<()> {
        let (t, p) = fixture(100)?;
        let c = Config::default();
        let r = ReviewCache::default().save(
            t.path(),
            &c,
            &p.relative,
            vec![edit(&p, 0, "打开 {0}"), edit(&p, 98, "打开")],
        )?;
        assert_eq!(r["changes"].as_array().unwrap().len(), 2);
        assert!(r.get("rows").is_none());
        assert_eq!(r["memory"], 1);
        assert!(!r["changes"][1]["issues"].as_array().unwrap().is_empty());
        let saved = load(t.path())?;
        assert_eq!(saved.rows[0].cn, "打开 {0}");
        assert_eq!(saved.rows[98].cn, "打开");
        assert_eq!(saved.rows[1].cn, "");
        assert!(export(t.path()).is_err());
        Ok(())
    }

    #[test]
    fn reject_stale_or_duplicate_edits_before_any_writes() -> Result<()> {
        let (t, p) = fixture(3)?;
        let c = Config::default();
        let initial = fs::read(project_path(t.path()))?;
        let mut stale = edit(&p, 1, "打开 {0}");
        stale.before.push('!');
        let change = || edit(&p, 0, "开始 {0}");
        assert!(ReviewCache::default()
            .save(t.path(), &c, &p.relative, vec![change(), stale])
            .is_err());
        assert!(ReviewCache::default()
            .save(t.path(), &c, &p.relative, vec![change(), change()])
            .is_err());
        assert!(ReviewCache::default()
            .save(t.path(), &c, "other", vec![change()])
            .is_err());
        assert_eq!(fs::read(project_path(t.path()))?, initial);
        let count: i64 =
            db(t.path())?.query_row("SELECT count(*) FROM memory", [], |r| r.get(0))?;
        assert_eq!(count, 0);
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn locked_draft_rolls_back_memory_and_allows_retry() -> Result<()> {
        use std::os::windows::fs::OpenOptionsExt;
        let (t, p) = fixture(3)?;
        let c = Config::default();
        let root = t.path();
        let path = project_path(root);
        let before = fs::read(&path)?;
        // FILE_SHARE_READ | FILE_SHARE_WRITE, intentionally omit FILE_SHARE_DELETE.
        let lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(3)
            .open(&path)?;
        let mut cache = ReviewCache::default();
        let save = || vec![edit(&p, 0, "打开 {0}"), edit(&p, 1, "开始 {0}")];
        let failure = cache.save(root, &c, &p.relative, save()).unwrap_err();
        assert!(failure.to_string().contains("保存草稿失败"));
        assert_eq!(before, fs::read(&path)?);
        let count: i64 = db(root)?.query_row("SELECT count(*) FROM memory", [], |r| r.get(0))?;
        assert_eq!(count, 0);
        drop(lock);
        let result = cache.save(root, &c, &p.relative, save())?;
        assert_eq!(result["memory"], 2);
        assert_eq!(load(root)?.rows[1].cn, "开始 {0}");
        Ok(())
    }

    #[test]
    fn warm_cache_detects_same_length_replacements() -> Result<()> {
        let (t, p) = fixture(4)?;
        let c = Config::default();
        let mut cache = ReviewCache::default();
        cache.save(t.path(), &c, &p.relative, vec![edit(&p, 0, "打开 {0}")])?;
        assert!(cache.0.is_some());
        let mut changed = load(t.path())?;
        let old = edit(&changed, 0, "界面 {0}");
        let len = fs::metadata(project_path(t.path()))?.len();
        changed.rows[0].cn = "关闭 {0}".into();
        save_draft(t.path(), &changed)?;
        assert_eq!(len, fs::metadata(project_path(t.path()))?.len());
        assert!(cache.save(t.path(), &c, &p.relative, vec![old]).is_err());
        assert!(cache.0.is_none());
        assert_eq!(load(t.path())?.rows[0].cn, "关闭 {0}");
        Ok(())
    }
    #[test]
    #[ignore = "timing comparison on a local synthetic draft"]
    fn compare_review_payload() -> Result<()> {
        let (base, p) = fixture(10_000)?;
        let (new_root, new_project) = fixture(10_000)?;
        let c = Config::default();
        let mut old = vec![];
        let mut new = vec![];
        let mut cache = ReviewCache::default();
        for round in 0..10 {
            for sparse in [round % 2 == 0, round % 2 != 0] {
                let start = std::time::Instant::now();
                let result = if sparse {
                    cache.save(
                        new_root.path(),
                        &c,
                        &new_project.relative,
                        vec![edit(&new_project, round, "打开 {0}")],
                    )?
                } else {
                    review(base.path(), &c, round, "打开 {0}")?
                };
                let bytes = serde_json::to_vec(&result)?.len();
                let elapsed = start.elapsed();
                if round > 0 {
                    let times = if sparse { &mut new } else { &mut old };
                    times.push((elapsed, bytes));
                }
            }
        }
        old.sort_unstable();
        new.sort_unstable();
        println!(
            "10k draft, median incl. serialization: full {:?}, patch {:?}",
            old[4], new[4]
        );
        assert!(new[4].1 * 100 < old[4].1);
        assert_eq!(
            present(&load(base.path())?),
            present(&load(new_root.path())?)
        );
        assert_eq!(p.relative, new_project.relative);
        assert!(load(new_root.path())?.rows[..10]
            .iter()
            .all(|r| r.cn == "打开 {0}"));
        Ok(())
    }
}
