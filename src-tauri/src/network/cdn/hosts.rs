//! Only the two legacy blocks and the five fixed Limbus domains are editable.
//! Elevated mode accepts typed IPv4 slots and an expected digest, never a file path.
use super::*;
#[cfg(test)]
mod tests;
use sha2::{Digest, Sha256};
use std::{
    ffi::{OsStr, OsString},
    io::Write,
    ops::Range,
    os::windows::ffi::{OsStrExt, OsStringExt},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, WAIT_OBJECT_0},
    Storage::FileSystem::ReplaceFileW,
    System::{
        SystemInformation::GetSystemDirectoryW,
        Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE},
    },
    UI::Shell::{ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW},
};

const START: [&str; 2] = ["# START-OF-LLC-BABEL-CF", "# START-OF-LLC-BABEL-AMAZON"];
const END: [&str; 2] = ["# END-OF-LLC-BABEL-CF", "# END-OF-LLC-BABEL-AMAZON"];
type Change = Option<Addresses>;
type Entries = BTreeMap<String, Ipv4Addr>;
#[derive(Default)]
struct Layout {
    entries: Entries,
    spans: [Option<Range<usize>>; 2],
    outside: Vec<String>,
}
fn family(name: &str) -> Option<usize> {
    if DOWNLOADS.contains(&name) {
        Some(0)
    } else if APIS.contains(&name) {
        Some(1)
    } else {
        None
    }
}

fn layout(data: &[u8]) -> Result<Layout> {
    let mut result = Layout::default();
    let mut pos = 0;
    let mut open = None;
    for line in data.split_inclusive(|b| *b == b'\n') {
        let begin = pos;
        pos += line.len();
        let s = String::from_utf8_lossy(line);
        let s = s.trim();
        if let Some(i) = START.iter().position(|&m| m == s) {
            ensure!(
                open.is_none() && result.spans[i].is_none(),
                "hosts 受管标记重复或嵌套"
            );
            open = Some((i, begin));
        } else if let Some(i) = END.iter().position(|&m| m == s) {
            let (group, offset) = open.take().context("hosts 缺少起始标记")?;
            ensure!(i == group, "hosts 标记不匹配");
            result.spans[i] = Some(offset..pos);
        } else {
            let mut fields = s.split('#').next().unwrap_or("").split_whitespace();
            let Some(addr) = fields.next() else { continue };
            for field in fields {
                let domain = field.trim_end_matches('.').to_ascii_lowercase();
                if let Some((group, _)) = open {
                    ensure!(
                        family(&domain) == Some(group),
                        "受管块内含其他域名，已保留原文件"
                    );
                    let ip = addr.parse().context("受管块的地址格式有误")?;
                    ensure!(result.entries.insert(domain, ip).is_none(), "受管域名重复");
                } else if family(&domain).is_some() {
                    result.outside.push(domain);
                }
            }
        }
    }
    ensure!(open.is_none(), "hosts 缺少结束标记");
    Ok(result)
}
fn validate(change: Change) -> Result<()> {
    if let Some(a) = change {
        ensure!(
            a.iter().any(Option::is_some) && a.into_iter().flatten().all(public),
            "必须是有效的公网 IPv4 地址"
        );
        ensure!(
            a[0].is_none_or(cfst::cloudflare),
            "Cloudflare 地址不在受支持范围"
        );
    }
    Ok(())
}

