//! Convert the Android hash pack against the current PC JSON tree. Use only
//! unambiguous records, never rename a whole mobile file to a guessed PC path.
use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};
use md5::{Digest, Md5};
use neo_translation::align;
use std::{
    collections::{HashMap, HashSet},
    io::Read,
};
type Index = HashMap<String, Vec<(usize, usize)>>;
struct Mobile {
    files: Vec<(String, Vec<Value>)>,
    ids: Index,
    ordered: HashMap<Vec<Option<String>>, Vec<usize>>,
}
fn signature(rows: &[Value]) -> Vec<Option<String>> {
    rows.iter().map(id).collect()
}
fn id(v: &Value) -> Option<String> {
    match v.get("id").or_else(|| v.get("key")).unwrap_or(&Value::Null) {
        Value::Number(n) => Some(n.to_string()),
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        _ => None,
    }
}
fn load(zip: &Path, j: &Job) -> Result<Mobile> {
    let mut z = zip::ZipArchive::new(fs::File::open(zip)?)?;
    let mut m = Mobile {
        files: vec![],
        ids: HashMap::new(),
        ordered: HashMap::new(),
    };
    ensure!(z.len() < 50000, "文件数异常");
    let mut size = 0;
    for i in 0..z.len() {
        j.check()?;
        let mut f = z.by_index(i)?;
        if f.is_dir() || f.is_symlink() || f.size() > 32 << 20 {
            continue;
        }
        let n = f.name().replace('\\', "/");
        if n.contains("..") || n.ends_with(".db") {
            continue;
        }
        let mut b = vec![];
        f.by_ref().take((32 << 20) + 1).read_to_end(&mut b)?;
        size += b.len();
        ensure!(size < 512 << 20, "解压内容过大");
        let Ok(mut doc) =
            serde_json::from_slice::<Value>(b.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&b))
        else {
            continue;
        };
        let Some(rows) = doc.get_mut("dataList").and_then(Value::as_array_mut) else {
            continue;
        };
        for (k, v) in rows.iter().enumerate() {
            if let Some(s) = id(v) {
                m.ids.entry(s).or_default().push((m.files.len(), k))
            }
        }
        m.ordered
            .entry(signature(rows))
            .or_default()
            .push(m.files.len());
        m.files.push((n, std::mem::take(rows)));
    }
    ensure!(!m.ids.is_empty(), "手机资源中没有可识别的 dataList");
    Ok(m)
}
fn structural(v: &Value) -> Vec<String> {
    let mut fields = v
        .as_object()
        .into_iter()
        .flat_map(|x| x.keys())
        .filter(|k| k.as_str() != "id")
        .cloned()
        .collect::<Vec<_>>();
    fields.sort();
    fields
}
fn map_file(
    src: &Value,
    file: &str,
    m: &Mobile,
    frequency: &HashMap<String, usize>,
) -> (HashMap<String, String>, usize) {
    let mut result = HashMap::new();
    let mut conflicts = 0;
    let Some(rows) = src["dataList"].as_array() else {
        return (result, 0);
    };
    let ordered = m.ordered.get(&signature(rows));
    let mut identical = HashSet::new();
    let mut scores = HashMap::<usize, usize>::new();
    let mut counts = HashMap::<String, usize>::new();
    for v in rows {
        if let Some(i) = id(v) {
            *counts.entry(i.clone()).or_default() += 1;
            if let Some(l) = m.ids.get(&i) {
                if let Some(exact) = ordered {
                    for &f in exact {
                        *scores.entry(f).or_default() += 1;
                    }
                    continue;
                }
                if l.len() > 64 {
                    continue;
                }
                for &(f, _) in l {
                    *scores.entry(f).or_default() +=
                        if frequency.get(&i) == Some(&1) { 6 } else { 1 };
                }
            }
        }
    }
    // Resolve the ordered signature once per file, before comparing individual fields.
    let mut exact_ids = HashMap::<String, Vec<(usize, usize)>>::new();
    for &f in scores.keys() {
        let rs = &m.files[f].1;
        if rs.len() == rows.len()
            && rows.iter().zip(rs).all(|(a, b)| {
                id(a) == id(b) && structural(a).iter().any(|key| b.get(key).is_some())
            })
        {
            identical.insert(f);
            for (k, r) in rs.iter().enumerate() {
                if let Some(key) = id(r) {
                    exact_ids.entry(key).or_default().push((f, k))
                }
            }
        }
    }
    let mut ordinal = HashMap::<String, usize>::new();
    for (pos, v) in rows.iter().enumerate() {
        let Some(i) = id(v) else { continue };
        let nth = ordinal.entry(i.clone()).or_default();
        let occ = *nth;
        *nth += 1;
        let Some(candidates) = exact_ids.get(&i).or_else(|| m.ids.get(&i)) else {
            continue;
        };
        if candidates.len() > 64 && !exact_ids.contains_key(&i) {
            conflicts += 1;
            continue;
        }
        let mut repeats = HashMap::<usize, usize>::new();
        for &(f, _) in candidates {
            *repeats.entry(f).or_default() += 1
        }
        let mut rank = HashMap::<usize, usize>::new();
        let mut best = 0;
        let mut hit = None;
        let mut tied = false;
        let shape = structural(v);
        for &(f, k) in candidates {
            let (n, rs) = &m.files[f];
            let r = &rs[k];
            if !scores.contains_key(&f) {
                continue;
            }
            let ix = rank.entry(f).or_default();
            let index = *ix;
            *ix += 1;
            if counts[&i] != repeats[&f] || index != occ {
                continue;
            }
            let structure = structural(r);
            if !shape.iter().any(|a| structure.contains(a)) {
                continue;
            }
            if v.get("model").is_some() && r.get("model").is_some() && v["model"] != r["model"] {
                continue;
            }
            let named = n
                .rsplit('/')
                .next()
                .is_some_and(|s| s.eq_ignore_ascii_case(file.rsplit('/').next().unwrap_or(file)));
            let nearby = [-1isize, 1]
                .iter()
                .filter(|d| {
                    let a = pos
                        .checked_add_signed(**d)
                        .and_then(|x| rows.get(x))
                        .and_then(id);
                    let b = k
                        .checked_add_signed(**d)
                        .and_then(|x| rs.get(x))
                        .and_then(id);
                    a.is_some() && a == b
                })
                .count();
            let exact = identical.contains(&f);
            let score = scores[&f] * 100 / (rows.len().max(rs.len()).max(1))
                + usize::from(named) * 10000
                + usize::from(exact) * 1000
                + usize::from(shape == structure) * 3
                + nearby * 4;
            if !named
                && frequency.get(&i).copied().unwrap_or(1) > 1
                && ((!exact && (scores[&f] < 6 || nearby == 0))
                    || (rows.len() == 1 && shape != structure))
            {
                continue;
            }
            if score > best {
                best = score;
                hit = Some(r);
                tied = false
            } else if score == best && hit != Some(r) {
                tied = true
            }
        }
        if tied {
            conflicts += 1;
            continue;
        }
        let Some(r) = hit else { continue };
        // Canonicalize this record's ID only in the comparison views. The PC type stays intact.
        let mut peer = r.clone();
        if v.get("key").is_some() {
            peer["key"] = v["key"].clone();
        }
        if v.get("id").is_some() {
            peer["id"] = v["id"].clone();
        }
        let original = json!({"dataList":[v]});
        let matched = align(
            file,
            &original,
            "kr",
            &[("cn".into(), json!({"dataList":[peer]}))],
        );
        for u in matched {
            if u.cn.trim().is_empty() {
                continue;
            }
            if let Some(rest) = u.path.strip_prefix("/dataList/0/") {
                result.insert(format!("/dataList/{pos}/{rest}"), u.cn);
            }
        }
    }
    (result, conflicts)
}
fn template_path(base: &Path, file: &Path) -> Result<PathBuf> {
    let rel = file.strip_prefix(base)?;
    let n = rel.file_name().context("文件无名称")?.to_string_lossy();
    Ok(rel.with_file_name(name(n.strip_prefix("KR_").unwrap_or(&n))?))
}
pub fn convert(root: &Path, c: &Config, archive: &Path, identity: &str, j: &Job) -> Result<Value> {
    let language = lang(c)?;
    let pc = language
        .parent()
        .unwrap()
        .join("Assets/Resources_moved/Localize/kr");
    let active = packages::active(c);
    let fallback = if language.join("LLC_zh-CN").is_dir() {
        Some(language.join("LLC_zh-CN"))
    } else if !active.is_empty() {
        Some(language.join(name(&active)?))
    } else {
        None
    };
    let source = if pc.is_dir() {
        pc
    } else {
        fallback
            .clone()
            .context("请先完成游戏原文下载或安装零协会汉化")?
    };
    let m = load(archive, j)?;
    let mut frequency = HashMap::new();
    let mut files = vec![];
    for e in packages::files(&source).filter(|e| e.path().extension().is_some_and(|s| s == "json"))
    {
        j.check()?;
        let Ok(v) = read(e.path()) else { continue };
        let Some(rows) = v["dataList"].as_array() else {
            continue;
        };
        for i in rows.iter().filter_map(id).collect::<HashSet<_>>() {
            *frequency.entry(i).or_insert(0) += 1;
        }
        files.push(e.into_path())
    }
    ensure!(!files.is_empty(), "没有找到可用桌面端语言结构");
    let stage = tempfile::tempdir_in(root.join("temp"))?;
    if let Some(other) = &fallback {
        if other.join("Font").exists() {
            packages::copy_tree(&other.join("Font"), &stage.path().join("Font"), j)?;
        }
    }
    let mut translated = 0;
    let mut base_count = 0;
    let mut original = 0;
    let mut conflicts = 0;
    let mut issues = vec![];
    let count = std::sync::atomic::AtomicUsize::new(0);
    let processed = std::sync::atomic::AtomicUsize::new(0);
    let task = || -> Result<Vec<_>> {
        let mut reports = vec![];
        loop {
            j.check()?;
            let idx = count.fetch_add(1, Ordering::Relaxed);
            let Some(path) = files.get(idx) else { break };
            let relative = template_path(&source, path)?;
            let file = relative.to_string_lossy().replace('\\', "/");
            let mut doc = read(path)?;
            let (mapped, ambiguous) = map_file(&doc, &file, &m, &frequency);
            let mut translated = 0;
            let mut base_count = 0;
            let others = fallback
                .as_ref()
                .and_then(|d| read(&d.join(&relative)).ok())
                .map(|v| vec![("cn".into(), v)])
                .unwrap_or_default();
            let mut missing = 0;
            for u in align(&file, &doc, "kr", &others) {
                let text = if let Some(t) = mapped.get(&u.path) {
                    translated += 1;
                    t.clone()
                } else if !u.cn.is_empty() {
                    base_count += 1;
                    u.cn
                } else {
                    missing += 1;
                    continue;
                };
                *doc.pointer_mut(&u.path).context("PC 结构发生变化")? = json!(text)
            }
            let dest = stage.path().join(relative);
            fs::create_dir_all(dest.parent().unwrap())?;
            fs::write(dest, serde_json::to_vec(&doc)?)?;
            reports.push((file, translated, base_count, missing, ambiguous));
            let n = processed.fetch_add(1, Ordering::Relaxed) + 1;
            j.set("对齐手机端和桌面端文本", (n * 100 / files.len()) as u32);
        }
        Ok(reports)
    };
    let groups = std::thread::scope(|scope| {
        let workers = std::thread::available_parallelism()
            .map_or(2, usize::from)
            .clamp(2, 5);
        (0..workers)
            .map(|_| scope.spawn(task))
            .collect::<Vec<_>>()
            .into_iter()
            .map(|h| h.join().map_err(|_| anyhow!("转换线程中断"))?)
            .collect::<Result<Vec<_>>>()
    })?;
    for (file, passed, reference, missing, ambiguous) in groups.into_iter().flatten() {
        translated += passed;
        base_count += reference;
        original += missing;
        conflicts += ambiguous;
        if missing + ambiguous > 0 {
            issues.push(json!({"file":file,"untranslated":missing,"ambiguous":ambiguous}))
        }
    }
    issues.sort_by(|a, b| a["file"].as_str().cmp(&b["file"].as_str()));
    save(
        &root.join("logs/ourplay.json"),
        &json!({"mobile":translated,"reference":base_count,"original":original,"ambiguous":conflicts,"files":issues}),
    )?;
    ensure!(translated > 0, "没有可靠匹配的手机端译文，原语言包保持不变");
    let id = format!("{}-{}", name(identity)?, stamp());
    fs::rename(stage.path(), root.join("packages").join(&id))?;
    Ok(
        json!({"id":id,"message":format!("手机端译文 {translated} 条，参考译文 {base_count} 条，保留原文 {original} 条，歧义记录 {conflicts} 条")}),
    )
}
pub fn download(root: &Path, c: &Config, unofficial: bool, j: &Job) -> Result<Value> {
    let http = network::client(180)?;
    let mut bytes = [0u8; 8];
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut bytes)
        .map_err(|_| anyhow!("请求初始化失败"))?;
    let device = json!({"aid":format!("{:016x}",u64::from_le_bytes(bytes)),"deviceId":(u64::from_le_bytes(bytes)>>1).to_string(),"apiPublicFlag":110,"nuserid":"0","userId":"0","uid":0,"guestid":0,"chid":610035,"channel":"610035","brand":"generic","model":"Android","abi":"arm64-v8a","release":"9","os":"Android","pkg":"com.excean.gspace","packageName":"com.excean.gspace","productId":6000,"mainver":306800,"vc":11020,"vn":"8.5.9","language":"zh","country":"cn","api":28});
    let form = json!({"pkg":"com.ProjectMoon.LimbusCompany","language_type":"chinese","language_ver":0,"split":1,"is_unofficial":if unofficial{3}else{2},"ver":"406"});
    let reply: Value = http
        .post("https://gapi.ourplay.com.cn/depends/zhapk")
        .header("User-Agent", "okhttp/3.12.13")
        .header("device-user", STANDARD.encode(device.to_string()))
        .form(&form)
        .send()?
        .error_for_status()?
        .json()?;
    ensure!(
        reply["code"] == 1,
        "OurPlay 手机端暂时不可用（{}），可以直接导入手机端 transfile.zip",
        reply["msg"].as_str().unwrap_or("响应异常")
    );
    let data = &reply["data"];
    let hash = data["md5"]
        .as_str()
        .context("手机端未提供校验信息")?
        .to_ascii_lowercase();
    ensure!(
        hash.len() == 32 && hash.bytes().all(|b| b.is_ascii_hexdigit()),
        "MD5 格式错误"
    );
    let base = lang(c)?
        .parent()
        .unwrap()
        .join("StreamingAssets/aa/settings.json");
    let revision = fs::metadata(base)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |t| t.as_secs());
    let identity = format!(
        "OurPlay-{}-{}-{revision}",
        if unofficial { "fun" } else { "standard" },
        hash
    );
    if let Some(id) = packages::cached(root, &identity) {
        return Ok(json!({"id":id,"message":"本地已有当前版本"}));
    }
    let url = data["url"]
        .as_str()
        .context("未返回下载链接")?
        .replacen("http://", "https://", 1);
    let dst = root.join("cache/downloads").join(format!("{identity}.zip"));
    network::download(root, &http, &url, &dst, j)?;
    let mut md5 = Md5::new();
    let bytes = fs::read(&dst)?;
    md5.update(&bytes);
    let actual = md5
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    if actual != hash {
        fs::remove_file(&dst)?;
        bail!("OurPlay 下载校验失败")
    }
    let result = convert(root, c, &dst, &identity, j)?;
    packages::remember(root, &identity, &result)?;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn duplicate_ids_and_levels() {
        let src = json!({"dataList":[{"id":1,"levelList":[{"level":1,"desc":"a"},{"level":4,"desc":"b"}]},{"id":2,"name":"c"}]});
        let mut m = Mobile {
            ordered: HashMap::new(),
            files: vec![
                (
                    "aa".into(),
                    vec![
                        json!({"id":1,"levelList":[{"level":4,"desc":"四"},{"level":1,"desc":"一"}]}),
                        json!({"id":2,"name":"二"}),
                    ],
                ),
                (
                    "bb".into(),
                    vec![json!({"id":1,"levelList":[{"level":4,"desc":"冲突"}]})],
                ),
            ],
            ids: HashMap::from([
                ("1".into(), vec![(0, 0), (1, 0)]),
                ("2".into(), vec![(0, 1)]),
            ]),
        };
        let counts = HashMap::from([("1".into(), 2usize)]);
        let r = map_file(&src, "Skills.json", &m, &counts);
        assert_eq!(r.0["/dataList/0/levelList/0/desc"], "一");
        assert_eq!(r.0["/dataList/0/levelList/1/desc"], "四");
        m.files[1].1.push(json!({"id":2,"name":"二"}));
        m.ids.get_mut("2").unwrap().push((1, 1));
        let r = map_file(&src, "Skills.json", &m, &counts);
        assert_eq!(r.1, 1);
        assert_eq!(r.0.len(), 1)
    }
    #[test]
    #[ignore = "read-only sample Android archive and installed game"]
    fn real_mobile() -> Result<()> {
        let t = tempfile::tempdir()?;
        for dir in ["temp", "packages"] {
            fs::create_dir(t.path().join(dir))?
        }
        let file = PathBuf::from(std::env::var_os("NEO_OURPLAY").context("sample")?);
        let start = std::time::Instant::now();
        let v = convert(
            t.path(),
            &Config::default(),
            &file,
            "sample",
            &Job::default(),
        )?;
        println!("{} {:?}", v["message"], start.elapsed());
        let report = read(&t.path().join("logs/ourplay.json"))?;
        assert!(report["mobile"].as_u64().unwrap() > 1000);
        Ok(())
    }
    #[test]
    #[ignore = "live mobile API, read-only game"]
    fn live_mobile() -> Result<()> {
        let t = tempfile::tempdir()?;
        for dir in ["temp", "packages"] {
            fs::create_dir(t.path().join(dir))?
        }
        for fun in [false, true] {
            let r = download(t.path(), &Config::default(), fun, &Job::default())?;
            println!("fun={fun} {}", r["message"]);
        }
        Ok(())
    }
}
