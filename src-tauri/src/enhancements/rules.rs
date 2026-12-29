//! User-supplied local JSON only. Never load binaries or follow paths in a rules file.
use super::*;
struct Rule {
    file: Regex,
    aim: Vec<Vec<String>>,
    edits: Vec<(String, String, Option<Regex>, bool)>,
}
fn compile(doc: &Value) -> Result<Vec<Rule>> {
    let mut rules = vec![];
    for v in doc["rules"].as_array().context("缺少规则")? {
        let file = Regex::new(v["aimFile"].as_str().unwrap_or(""))?;
        let aim = v["aim"]
            .as_str()
            .unwrap_or("")
            .split(',')
            .map(|a| {
                a.trim()
                    .split('.')
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect()
            })
            .collect();
        let mut edits = vec![];
        for a in v["action"].as_array().into_iter().flatten() {
            let Some(from) = a["from"].as_str().filter(|s| !s.is_empty()) else {
                continue;
            };
            let mut to = a["to"].as_str().unwrap_or("").to_owned();
            let re = if a["mode"] == "regex" {
                for n in 1..10 {
                    to = to.replace(&format!(r"\{n}"), &format!("${{{n}}}"));
                }
                let pattern = from.replace(r"(?<!\w)", r"\b").replace(r"(?!\w)", r"\b");
                Some(Regex::new(&pattern)?)
            } else {
                None
            };
            edits.push((from.to_owned(), to, re, a["mode"] == "end"));
        }
        rules.push(Rule { file, aim, edits })
    }
    rules.sort_by_key(|r| {
        std::cmp::Reverse((
            !r.file.as_str().is_empty(),
            r.aim.first().map_or(0, Vec::len),
        ))
    });
    Ok(rules)
}
fn edit(v: &mut Value, path: &[String], rule: &Rule) -> Result<()> {
    if let Some((head, tail)) = path.split_first() {
        if head == "*" {
            if let Some(a) = v.as_array_mut() {
                for child in a {
                    edit(child, tail, rule)?
                }
            } else if let Some(m) = v.as_object_mut() {
                for (k, child) in m {
                    if k != "id" && k != "key" {
                        edit(child, tail, rule)?
                    }
                }
            }
        } else if let Some((key, x)) = head.strip_suffix(']').and_then(|h| h.split_once('[')) {
            if key != "id" && x.parse::<usize>().is_ok() {
                let arr = if key.is_empty() {
                    Some(v)
                } else {
                    v.get_mut(key)
                };
                if let Some(child) = arr.and_then(|a| a.get_mut(x.parse::<usize>().unwrap())) {
                    edit(child, tail, rule)?
                }
            } else if let Some(a) = v.as_array_mut() {
                for r in a {
                    if r[key] == x || r[key].as_i64().is_some_and(|n| n.to_string() == x) {
                        edit(r, tail, rule)?
                    }
                }
            }
        } else if let Some(a) = v.as_array_mut() {
            for child in a {
                edit(child, path, rule)?
            }
        } else if head != "id" && head != "key" {
            if let Some(child) = v.get_mut(head) {
                edit(child, tail, rule)?
            }
        }
    } else if let Value::String(s) = v {
        for (from, to, re, end) in &rule.edits {
            ensure!(s.len() < 128 * 1024 && to.len() <= 8192, "替换后的内容过长");
            if let Some(r) = re {
                ensure!(r.find_iter(s).take(4097).count() <= 4096, "规则匹配过多");
            }
            if let Some(r) = re {
                *s = r.replace_all(s, to.as_str()).into_owned()
            } else if *end {
                if s.ends_with(from.as_str()) {
                    s.truncate(s.len() - from.len());
                    s.push_str(to)
                }
            } else if s.contains(from.as_str()) {
                *s = s.replace(from, to)
            }
            ensure!(s.len() <= 1 << 20, "增强规则输出超限")
        }
    } else if v.is_array() || v.is_object() {
        edit(v, &["*".into()], rule)?
    }
    Ok(())
}

fn compiled(doc: &Value) -> Result<Vec<Rule>> {
    let rules = compile(doc)?;
    ensure!(!rules.is_empty() && rules.len() <= 5000, "本地规则数量无效");
    ensure!(
        rules
            .iter()
            .all(|r| !r.edits.is_empty() && r.aim.iter().all(|a| a.len() <= 32)),
        "替换规则无有效目标或层级过深"
    );
    Ok(rules)
}
pub(crate) fn import(root: &Path, path: &Path) -> Result<Value> {
    plain(path)?;
    ensure!(
        path.is_file() && path.metadata()?.len() < 2 * 1024 * 1024,
        "请选择 2 MiB 以内的规则 JSON"
    );
    let doc = read(path)?;
    let n = compiled(&doc)?.len();
    let title = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("本地规则");
    save(
        &root.join("database/local-rules.json"),
        &json!({"title":title,"doc":doc}),
    )?;
    Ok(json!({"message":format!("已导入 {n} 组本地规则，勾选后可应用")}))
}
pub(crate) fn apply(root: &Path, dir: &Path, j: &Job) -> Result<usize> {
    let value = read(&root.join("database/local-rules.json")).context("请先导入本地规则")?;
    let doc = &value["doc"];
    let rules = compiled(doc)?;
    let mut count = 0;
    for e in packages::files(dir) {
        j.check()?;
        let p = e.path();
        let file = e.file_name().to_string_lossy();
        if !file.ends_with(".json")
            || doc["blacklist"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .any(|b| p.strip_prefix(dir).is_ok_and(|rel| rel.starts_with(b)))
        {
            continue;
        }
        let matching: Vec<_> = rules.iter().filter(|r| r.file.is_match(&file)).collect();
        if matching.is_empty() {
            continue;
        }
        let mut v = read(p)?;
        if !v["dataList"].is_array() {
            continue;
        }
        let before = v.clone();
        for rule in matching {
            for aim in &rule.aim {
                edit(&mut v, aim, rule)?
            }
        }
        if v != before {
            save(p, &v)?;
            count += 1;
        }
    }
    Ok(count)
}
