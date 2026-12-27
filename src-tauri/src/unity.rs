use anyhow::{anyhow, ensure, Result};
use std::{fs, path::Path};
use unityfs::{assets::AssetManager, Bundle, Reader, SerializedFile, UnityValue, UnityVersion};

/// Only for trusted local game assets. Never use an archive entry name as an output path.
pub fn read(path: &Path) -> Result<Vec<(String, Vec<u8>)>> {
    ensure!(
        fs::metadata(path)?.len() < 512 * 1024 * 1024,
        "资源超过 512 MiB"
    );
    let bytes = fs::read(path)?;
    let mut manager = AssetManager::new();
    if bytes.starts_with(b"UnityFS\0") {
        let b = Bundle::read(&mut Reader::new(bytes, UnityVersion::default()))
            .map_err(|e| anyhow!("{e}"))?;
        for e in b.files {
            if e.name.ends_with(".resS") || e.name.ends_with(".resource") || e.data.len() < 32 {
                continue;
            }
            let sf = SerializedFile::read(&mut Reader::new(e.data, b.engine_version.clone()));
            manager.add_file(e.name, sf)
        }
    } else {
        ensure!(
            path.extension().is_some_and(|e| e == "assets") && bytes.len() > 48,
            "请选取 UnityFS 或 .assets"
        );
        manager.add_file(
            "data".into(),
            SerializedFile::read(&mut Reader::new(bytes, UnityVersion::default())),
        );
    }
    let mut out = vec![];
    for (file, sf) in &manager.files {
        for o in sf.objects.iter().filter(|o| o.class_id == 49) {
            let Ok(v) = manager.read_object_value(file, 0, o.path_id) else {
                continue;
            };
            let Some(UnityValue::String(name)) = v.get("m_Name") else {
                continue;
            };
            let content = match v.get("m_Script") {
                Some(UnityValue::String(s)) => s.as_bytes().to_vec(),
                Some(UnityValue::Bytes(b)) => b.clone(),
                _ => continue,
            };
            out.push((name.clone(), content));
        }
    }
    Ok(out)
}
