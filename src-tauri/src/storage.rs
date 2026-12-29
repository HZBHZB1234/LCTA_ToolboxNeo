use super::*;
pub use neo_engine::storage::*;
use std::ptr::{null, null_mut};
use windows_sys::Win32::{Foundation::LocalFree, Security::Cryptography::*};

pub fn crypt(data: &[u8], encrypt: bool) -> Result<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: data.len().try_into()?,
        pbData: data.as_ptr() as *mut _,
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    // Both DPAPI functions allocate the result with LocalAlloc. No plaintext ever enters settings.
    unsafe {
        let ok = if encrypt {
            CryptProtectData(&input, null(), null(), null(), null(), 1, &mut output)
        } else {
            CryptUnprotectData(&input, null_mut(), null(), null(), null(), 1, &mut output)
        };
        ensure!(
            ok != 0 && !output.pbData.is_null(),
            "无法使用当前 Windows 用户凭据"
        );
        let result = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(output.pbData.cast());
        Ok(result)
    }
}
pub fn find_game() -> String {
    let steam = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
        .open_subkey("Software\\Valve\\Steam")
        .ok()
        .and_then(|x| x.get_value::<String, _>("SteamPath").ok())
        .unwrap_or_default();
    let mut paths = vec![
        PathBuf::from(&steam),
        PathBuf::from(r"C:\Program Files (x86)\Steam"),
    ];
    if let Ok(s) = fs::read_to_string(Path::new(&steam).join("steamapps/libraryfolders.vdf")) {
        for l in s.lines().filter(|l| l.contains("\"path\"")) {
            if let Some(p) = l.split('"').nth(3) {
                paths.push(p.replace("\\\\", "\\").into())
            }
        }
    }
    paths
        .into_iter()
        .map(|p| p.join("steamapps/common/Limbus Company"))
        .find(|p| p.join("LimbusCompany.exe").is_file())
        .map(|p| p.to_string_lossy().replace('/', "\\"))
        .unwrap_or_default()
}
// A small allow-list keeps user-provided strings out of initialization scripts.
pub fn window_theme(root: &Path) -> (tauri::webview::Color, &'static str) {
    use tauri::webview::Color;
    let preference = read(&root.join("config.json")).unwrap_or(Value::Null);
    match preference["theme"].as_str() {
        Some("dark") => (Color(20, 23, 32, 255), "window.__NEO_THEME__ = 'dark';"),
        Some("system") => (
            Color(237, 239, 242, 255),
            "window.__NEO_THEME__ = 'system';",
        ),
        _ => (Color(237, 239, 242, 255), "window.__NEO_THEME__ = 'light';"),
    }
}
pub fn user_root() -> Result<PathBuf> {
    let root = PathBuf::from(std::env::var_os("APPDATA").context("未找到 APPDATA")?)
        .join("LCTA_ToolboxNeo");
    ensure!(root.is_absolute(), "APPDATA 路径无效");
    for d in [
        "cache/webview",
        "packages",
        "fonts",
        "database",
        "temp",
        "backups",
        "translations",
        "logs",
        "updates",
        "dictionaries",
    ] {
        fs::create_dir_all(root.join(d))?
    }
    Ok(root)
}
pub fn config(root: &Path) -> Result<Config> {
    providers::effective(root, saved_config(root)?)
}
pub fn saved_config(root: &Path) -> Result<Config> {
    let p = root.join("config.json");
    let mut c = if p.exists() {
        let old = read(&p)?;
        let mut cfg: Config = serde_json::from_value(old.clone())?;
        if old.get("style").is_none() {
            for n in old["presets"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_u64)
            {
                match n {
                    0 => cfg.style.replacements = true,
                    3 | 4 | 8 => {
                        cfg.style.voices = true;
                        cfg.style.bubble = if n == 4 { "plain" } else { "color" }.into()
                    }
                    5 => cfg.style.tips = true,
                    7 => cfg.style.events = true,
                    _ => {}
                }
            }
        }
        cfg
    } else {
        Config {
            game: find_game(),
            theme: "light".into(),
            ..Config::default()
        }
    };
    c.credential = Some(key);
    Ok(c)
}
pub fn key(root: &Path, c: &Config) -> Result<String> {
    if !c.provider_id.is_empty() {
        return providers::credential(root, c);
    }
    if root.join("database/providers.json").is_file() {
        return Ok(String::new());
    }
    legacy_key(root, c)
}
pub fn legacy_key(root: &Path, c: &Config) -> Result<String> {
    let p = root.join("database/key.bin");
    if !p.is_file() {
        return Ok(String::new());
    }
    let secret: Value = serde_json::from_slice(&crypt(&fs::read(p)?, false)?)?;
    ensure!(
        secret["endpoint"] == c.endpoint,
        "服务地址已变更，请重新填写密钥"
    );
    Ok(secret["key"].as_str().unwrap_or("").into())
}
pub fn list(p: &Path) -> Vec<String> {
    let mut items = fs::read_dir(p)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|s| !s.starts_with('.') && name(s).is_ok())
        .collect::<Vec<_>>();
    items.sort();
    items
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn safe_names() {
        for s in ["..", "../test", "a:b", "con.json", "NUL ", "COM1"] {
            assert!(name(s).is_err())
        }
    }
    #[test]
    fn dpapi() {
        let sealed = crypt(b"sample", true).unwrap();
        assert_ne!(sealed, b"sample");
        assert_eq!(crypt(&sealed, false).unwrap(), b"sample")
    }
}
