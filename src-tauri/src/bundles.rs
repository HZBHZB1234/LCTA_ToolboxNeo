//! Addressables cache warmer. Never overwrite an existing cache directory.
use super::*;
use reqwest::blocking::Client;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::sync::atomic::AtomicUsize;
use std::time::Duration;

mod manifest;
use network::cdn::{Routes, BUNDLES as HOST};
use std::{cmp::Reverse, sync::atomic::AtomicU64, time::Instant};
use transfer::limit::{Limit, MAX};
#[derive(Debug, Clone, Serialize)]
struct Entry {
    file: String,
    inner: String,
    outer: String,
    size: Option<u64>,
}
struct Plan {
    entries: Vec<Entry>,
    unknown: Vec<String>,
    local: usize,
}
// Special bundles store two length-prefixed fragments followed by the
// composite name reference. Do not assume either component has a fixed width.
fn special_size(tail: &[u8], prefix: &str) -> Option<u64> {
    let (head, suffix) = prefix.rsplit_once('_')?;
    let mut offset = 0;
    for fragment in [suffix, head] {
        let len = u32::from_le_bytes(tail.get(offset..offset + 4)?.try_into().ok()?) as usize;
        offset += 4;
        if fragment.len() != len || tail.get(offset..offset + len)? != fragment.as_bytes() {
            return None;
        }
        offset += len;
    }
    if tail.get(offset + 4..offset + 8)? != [255; 4] {
        return None;
    }
    let len = u32::from_le_bytes(tail.get(offset + 28..offset + 32)?.try_into().ok()?);
    (len > 0).then_some(len as u64)
}
fn catalog(data: &[u8]) -> Result<Plan> {
    let names =
        regex::bytes::Regex::new(r"(?-u)([A-Za-z0-9_.-]{1,165})_([a-fA-F0-9]{32})\.bundle")?;
    let mut found = BTreeMap::new();
    let mut all = BTreeSet::new();
    let mut local = BTreeSet::new();
    for m in names.captures_iter(data) {
        let full = m.get(0).unwrap();
        let file = std::str::from_utf8(full.as_bytes())?.to_owned();
        let prefix = std::str::from_utf8(&m[1])?;
        if prefix == "l" {
            continue;
        }
        all.insert(file.clone());
        let bytes = &data[full.end()..data.len().min(full.end() + 250)];
        let inner = std::str::from_utf8(&m[2])?.to_ascii_lowercase();
        let mut h = [0; 16];
        for (i, slot) in h.iter_mut().enumerate() {
            *slot = u8::from_str_radix(&inner[i * 2..i * 2 + 2], 16)?;
        }
        // Unity may deduplicate the internal file path and store it between filename and hash.
        let Some(ix) = bytes.windows(16).position(|v| v == h) else {
            continue;
        };
        if ix == 0 || bytes[..ix].windows(11).any(|v| v == b"RuntimePath") {
            local.insert(file.clone());
            continue;
        }
        let tail = &bytes[ix + 16..];
        let (outer, size) =
            if prefix.ends_with("_monoscripts") || prefix == "vfx__unitybuiltinassets" {
                (prefix.to_owned(), special_size(tail, prefix))
            } else if tail.len() >= 52
                && tail[0..4] == 32u32.to_le_bytes()
                && tail[4..36].iter().all(u8::is_ascii_hexdigit)
            {
                let len = u32::from_le_bytes(tail[48..52].try_into()?) as u64;
                (
                    std::str::from_utf8(&tail[4..36])?.to_ascii_lowercase(),
                    (len > 0).then_some(len),
                )
            } else {
                continue;
            };
        if inner != outer && name(&outer).is_ok() {
            found.insert(
                file.clone(),
                Entry {
                    file,
                    inner,
                    outer,
                    size,
                },
            );
        }
    }
    ensure!(!found.is_empty(), "目录缺少可识别的 UnityFS 缓存记录");
    let unknown = all
        .into_iter()
        .filter(|f| !found.contains_key(f) && !local.contains(f))
        .collect();
    Ok(Plan {
        entries: found.into_values().collect(),
        unknown,
        local: local.len(),
    })
}
fn remote(aa: &Path) -> Result<(String, String)> {
    let settings = read(&aa.join("settings.json"))?;
    let re = regex::Regex::new(
        r"^https://download\.limbuscompanycdn\.org/(s[0-9]{8}_[A-Za-z0-9_-]+)/([A-Za-z0-9_.-]+)\.(?:hash|bin)(\?.*)?$",
    )?;
    for row in settings["m_CatalogLocations"]
        .as_array()
        .context("缺少游戏资源目录")?
    {
        if let Some(m) = row["m_InternalId"].as_str().and_then(|s| re.captures(s)) {
            return Ok((
                m[1].into(),
                format!(
                    "https://{HOST}/{}/{}.bin{}",
                    &m[1],
                    &m[2],
                    m.get(3).map_or("", |s| s.as_str())
                ),
            ));
        }
    }
    bail!("本地版本缺少官方资源清单地址")
}
fn inspect(dir: &Path, entry: &Entry) -> bool {
    let base = dir.join(&entry.outer).join(&entry.inner);
    if !base.join("__info").is_file() || base.join("__data.aria2").exists() {
        return false;
    }
    let mut head = [0; 8];
    fs::File::open(base.join("__data"))
        .and_then(|mut f| f.read_exact(&mut head))
        .is_ok()
        && &head == b"UnityFS\0"
}
fn put(cache: &Path, src: &Path, e: &Entry) -> Result<()> {
    let base = cache.join(name(&e.outer)?);
    plain(&base)?;
    fs::create_dir_all(&base)?;
    let dest = base.join(name(&e.inner)?);
    plain(&dest)?;
    if inspect(cache, e) {
        return Ok(());
    }
    ensure!(!dest.exists(), "已有不完整的缓存记录，保留原目录");
    ensure!(
        src.metadata()?.len() <= 768 * 1024 * 1024,
        "资源超过单包内存上限"
    );
    let data = fs::read(src)?;
    ensure!(data.starts_with(b"UnityFS\0"), "无效的 Bundle 头");
    let parsed = repack::parse_bundle(data)?;
    ensure!(!parsed.nodes().is_empty(), "空资源包");
    drop(parsed);
    let stage = tempfile::Builder::new().prefix(".neo-").tempdir_in(base)?;
    fs::copy(src, stage.path().join("__data"))?;
    fs::write(
        stage.path().join("__info"),
        format!("-1\n{}\n1\n__data\n", stamp() / 1000),
    )?;
    fs::rename(stage.path(), dest)?;
    Ok(())
}
/// Prefer the catalog's exact cache key. Offline clients may only have one
/// validated revision under the game's stable static-data cache directory.
pub fn static_bundle(root: &Path, c: &Config) -> Result<PathBuf> {
    let dir = migration::cache(root)?;
    let aa = lang(c)?.parent().unwrap().join("StreamingAssets/aa");
    let cached = remote(&aa)
        .ok()
        .map(|(v, _)| root.join(format!("cache/{v}.bin")));
    let mut key = "64bd0105e9544bef32ddae650b8bcb26".to_owned();
    for file in cached.into_iter().chain([aa.join("catalog.bin")]) {
        if let Ok(p) = fs::read(file)
            .map_err(anyhow::Error::from)
            .and_then(|b| catalog(&b))
        {
            if let Some(e) = p
                .entries
                .iter()
                .find(|e| e.file.starts_with("static_s1_0_assets_all_"))
            {
                key = e.outer.clone();
                let path = dir.join(&key).join(&e.inner).join("__data");
                if path.is_file() {
                    plain(&path)?;
                    return Ok(path);
                }
            }
        }
    }
    let base = dir.join(name(&key)?);
    plain(&base)?;
    let mut candidates = list(&base)
        .into_iter()
        .map(|n| base.join(n).join("__data"))
        .filter(|p| p.is_file());
    let path = candidates
        .next()
        .context("未找到静态数据，请先预下载游戏资源")?;
    ensure!(
        candidates.next().is_none(),
        "存在多个静态数据版本，请先更新资源清单"
    );
    plain(&path)?;
    Ok(path)
}
pub fn run(root: &Path, c: &Config, j: &Job, perform: bool) -> Result<Value> {
    let clock = Instant::now();
    let aa = lang(c)?.parent().unwrap().join("StreamingAssets/aa");
    let (ver, url) = remote(&aa)?;
    let dir = migration::cache(root)?;
    plain(&dir)?;
    j.check()?;
    let mut routes = Routes::new(root, HOST, c.optimize_cdn)?;
    j.set("读取官方资源清单", 1);
    let (p, source, reused) = manifest::load(root, &aa, &ver, &url, &routes, j)?;
    let mut missing = vec![];
    for e in &p.entries {
        j.check()?;
        plain(&dir.join(&e.outer).join(&e.inner))?;
        if !inspect(&dir, e) {
            missing.push(e)
        }
    }
    missing.sort_by_key(|e| Reverse(e.size.unwrap_or(0)));
    let bytes = missing.iter().filter_map(|e| e.size).sum::<u64>();
    let mut report = json!({"source":source,"catalogReused":reused,"scanMs":clock.elapsed().as_millis() as u64,"total":p.entries.len(),"missing":missing.len(),"bytes":bytes,"unmapped":p.unknown,"local":p.local,"time":stamp() as u64});
    let log = root.join("logs/bundles.json");
    save(&log, &report)?;
    if !perform {
        return Ok(
            json!({"message":format!("需下载 {} 个资源，预计 {:.1} MiB",missing.len(),bytes as f64/1048576.)}),
        );
    }
    packages::available()?;
    if let Some(e) = missing
        .first()
        .filter(|e| e.size.is_some_and(|n| n >= 512 << 10))
    {
        routes.select(&format!("https://{HOST}/{ver}/{}", e.file), b"UnityFS\0", j)?;
    }
    let limit = Limit::new();
    let download_start = Instant::now();
    let parse = Mutex::new(());
    let written = AtomicU64::new(0);
    let count = AtomicUsize::new(0);
    let done = AtomicUsize::new(0);
    let failed = Mutex::new(Vec::new());
    let batch = || loop {
        if count.load(Ordering::Relaxed) >= missing.len() {
            break;
        }
        let i = count.fetch_add(1, Ordering::Relaxed);
        let Some(e) = missing.get(i) else { break };
        let out = root.join("cache/bundles").join(&e.inner);
        let result = (|| -> Result<()> {
            transfer::resource(
                root,
                &routes,
                &format!("https://{HOST}/{ver}/{}", e.file),
                &out,
                j,
                Some(&limit),
                e.size,
            )?;
            let len = out.metadata()?.len();
            // Limit peak memory independently of connection count.
            let _parser = parse.lock().unwrap();
            j.check()?;
            put(&dir, &out, e)?;
            written.fetch_add(len, Ordering::Relaxed);
            let _ = fs::remove_file(out);
            Ok(())
        })();
        if let Err(err) = result {
            failed
                .lock()
                .unwrap()
                .push(json!({"file":e.file,"error":err.to_string()}));
        }
        let n = done.fetch_add(1, Ordering::Relaxed) + 1;
        j.set(
            &format!("处理资源 {n} / {}", missing.len()),
            (n * 100 / missing.len()) as u32,
        )
    };
    std::thread::scope(|s| {
        for _ in 0..missing.len().min(MAX) {
            s.spawn(batch);
        }
    });
    report["downloadMs"] = json!(download_start.elapsed().as_millis() as u64);
    report["elapsedMs"] = json!(clock.elapsed().as_millis() as u64);
    report["writtenBytes"] = json!(written.load(Ordering::Relaxed));
    report["transfer"] = limit.summary();
    report["cdn"] = routes.summary();
    let errors = failed.into_inner().unwrap();
    let ok = done.load(Ordering::Relaxed) - errors.len();
    report["failed"] = json!(errors);
    report["written"] = json!(ok);
    report["missing"] = json!(missing.len() - ok);
    report["cancelled"] = json!(j.stop.load(Ordering::Relaxed));
    save(&log, &report)?;
    j.check()?;
    ensure!(
        errors.is_empty() && p.unknown.is_empty(),
        "写入 {ok} 件，失败 {} 件，未映射 {} 件，详见诊断目录",
        errors.len(),
        p.unknown.len()
    );
    Ok(json!({"message":format!("已验证并写入 {ok} 个资源，已有缓存已跳过")}))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn truncated() {
        assert!(catalog(b"x_00000000000000000000000000000000.bundle").is_err())
    }
    #[test]
    #[ignore = "Local game fixtures only"]
    fn live_catalog() -> Result<()> {
        let aa = lang(&Config::default())?
            .parent()
            .unwrap()
            .join("StreamingAssets/aa");
        remote(&aa)?;
        let data = fs::read(
            PathBuf::from(std::env::var_os("USERPROFILE").unwrap()).join(
                "AppData/LocalLow/ProjectMoon/LimbusCompany/com.unity.addressables/catalog_S1.bin",
            ),
        )?;
        let p = catalog(&data)?;
        let cache = migration::cache(&user_root()?)?;
        let n = p.entries.iter().filter(|e| inspect(&cache, e)).count();
        println!(
            "remote={} builtin={} matched={} unknown={:?}",
            p.entries.len(),
            p.local,
            n,
            p.unknown
        );
        ensure!(p.unknown.is_empty() && n > 100, "mapping incomplete");
        let fixture = p
            .entries
            .iter()
            .find(|e| inspect(&cache, e) && e.size.is_some_and(|n| n < 1_048_576))
            .context("没有小包")?;
        let tmp = tempfile::tempdir()?;
        let src = cache
            .join(&fixture.outer)
            .join(&fixture.inner)
            .join("__data");
        put(tmp.path(), &src, fixture)?;
        assert!(inspect(tmp.path(), fixture));
        Ok(())
    }
}

