//! Portable offline/online batch runner. All paths are supplied explicitly.
use super::*;
use neo_translation::{buffs, check, highest, references, scope, untranslated, Severity};
pub(crate) mod audit;
#[cfg(test)]
mod tests;
use providers::{normalize, preset, valid_id};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::time::Instant;
use workbench::{
    planning::Planner,
    scheduler::{stream_with_pool, Pool},
    Dictionary, Project,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    raw: PathBuf,
    cooked: PathBuf,
    state: PathBuf,
    output: PathBuf,
    report: PathBuf,
    providers: Vec<Provider>,
    mode: String,
    #[serde(default)]
    scan: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Provider {
    id: String,
    kind: String,
    model: String,
    concurrency: usize,
    #[serde(default)]
    key_env: String,
    #[serde(default)]
    endpoint: String,
    #[serde(default)]
    protocol: String,
    #[serde(default)]
    workspace: String,
    #[serde(default)]
    rpm: u64,
    #[serde(default)]
    tpm: u64,
    #[serde(default)]
    timeout: Option<u64>,
    #[serde(default)]
    reasoning: Option<String>,
}
impl Provider {
    fn config(&self, r: &Request) -> Result<Config> {
        let (url, protocol, currency) = if self.kind == "custom" {
            (
                normalize(&self.endpoint)?,
                if self.protocol.is_empty() {
                    "openai"
                } else {
                    &self.protocol
                },
                "USD",
            )
        } else {
            let p = preset(&self.kind).context("未知供应商")?;
            let default = p["endpoint"].as_str().context("缺少地址")?;
            ensure!(
                self.endpoint.is_empty()
                    || self.endpoint == default
                    || p["regions"]
                        .as_object()
                        .is_some_and(|m| m.values().any(|x| x == &self.endpoint)),
                "供应商地域错误"
            );
            ensure!(!self.key_env.is_empty(), "请指定密钥环境变量");
            (
                if self.endpoint.is_empty() {
                    default.to_owned()
                } else {
                    self.endpoint.clone()
                },
                p["protocol"].as_str().unwrap(),
                p["currency"].as_str().unwrap(),
            )
        };
        let cap = match self.kind.as_str() {
            "go" => 20,
            "deepseek" => 2000,
            _ => 4096,
        };
        let timeout = self.timeout.unwrap_or(90);
        let reasoning = self.reasoning.clone().unwrap_or_else(|| "auto".into());
        ensure!(
            matches!(
                reasoning.as_str(),
                "auto" | "default" | "low" | "high" | "off"
            ) && matches!(protocol, "anthropic" | "openai")
                && valid_id(&self.model)
                && valid_id(&self.id)
                && (1..=cap).contains(&self.concurrency)
                && (10..=600).contains(&timeout),
            "无效模型、协议、超时或并发设置"
        );
        ensure!(
            self.key_env
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b == b'_' || b.is_ascii_digit()),
            "密钥变量名格式错误"
        );
        Ok(Config {
            endpoint: url,
            protocol: protocol.into(),
            currency: currency.into(),
            model: self.model.clone(),
            provider_id: self.id.clone(),
            account_name: self.id.clone(),
            provider_kind: self.kind.clone(),
            key_env: self.key_env.clone(),
            concurrency: self.concurrency,
            mode: r.mode.clone(),
            workspace: self.workspace.clone(),
            rpm: self.rpm,
            tpm: self.tpm,
            timeout,
            reasoning,
            raw: Some(r.raw.clone()),
            cooked: Some(r.cooked.clone()),
            ..Default::default()
        })
    }
}
type Snapshot = BTreeMap<String, (String, String)>;
fn hash(s: &str) -> String {
    format!("{:x}", Sha256::digest(s.as_bytes()))
}
fn rel(path: &Path) -> Result<PathBuf> {
    let raw = path
        .file_name()
        .and_then(|v| v.to_str())
        .context("无效原文文件名")?;
    let path = path.with_file_name(raw.strip_prefix("KR_").unwrap_or(raw));
    for s in path.iter() {
        name(s.to_str().context("路径编码错误")?)?;
    }
    Ok(path)
}
struct Task {
    path: PathBuf,
    relative: PathBuf,
}
fn merge(
    t: &Task,
    r: &Request,
    previous: &Snapshot,
    mut next: Option<&mut Snapshot>,
    c: &Config,
    dict: &Dictionary,
) -> Result<Option<Project>> {
    let reference = r.cooked.join(&t.relative);
    if dict.rules.for_file(&t.relative.to_string_lossy()).excluded {
        if !r.scan && next.is_some() {
            let dest = r.output.join(&t.relative);
            fs::create_dir_all(dest.parent().context("输出路径无效")?)?;
            fs::copy(&t.path, dest)?;
        }
        return Ok(None);
    }
    let mut p = match workbench::parse_with(&t.path, c, dict, false) {
        Ok(p) => p,
        Err(e) if e.to_string() == "没有识别到可翻译的字段" => {
            if !r.scan && next.is_some() {
                let out = r.output.join(&t.relative);
                fs::create_dir_all(out.parent().context("输出路径无效")?)?;
                fs::copy(&t.path, &out)?;
            }
            return Ok(None);
        }
        Err(e) => return Err(e),
    };
    p.relative = t
        .relative
        .to_str()
        .context("路径编码错误")?
        .replace('\\', "/");
    let known = if reference.is_file() {
        references(&read(&reference)?)
    } else {
        HashMap::new()
    };
    let mut pending = vec![];
    for mut u in p.rows.drain(..) {
        let key = hash(&format!("{}\n{}", p.relative, u.label));
        let source = hash(u.source());
        let target = known.get(&u.label).filter(|s| scope::useful_reference(s));
        let checksum = target.map(|s| hash(s)).unwrap_or_default();
        let stale = previous
            .get(&key)
            .is_some_and(|(a, b)| a != &source && b == &checksum);
        if let Some(ref mut dest) = next {
            dest.insert(
                key.clone(),
                if stale {
                    previous[&key].clone()
                } else {
                    (source, checksum)
                },
            );
        }
        if let Some(cn) = target.filter(|_| !stale) {
            *p.doc.pointer_mut(&u.path).context("字段位置丢失")? = json!(cn);
        } else {
            // Only an aligned, non-stale reference may be used after a failed repair.
            // A Korean placeholder identical to the source is not a translation.
            if !stale {
                u.fallback = known
                    .get(&u.label)
                    .filter(|text| !text.trim().is_empty() && text.as_str() != u.source())
                    .cloned();
            }
            pending.push(u)
        }
    }
    p.rows = pending;
    if p.rows.is_empty() {
        if !r.scan && next.is_some() {
            save(&r.output.join(&t.relative), &p.doc)?;
        }
        return Ok(None);
    }
    Ok(Some(p))
}
fn execute(r: &Request, j: &Job, report: &mut Value) -> Result<()> {
    ensure!(
        matches!(r.mode.as_str(), "standard" | "quality" | "quick"),
        "无效翻译模式"
    );
    ensure!(
        r.cooked.is_dir() && ["kr", "jp", "en"].iter().all(|l| r.raw.join(l).is_dir()),
        "需要三语原文和零协目录"
    );
    let mut ids = std::collections::HashSet::new();
    let mut providers = r
        .providers
        .iter()
        .map(|p| p.config(r))
        .collect::<Result<Vec<_>>>()?;
    ensure!(
        providers.iter().all(|v| ids.insert(v.provider_id.clone())),
        "账号 ID 重复"
    );
    ensure!(!providers.is_empty(), "请配置翻译供应商");
    let mut c = providers.remove(0);
    c.routes = providers;
    let baseline = r.state.join("baseline.json");
    let old: Snapshot = if baseline.is_file() {
        serde_json::from_slice(&fs::read(&baseline)?)?
    } else {
        Snapshot::new()
    };
    let raw = r.raw.join("kr");
    let mut files = BTreeMap::new();
    for entry in walkdir::WalkDir::new(&raw) {
        let entry = entry?;
        ensure!(!entry.file_type().is_symlink(), "不支持链接");
        if !entry.file_type().is_file() || entry.path().extension().is_none_or(|x| x != "json") {
            continue;
        }
        let relative = rel(entry.path().strip_prefix(&raw)?)?;
        ensure!(
            files.insert(relative, entry.into_path()).is_none(),
            "原文路径冲突"
        );
    }
    ensure!(!files.is_empty(), "原文目录为空");
    if !r.scan {
        ensure!(!r.output.exists(), "请使用全新的输出目录");
        fs::create_dir_all(&r.output)?;
        for item in walkdir::WalkDir::new(&r.cooked) {
            let item = item?;
            ensure!(!item.file_type().is_symlink(), "不支持链接");
            if !item.file_type().is_file() {
                continue;
            }
            let rel = item.path().strip_prefix(&r.cooked)?;
            if rel.extension().is_some_and(|x| x == "json") && !rel.starts_with("Info") {
                continue;
            }
            let dest = r.output.join(rel);
            fs::create_dir_all(dest.parent().unwrap())?;
            fs::copy(item.path(), dest)?;
        }
    }
    fs::create_dir_all(r.state.join("database"))?;
    let dict = Dictionary::with_rules(&c, workbench::exclusions(&r.state)?);
    let mut planner = Planner::default();
    let mut tasks = vec![];
    let mut next = Snapshot::new();
    let mut missing = 0;
    report["files"] = json!(files.len());
    for (relative, path) in &files {
        let (relative, path) = (relative.clone(), path.clone());
        let t = Task { path, relative };
        if let Some(p) = merge(&t, r, &old, Some(&mut next), &c, &dict)
            .with_context(|| format!("读取 {}", t.relative.display()))?
        {
            missing += p.rows.len();
            planner.collect(&p);
            tasks.push(t);
        }
    }
    report["pending"] = json!(missing);
    report["fields"] = json!(next.len());
    report["authority"] = json!(next.len() - missing);
    report["changed_files"] = json!(tasks.len());
    eprintln!("范围 {} 个字段，需处理 {missing} 个字段", next.len());
    if r.scan {
        audit::run(r, &files, &old, &next, &dict.rules, report, j)?;
        return Ok(());
    }
    report["warnings"] = json!(0);
    report["infos"] = json!(0);
    report["fallbacks"] = json!(0);
    report["errors"] = json!(0);
    report["issues"] = json!([]);
    let mut buff_stats = buffs::Stats::default();
    report["buffs"] = json!(buff_stats);
    if !tasks.is_empty() {
        let mut pool = Pool::new(&c)?;
        let names = planner.resolve(&r.state, &c, j, &mut pool)?;
        let mut methods = BTreeMap::<String, usize>::new();
        let mut failures = Vec::new();
        let mut warnings = 0usize;
        let mut infos = 0usize;
        let mut fallbacks = 0usize;
        let mut details = Vec::new();
        let count = stream_with_pool(
            &mut pool,
            &r.state,
            &c,
            j,
            tasks.len(),
            |i| {
                let mut p =
                    merge(&tasks[i], r, &old, None, &c, &dict)?.context("输入范围发生变化")?;
                names.apply(&mut p);
                Ok(Some(p))
            },
            |rx| {
                let mut n = 0;
                for (i, mut p) in rx {
                    for u in &p.rows {
                        *methods.entry(u.method.clone()).or_default() += 1;
                        let checked = check(u, &u.cn, &p.dict);
                        buff_stats.record(u, &checked);
                        let mut issues = checked.issues;
                        // Keep scheduler diagnostics alongside the independent final check.
                        issues.extend(u.issues.iter().cloned());
                        issues.sort();
                        issues.dedup();
                        if u.method.starts_with("回退") {
                            fallbacks += 1;
                        }
                        if let Some(level) = highest(&issues) {
                            let entry = json!({"file":p.relative,"field":u.label,"severity":level,
                                "method":u.method,"issues":issues});
                            match level {
                                Severity::Error => failures.push(entry),
                                Severity::Warning => {
                                    warnings += 1;
                                    details.push(entry);
                                }
                                Severity::Info => {
                                    infos += 1;
                                    details.push(entry);
                                }
                            }
                        }
                        *p.doc.pointer_mut(&u.path).context("输出字段丢失")? = json!(checked.text);
                    }
                    save(&r.output.join(&tasks[i].relative), &p.doc)?;
                    n += 1;
                }
                Ok(n)
            },
        )?;
        report["methods"] = json!(methods);
        report["buffs"] = json!(buff_stats);
        report["warnings"] = json!(warnings);
        report["infos"] = json!(infos);
        report["fallbacks"] = json!(fallbacks);
        report["errors"] = json!(failures.len());
        let safe = failures.is_empty();
        failures.extend(details);
        report["issues"] = json!(failures);
        ensure!(count == tasks.len(), "文件处理不完整，已阻止发布");
        if !safe {
            eprintln!("检测到未修复的结构错误，继续收集成品诊断");
        }
    }
    audit::run(r, &files, &old, &next, &dict.rules, report, j)?;
    ensure!(
        report["errors"].as_u64() == Some(0),
        "存在未修复的结构错误，已阻止发布"
    );
    save(&r.state.join("candidate.json"), &next)?;
    Ok(())
}
pub fn run(path: &Path) -> Result<()> {
    let r: Request = serde_json::from_value(read(path)?)?;
    let j = Job::default();
    let start = Instant::now();
    // A failed new attempt must never expose the last attempt's candidate.
    if !r.scan {
        let candidate = r.state.join("candidate.json");
        if candidate.try_exists()? {
            plain(&candidate)?;
            fs::remove_file(candidate)?;
        }
    }
    let mut report = json!({"engine":env!("CARGO_PKG_VERSION")});
    let conn = db_setup(&r.state)?;
    let last: i64 = conn.query_row("SELECT coalesce(max(rowid),0) FROM usage_log", [], |v| {
        v.get(0)
    })?;
    let result = execute(&r, &j, &mut report);
    report["ok"] = json!(result.is_ok());
    report["elapsed_ms"] = json!(start.elapsed().as_millis() as u64);
    report["switches"] = json!(*j.events.lock().unwrap());
    let rows=conn.prepare("SELECT provider,model,currency,count(*),sum(prompt),sum(completion),sum(estimate),sum(allowance) FROM usage_log WHERE rowid>?1 GROUP BY provider,model,currency")?.query_map([last],|q|Ok(json!({"account":q.get::<_,String>(0)?,"model":q.get::<_,String>(1)?,"currency":q.get::<_,String>(2)?,"calls":q.get::<_,u64>(3)?,"input":q.get::<_,Option<u64>>(4)?,"output":q.get::<_,Option<u64>>(5)?,"cost":q.get::<_,Option<f64>>(6)?,"allowance":q.get::<_,Option<f64>>(7)?})))?.collect::<rusqlite::Result<Vec<_>>>()?;
    report["usage"] = json!(rows);
    if let Err(ref error) = result {
        report["error"] = json!(error.to_string());
    }
    save(&r.report, &report)?;
    result
}
fn db_setup(state: &Path) -> Result<rusqlite::Connection> {
    fs::create_dir_all(state.join("database"))?;
    db(state)
}