fn edit_ascii(data: &[u8], change: Change) -> Result<(Entries, Vec<u8>)> {
    validate(change)?;
    ensure!(!data.contains(&0), "无法识别 hosts 文件编码");
    let parsed = layout(data)?;
    let mut out = data.to_vec();
    let nl = if data.windows(2).any(|v| v == b"\r\n") || data.is_empty() {
        "\r\n"
    } else {
        "\n"
    };
    let mut edits = Vec::new();
    for group in 0..2 {
        let span = parsed.spans[group].clone();
        let mut block = String::new();
        if let Some([cf, api, notice]) = change {
            if (group == 0 && cf.is_none()) || (group == 1 && api.is_none() && notice.is_none()) {
                continue;
            }
            let mut next = Entries::new();
            if group == 0 {
                if let Some(ip) = cf {
                    for host in DOWNLOADS {
                        next.insert(host.into(), ip);
                    }
                }
            } else {
                for (host, ip) in APIS.into_iter().zip([api, notice]) {
                    if let Some(addr) = ip.or_else(|| parsed.entries.get(host).copied()) {
                        next.insert(host.into(), addr);
                    }
                }
            }
            ensure!(
                !parsed.outside.iter().any(|h| next.contains_key(h)),
                "受管块之外已有同名记录，请先检查 hosts"
            );
            if next.iter().all(|(k, v)| parsed.entries.get(k) == Some(v)) {
                continue;
            }
            block += START[group];
            block += nl;
            for (host, ip) in next {
                block += &format!("{ip}\t{host}{nl}")
            }
            block += END[group];
            block += nl;
        } else if span.is_none() {
            continue;
        }
        // Prepend new blocks to preserve even files that have no final newline.
        edits.push((span.unwrap_or(0..0), block));
    }
    edits.sort_by_key(|(span, _)| std::cmp::Reverse((span.start, span.end)));
    for (span, text) in edits {
        out.splice(span, text.bytes());
    }
    Ok((parsed.entries, out))
}
fn edit(data: &[u8], change: Change) -> Result<(Entries, Vec<u8>)> {
    if data.starts_with(&[255, 254]) || data.starts_with(&[254, 255]) {
        ensure!(data.len() % 2 == 0, "hosts UTF-16 长度有误");
        let le = data[0] == 255;
        let words: Vec<_> = data[2..]
            .chunks_exact(2)
            .map(|b| {
                if le {
                    u16::from_le_bytes([b[0], b[1]])
                } else {
                    u16::from_be_bytes([b[0], b[1]])
                }
            })
            .collect();
        let (parsed, bytes) = edit_ascii(String::from_utf16(&words)?.as_bytes(), change)?;
        let mut out = data[..2].to_vec();
        for w in std::str::from_utf8(&bytes)?.encode_utf16() {
            out.extend(if le { w.to_le_bytes() } else { w.to_be_bytes() })
        }
        Ok((parsed, out))
    } else if let Some(content) = data.strip_prefix(b"\xef\xbb\xbf") {
        let (parsed, mut out) = edit_ascii(content, change)?;
        out.splice(0..0, [239, 187, 191]);
        Ok((parsed, out))
    } else {
        edit_ascii(data, change)
    }
}

fn system_path() -> Result<PathBuf> {
    let mut dir = [0u16; 32768];
    // SAFETY: the API gets the size of the writable UTF-16 buffer in characters.
    let n = unsafe { GetSystemDirectoryW(dir.as_mut_ptr(), dir.len() as u32) } as usize;
    ensure!(n > 0 && n < dir.len(), "无法定位系统目录");
    let path = PathBuf::from(OsString::from_wide(&dir[..n])).join("drivers/etc/hosts");
    plain(&path)?;
    Ok(path)
}
fn read_hosts(path: &Path) -> Result<Vec<u8>> {
    plain(path)?;
    ensure!(path.metadata()?.len() <= 16 << 20, "hosts 文件过大");
    Ok(fs::read(path)?)
}
pub(super) fn current() -> Result<Entries> {
    Ok(edit(&read_hosts(&system_path()?)?, None)?.0)
}
fn wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain([0]).collect()
}
fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn replace(path: &Path, change: Change, expected: &str) -> Result<bool> {
    let bytes = read_hosts(path)?;
    ensure!(
        digest(&bytes) == expected,
        "hosts 已被其他程序修改，请重新操作"
    );
    let (_, next) = edit(&bytes, change)?;
    if bytes == next {
        return Ok(false);
    }
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().context("系统路径无效")?)?;
    tmp.write_all(&next)?;
    tmp.as_file().sync_all()?;
    let tmp = tmp.into_temp_path();
    let dst = wide(path.as_os_str());
    let src = wide(tmp.as_os_str());
    ensure!(read_hosts(path)? == bytes, "hosts 在保存前已更改");
    // SAFETY: both paths are NUL-terminated, remain alive, and refer to siblings.
    // ReplaceFile preserves the original file's ACL. No redirect or arbitrary output.
    if unsafe {
        ReplaceFileW(
            dst.as_ptr(),
            src.as_ptr(),
            std::ptr::null(),
            0,
            std::ptr::null(),
            std::ptr::null(),
        )
    } == 0
    {
        return Err(std::io::Error::last_os_error().into());
    }
    ensure!(read_hosts(path)? == next, "hosts 写入后核对失败");
    Ok(true)
}

