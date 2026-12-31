//! Legacy CloudflareSpeedTest v2.3.5, pinned to the upstream Windows x64 asset.
//! Only the binary and ip.txt are unpacked, in a new private working directory.
use super::*;
use sha2::{Digest, Sha256};
use std::{
    io::{Cursor, Read},
    os::windows::process::CommandExt,
    process::Stdio,
};

const SHA: &str = "67d06a0c68b7fd6998d5e6abea1dbf850cac2c19c5d8c5980aa32fc7aba1ff5f";
const SIZE: usize = 3324747;
const RELEASE: &str =
    "https://github.com/XIU2/CloudflareSpeedTest/releases/download/v2.3.5/cfst_windows_amd64.zip";
const ASSET: &str =
    "https://api.github.com/repos/XIU2/CloudflareSpeedTest/releases/assets/408182108";
fn verified(bytes: &[u8]) -> bool {
    bytes.len() == SIZE && format!("{:x}", Sha256::digest(bytes)) == SHA
}
fn package(root: &Path, j: &Job) -> Result<Vec<u8>> {
    let path = root.join("cache/cdn/cfst-2.3.5.zip");
    plain(&path)?;
    if path.metadata().is_ok_and(|m| m.len() == SIZE as u64) {
        let bytes = fs::read(&path)?;
        if verified(&bytes) {
            return Ok(bytes);
        }
    }
    j.set("下载并校验 CloudflareSpeedTest", 2);
    let http = network::client(180)?;
    for url in [RELEASE, ASSET] {
        j.check()?;
        let result = (|| -> Result<Vec<u8>> {
            let mut resp = http
                .get(url)
                .header("Accept", "application/octet-stream")
                .send()?
                .error_for_status()?;
            let mut buf = [0; 32768];
            let mut bytes = Vec::with_capacity(SIZE);
            loop {
                j.check()?;
                let n = resp.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                ensure!(bytes.len() + n <= SIZE, "测速工具包大小不匹配");
                bytes.extend_from_slice(&buf[..n]);
            }
            ensure!(verified(&bytes), "测速工具包校验失败");
            Ok(bytes)
        })();
        match result {
            Ok(bytes) => {
                write(&path, &bytes)?;
                return Ok(bytes);
            }
            Err(e) if url == ASSET => return Err(e.context("获取测速工具失败")),
            _ => {}
        }
    }
    unreachable!()
}
fn unpack(bytes: &[u8], dir: &Path) -> Result<()> {
    ensure!(verified(bytes), "测速工具包摘要不匹配");
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes))?;
    for name in ["cfst.exe", "ip.txt"] {
        let mut entry = archive.by_name(name)?;
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(dir.join(name))?;
        std::io::copy(&mut entry, &mut f)?;
        f.sync_all()?;
    }
    Ok(())
}

pub(super) fn cloudflare(ip: Ipv4Addr) -> bool {
    // IPv4 allocations used by the pinned release, including its split 172.64 block.
    let [a, b, c, _] = ip.octets();
    match (a, b, c) {
        (173, 245, 48..=63)
        | (103, 21, 244..=247)
        | (103, 22, 200..=203)
        | (103, 31, 4..=7)
        | (141, 101, 64..=127)
        | (108, 162, 192..=255)
        | (190, 93, 240..=255)
        | (188, 114, 96..=111)
        | (197, 234, 240..=243)
        | (198, 41, 128..=255)
        | (162, 158..=159, _)
        | (104, 16..=31, _)
        | (172, 65..=67, _)
        | (131, 0, 72..=75) => true,
        (172, 64, n) => n != 228,
        _ => false,
    }
}
fn parse(data: &str) -> Result<Pick> {
    for row in data.lines().skip(1) {
        let cols: Vec<_> = row.split(',').map(str::trim).collect();
        if cols.len() < 6 {
            continue;
        }
        let (Ok(ip), Ok(loss), Ok(ms), Ok(speed)) = (
            cols[0].parse::<Ipv4Addr>(),
            cols[3].parse::<f64>(),
            cols[4].parse::<f64>(),
            cols[5].parse::<f64>(),
        ) else {
            continue;
        };
        if cloudflare(ip)
            && (0.0..1.0).contains(&loss)
            && ms.is_finite()
            && ms >= 0.
            && speed.is_finite()
            && speed > 0.
        {
            return Ok(Pick {
                ip,
                ms,
                speed: Some(speed),
                loss: Some(loss),
                at: stamp() as u64,
            });
        }
    }
    bail!("未测得可用下载节点")
}

pub(super) fn run(root: &Path, j: &Job) -> Result<Pick> {
    let bytes = package(root, j)?;
    let tmp = tempfile::tempdir_in(root.join("temp"))?;
    unpack(&bytes, tmp.path())?;
    j.check()?;
    let start = Instant::now();
    let mut child = Command::new(tmp.path().join("cfst.exe"))
        .current_dir(tmp.path())
        .args([
            "-f",
            "ip.txt",
            "-url",
            "https://cf.xiu2.xyz/url",
            "-t",
            "2",
            "-dn",
            "25",
            "-dt",
            "5",
            "-p",
            "0",
            "-o",
            "result_cf.csv",
        ])
        .creation_flags(0x08000000)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("无法启动 CloudflareSpeedTest")?;
    loop {
        let elapsed = start.elapsed().as_secs();
        if j.check().is_err() || elapsed >= 900 {
            let _ = child.kill();
            let _ = child.wait();
            j.check()?;
            bail!("Cloudflare 测速超时")
        }
        if let Some(status) = child.try_wait()? {
            ensure!(status.success(), "Cloudflare 测速工具异常退出");
            break;
        }
        j.set(
            &format!("Cloudflare 延迟与下载测速 · 已运行 {elapsed} 秒"),
            5 + (elapsed / 3).min(60) as u32,
        );
        std::thread::sleep(Duration::from_millis(200));
    }
    parse(&fs::read_to_string(tmp.path().join("result_cf.csv")).context("测速工具没有返回结果")?)
}

#[test]
fn result_requires_a_valid_download() {
    let row="IP,sent,received,loss,latency,speed,edge\n127.0.0.1,2,2,0,2,9,SIN\n172.64.33.35,2,2,0.00,69.13,2.83,SIN\n";
    let p = parse(row).unwrap();
    assert_eq!(p.ip.to_string(), "172.64.33.35");
    assert_eq!(p.speed, Some(2.83));
    assert!(parse(&row.replace("2.83", "NaN")).is_err());
    assert!(!verified(b"invalid"));
}

#[test]
#[ignore = "Downloads the pinned archive without running a speed test"]
fn official_package() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    if let Some(zip) = std::env::var_os("NEO_CFST_ARCHIVE") {
        write(
            &tmp.path().join("cache/cdn/cfst-2.3.5.zip"),
            &fs::read(zip)?,
        )?;
    }
    let data = package(tmp.path(), &Job::default())?;
    unpack(&data, tmp.path())?;
    assert_eq!(fs::metadata(tmp.path().join("cfst.exe"))?.len(), 8430592);
    Ok(())
}
