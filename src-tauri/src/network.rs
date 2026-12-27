use super::*;
use reqwest::blocking::Client;
use std::{
    io::{Read, Write},
    time::Duration,
};
pub fn client(t: u64) -> Result<Client> {
    Ok(Client::builder()
        .user_agent("LCTA-ToolboxNeo/0.1")
        .connect_timeout(Duration::from_secs(12))
        .timeout(Duration::from_secs(t.clamp(10, 600)))
        .build()?)
}
pub fn download(root: &Path, client: &Client, url: &str, out: &Path, j: &Job) -> Result<()> {
    ensure!(url.starts_with("https://"), "只允许 HTTPS");
    if out.is_file() {
        return Ok(());
    }
    if let Some(p) = out.parent() {
        fs::create_dir_all(p)?
    }
    let mut response = None;
    for attempt in 0..3 {
        j.check()?;
        if attempt > 0 {
            j.set("连接失败，正在重试", 0);
            std::thread::sleep(Duration::from_millis(450 * attempt))
        }
        let r = client.get(url).send().and_then(|r| r.error_for_status());
        match r {
            Ok(v) => {
                response = Some(v);
                break;
            }
            Err(e)
                if attempt == 2
                    || e.status()
                        .is_some_and(|s| s.is_client_error() && s.as_u16() != 429) =>
            {
                return Err(e.into())
            }
            Err(_) => continue,
        }
    }
    let mut res = response.context("连接失败")?;
    let size = res.content_length().unwrap_or(0);
    let mut n = 0;
    let mut fp = tempfile::NamedTempFile::new_in(root.join("temp"))?;
    let mut buffer = [0u8; 65536];
    loop {
        j.check()?;
        let len = res.read(&mut buffer)?;
        if len == 0 {
            break;
        }
        n += len as u64;
        ensure!(n <= 768 * 1024 * 1024, "下载超过上限");
        fp.write_all(&buffer[..len])?;
        j.set(
            &format!("已下载 {:.1} MiB", n as f64 / 1048576.),
            (n * 90 / size.max(n)) as u32,
        )
    }
    ensure!(n > 0 && (size == 0 || size == n), "下载不完整");
    fp.persist(out)?;
    Ok(())
}
pub fn llc(root: &Path, j: &Job) -> Result<Value> {
    let http = client(300)?;
    j.set("查询零协会 GitHub 发布", 5);
    let info:Value=http.get("https://api.github.com/repos/LocalizeLimbusCompany/LocalizeLimbusCompany/releases/latest").send()?.error_for_status()?.json()?;
    let asset = info["assets"]
        .as_array()
        .context("发布信息异常")?
        .iter()
        .find(|v| {
            v["name"].as_str().is_some_and(|s| {
                s.starts_with("LimbusLocalize") && (s.ends_with(".7z") || s.ends_with(".zip"))
            })
        })
        .context("当前发布没有可用汉化包")?;
    let tag = name(asset["name"].as_str().unwrap())?;
    let target = root.join("cache/downloads").join(tag);
    let stem = target.file_stem().unwrap().to_string_lossy();
    if let Some(id) = list(&root.join("packages"))
        .into_iter()
        .find(|n| n.starts_with(&format!("{stem}-")))
    {
        return Ok(json!({"message":"本地已有当前版本","id":id}));
    }
    let url = asset["browser_download_url"]
        .as_str()
        .context("无下载链接")?;
    ensure!(
        url.starts_with("https://github.com/LocalizeLimbusCompany/"),
        "下载源异常"
    );
    download(root, &http, url, &target, j)?;
    if let Some(hash) = asset["digest"]
        .as_str()
        .and_then(|s| s.strip_prefix("sha256:"))
    {
        use sha2::{Digest, Sha256};
        ensure!(
            format!("{:x}", Sha256::digest(fs::read(&target)?)) == hash,
            "资源校验失败"
        );
    }
    let font = root.join("cache/downloads/LLCCN-Font.7z");
    download(root,&http,"https://github.com/LocalizeLimbusCompany/LocalizeLimbusCompany/raw/refs/heads/main/Fonts/LLCCN-Font.7z",&font,j)?;
    packages::import(root, &target, "packages", Some(&font), j)
}
pub fn preload(root: &Path, c: &Config, j: &Job) -> Result<Value> {
    let game = lang(c)?.parent().unwrap().to_path_buf();
    let bytes = fs::read(game.join("resources.assets"))?;
    let re =
        regex::bytes::Regex::new(r"downloadcommon\.limbuscompanycdn\.org/(l\d{8}_[A-Za-z0-9_-]+)")?;
    let ver = re
        .captures_iter(&bytes)
        .map(|cap| String::from_utf8_lossy(&cap[1]).to_string())
        .max()
        .context("未识别本地游戏资源版本")?;
    drop(bytes);
    let domain = "downloadcommon.limbuscompanycdn.org";
    let mut builder = Client::builder();
    if let Some(addr) = best_endpoint(root, domain, j) {
        builder = builder.resolve(domain, addr);
    }
    let http = builder
        .user_agent("UnityPlayer/6000.3.12f1 (UnityWebRequest/1.0, libcurl/8.5.0-DEV)")
        .timeout(Duration::from_secs(300))
        .build()?;
    let dir = root.join("cache/localize").join(&ver);
    for locale in ["kr", "en", "jp"] {
        j.check()?;
        let zip = dir.join(format!("localize_{locale}.zip"));
        let url=format!("https://downloadcommon.limbuscompanycdn.org/{ver}/Assets/Resources_moved/Localize/localize_{locale}.zip");
        download(root, &http, &url, &zip, j)?;
        if !dir.join(locale).exists() {
            let tmp = tempfile::tempdir_in(root.join("temp"))?;
            packages::unpack(&zip, tmp.path(), j)?;
            let loc = packages::base(tmp.path())?;
            fs::rename(loc, dir.join(locale))?;
        }
    }
    save(&root.join("cache/localize/current.json"), &ver)?;
    Ok(json!({"message":"三语原文已缓存，可在翻译工作台打开","version":ver}))
}
// Limit probes to public resource hosts returned by the system resolver. TLS keeps the original host.
fn best_endpoint(root: &Path, domain: &str, j: &Job) -> Option<std::net::SocketAddr> {
    use std::net::{TcpStream, ToSocketAddrs};
    let path = root.join("cache/endpoint.json");
    let mut addresses = (domain, 443)
        .to_socket_addrs()
        .ok()?
        .take(6)
        .collect::<Vec<_>>();
    addresses.retain(|a| !a.ip().is_loopback() && !a.ip().is_unspecified());
    if let Ok(cache) = read(&path) {
        if cache["at"]
            .as_u64()
            .is_some_and(|s| (stamp() as u64).saturating_sub(s) < 3_600_000)
        {
            if let Some(a) = cache["addr"]
                .as_str()
                .and_then(|s| s.parse().ok())
                .filter(|a| addresses.contains(a))
            {
                return Some(a);
            }
        }
    }
    j.set("选择可用的资源下载节点", 3);
    let fastest = std::thread::scope(|scope| {
        addresses
            .iter()
            .map(|&a| {
                scope.spawn(move || {
                    let start = std::time::Instant::now();
                    let _stream = TcpStream::connect_timeout(&a, Duration::from_secs(2)).ok()?;
                    Some((start.elapsed(), a))
                })
            })
            .collect::<Vec<_>>()
            .into_iter()
            .filter_map(|h| h.join().ok().flatten())
            .min()
    })?
    .1;
    let _ = save(
        &path,
        &json!({"at":stamp() as u64,"addr":fastest.to_string()}),
    );
    Some(fastest)
}
pub fn check(root: &Path, j: &Job) -> Result<Value> {
    let http = client(12)?;
    let mut rows = vec![];
    for (i, domain) in [
        "downloadcommon.limbuscompanycdn.org",
        "download.limbuscompanycdn.org",
        "notice.limbuscompanyapi.com",
        "api.github.com",
    ]
    .iter()
    .enumerate()
    {
        j.check()?;
        j.set("测试网络连接", i as u32 * 25);
        let now = std::time::Instant::now();
        let res = http.head(format!("https://{domain}/")).send();
        rows.push(json!({"host":domain,"status":res.map(|r|r.status().as_u16()).unwrap_or(0),"ms":now.elapsed().as_millis()}))
    }
    save(&root.join("cache/network.json"), &rows)?;
    Ok(json!({"message":"连通性测试完成","rows":rows}))
}
