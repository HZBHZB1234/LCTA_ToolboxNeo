//! Keep one validated, contiguous prefix across interruptions. The second range
//! is disposable and cannot contaminate that prefix if the remote file changes.
use super::*;
use network::cdn::Routes;
use reqwest::{
    blocking::{Client, Response},
    header,
};
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Write},
    time::Duration,
};

pub(crate) mod limit;
use limit::Limit;

const MAX_BYTES: u64 = 2_147_483_648;
const SPLIT_AT: u64 = 32 << 20;

pub fn get(root: &Path, http: &Client, url: &str, out: &Path, j: &Job, notify: bool) -> Result<()> {
    let routes = Routes::single(http.clone());
    Download {
        routes: &routes,
        url,
        j,
        limit: None,
        notify,
    }
    .run(root, out, None)
}
pub(crate) fn resource(
    root: &Path,
    routes: &Routes,
    url: &str,
    out: &Path,
    j: &Job,
    budget: Option<&Limit>,
    estimate: Option<u64>,
) -> Result<()> {
    Download {
        routes,
        url,
        j,
        limit: budget,
        notify: budget.is_none(),
    }
    .run(root, out, estimate)
}

fn validator(r: &Response) -> &str {
    let headers = r.headers();
    headers
        .get(header::ETAG)
        .and_then(|s| s.to_str().ok())
        .filter(|s| s.starts_with('"') && s.ends_with('"') && s.len() >= 2)
        .or_else(|| {
            headers
                .get(header::LAST_MODIFIED)
                .and_then(|v| v.to_str().ok())
        })
        .unwrap_or_default()
}

fn range(r: &Response, start: u64, last: Option<u64>) -> Result<u64> {
    let spec = r
        .headers()
        .get(header::CONTENT_RANGE)
        .and_then(|s| s.to_str().ok())
        .and_then(|v| v.strip_prefix("bytes "))
        .context("缺少续传范围")?;
    let (span, total) = spec.split_once('/').context("无效的续传范围")?;
    let (a, b) = span.split_once('-').context("无效的续传范围")?;
    let (a, b, total) = (a.parse::<u64>()?, b.parse::<u64>()?, total.parse::<u64>()?);
    ensure!(
        a == start
            && b >= a
            && b < total
            && total <= MAX_BYTES
            && b == last.unwrap_or(total - 1)
            && r.content_length().is_none_or(|n| n == b - a + 1),
        "续传范围或长度不匹配"
    );
    Ok(total)
}

struct Download<'a> {
    routes: &'a Routes,
    url: &'a str,
    j: &'a Job,
    limit: Option<&'a Limit>,
    notify: bool,
}

