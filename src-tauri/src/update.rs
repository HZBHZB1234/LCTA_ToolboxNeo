//! Signed release feed. Signature covers the exact UTF-8 payload, including URL, hash,
//! file length and target. The updater has no user-selectable executable path.
use super::*;
use base64::{
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
    Engine,
};
use ring::signature::{UnparsedPublicKey, ED25519};
use semver::Version;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::time::Duration;

const KEY: &str = include_str!("../update.pub");
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    product: String,
    version: String,
    target: String,
    url: String,
    length: u64,
    sha256: String,
}
fn verify(envelope: &[u8], key: &str) -> Result<Manifest> {
    ensure!(envelope.len() < 65536, "清单过大");
    let json: Value = serde_json::from_slice(envelope)?;
    let payload = STANDARD.decode(json["payload"].as_str().context("缺少更新数据")?)?;
    let signature = STANDARD.decode(json["signature"].as_str().context("缺少数字签名")?)?;
    UnparsedPublicKey::new(&ED25519, URL_SAFE_NO_PAD.decode(key.trim())?)
        .verify(&payload, &signature)
        .map_err(|_| anyhow!("更新签名无效"))?;
    let m: Manifest = serde_json::from_slice(&payload)?;
    ensure!(
        m.product == "LCTA_ToolboxNeo" && m.target == "windows-x86_64",
        "程序或平台不匹配"
    );
    ensure!(
        m.length > 0
            && m.length <= 256 * 1024 * 1024
            && m.sha256.len() == 64
            && m.sha256.bytes().all(|c| c.is_ascii_hexdigit()),
        "清单字段无效"
    );
    ensure!(
        reqwest::Url::parse(&m.url)?.scheme() == "https",
        "禁止非 HTTPS 下载"
    );
    Version::parse(&m.version)?;
    Ok(m)
}
fn newer(m: &Manifest) -> Result<bool> {
    Ok(Version::parse(&m.version)?
        .cmp_precedence(&Version::parse(env!("CARGO_PKG_VERSION"))?)
        .is_gt())
}
fn hash(path: &Path) -> Result<String> {
    let mut file = fs::File::open(path)?;
    let mut h = Sha256::new();
    std::io::copy(&mut file, &mut h)?;
    Ok(format!("{:x}", h.finalize()))
}
fn validate_binary(file: &Path, m: &Manifest) -> Result<()> {
    plain(file)?;
    ensure!(
        file.metadata()?.len() == m.length && hash(file)? == m.sha256,
        "更新文件大小或摘要不符"
    );
    Ok(())
}
pub fn pending(root: &Path) -> Option<String> {
    let dir = root.join("updates");
    let m = verify(&fs::read(dir.join("pending.json")).ok()?, KEY).ok()?;
    if newer(&m).ok()? && dir.join("next.exe").is_file() {
        Some(m.version)
    } else {
        None
    }
}
pub fn fetch(root: &Path, c: &Config, j: &Job, offline: bool) -> Result<Value> {
    let dir = root.join("updates");
    plain(&dir)?;
    let http = reqwest::blocking::Client::builder()
        .user_agent("NeoRelease")
        .timeout(Duration::from_secs(120))
        .https_only(true)
        .build()?;
    let mut source = None;
    let mut envelope = vec![];
    if offline {
        let file = rfd::FileDialog::new()
            .add_filter("latest.json", &["json"])
            .pick_file()
            .context("已取消选择")?;
        ensure!(file.metadata()?.len() < 65536, "清单过大");
        envelope = fs::read(&file)?;
        source = Some(file.with_file_name("LCTA_ToolboxNeo.exe"));
    } else {
        let url =
            reqwest::Url::parse(&c.update_feed).context("请在设置中填写 HTTPS 更新清单地址")?;
        ensure!(
            url.scheme() == "https" && url.username().is_empty() && url.password().is_none(),
            "仅允许 HTTPS 更新源"
        );
        http.get(url)
            .send()?
            .error_for_status()?
            .take(65536)
            .read_to_end(&mut envelope)?;
    }
    let manifest = verify(&envelope, KEY)?;
    if !newer(&manifest)? {
        return Ok(json!({"message":"当前已是最新版本"}));
    }
    j.set("已验证签名，正在获取更新", 15);
    let work = tempfile::tempdir_in(&dir)?;
    let stage = work.path().join("next.exe");
    if let Some(path) = source {
        validate_binary(&path, &manifest)?;
        fs::copy(&path, &stage)?;
    } else {
        transfer::get(root, &http, &manifest.url, &stage, j, true)?;
    }
    validate_binary(&stage, &manifest)?;
    j.check()?;
    fs::rename(&stage, dir.join("next.exe"))?;
    write(&dir.join("pending.json"), &envelope)?;
    Ok(json!({"message":format!("版本 {} 已通过校验，可重启安装",manifest.version)}))
}
fn verified(dir: &Path) -> Result<Manifest> {
    let m = verify(&fs::read(dir.join("pending.json"))?, KEY)?;
    ensure!(newer(&m)?, "更新版本必须高于当前版本");
    validate_binary(&dir.join("next.exe"), &m)?;
    Ok(m)
}
pub fn schedule(root: &Path) -> Result<Value> {
    let _guard = lock_game(root)?;
    let dir = root.join("updates");
    verified(&dir)?;
    let exe = std::env::current_exe()?;
    plain(&exe)?;
    ensure!(
        exe.file_name()
            .is_some_and(|s| s.eq_ignore_ascii_case("LCTA_ToolboxNeo.exe")),
        "安装前请恢复 EXE 的原始文件名"
    );
    let helper = dir.join("installer.exe");
    plain(&helper)?;
    fs::copy(&exe, &helper)?;
    ensure!(hash(&exe)? == hash(&helper)?, "安装器校验失败");
    let plan = json!({"dest":exe,"at":stamp() as u64});
    write(
        &dir.join("install.bin"),
        &crypt(&serde_json::to_vec(&plan)?, true)?,
    )?;
    Command::new(helper)
        .current_dir(&dir)
        .arg("--apply-signed-release")
        .spawn()?;
    Ok(json!({"message":"正在重启安装"}))
}
fn atomic_replace(from: &Path, to: &Path, expected: &str) -> Result<()> {
    let mut tmp = tempfile::Builder::new()
        .prefix(".neo-stage-")
        .tempfile_in(to.parent().context("缺少安装目录")?)?;
    std::io::copy(&mut fs::File::open(from)?, &mut tmp)?;
    tmp.flush()?;
    tmp.as_file().sync_all()?;
    ensure!(hash(tmp.path())? == expected, "暂存校验失败");
    tmp.persist(to)?;
    Ok(())
}
fn replace_checked(
    from: &Path,
    to: &Path,
    backup: &Path,
    manifest: &Manifest,
    probe: impl FnOnce() -> Result<()>,
) -> Result<()> {
    validate_binary(from, manifest)?;
    let old = hash(to)?;
    fs::copy(to, backup)?;
    ensure!(hash(backup)? == old, "原版本备份失败");
    atomic_replace(from, to, &manifest.sha256)?;
    if let Err(e) = probe() {
        atomic_replace(backup, to, &old)
            .context("自动还原失败，旧版本保留于 updates/previous.exe")?;
        bail!("更新启动失败，已还原原版本。{e}")
    }
    Ok(())
}
pub fn apply(root: &Path) -> Result<()> {
    let dir = root.join("updates");
    plain(&dir)?;
    let helper = std::env::current_exe()?;
    ensure!(
        helper.canonicalize()? == dir.join("installer.exe").canonicalize()?,
        "无效的安装器启动位置"
    );
    let plan: Value = serde_json::from_slice(&crypt(&fs::read(dir.join("install.bin"))?, false)?)?;
    ensure!(
        (stamp() as u64).abs_diff(plan["at"].as_u64().context("无效安装请求")?) < 120000,
        "安装请求过期"
    );
    let to = PathBuf::from(plan["dest"].as_str().context("缺少安装位置")?);
    plain(&to)?;
    ensure!(
        to.file_name()
            .is_some_and(|s| s.eq_ignore_ascii_case("LCTA_ToolboxNeo.exe"))
            && hash(&helper)? == hash(&to)?,
        "原程序不匹配"
    );
    let m = verified(&dir)?;
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(root.join("database/gui.lock"))?;
    let mut acquired = false;
    for _ in 0..150 {
        if lock.try_lock().is_ok() {
            acquired = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(100))
    }
    ensure!(acquired, "主程序未退出");
    let _guard = lock_game(root)?;
    fs::remove_file(dir.join("install.bin"))?;
    let profile = tempfile::tempdir_in(&dir)?;
    // File locks are released during teardown before the executable image is always unmapped.
    std::thread::sleep(Duration::from_millis(500));
    // Exercise the actual embedded WebView and the new IPC handler before committing.
    let r = replace_checked(
        &dir.join("next.exe"),
        &to,
        &dir.join("previous.exe"),
        &m,
        || {
            let mut child = Command::new(&to)
                .env("APPDATA", profile.path())
                .arg("--ui-smoke")
                .spawn()?;
            for _ in 0..300 {
                if let Some(status) = child.try_wait()? {
                    ensure!(
                        status.success()
                            && profile
                                .path()
                                .join("LCTA_ToolboxNeo/logs/ui-ready.json")
                                .is_file(),
                        "界面检查失败"
                    );
                    return Ok(());
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            child.kill()?;
            child.wait()?;
            bail!("新版本启动超时")
        },
    );
    drop(lock);
    drop(_guard);
    if r.is_ok() {
        fs::remove_file(dir.join("pending.json"))?;
    }
    Command::new(&to).spawn()?;
    r
}
#[cfg(test)]
mod tests {
    use super::*;
    use ring::{
        rand::SystemRandom,
        signature::{Ed25519KeyPair, KeyPair},
    };
    #[test]
    fn signature_and_fallback() -> Result<()> {
        let pair = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
        let signer = Ed25519KeyPair::from_pkcs8(pair.as_ref()).unwrap();
        let public = URL_SAFE_NO_PAD.encode(signer.public_key().as_ref());
        let root = tempfile::tempdir()?;
        let a = root.path().join("old");
        let b = root.path().join("new");
        let backup = root.path().join("previous");
        fs::write(&a, b"old")?;
        fs::write(&b, b"new")?;
        let payload = serde_json::to_vec(
            &json!({"product":"LCTA_ToolboxNeo","version":"9.9.9","target":"windows-x86_64","url":"https://example.org/release.exe","length":3,"sha256":hash(&b)?}),
        )?;
        let env = serde_json::to_vec(
            &json!({"payload":STANDARD.encode(&payload),"signature":STANDARD.encode(signer.sign(&payload).as_ref())}),
        )?;
        assert!(verify(&env, KEY).is_err());
        let m = verify(&env, &public)?;
        assert!(newer(&m)?);
        assert!(replace_checked(&b, &a, &backup, &m, || bail!("probe failed")).is_err());
        assert_eq!(fs::read(&a)?, b"old");
        replace_checked(&b, &a, &backup, &m, || Ok(()))?;
        assert_eq!(fs::read(&a)?, b"new");
        fs::write(&b, "bad")?;
        assert!(validate_binary(&b, &m).is_err());
        Ok(())
    }
    #[test]
    #[ignore = "requires local signed output"]
    fn release_signature() -> Result<()> {
        let p = PathBuf::from(std::env::var_os("NEO_SIGNED").context("no fixture")?);
        let m = verify(&fs::read(p.join("latest.json"))?, KEY)?;
        validate_binary(&p.join("LCTA_ToolboxNeo.exe"), &m)
    }
}
