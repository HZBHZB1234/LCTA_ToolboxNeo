//! Read-only Unity support for resource validation and combat text styles.
use anyhow::{anyhow, ensure, Context, Result};
use std::{fs, path::Path};
use unity_asset_binary::{AssetBundle, SerializedFile};
use unityfs::{Bundle, Reader, UnityVersion};

/// The PC client strips the player revision on UnityFS v8. Interpret this
/// specific layout as Unity 6, like the game's player; preserve flags, block
/// offsets, and all bytes after the aligned header. Only touches a memory copy.
pub fn parse_bundle(mut data: Vec<u8>) -> Result<AssetBundle> {
    const STRIPPED: &[u8] = b"UnityFS\0\0\0\0\x085.x.x\x000.0.0\0";
    if data.starts_with(STRIPPED) && data.len() > 48 && data[44..48] == [0; 4] {
        data.copy_within(23..44, 26);
        data[18..26].copy_from_slice(b"6000.3.0");
    }
    Ok(AssetBundle::from_bytes(data)?)
}
fn serialized(mut bytes: Vec<u8>) -> Result<SerializedFile> {
    // Stripped release CABs use "0.0.0". The type registry needs the real
    // Unity 6 string table. Add four metadata bytes to preserve 4-byte
    // object-table alignment. Keep all payload bytes and relative offsets.
    let stripped =
        bytes.get(48..54) == Some(b"0.0.0\0") && bytes.get(8..12) == Some(&22u32.to_be_bytes());
    if stripped {
        let header = unity_asset_binary::SerializedFileHeader::parse(&bytes)?;
        ensure!(
            header.metadata.start == 48 && header.data_offset >= header.metadata.end,
            "异常元数据偏移"
        );
        bytes.splice(header.data_offset..header.data_offset, [0; 12]);
        bytes.splice(48..54, *b"6000.3.12\0");
        sizes(
            &mut bytes,
            header.metadata.len() + 4,
            header.data_offset + 16,
        )?;
    }
    let tpk = unity_asset_binary::typetree::TpkTypeTreeRegistry::builtin()?;
    Ok(SerializedFile::parse(bytes.into(), Some(tpk))?)
}
fn sizes(data: &mut [u8], metadata: usize, offset: usize) -> Result<()> {
    let len = data.len() as u64;
    data[20..24].copy_from_slice(&u32::try_from(metadata)?.to_be_bytes());
    data[24..32].copy_from_slice(&len.to_be_bytes());
    data[32..40].copy_from_slice(&(offset as u64).to_be_bytes());
    Ok(())
}

fn collect(bytes: Vec<u8>, out: &mut Vec<(String, Vec<u8>)>) -> Result<()> {
    let sf = serialized(bytes)?;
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

#[test]
#[ignore = "requires trusted local Unity files"]
fn matches_reference_reader() -> Result<()> {
    for var in ["NEO_UNITY_ASSETS", "NEO_UNITY_BUNDLE"] {
        let path = std::env::var_os(var).with_context(|| format!("缺少测试资源 {var}"))?;
        let path = Path::new(&path);
        let mut expected = reference::read(path)?;
        let mut actual = read(path)?;
        expected.sort();
        actual.sort();
        ensure!(!actual.is_empty(), "{var} 没有可读的 TextAsset");
        ensure!(expected == actual, "{var} 的 TextAsset 与参考解析器不一致");
    }
    Ok(())
}
