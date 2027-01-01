use super::*;
use tempfile::TempDir;

fn staged(dir: &Path, i: usize) -> PathBuf {
    dir.join(format!("new-{i}"))
}
fn backup(dir: &Path, i: usize) -> PathBuf {
    dir.join(format!("old-{i}"))
}

fn verify_write(entry: &Entry, mut reader: impl Read, out: &Path) -> Result<()> {
    let mut data = Vec::new();
    reader
        .by_ref()
        .take(entry.expected.size + 1)
        .read_to_end(&mut data)?;
    ensure!(
        Fingerprint::of(&data) == entry.expected,
        "官方原文与清单不符：{}",
        entry.relative
    );
    fs::write(out, data)?;
    Ok(())
}

/// The CDN serves language files in LocalizeTemp_<lang> archives. Read only
/// manifest-selected entries. Never use a ZIP member as an output path.
pub(super) fn stage(
    changes: &[Change<'_>],
    dir: &Path,
    tmp: &Path,
    j: &Job,
    fetch: impl Fn(&str, &Path) -> Result<()>,
) -> Result<u64> {
    let mut received = 0;
    let mut done = 0;
    for locale in LANGS {
        let prefix = format!("{locale}/");
        if !changes
            .iter()
            .any(|c| c.entry.relative.starts_with(&prefix))
        {
            continue;
        }
        j.check()?;
        j.set(
            &format!("下载官方 {locale} 原文包"),
            40 + done * 40 / changes.len() as u32,
        );
        let file = format!("localize_{locale}.zip");
        let archive = tmp.join(&file);
        fetch(&file, &archive).with_context(|| format!("下载 {file} 失败"))?;
        received += archive.metadata()?.len();
        let mut zip = zip::ZipArchive::new(fs::File::open(archive)?)?;
        for (i, c) in changes.iter().enumerate() {
            let Some(rel) = c.entry.relative.strip_prefix(&prefix) else {
                continue;
            };
            j.check()?;
            let key = format!("LocalizeTemp_{locale}/{rel}");
            let f = zip
                .by_name(&key)
                .with_context(|| format!("原文包缺少 {key}"))?;
            ensure!(
                !f.is_dir() && !f.is_symlink() && f.size() == c.entry.expected.size,
                "原文包条目无效：{key}"
            );
            verify_write(c.entry, f, &staged(dir, i))?;
            done += 1;
        }
    }
    for (i, c) in changes.iter().enumerate() {
        let rel = &c.entry.relative;
        if rel
            .split_once('/')
            .is_some_and(|(first, _)| LANGS.contains(&first))
        {
            continue;
        }
        j.check()?;
        j.set(
            &format!("下载公共原文 {rel}"),
            40 + done * 40 / changes.len() as u32,
        );
        let file = tmp.join(format!("shared-{i}"));
        fetch(rel, &file).with_context(|| format!("下载 {rel} 失败"))?;
        received += file.metadata()?.len();
        verify_write(c.entry, fs::File::open(file)?, &staged(dir, i))?;
        done += 1;
    }
    Ok(received)
}

// Install only after checking the whole batch. Keep backups on the destination
// volume for rollback and publish the root file list last.
pub(super) fn commit(
    dir: &Path,
    changes: &[Change<'_>],
    stage: TempDir,
    j: &Job,
    check: fn() -> Result<()>,
) -> Result<()> {
    let mut applied = 0;
    let result = (|| -> Result<()> {
        for (i, c) in changes.iter().enumerate() {
            j.check()?;
            if i % 64 == 0 || i + 1 == changes.len() {
                check()?
            }
            let dest = dir.join(&c.entry.relative);
            ensure!(
                observed(&dest)? == c.before,
                "原文已被其他程序修改：{}",
                c.entry.relative
            );
            fs::create_dir_all(dest.parent().context("原文路径无效")?)?;
            plain(&dest)?;
            if c.before.is_some() {
                let old = backup(stage.path(), i);
                fs::copy(&dest, &old)?;
                ensure!(observed(&old)? == c.before, "备份原文时文件发生变化");
            }
            fs::rename(staged(stage.path(), i), &dest)
                .with_context(|| format!("无法更新 {}，请检查权限或文件占用", dest.display()))?;
            applied += 1;
            j.set(
                &format!("写入原文 {applied} / {}", changes.len()),
                80 + (20 * applied / changes.len()) as u32,
            );
        }
        Ok(())
    })();
    if let Err(error) = result {
        let mut failed = Vec::new();
        for (i, c) in changes[..applied].iter().enumerate().rev() {
            let dest = dir.join(&c.entry.relative);
            let restored = (|| -> Result<()> {
                ensure!(
                    observed(&dest)?.as_ref() == Some(&c.entry.expected),
                    "文件已变化"
                );
                if c.before.is_some() {
                    fs::rename(backup(stage.path(), i), &dest)?
                } else {
                    fs::remove_file(&dest)?
                }
                Ok(())
            })();
            if restored.is_err() {
                failed.push(c.entry.relative.as_str())
            }
        }
        if !failed.is_empty() {
            let kept = stage.keep();
            bail!(
                "{error:#}，未完整回退 {}，原件保留在 {}",
                failed.join("、"),
                kept.display()
            )
        }
        return Err(error);
    }
    Ok(())
}
