//! All partial downloads live in AppData. Resume only with a matching HTTP validator.
use super::*;
use reqwest::{blocking::Client, header};
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Write},
    time::Duration,
};

pub fn get(root: &Path, http: &Client, url: &str, out: &Path, j: &Job, notify: bool) -> Result<()> {
    ensure!(
        url.starts_with("https://") || cfg!(test) && url.starts_with("http://127.0.0.1:"),
        "需要 HTTPS"
    );
    let dir = root.join("cache/partial");
    plain(&dir)?;
    fs::create_dir_all(&dir)?;
    let key = format!("{:x}", Sha256::digest(url.as_bytes()));
    let part = dir.join(format!("{key}.part"));
    let etag = dir.join(format!("{key}.validator"));
    plain(&part)?;
    plain(&etag)?;
    for attempt in 0..3 {
        j.check()?;
        if attempt > 0 {
            std::thread::sleep(Duration::from_millis(attempt * 400));
            j.check()?
        }
        let result = (|| -> Result<()> {
            let mut n = part.metadata().map(|m| m.len()).unwrap_or_default();
            let validator = fs::read_to_string(&etag).unwrap_or_default();
            if validator.is_empty() {
                n = 0
            }
            let mut req = http.get(url).header(header::ACCEPT_ENCODING, "identity");
            if n > 0 {
                req = req
                    .header(header::RANGE, format!("bytes={n}-"))
                    .header(header::IF_RANGE, &validator)
            }
            let mut res = req.send()?;
            if res.status().as_u16() == 416 {
                let _ = fs::remove_file(&etag);
                bail!("服务器不再支持该断点")
            }
            res = res.error_for_status()?;
            let tag = res
                .headers()
                .get(header::ETAG)
                .and_then(|v| v.to_str().ok())
                .filter(|s| !s.starts_with("W/"))
                .or_else(|| {
                    res.headers()
                        .get(header::LAST_MODIFIED)
                        .and_then(|v| v.to_str().ok())
                })
                .unwrap_or_default()
                .to_owned();
            let size = match res.status().as_u16() {
                206 => {
                    let range = res
                        .headers()
                        .get(header::CONTENT_RANGE)
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or_default();
                    let re = regex::Regex::new(r"^bytes (\d+)-(\d+)/(\d+)$")?;
                    let cap = re.captures(range).context("无效的续传范围")?;
                    let total = cap[3].parse::<u64>()?;
                    if tag != validator
                        || n == 0
                        || cap[1].parse::<u64>()? != n
                        || cap[2].parse::<u64>()?.checked_add(1) != Some(total)
                    {
                        let _ = fs::remove_file(&etag);
                        bail!("断点已过期")
                    }
                    total
                }
                200 => {
                    n = 0;
                    res.content_length().unwrap_or(0)
                }
                _ => bail!("下载请求返回意外状态"),
            };
            const LIMIT: u64 = 2_147_483_648;
            ensure!(size <= LIMIT && n <= LIMIT, "单文件超出 2 GiB 限制");
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(n == 0)
                .append(n > 0)
                .open(&part)?;
            if n == 0 {
                write(&etag, tag.as_bytes())?
            }
            let mut buf = [0; 65536];
            loop {
                j.check()?;
                let len = res.read(&mut buf)?;
                if len == 0 {
                    break;
                }
                n += len as u64;
                ensure!(n <= LIMIT, "下载过大");
                file.write_all(&buf[..len])?;
                if notify {
                    j.set(
                        &format!("已下载 {:.1} MiB", n as f64 / 1048576.),
                        if size == 0 {
                            0
                        } else {
                            (90 * n / size).min(90) as u32
                        },
                    )
                }
            }
            ensure!(n > 0 && (size == 0 || size == n), "文件未完整下载");
            file.sync_all()?;
            drop(file);
            plain(out)?;
            fs::create_dir_all(out.parent().context("下载路径错误")?)?;
            fs::rename(&part, out)?;
            let _ = fs::remove_file(&etag);
            Ok(())
        })();
        if result.is_ok() || attempt == 2 {
            return result;
        }
    }
    unreachable!()
}
#[test]
fn resumes() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let server = std::net::TcpListener::bind("127.0.0.1:0")?;
    let url = format!("http://{}/bundle", server.local_addr()?);
    let worker = std::thread::spawn(move || {
        for i in 0..2 {
            let (mut s, _) = server.accept().unwrap();
            let mut b = [0; 4096];
            let n = s.read(&mut b).unwrap();
            if i == 0 {
                write!(s,"HTTP/1.1 200 OK\r\nContent-Length: 8\r\nETag: \"v1\"\r\nConnection: close\r\n\r\nabcd").unwrap()
            } else {
                assert!(String::from_utf8_lossy(&b[..n]).contains("bytes=4-"));
                write!(s,"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 4-7/8\r\nETag: \"v1\"\r\nContent-Length: 4\r\nConnection: close\r\n\r\nefgh").unwrap()
            }
        }
    });
    let f = temp.path().join("out");
    get(
        temp.path(),
        &Client::builder().no_proxy().build()?,
        &url,
        &f,
        &Job::default(),
        true,
    )?;
    worker.join().unwrap();
    assert_eq!(fs::read(f)?, b"abcdefgh");
    Ok(())
}
