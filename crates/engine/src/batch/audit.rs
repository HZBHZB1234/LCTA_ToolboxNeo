//! Inspect the actual output against the input tree. Deliberately independent
//! of align(), its field inventory and the scheduler's pending rows.
use super::*;

#[derive(Default, Serialize)]
struct Coverage {
    strings: usize,
    eligible: usize,
    inherited: usize,
    missing: usize,
    stale: usize,
    excluded: BTreeMap<String, usize>,
    excluded_fields: BTreeMap<String, usize>,
    skipped_files: Vec<String>,
    fields: BTreeMap<String, usize>,
    unclassified: BTreeMap<String, usize>,
    conflicts: usize,
    residual: usize,
    recovered: usize,
    verified_files: usize,
}

fn count(map: &mut BTreeMap<String, usize>, name: &str) {
    *map.entry(name.to_owned()).or_default() += 1;
}
struct Audit<'a> {
    old: &'a Snapshot,
    next: Option<&'a Snapshot>,
    totals: Coverage,
    pending: Vec<Value>,
    issues: Vec<Value>,
}
struct File<'a> {
    name: &'a str,
    source: &'a Value,
    reference: HashMap<String, String>,
    policy: scope::FileRules<'a>,
}
impl Audit<'_> {
    fn issue(&mut self, file: &str, label: &str, severity: &str, message: &str) {
        self.issues.push(json!({"file":file,"field":label,"severity":severity,"method":"成品检查","issues":[message]}));
    }
    fn visit(
        &mut self,
        file: &File<'_>,
        value: &Value,
        mut output: Option<&mut Value>,
        ptr: &str,
        label: &str,
        field: &str,
    ) -> Result<()> {
        let path = file.name;
        match value {
            Value::Object(obj) => {
                if let Some(out) = output.as_deref() {
                    ensure!(
                        out.as_object().is_some_and(
                            |o| o.len() == obj.len() && obj.keys().all(|k| o.contains_key(k))
                        ),
                        "成品对象结构变化 {path} {ptr}"
                    );
                }
                for (name, child) in obj {
                    let escaped = name.replace('~', "~0").replace('/', "~1");
                    self.visit(
                        file,
                        child,
                        output.as_deref_mut().and_then(|o| o.get_mut(name)),
                        &format!("{ptr}/{escaped}"),
                        &format!("{label}/{escaped}"),
                        name,
                    )?;
                }
            }
            Value::Array(items) => {
                if let Some(out) = output.as_deref() {
                    ensure!(
                        out.as_array().is_some_and(|a| a.len() == items.len()),
                        "成品数组长度变化 {path} {ptr}"
                    );
                }
                let mut seen = HashMap::new();
                for (i, child) in items.iter().enumerate() {
                    let key = ["id", "level", "key", "coinIndex"]
                        .iter()
                        .find_map(|&k| child.get(k))
                        .map(|v| format!("={v}"))
                        .unwrap_or_else(|| i.to_string());
                    let n = seen.entry(key.clone()).or_insert(0usize);
                    let part = if *n == 0 { key } else { format!("{key}#{n}") };
                    *n += 1;
                    self.visit(
                        file,
                        child,
                        output.as_deref_mut().and_then(|o| o.get_mut(i)),
                        &format!("{ptr}/{i}"),
                        &format!("{label}/{part}"),
                        field,
                    )?;
                }
            }
            Value::String(src) => {
                self.totals.strings += 1;
                let reference = file
                    .reference
                    .get(label)
                    .filter(|s| scope::useful_reference(s));
                if let Some(reason) = file.policy.exclusion(file.source, ptr, src) {
                    count(&mut self.totals.excluded, reason);
                    count(&mut self.totals.excluded_fields, field);
                    ensure!(
                        output.as_deref().is_none_or(|v| v == value),
                        "被排除的值发生改变 {path} {ptr}"
                    );
                    if untranslated(src)
                        && reference.is_some_and(|s| {
                            s.chars().any(|c| ('\u{3400}'..='\u{9fff}').contains(&c))
                        })
                    {
                        self.totals.conflicts += 1;
                        self.issue(path, label, "warning", "排除规则与零协中文冲突，保留原值");
                    }
                    return Ok(());
                }
                self.totals.eligible += 1;
                count(&mut self.totals.fields, field);
                if !neo_translation::classified_field(field) {
                    count(&mut self.totals.unclassified, field);
                }
                let id = hash(&format!("{path}\n{label}"));
                let stale = reference.is_some_and(|text| {
                    self.old
                        .get(&id)
                        .is_some_and(|(a, b)| *a != hash(src) && *b == hash(text))
                });
                let usable = reference.filter(|_| !stale);
                if usable.is_some() {
                    self.totals.inherited += 1;
                } else {
                    if stale {
                        self.totals.stale += 1;
                    } else {
                        self.totals.missing += 1;
                    }
                    self.pending.push(json!({"file":path,"field":label,"pointer":ptr,"reason":if stale {"stale"}else{"missing"}}));
                }
                if self.next.is_some_and(|next| !next.contains_key(&id)) {
                    self.issue(path, label, "error", "原文可翻译字段未进入处理范围");
                }
                if let Some(out) = output {
                    let s = out.as_str().context("译文字段类型变化")?;
                    if let Some(cn) = usable {
                        if s != cn {
                            if s == src || untranslated(s) || s.trim().is_empty() {
                                *out = json!(cn);
                                self.totals.recovered += 1;
                            } else {
                                self.issue(path, label, "error", "沿用字段与零协参考不一致");
                            }
                        }
                    } else if s.trim().is_empty() {
                        self.issue(path, label, "error", "成品译文为空");
                    } else if untranslated(s) {
                        self.totals.residual += 1;
                        self.issue(path, label, "warning", "成品残留韩文");
                    }
                }
            }
            _ => ensure!(
                output.as_deref().is_none_or(|v| v == value),
                "非文本值发生变化 {path} {ptr}"
            ),
        }
        Ok(())
    }
}

