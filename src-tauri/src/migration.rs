//! Move only the game's Unity cache. The managed junction is the sole allowed link.
use super::*;
use sha2::{Digest, Sha256};
use std::io::Read;
const GAME: &str = "ProjectMoon_LimbusCompany";
pub fn origin() -> Result<PathBuf> {
    let unity = PathBuf::from(std::env::var_os("USERPROFILE").context("用户目录不存在")?)
        .join("AppData/LocalLow/Unity");
    Ok(if unity.exists() {
        unity.canonicalize()?
    } else {
        unity
    }
    .join(GAME))
}
fn receipt(root: &Path) -> PathBuf {
    root.join("database/cache-location.json")
}
pub fn cache(root: &Path) -> Result<PathBuf> {
    let from = origin()?;
    resolve(root, &from)
}
fn resolve(root: &Path, from: &Path) -> Result<PathBuf> {
    if junction::exists(from).unwrap_or(false) {
        let d = read(&receipt(root)).context("已有外部迁移链接，保留现状")?;
        let target = from.canonicalize()?;
        ensure!(
            json!(target) == d["target"] && json!(from) == d["source"],
            "缓存链接已被更改"
        );
        plain(&target)?;
        Ok(target)
    } else {
        plain(from)?;
        Ok(from.to_owned())
    }
}
fn digest(path: &Path, j: &Job) -> Result<Vec<u8>> {
    let mut f = fs::File::open(path)?;
    let mut d = Sha256::new();
    let mut buf = vec![0; 1024 * 1024];
    loop {
        j.check()?;
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        d.update(&buf[..n])
    }
    Ok(d.finalize().to_vec())
}
fn inventory(
    path: &Path,
    j: &Job,
) -> Result<std::collections::BTreeMap<PathBuf, (u64, std::time::SystemTime)>> {
    let mut out = std::collections::BTreeMap::new();
    for e in walkdir::WalkDir::new(path) {
        j.check()?;
        let e = e?;
        plain(e.path())?;
        if e.file_type().is_file() {
            let m = e.metadata()?;
            out.insert(
                e.path().strip_prefix(path)?.to_owned(),
                (m.len(), m.modified()?),
            );
        }
    }
    ensure!(!out.is_empty(), "没有找到游戏资源缓存");
    Ok(out)
}
fn copy_verified(src: &Path, dst: &Path, j: &Job) -> Result<()> {
    let rows = inventory(src, j)?;
    let total = rows.values().map(|m| m.0).sum::<u64>();
    let mut done = 0;
    for (rel, (size, _)) in &rows {
        j.check()?;
        let from = src.join(rel);
        let to = dst.join(rel);
        plain(&to)?;
        fs::create_dir_all(to.parent().unwrap())?;
        fs::copy(&from, &to)?;
        ensure!(digest(&from, j)? == digest(&to, j)?, "缓存校验失败");
        done += size;
        j.set(
            &format!(
                "校验游戏缓存 {:.1} / {:.1} GiB",
                done as f64 / 1073741824.,
                total as f64 / 1073741824.
            ),
            (done * 100 / total.max(1)) as u32,
        );
    }
    ensure!(
        inventory(src, j)? == rows,
        "复制期间游戏缓存发生变化，请退出游戏后再试"
    );
    j.check()
}
fn relocate(root: &Path, from: &Path, parent: Option<&Path>, j: &Job) -> Result<()> {
    let source = resolve(root, from)?;
    if let Some(parent) = parent {
        ensure!(source == from, "已迁移，请先还原");
        let parent = parent.canonicalize()?;
        plain(&parent)?;
        ensure!(
            !parent.starts_with(from.canonicalize()?) && !parent.starts_with(root.canonicalize()?),
            "不能迁入缓存或应用数据目录"
        );
        let dst = parent.join(GAME);
        ensure!(!dst.try_exists()?, "目标已有同名目录，请选择其他位置");
        let stage = tempfile::tempdir_in(&parent)?;
        copy_verified(from, stage.path(), j)?;
        fs::rename(stage.path(), &dst)?;
        let old = from.with_file_name(format!("neo-original-{}", stamp()));
        let result = (|| -> Result<()> {
            save(
                &receipt(root),
                &json!({"source":from,"target":dst.canonicalize()?}),
            )?;
            fs::rename(from, &old)?;
            if let Err(e) = junction::create(&dst, from) {
                fs::rename(&old, from)?;
                return Err(e.into());
            }
            Ok(())
        })();
        if let Err(e) = result {
            if !old.exists() {
                let _ = fs::remove_dir_all(&dst);
            }
            return Err(e);
        }
        fs::remove_dir_all(&old).context("迁移成功，旧目录清理未完成")?;
    } else {
        ensure!(source != from, "没有 Neo 管理的迁移记录");
        let stage = tempfile::tempdir_in(from.parent().unwrap())?;
        copy_verified(&source, stage.path(), j)?;
        ensure!(resolve(root, from)? == source, "缓存位置已变化");
        junction::delete(from)?;
        if let Err(e) = fs::rename(stage.path(), from) {
            junction::create(&source, from)?;
            return Err(e.into());
        }
        fs::remove_file(receipt(root))?;
        fs::remove_dir_all(source).context("已还原，原目标目录清理未完成")?;
    }
    Ok(())
}
pub fn run(root: &Path, undo: bool, j: &Job) -> Result<Value> {
    packages::available()?;
    let target = if undo {
        None
    } else {
        Some(
            rfd::FileDialog::new()
                .set_title("选择游戏资源目标盘的父目录")
                .pick_folder()
                .context("已取消选择")?,
        )
    };
    relocate(root, &origin()?, target.as_deref(), j)?;
    Ok(json!({"message":if undo{"缓存已还原"}else{"已迁移并验证游戏缓存"}}))
}
#[test]
fn move_and_return() -> Result<()> {
    let t = tempfile::tempdir()?;
    let root = t.path().join("app");
    fs::create_dir(&root)?;
    let src = t.path().join(GAME);
    let dest = t.path().join("disk");
    fs::create_dir(&dest)?;
    write(&src.join("a/__data"), b"UnityFS")?;
    let job = Job::default();
    relocate(&root, &src, Some(&dest), &job)?;
    assert_eq!(resolve(&root, &src)?, dest.join(GAME).canonicalize()?);
    write(&src.join("b/__data"), b"updated")?;
    relocate(&root, &src, None, &job)?;
    assert_eq!(fs::read(src.join("b/__data"))?, b"updated");
    assert!(!dest.join(GAME).exists());
    Ok(())
}
