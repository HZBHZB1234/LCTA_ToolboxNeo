//! Repack a selected set of TextAssets. The source is always immutable.
//! The extraction manifest belongs to Neo, not to a remote mod.
use super::*;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use unity_asset_binary::{
    AssetBundle, BundleEdits, BundleWriter, PackerOptions, SerializedFile,
    SerializedFileEditSession, SerializedFileWriter, UnityPyPacker,
};
fn digest(b: &[u8]) -> String {
    format!("{:x}", Sha256::digest(b))
}
#[derive(Serialize, Deserialize)]
struct Record {
    name: String,
    file: String,
    sha256: String,
}
#[derive(Serialize, Deserialize)]
struct Manifest {
    source: PathBuf,
    sha256: String,
    entries: Vec<Record>,
}
pub fn extract(root: &Path, source: &Path, j: &Job) -> Result<PathBuf> {
    let resolved = source.canonicalize()?;
    let source = resolved.as_path();
    plain(source)?;
    j.set("读取 TextAsset", 5);
    let values = unity::read(source)?;
    ensure!(!values.is_empty(), "没有找到可读 TextAsset");
    let dir = root.join("cache/extracted").join(stamp().to_string());
    plain(&dir)?;
    let mut manifest = Manifest {
        source: source.to_owned(),
        sha256: digest(&fs::read(source)?),
        entries: vec![],
    };
    for (i, (n, b)) in values.into_iter().enumerate() {
        j.check()?;
        let safe = n
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .take(62)
            .collect::<String>();
        let file = format!(
            "{i:05}-{safe}.{}",
            if serde_json::from_slice::<Value>(&b).is_ok() {
                "json"
            } else {
                "txt"
            }
        );
        write(&dir.join(&file), &b)?;
        manifest.entries.push(Record {
            name: n,
            file,
            sha256: digest(&b),
        });
    }
    save(&dir.join("neo-assets.json"), &manifest)?;
    Ok(dir)
}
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
pub(super) fn serialized(mut bytes: Vec<u8>) -> Result<(SerializedFile, bool)> {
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
    Ok((SerializedFile::parse(bytes.into(), Some(tpk))?, stripped))
}
fn sizes(data: &mut [u8], metadata: usize, offset: usize) -> Result<()> {
    let len = data.len() as u64;
    data[20..24].copy_from_slice(&u32::try_from(metadata)?.to_be_bytes());
    data[24..32].copy_from_slice(&len.to_be_bytes());
    data[32..40].copy_from_slice(&(offset as u64).to_be_bytes());
    Ok(())
}
fn restore_revision(bytes: &mut Vec<u8>) -> Result<()> {
    let h = unity_asset_binary::SerializedFileHeader::parse(bytes)?;
    ensure!(bytes.get(48..58) == Some(b"6000.3.12\0"), "版本信息已变化");
    let len = h.metadata.len() - 4;
    let offset = (48 + len).next_multiple_of(16);
    let mut rebuilt = Vec::with_capacity(bytes.len());
    rebuilt.extend_from_slice(&bytes[..48]);
    rebuilt.extend_from_slice(b"0.0.0\0");
    rebuilt.extend_from_slice(&bytes[58..h.metadata.end]);
    rebuilt.resize(offset, 0);
    rebuilt.extend_from_slice(&bytes[h.data_offset..]);
    sizes(&mut rebuilt, len, offset)?;
    *bytes = rebuilt;
    Ok(())
}
fn edit(
    input: (SerializedFile, bool),
    updates: &BTreeMap<String, String>,
    applied: &mut Vec<String>,
) -> Result<Option<Vec<u8>>> {
    let sf = &input.0;
    let mut session = SerializedFileEditSession::new(sf);
    for h in sf.handles().filter(|h| h.info().class_id.0 == 49) {
        let Some(n) = h.peek_name()? else { continue };
        let Some(text) = updates.get(&n) else {
            continue;
        };
        ensure!(
            !applied.contains(&n),
            "重复的 TextAsset 名称 {n}，不能安全写回"
        );
        session.edit_object(h.info().path_id, |o| {
            o.set("m_Script", text.clone());
            Ok(())
        })?;
        applied.push(n);
    }
    if session.edits().is_empty() {
        return Ok(None);
    }
    let mut bytes = SerializedFileWriter::save(sf, session.edits())?;
    if input.1 {
        restore_revision(&mut bytes)?
    }
    let (check, _) = serialized(bytes.clone())?;
    ensure!(
        sf.objects().len() == check.objects().len(),
        "序列化记录数变化"
    );
    for h in sf.handles() {
        let id = h.info().path_id;
        let other = check.object(id).context("写回后存在丢失的对象")?;
        ensure!(
            other.raw_data() == session.edits().get(id).unwrap_or(h.raw_data()),
            "写回后二进制数据不匹配"
        );
    }
    Ok(Some(bytes))
}
pub fn build(root: &Path, dir: &Path, j: &Job) -> Result<Value> {
    let parent = root.join("cache/extracted");
    ensure!(
        dir.canonicalize()?.parent() == Some(parent.canonicalize()?.as_path()),
        "请在 Neo 提取目录选择带清单的文件夹"
    );
    plain(dir)?;
    let m: Manifest = serde_json::from_value(read(&dir.join("neo-assets.json"))?)?;
    plain(&m.source)?;
    ensure!(
        fs::metadata(&m.source)?.len() < 512 * 1024 * 1024,
        "资源超过 512 MiB"
    );
    let src = fs::read(&m.source)?;
    ensure!(digest(&src) == m.sha256, "原始文件已经变化，请再次提取");
    let mut updates = BTreeMap::new();
    for e in &m.entries {
        j.check()?;
        let path = dir.join(name(&e.file)?);
        plain(&path)?;
        ensure!(path.metadata()?.len() < 64 * 1024 * 1024, "单份译文过大");
        let b = fs::read(&path)?;
        if digest(&b) == e.sha256 {
            continue;
        }
        if e.file.ends_with(".json") {
            let _: Value = serde_json::from_slice(&b).context("修改后的 JSON 无效")?;
        }
        ensure!(
            updates
                .insert(e.name.clone(), String::from_utf8(b)?)
                .is_none(),
            "同名资源不能同时编辑"
        );
    }
    ensure!(!updates.is_empty(), "没有检测到已修改的文本");
    j.set("序列化并检查各个对象", 35);
    let mut applied = vec![];
    let bundle = src.starts_with(b"UnityFS\0");
    let bytes = if bundle {
        let stripped = src.get(18..24) == Some(b"0.0.0\0");
        let b = parse_bundle(src)?;
        let mut edits = BundleEdits::new();
        for (i, n) in b.nodes().iter().enumerate() {
            if !b.node_is_serialized_file(i) {
                continue;
            }
            if let Some(data) = edit(serialized(b.node_bytes(i)?)?, &updates, &mut applied)? {
                edits.replace_file_bytes(&n.name, data)
            }
        }
        j.check()?;
        let mut written = BundleWriter::save(
            &b,
            &edits,
            PackerOptions {
                packer: UnityPyPacker::Lz4,
            },
        )?;
        if stripped && written.get(18..27) == Some(b"6000.3.0\0") {
            written.copy_within(26..47, 23);
            written[18..23].copy_from_slice(b"0.0.0");
            written[44..48].fill(0);
        }
        written
    } else {
        edit(serialized(src)?, &updates, &mut applied)?.context("文件中没有对应 TextAsset")?
    };
    ensure!(updates.len() == applied.len(), "部分修改无法匹配原始对象");
    j.check()?;
    j.set("使用第二个解析库读回校验", 85);
    let temp = tempfile::tempdir_in(root.join("temp"))?;
    let path = temp.path().join(if bundle {
        "rebuilt.bundle"
    } else {
        "rebuilt.assets"
    });
    write(&path, &bytes)?;
    let mut expected = m
        .entries
        .iter()
        .map(|e| {
            (
                e.name.clone(),
                updates
                    .get(&e.name)
                    .map_or_else(|| e.sha256.clone(), |v| digest(v.as_bytes())),
            )
        })
        .collect::<Vec<_>>();
    #[cfg(test)]
    unity::verify_reference(&path)?;
    let mut actual = unity::read(&path)?
        .into_iter()
        .map(|(n, b)| (n, digest(&b)))
        .collect::<Vec<_>>();
    expected.sort();
    actual.sort();
    ensure!(actual == expected, "独立解析校验不通过，未输出");
    j.check()?;
    let out = root.join("repacked").join(stamp().to_string());
    plain(&out)?;
    fs::create_dir_all(&out)?;
    fs::rename(&path, out.join(path.file_name().unwrap()))?;
    Ok(
        json!({"message":format!("已重打包并验证 {} 项修改，原文件未改动",applied.len()),"directory":out}),
    )
}
#[test]
#[ignore = "requires trusted local Unity files"]
fn roundtrip() -> Result<()> {
    let root = tempfile::tempdir()?;
    fs::create_dir_all(root.path().join("temp"))?;
    for var in ["NEO_UNITY_ASSETS", "NEO_UNITY_BUNDLE"] {
        let src = PathBuf::from(std::env::var_os(var).context("缺少测试资源")?);
        let j = Job::default();
        unity::verify_reference(&src)?;
        let dir = extract(root.path(), &src, &j)?;
        let m: Manifest = serde_json::from_value(read(&dir.join("neo-assets.json"))?)?;
        assert!(build(root.path(), &dir, &j).is_err());
        let input = dir.join(
            &m.entries
                .iter()
                .find(|e| e.file.ends_with(".json"))
                .context("未发现 JSON")?
                .file,
        );
        let mut changed = fs::read(&input)?;
        changed.extend_from_slice(b"  \n  ");
        fs::write(&input, changed)?;
        let result = build(root.path(), &dir, &j)?;
        ensure!(digest(&fs::read(&src)?) == m.sha256, "输入数据发生变化");
        println!(
            "{var} verified {} objects: {}",
            m.entries.len(),
            result["message"]
        );
    }
    Ok(())
}