/// Desktop projects may contain previously merged records. Inspect all output
/// leaves, including fields not listed in the patch, without uploading them.
pub(crate) fn desktop(
    name: &str,
    source: &Value,
    output: &mut Value,
    rules: &scope::Rules,
) -> Result<Vec<Value>> {
    let old = Snapshot::new();
    let mut audit = Audit {
        old: &old,
        next: None,
        totals: Coverage::default(),
        pending: vec![],
        issues: vec![],
    };
    let file = File {
        name,
        source,
        reference: HashMap::new(),
        policy: rules.for_file(name),
    };
    ensure!(!file.policy.excluded, "文件已被排除，请重新扫描");
    audit.visit(&file, source, Some(output), "", "", "")?;
    ensure!(
        audit.issues.iter().all(|x| x["severity"] != "error"),
        "导出内容有空译文"
    );
    Ok(audit.issues)
}
pub(super) fn run(
    r: &Request,
    files: &BTreeMap<PathBuf, PathBuf>,
    old: &Snapshot,
    next: &Snapshot,
    rules: &scope::Rules,
    report: &mut Value,
    j: &Job,
) -> Result<()> {
    let mut audit = Audit {
        old,
        next: Some(next),
        totals: Coverage::default(),
        pending: vec![],
        issues: vec![],
    };
    for (rel, src) in files {
        j.check()?;
        let name = rel.to_string_lossy().replace('\\', "/");
        let policy = rules.for_file(&name);
        let out = r.output.join(rel);
        let reference = r.cooked.join(rel);
        let source = if policy.excluded {
            audit.totals.skipped_files.push(name.clone());
            if !r.scan {
                ensure!(fs::read(src)? == fs::read(&out)?, "排除文件被修改 {name}");
            }
            let Ok(doc) = read(src) else {
                continue;
            };
            doc
        } else {
            read(src)?
        };
        let mut output = if r.scan { None } else { Some(read(&out)?) };
        let before = audit.totals.recovered;
        let file = File {
            name: &name,
            source: &source,
            reference: if reference.is_file() {
                references(&read(&reference)?)
            } else {
                HashMap::new()
            },
            policy,
        };
        audit.visit(&file, &source, output.as_mut(), "", "", "")?;
        if let Some(doc) = output {
            if audit.totals.recovered != before {
                save(&out, &doc)?;
                ensure!(read(&out)? == doc, "修复后的成品回读失败 {name}");
            }
            audit.totals.verified_files += 1;
        }
    }
    let mut entries = report["issues"]
        .take()
        .as_array()
        .cloned()
        .unwrap_or_default();
    for finding in audit.issues {
        if let Some(existing) = entries
            .iter_mut()
            .find(|e| e["file"] == finding["file"] && e["field"] == finding["field"])
        {
            if finding["severity"] == "error" || existing["severity"] == "info" {
                existing["severity"] = finding["severity"].clone();
            }
            existing["issues"]
                .as_array_mut()
                .unwrap()
                .push(finding["issues"][0].clone());
        } else {
            entries.push(finding);
        }
    }
    for (name, level) in [
        ("errors", "error"),
        ("warnings", "warning"),
        ("infos", "info"),
    ] {
        report[name] = json!(entries.iter().filter(|e| e["severity"] == level).count());
    }
    report["issues"] = json!(entries);
    report["coverage"] = json!(audit.totals);
    report["coverage"]["rules"] = json!(rules.revision);
    report["incremental"] = Value::Array(audit.pending);
    ensure!(
        audit.totals.eligible == next.len()
            && audit.totals.inherited == report["authority"].as_u64().unwrap() as usize,
        "提取范围与独立扫描不一致"
    );
    Ok(())
}