fn params(change: Change, expected: &str) -> String {
    let op = match change {
        None => "remove".to_owned(),
        Some(ips) => ips
            .map(|v| v.map_or_else(|| "-".into(), |a| a.to_string()))
            .join(" "),
    };
    format!("--cdn-hosts {expected} {op}")
}
fn parse_args(args: &[String]) -> Result<(Change, &str)> {
    let (sha, rest) = args.split_first().context("缺少校验值")?;
    ensure!(
        sha.len() == 64 && sha.bytes().all(|b| b.is_ascii_hexdigit()),
        "无效的校验值"
    );
    let addr = |s: &str| -> Result<Option<Ipv4Addr>> {
        if s == "-" {
            Ok(None)
        } else {
            Ok(Some(s.parse()?))
        }
    };
    let change = match rest {
        [s] if s == "remove" => None,
        [cf, www, notice] => Some([addr(cf)?, addr(www)?, addr(notice)?]),
        _ => bail!("无效的操作"),
    };
    validate(change)?;
    Ok((change, sha))
}
pub(crate) fn helper(args: &[String]) -> Result<()> {
    let (change, sha) = parse_args(args)?;
    replace(&system_path()?, change, sha)?;
    Ok(())
}

fn elevate(change: Change, expected: &str) -> Result<()> {
    let exe = wide(std::env::current_exe()?.as_os_str());
    let verb = wide(OsStr::new("runas"));
    let args = wide(OsStr::new(&params(change, expected)));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: verb.as_ptr(),
        lpFile: exe.as_ptr(),
        lpParameters: args.as_ptr(),
        ..Default::default()
    };
    // SAFETY: the shell sees only this executable and fixed, typed arguments.
    // We own the returned process handle and close it even when waiting fails.
    unsafe {
        if ShellExecuteExW(&mut info) == 0 {
            return Err(std::io::Error::last_os_error()).context("未获得 hosts 写入权限");
        }
        let p = info.hProcess;
        ensure!(!p.is_null(), "未启动 hosts 写入助手");
        let mut status = 1;
        let ok = WaitForSingleObject(p, INFINITE) == WAIT_OBJECT_0
            && GetExitCodeProcess(p, &mut status) != 0;
        CloseHandle(p);
        ensure!(ok && status == 0, "未能写入 hosts，请检查文件占用或权限");
    }
    Ok(())
}
pub(super) fn change(change: Change) -> Result<bool> {
    let path = system_path()?;
    let data = read_hosts(&path)?;
    let (_, expected) = edit(&data, change)?;
    if expected == data {
        return Ok(false);
    }
    let sha = digest(&data);
    match replace(&path, change, &sha) {
        Err(e)
            if e.downcast_ref::<std::io::Error>()
                .is_some_and(|err| err.kind() == std::io::ErrorKind::PermissionDenied) =>
        {
            elevate(change, &sha)?;
            ensure!(read_hosts(&path)? == expected, "管理员写入后核对失败");
            Ok(true)
        }
        r => r,
    }
}
