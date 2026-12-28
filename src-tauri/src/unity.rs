//! Keep the independent UnityFS container reader, but share the writer's
//! version-aware serialized-object table. Do not link a second type database.
use crate::repack::serialized;
use anyhow::{anyhow, ensure, Context, Result};
use std::{fs, path::Path};
use unityfs::{Bundle, Reader, UnityVersion};

fn collect(bytes: Vec<u8>, out: &mut Vec<(String, Vec<u8>)>) -> Result<()> {
    let (sf, _) = serialized(bytes)?;
    for obj in sf.handles().filter(|h| h.info().class_id.0 == 49) {
        let value = obj.read().context("TextAsset 解码失败")?.class;
        let name = value
            .get("m_Name")
            .and_then(|v| v.as_str())
            .context("TextAsset 缺少名称")?;
        let content = value
            .get("m_Script")
            .and_then(|v| v.as_bytes())
            .context("TextAsset 缺少内容")?;
        out.push((name.to_owned(), content.to_vec()));
    }
    Ok(())
}
pub fn read(path: &Path) -> Result<Vec<(String, Vec<u8>)>> {
    ensure!(
        fs::metadata(path)?.len() < 512 * 1024 * 1024,
        "资源超过 512 MiB"
    );
    let bytes = fs::read(path)?;
    let mut out = Vec::new();
    if bytes.starts_with(b"UnityFS\0") {
        let b = Bundle::read(&mut Reader::new(bytes, UnityVersion::default()))
            .map_err(|e| anyhow!("{e}"))?;
        for e in b.files {
            if e.name.ends_with(".resS") || e.name.ends_with(".resource") || e.data.len() < 32 {
                continue;
            }
            collect(e.data, &mut out)?;
        }
    } else {
        ensure!(
            path.extension().is_some_and(|e| e == "assets") && bytes.len() > 48,
            "请选取 UnityFS 或 .assets"
        );
        collect(bytes, &mut out)?;
    }
    Ok(out)
}

#[cfg(test)]
#[path = "../examples/common/reference.rs"]
mod reference;

#[cfg(test)]
pub fn verify_reference(path: &Path) -> Result<()> {
    let mut expected = reference::read(path)?;
    let mut actual = read(path)?;
    expected.sort();
    actual.sort();
    ensure!(expected == actual, "TextAsset 与完整参考解析器不一致");
    Ok(())
}
