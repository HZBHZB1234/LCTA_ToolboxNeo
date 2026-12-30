use super::*;
use reqwest::blocking::Client;
use std::time::Duration;
pub fn client(t: u64) -> Result<Client> {
    Ok(Client::builder()
        .user_agent("LCTA-ToolboxNeo/0.3")
        .connect_timeout(Duration::from_secs(12))
        .timeout(Duration::from_secs(t.clamp(10, 600)))
        .build()?)
}
pub fn download(root: &Path, client: &Client, url: &str, out: &Path, j: &Job) -> Result<()> {
    if out.is_file() {
        return Ok(());
    }
    transfer::get(root, client, url, out, j, true)
}
pub fn github(root: &Path, _c: &Config, au: bool, j: &Job) -> Result<Value> {
    let http = client(300)?;
    let (repo, prefix, source) = if au {
        ("HZBHZB1234/LCTA_auto_update", "LLc-CN-LCTA", "au")
    } else {
        (
            "LocalizeLimbusCompany/LocalizeLimbusCompany",
            "LimbusLocalize",
            "llc",
        )
    };
    j.set("查询汉化发布", 4);
    let query = |suffix: &str| -> Result<Value> {
        j.check()?;
        Ok(http
            .get(format!(
                "https://api.github.com/repos/{repo}/releases{suffix}"
            ))
            .timeout(Duration::from_secs(18))
            .send()?
            .error_for_status()?
            .json()?)
    };
    let info = match query("/latest") {
        Ok(v) => v,
        Err(_) => query("?per_page=5")?
            .as_array()
            .and_then(|r| {
                r.iter()
                    .find(|v| v["draft"] == false && v["prerelease"] == false)
            })
            .cloned()
            .context("没有可用的正式发布")?,
    };
    let asset = info["assets"]
        .as_array()
        .context("发布信息异常")?
        .iter()
        .filter(|v| {
            v["name"].as_str().is_some_and(|s| {
                s.starts_with(prefix) && (s.ends_with(".zip") || s.ends_with(".7z"))
            })
        })
        .min_by_key(|v| !v["name"].as_str().unwrap().ends_with(".zip"))
        .context("未找到可用语言包")?;
    let tag = name(asset["name"].as_str().unwrap())?;
    let identity = format!("{source}-{}", asset["id"].as_u64().context("缺少资产 ID")?);
    if let Some(id) = packages::cached(root, &identity) {
        return Ok(json!({"id":id,"message":"本地已有当前版本"}));
    }
    let url = asset["browser_download_url"]
        .as_str()
        .context("缺少发布地址")?;
    ensure!(
        url.starts_with(&format!("https://github.com/{repo}/")),
        "发布地址异常"
    );
    let target = root.join("cache/downloads").join(&identity).join(tag);
    if let Err(first) = download(root, &http, url, &target, j) {
        j.check()?;
        let api = asset["url"].as_str().context("缺少资产地址")?;
        ensure!(
            api.starts_with(&format!(
                "https://api.github.com/repos/{repo}/releases/assets/"
            )),
            "发布地址异常"
        );
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert(reqwest::header::ACCEPT, "application/octet-stream".parse()?);
        let fallback = Client::builder()
            .user_agent("LCTA-ToolboxNeo/0.3")
            .default_headers(headers)
            .connect_timeout(Duration::from_secs(12))
            .timeout(Duration::from_secs(90))
            .build()?;
        download(root, &fallback, api, &target, j)
            .with_context(|| format!("GitHub 下载失败，{first}"))?;
    }
    use sha2::{Digest, Sha256};
    if target.metadata()?.len() != asset["size"].as_u64().context("缺少文件大小")?
        || asset["digest"]
            .as_str()
            .and_then(|s| s.strip_prefix("sha256:"))
            .is_some_and(|h| {
                fs::read(&target).map_or(true, |b| format!("{:x}", Sha256::digest(b)) != h)
            })
    {
        fs::remove_file(&target)?;
        bail!("汉化包校验失败")
    }
    let result = packages::import(root, &target, "packages", None, j)?;
    packages::remember(root, &identity, &result)?;
    Ok(result)
}
pub fn ensure_font(root: &Path, c: &Config, id: &str, j: &Job) -> Result<()> {
    let contains = |dir: &Path| {
        packages::files(dir).any(|f| {
            f.path()
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("ttf") || e.eq_ignore_ascii_case("otf"))
        })
    };
    let dst = root.join("cache/default-font");
    if fonts::selected(root).is_some()
        || contains(&root.join("packages").join(name(id)?).join("Font"))
        || contains(&dst)
    {
        return Ok(());
    }
    let current = packages::active(c);
    if name(&current).is_ok() && contains(&lang(c)?.join(current).join("Font")) {
        return Ok(());
    }
    let file = root.join("cache/downloads/LLCCN-Font.7z");
    download(root,&client(180)?,"https://raw.githubusercontent.com/LocalizeLimbusCompany/LocalizeLimbusCompany/main/Fonts/LLCCN-Font.7z",&file,j)?;
    let temp = tempfile::tempdir_in(root.join("temp"))?;
    packages::unpack(&file, temp.path(), j)?;
    let font = walkdir::WalkDir::new(temp.path())
        .into_iter()
        .flatten()
        .find(|e| e.file_type().is_dir() && e.file_name().eq_ignore_ascii_case("font"))
        .context("未找到中文字体")?;
    packages::copy_tree(font.path(), &dst, j)?;
    ensure!(contains(&dst), "默认字体不可用，请导入字体");
    Ok(())
}
pub fn fetch(root: &Path, c: &Config, j: &Job) -> Result<Value> {
    match c.source.as_str() {
        "au" | "llc" => github(root, c, c.source == "au", j),
        "ourplay" | "fun" => ourplay::download(root, c, c.source == "fun", j),
        _ => bail!("本地语言包不需要在线更新"),
    }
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
    if let Some(addr) = c
        .optimize_cdn
        .then(|| best_endpoint(root, domain, j))
        .flatten()
    {
        builder = builder.resolve(domain, addr);
    }
    let http = builder
        .user_agent("UnityPlayer/6000.3.12f1 (UnityWebRequest/1.0, libcurl/8.5.0-DEV)")
        .timeout(Duration::from_secs(300))
        .build()?;
    let dir = root.join("cache/localize").join(&ver);
    for locale in ["kr", "en", "jp"] {
        j.check()?;
        let ready = dir.join(locale);
        if ready.is_dir()
            && packages::files(&ready).any(|f| f.path().extension().is_some_and(|x| x == "json"))
        {
            continue;
        }
        let zip = dir.join(format!("localize_{locale}.zip"));
        let url=format!("https://downloadcommon.limbuscompanycdn.org/{ver}/Assets/Resources_moved/Localize/localize_{locale}.zip");
        download(root, &http, &url, &zip, j)?;
        {
            let tmp = tempfile::tempdir_in(root.join("temp"))?;
            packages::unpack(&zip, tmp.path(), j)?;
            let loc = packages::base(tmp.path())?;
            ensure!(
                packages::files(&loc).any(|f| f.path().extension().is_some_and(|x| x == "json")),
                "原文包为空"
            );
            if ready.exists() {
                plain(&ready)?;
                fs::rename(&ready, dir.join(format!("invalid-{locale}-{}", stamp())))?;
            }
            fs::rename(loc, ready)?;
        }
    }
    save(&root.join("cache/localize/current.json"), &ver)?;
    Ok(json!({"message":"三语原文已缓存，可在翻译工作台打开","version":ver}))
}
// Limit probes to public resource hosts returned by the system resolver. TLS keeps the original host.
pub fn best_endpoint(root: &Path, domain: &str, j: &Job) -> Option<std::net::SocketAddr> {
    use std::net::{TcpStream, ToSocketAddrs};
    let path = root.join(format!("cache/endpoint-{domain}.json"));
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
