//! Curated, data-only releases. No external executables or user scripts.
use super::*;
use regex::Regex;
const LIST: &str =
    "https://lz.qaiu.top/v2/getFileList?url=https%3A%2F%2Fwwyi.lanzoub.com%2Fb014wpn02j&pwd=fib6";
pub fn validate(c: &Config) -> Result<()> {
    ensure!(
        c.presets.iter().all(|v| matches!(v, 0 | 3 | 4 | 5 | 7 | 8))
            && c.presets
                .iter()
                .filter(|&&v| matches!(v, 3 | 4 | 8))
                .count()
                <= 1,
        "请只选一种气泡样式"
    );
    Ok(())
}
fn extract(root: &Path, archive: &Path, n: u8, dest: &Path, j: &Job) -> Result<()> {
    let tmp = tempfile::tempdir_in(root.join("temp"))?;
    packages::unpack(archive, tmp.path(), j)?;
    let mut count = 0;
    for e in packages::files(tmp.path()) {
        j.check()?;
        let path = e.path();
        let rel = path.strip_prefix(tmp.path())?;
        if !path
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("json"))
        {
            continue;
        }
        let rel = if n == 0 {
            if rel != Path::new("替换配置文件.json") {
                continue;
            }
            rel
        } else {
            let Ok(r) = rel.strip_prefix("文件") else {
                continue;
            };
            r
        };
        let doc = read(path)?;
        if n == 0 {
            compile(&doc)?;
        } else if !doc["dataList"].is_array() {
            continue;
        }
        save(&dest.join(rel), &doc)?;
        count += 1;
    }
    ensure!(count > 0, "调爪 {n} 号包内没有适用的 JSON 数据");
    Ok(())
}
pub fn sync(root: &Path, c: &Config, j: &Job) -> Result<bool> {
    validate(c)?;
    if c.presets.is_empty() {
        return Ok(false);
    }
    let http = network::client(150)?;
    let list: Value = http.get(LIST).send()?.error_for_status()?.json()?;
    let dir = root.join("cache/presets");
    fs::create_dir_all(&dir)?;
    let manifest = dir.join("index.json");
    let mut versions = read(&manifest).unwrap_or(json!({}));
    let mut changed = false;
    for &n in &c.presets {
        j.check()?;
        let row = list["data"]
            .as_array()
            .and_then(|v| {
                v.iter().find(|x| {
                    x["fileName"]
                        .as_str()
                        .is_some_and(|s| s.starts_with(&format!("{n}.")))
                })
            })
            .context("调爪资源清单不可用")?;
        let id = row["fileId"].as_str().context("未找到资源地址")?;
        let key = name(id.split('?').next().unwrap_or(""))?;
        ensure!(
            key.bytes().all(|b| b.is_ascii_alphanumeric()),
            "资源编号异常"
        );
        let key = format!("{n}-{key}");
        let dest = dir.join(&key);
        if !dest.exists() {
            let tmp = tempfile::tempdir_in(&dir)?;
            let archive = tmp
                .path()
                .join(if n == 0 { "release.7z" } else { "release.zip" });
            let url = format!("https://lz.qaiu.top/parser?url=https://wwyi.lanzoub.com/{id}");
            network::download(root, &http, &url, &archive, j)?;
            let data = tmp.path().join("data");
            extract(root, &archive, n, &data, j)?;
            fs::rename(data, &dest)?;
        }
        if versions[n.to_string()] != key {
            versions[n.to_string()] = json!(key);
            changed = true
        }
    }
    save(&manifest, &versions)?;
    Ok(changed)
}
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
pub fn apply(root: &Path, dir: &Path, c: &Config, j: &Job) -> Result<()> {
    validate(c)?;
    if c.presets.is_empty() {
        return Ok(());
    }
    let cache = root.join("cache/presets");
    let versions = read(&cache.join("index.json")).context("请先在文本增强同步所选资源")?;
    for &n in &c.presets {
        let src = cache.join(name(
            versions[n.to_string()]
                .as_str()
                .context("请先同步所选文本资源")?,
        )?);
        if n != 0 {
            packages::copy_tree(&src, dir, j)?;
            continue;
        }
        let doc = read(&src.join("替换配置文件.json"))?;
        let rules = compile(&doc)?;
        for e in packages::files(dir) {
            j.check()?;
            let file = e.file_name().to_string_lossy();
            if !file.ends_with(".json") {
                continue;
            }
            if doc["blacklist"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .any(|b| e.path().strip_prefix(dir).is_ok_and(|p| p.starts_with(b)))
            {
                continue;
            }
            let mut v = read(e.path())?;
            if !v["dataList"].is_array() {
                continue;
            }
            let before = v.clone();
            for rule in &rules {
                if rule.file.is_match(&file) {
                    for aim in &rule.aim {
                        edit(&mut v, aim, rule)?
                    }
                }
            }
            if v != before {
                save(e.path(), &v)?
            }
        }
    }
    Ok(())
}
#[test]
fn scoped() -> Result<()> {
    let r = compile(
        &json!({"rules":[{"aim":"dataList.id[2].levelList[0].desc","action":[{"from":"a","to":"b"}]}]}),
    )?;
    let mut v = json!({"dataList":[{"id":1,"desc":"a"},{"id":2,"levelList":[{"desc":"a"}]}]});
    edit(&mut v, &r[0].aim[0], &r[0])?;
    assert_eq!(v["dataList"][0]["desc"], "a");
    assert_eq!(v["dataList"][1]["levelList"][0]["desc"], "b");
    assert!(validate(&Config {
        presets: vec![3, 8],
        ..Default::default()
    })
    .is_err());
    Ok(())
}

#[test]
#[ignore = "live preset data only"]
fn live_presets() -> Result<()> {
    let t = tempfile::tempdir()?;
    let root = t.path();
    fs::create_dir(root.join("temp"))?;
    let c = Config {
        presets: vec![0, 3, 5, 7],
        ..Default::default()
    };
    let j = Job::default();
    sync(root, &c, &j)?;
    let out = root.join("lang");
    save(
        &out.join("Test.json"),
        &json!({"dataList":[{"id":1,"name":"本国"}]}),
    )?;
    apply(root, &out, &c, &j)?;
    println!("presets: {} files", packages::files(&out).count());
    assert_eq!(read(&out.join("Test.json"))?["dataList"][0]["name"], "故土");
    Ok(())
}