#[test]
fn special_sizes_are_optional_and_checked() {
    for (head, suffix, n) in [
        ("vfx_", "unitybuiltinassets", 60565u32),
        ("a1d6854c8735f72d1361b49be9648465", "monoscripts", 90737),
    ] {
        let mut tail = Vec::new();
        for fragment in [suffix, head] {
            tail.extend((fragment.len() as u32).to_le_bytes());
            tail.extend(fragment.as_bytes());
        }
        let p = format!("{head}_{suffix}");
        tail.extend([0; 4]);
        tail.extend([255; 4]);
        tail.extend([0; 20]);
        tail.extend(n.to_le_bytes());
        assert_eq!(special_size(&tail, &p), Some(u64::from(n)));
        for i in 0..tail.len() {
            assert_eq!(special_size(&tail[..i], &p), None)
        }
        tail[0] = 0xff;
        assert_eq!(special_size(&tail, &p), None);
    }
}

/// Writes only to temporary caches. Transfers one 32–64 MiB graphics asset.
#[test]
#[ignore = "Official CDN and installed game required"]
fn online_prewarm() -> Result<()> {
    let c = Config {
        game: find_game(),
        optimize_cdn: true,
        ..Config::default()
    };
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let j = Job::default();
    for second in [false, true] {
        run(root, &c, &j, false)?;
        let report = read(&root.join("logs/bundles.json"))?;
        println!("scan {report}");
        ensure!(report["source"] == "在线清单" && report["catalogReused"] == second);
    }
    let (ver, _) = remote(&lang(&c)?.parent().unwrap().join("StreamingAssets/aa"))?;
    let p = catalog(&fs::read(root.join(format!("cache/{ver}.bin")))?)?;
    let e = p
        .entries
        .iter()
        .find(|e| {
            e.file.starts_with("shader_assets_")
                && e.size.is_some_and(|n| n > 32 << 20 && n <= 64 << 20)
        })
        .context("未找到指定大小的 shader 资源")?;
    let url = format!("https://{HOST}/{ver}/{}", e.file);
    let mut routes = Routes::new(root, HOST, true)?;
    routes.select(&url, b"UnityFS\0", &j)?;
    println!("selection {}", routes.summary());
    let budget = Limit::new();
    let out = root.join("cache/download");
    let start = Instant::now();
    transfer::resource(root, &routes, &url, &out, &j, Some(&budget), e.size)?;
    println!(
        "elapsed={:.3} bytes={} transfer={} routes={}",
        start.elapsed().as_secs_f64(),
        out.metadata()?.len(),
        budget.summary(),
        routes.summary()
    );
    let dir = root.join("unity");
    put(&dir, &out, e)?;
    assert!(inspect(&dir, e));
    let installed = migration::cache(&user_root()?)?
        .join(&e.outer)
        .join(&e.inner)
        .join("__data");
    if installed.is_file() {
        println!(
            "installed_bytes_match={}",
            fs::read(installed)? == fs::read(out)?
        );
    }
    Ok(())
}