impl Download<'_> {
    fn run(&self, root: &Path, out: &Path, estimate: Option<u64>) -> Result<()> {
        ensure!(
            self.url.starts_with("https://")
                || cfg!(test) && self.url.starts_with("http://127.0.0.1:"),
            "需要 HTTPS"
        );
        let dir = root.join("cache/partial");
        plain(&dir)?;
        fs::create_dir_all(&dir)?;
        let key = format!("{:x}", Sha256::digest(self.url.as_bytes()));
        let part = dir.join(format!("{key}.part"));
        let tag = dir.join(format!("{key}.validator"));
        plain(&part)?;
        plain(&tag)?;
        for attempt in 0..3 {
            self.j.check()?;
            if attempt > 0 {
                if let Some(b) = self.limit {
                    b.retry()
                }
                std::thread::sleep(Duration::from_millis(attempt * 400));
                self.j.check()?;
            }
            let hint = estimate.filter(|&n| attempt == 0 && n > SPLIT_AT && n <= MAX_BYTES);
            let permits = self
                .limit
                .map(|b| b.acquire(self.j, hint.is_some()))
                .transpose()?;
            let (_main, spare) = permits.unzip();
            let (id, http) = self.routes.current();
            let extra = hint
                .zip(spare.flatten())
                .map(|(size, slot)| (size / 2, slot));
            let result = self.attempt(id, http, &part, &tag, extra);
            if result.is_ok() {
                self.j.check()?;
                plain(out)?;
                fs::create_dir_all(out.parent().context("下载路径错误")?)?;
                fs::rename(&part, out)?;
                let _ = fs::remove_file(tag);
                return Ok(());
            }
            self.j.check()?;
            self.routes.failed(id);
            if attempt == 2 {
                return result;
            }
        }
        unreachable!()
    }

    fn attempt(
        &self,
        id: usize,
        http: &Client,
        part: &Path,
        tag_path: &Path,
        extra: Option<(u64, limit::Slot<'_>)>,
    ) -> Result<()> {
        let previous = fs::read_to_string(tag_path).unwrap_or_default();
        let mut n = if previous.is_empty() {
            0
        } else {
            part.metadata().map_or(0, |m| m.len())
        };
        let extra = extra.filter(|_| n == 0);
        let mut req = http
            .get(self.url)
            .header(header::ACCEPT_ENCODING, "identity");
        if n > 0 {
            req = req
                .header(header::RANGE, format!("bytes={n}-"))
                .header(header::IF_RANGE, &previous);
        } else if let Some((cut, _)) = &extra {
            req = req.header(header::RANGE, format!("bytes=0-{}", cut - 1));
        }
        let mut r = req.send()?;
        let tag = validator(&r).to_owned();
        let (total, split) = match r.status().as_u16() {
            200 => {
                drop(extra);
                n = 0;
                (r.content_length(), None)
            }
            206 => {
                if let Some((cut, slot)) = extra {
                    let size = range(&r, 0, Some(cut - 1))?;
                    ensure!(
                        size > SPLIT_AT && size > cut && !tag.is_empty(),
                        "服务器无法验证并行分段"
                    );
                    (Some(size), Some((cut, slot)))
                } else {
                    let valid = range(&r, n, None);
                    if valid.is_err() || n == 0 || tag != previous {
                        let _ = fs::remove_file(tag_path);
                        bail!("续传范围或验证器已变更")
                    }
                    (Some(valid?), None)
                }
            }
            416 => {
                let _ = fs::remove_file(tag_path);
                bail!("服务器不再支持该断点")
            }
            _ => {
                r.error_for_status()?;
                bail!("下载请求返回意外状态")
            }
        };
        ensure!(
            n <= MAX_BYTES && total.is_none_or(|t| t > 0 && t <= MAX_BYTES),
            "下载长度无效或超过 2 GiB"
        );
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(n == 0)
            .append(n > 0)
            .open(part)?;
        if n == 0 {
            write(tag_path, tag.as_bytes())?
        }
        if let Some((cut, slot)) = split {
            let total = total.context("分段长度缺失")?;
            let dir = part.parent().context("缺少临时目录")?;
            let tail = std::thread::scope(|s| -> Result<tempfile::NamedTempFile> {
                let other = s.spawn(|| {
                    let _slot = slot;
                    self.j.check()?;
                    let mut rest = http
                        .get(self.url)
                        .header(header::ACCEPT_ENCODING, "identity")
                        .header(header::RANGE, format!("bytes={cut}-"))
                        .header(header::IF_RANGE, &tag)
                        .send()?;
                    ensure!(
                        rest.status().as_u16() == 206
                            && validator(&rest) == tag
                            && range(&rest, cut, None)? == total,
                        "第二段的验证器或范围已变更"
                    );
                    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
                    self.copy(id, &mut rest, temp.as_file_mut(), cut, Some(total))?;
                    Ok::<_, anyhow::Error>(temp)
                });
                self.copy(id, &mut r, &mut file, 0, Some(cut))?;
                other.join().map_err(|_| anyhow!("分段下载中止"))?
            })?;
            self.j.check()?;
            let mut reader = tail.reopen()?;
            ensure!(
                std::io::copy(&mut reader, &mut file)? == total - cut,
                "分段数据不完整"
            );
            if let Some(b) = self.limit {
                b.split()
            }
        } else {
            self.copy(id, &mut r, &mut file, n, total)?;
        }
        file.sync_all()?;
        Ok(())
    }

    fn copy(
        &self,
        id: usize,
        r: &mut Response,
        file: &mut fs::File,
        mut n: u64,
        total: Option<u64>,
    ) -> Result<()> {
        let mut buf = [0; 65536];
        loop {
            self.j.check()?;
            let len = r.read(&mut buf)?;
            if len == 0 {
                break;
            }
            n += len as u64;
            ensure!(n <= total.unwrap_or(MAX_BYTES), "下载超过声明大小");
            file.write_all(&buf[..len])?;
            self.routes.received(id, len);
            if let Some(b) = self.limit {
                b.received(len)
            }
            if self.notify {
                self.j.set(
                    &format!("已下载 {:.1} MiB", n as f64 / 1048576.),
                    total.map_or(0, |size| (90 * n / size).min(90) as u32),
                );
            }
        }
        ensure!(n > 0 && total.is_none_or(|s| s == n), "文件未完整下载");
        Ok(())
    }
}

#[cfg(test)]
mod tests;
