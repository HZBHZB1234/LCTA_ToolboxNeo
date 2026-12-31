use super::*;
use sha2::{Digest, Sha256};

const MAX: u64 = 64 << 20;

/// The publisher's .hash is an opaque version, not a digest of catalog.bin.
/// Bind it to the exact download and URL so an interrupted pair of writes misses.
fn marker(url: &str, version: &str, data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(url);
    h.update(version);
    h.update(data);
    format!("{:x}", h.finalize())
}

fn hash_url(url: &str) -> Result<String> {
    let (base, query) = url
        .split_once('?')
        .map_or((url, String::new()), |(b, q)| (b, format!("?{q}")));
    Ok(format!(
        "{}.hash{query}",
        base.strip_suffix(".bin").context("资源目录地址异常")?
    ))
}

fn fetch(http: &Client, url: &str, limit: u64, j: &Job) -> Result<Vec<u8>> {
    j.check()?;
    let mut response = http
        .get(url)
        .timeout(Duration::from_secs(if limit == MAX { 25 } else { 5 }))
        .send()?
        .error_for_status()?;
    ensure!(response.status().as_u16() == 200, "资源目录响应异常");
    let mut bytes = Vec::new();
    let mut buf = [0; 65536];
    loop {
        j.check()?;
        let n = response.read(&mut buf)?;
        if n == 0 {
            break;
        }
        ensure!(bytes.len() + n <= limit as usize, "资源目录过大");
        bytes.extend_from_slice(&buf[..n]);
    }
    Ok(bytes)
}

fn online(http: &Client, url: &str, path: &Path, j: &Job) -> Result<(Plan, bool)> {
    let version = fetch(http, &hash_url(url)?, 128, j)
        .ok()
        .and_then(|b| String::from_utf8(b).ok())
        .map(|s| s.trim().to_owned())
        .filter(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit()));
    let side = path.with_extension("stamp");
    j.check()?;
    if let Some(v) = &version {
        if let (Ok(stamp), Ok(data)) = (fs::read_to_string(&side), fs::read(path)) {
            if stamp == marker(url, v, &data) {
                if let Ok(p) = catalog(&data) {
                    return Ok((p, true));
                }
            }
        }
    }
    let bytes = fetch(http, url, MAX, j)?;
    let p = catalog(&bytes)?;
    if write(path, &bytes).is_ok() {
        if let Some(v) = version {
            let _ = write(&side, marker(url, &v, &bytes).as_bytes());
        } else {
            let _ = fs::remove_file(&side);
        }
    }
    Ok((p, false))
}

pub(super) fn load(
    root: &Path,
    aa: &Path,
    ver: &str,
    url: &str,
    routes: &Routes,
    j: &Job,
) -> Result<(Plan, &'static str, bool)> {
    let path = root.join(format!("cache/{ver}.bin"));
    let (id, http) = routes.current();
    let result = online(http, url, &path, j).or_else(|e| {
        j.check()?;
        if id == 0 {
            return Err(e);
        }
        routes.failed(id);
        online(routes.default_client(), url, &path, j)
    });
    j.check()?;
    if let Ok((p, cached)) = result {
        return Ok((p, "在线清单", cached));
    }
    if let Ok(p) = fs::read(&path)
        .map_err(anyhow::Error::from)
        .and_then(|b| catalog(&b))
    {
        return Ok((p, "上次在线清单", false));
    }
    Ok((
        catalog(&fs::read(aa.join("catalog.bin"))?)?,
        "游戏内置清单",
        false,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::Write, net::TcpListener};
    fn fixture() -> Vec<u8> {
        let mut bytes = b"sample_11111111111111111111111111111111.bundle/".to_vec();
        bytes.extend([0x11; 16]);
        bytes.extend(32u32.to_le_bytes());
        bytes.extend([b'2'; 32]);
        bytes.extend([0; 12]);
        bytes.extend(321u32.to_le_bytes());
        bytes
    }

    #[test]
    fn version_hit_change_corruption_and_offline_fallback() -> Result<()> {
        let root = tempfile::tempdir()?;
        let path = root.path().join("cache/test.bin");
        let server = TcpListener::bind("127.0.0.1:0")?;
        let url = format!("http://{}/catalog.bin?key=a.bin", server.local_addr()?);
        let worker = std::thread::spawn(move || -> Result<()> {
            for item in ["1", "bin", "1", "2", "bin", "2", "bin", "bad", "bin"] {
                let (mut s, _) = server.accept()?;
                let mut buf = [0; 4096];
                let n = s.read(&mut buf)?;
                let ext = if item == "bin" { "bin" } else { "hash" };
                assert!(String::from_utf8_lossy(&buf[..n])
                    .starts_with(&format!("GET /catalog.{ext}?key=a.bin ")));
                let body = if item == "bin" {
                    fixture()
                } else {
                    item.repeat(32).into_bytes()
                };
                write!(
                    s,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                )?;
                s.write_all(&body)?;
            }
            Ok(())
        });
        let j = Job::default();
        let client = Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(2))
            .build()?;
        for (index, hit) in [false, true, false, false, false].into_iter().enumerate() {
            if index == 3 {
                fs::write(&path, b"corrupt")?
            }
            let (p, reused) = online(&client, &url, &path, &j)?;
            assert_eq!(reused, hit);
            assert_eq!(p.entries[0].size, Some(321));
        }
        worker.join().unwrap()?;
        let routes = Routes::single(client);
        assert_eq!(
            load(root.path(), root.path(), "test", &url, &routes, &j)?.1,
            "上次在线清单"
        );
        fs::write(&path, b"invalid")?;
        fs::write(root.path().join("catalog.bin"), fixture())?;
        assert_eq!(
            load(root.path(), root.path(), "test", &url, &routes, &j)?.1,
            "游戏内置清单"
        );
        j.stop.store(true, Ordering::Relaxed);
        assert!(load(root.path(), root.path(), "test", &url, &routes, &j).is_err());
        Ok(())
    }
}
