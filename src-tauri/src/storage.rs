use super::*;
use std::{
    io::Write,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{Foundation::LocalFree, Security::Cryptography::*};

pub fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path.parent().context("无上层目录")?;
    fs::create_dir_all(parent)?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path)?;
    Ok(())
}
pub fn save(path: &Path, data: &impl Serialize) -> Result<()> {
    write(path, &serde_json::to_vec_pretty(data)?)
}
pub fn read(path: &Path) -> Result<Value> {
    let b = fs::read(path).with_context(|| format!("无法读取 {}", path.display()))?;
    Ok(
        serde_json::from_slice(b.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&b))
            .with_context(|| format!("JSON 格式错误 {}", path.display()))?,
    )
}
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
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Config {
    pub game: String,
    pub theme: String,
    #[serde(skip)]
    pub provider_id: String,
    #[serde(skip)]
    pub provider_kind: String,
    #[serde(skip)]
    pub protocol: String,
    #[serde(skip)]
    pub workspace: String,
    #[serde(skip)]
    pub currency: String,
    #[serde(skip)]
    pub reasoning: String,
    pub endpoint: String,
    pub model: String,
    pub mode: String,
    pub auto_update: bool,
    pub source: String,
    pub concurrency: usize,
    pub rpm: u64,
    pub tpm: u64,
    pub presets: Vec<u8>,
    pub sync_presets: bool,
    pub optimize_cdn: bool,
    pub configured: bool,
    pub preload: bool,
    pub bundles: bool,
    pub progress_window: bool,
    pub crash_logs: bool,
    pub update_feed: String,
    pub auto_check: bool,
    pub notice: bool,
    pub timeout: u64,
    pub input_rate: f64,
    pub output_rate: f64,
    pub spacing: bool,
    pub highlight: bool,
    pub short: bool,
    pub lang: String,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            game: find_game(),
            theme: "dark".into(),
            provider_id: String::new(),
            provider_kind: String::new(),
            protocol: "openai".into(),
            workspace: String::new(),
            currency: "USD".into(),
            reasoning: "auto".into(),
            endpoint: "https://api.openai.com/v1".into(),
            model: "".into(),
            mode: "standard".into(),
            auto_update: false,
            source: "au".into(),
            concurrency: 6,
            rpm: 0,
            tpm: 0,
            presets: vec![],
            sync_presets: false,
            optimize_cdn: true,
            configured: false,
            preload: false,
            bundles: false,
            progress_window: true,
            crash_logs: true,
            update_feed: String::new(),
            auto_check: false,
            notice: false,
            timeout: 90,
            input_rate: 0.0,
            output_rate: 0.0,
            spacing: false,
            highlight: false,
            short: true,
            lang: "kr".into(),
        }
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
pub fn db(root: &Path) -> Result<rusqlite::Connection> {
    let c = rusqlite::Connection::open(root.join("database/neo.db"))?;
    c.busy_timeout(std::time::Duration::from_secs(5))?;
    c.execute_batch("PRAGMA journal_mode=WAL; PRAGMA temp_store=MEMORY;
 CREATE TABLE IF NOT EXISTS memory(k TEXT PRIMARY KEY, cn TEXT NOT NULL, manual INTEGER DEFAULT 0);
 CREATE TABLE IF NOT EXISTS usage_log(at INTEGER DEFAULT(unixepoch()), model TEXT NOT NULL, prompt INTEGER, completion INTEGER, estimate REAL);
 CREATE TABLE IF NOT EXISTS jobs(id INTEGER PRIMARY KEY,at INTEGER DEFAULT(unixepoch()),name TEXT,msg TEXT,ok INTEGER);")?;
    // Old databases contain four metrics without an account dimension.
    if !c
        .prepare("SELECT 1 FROM pragma_table_info('usage_log') WHERE name='provider'")?
        .exists([])?
    {
        c.execute_batch("BEGIN IMMEDIATE;")?;
        if !c
            .prepare("SELECT 1 FROM pragma_table_info('usage_log') WHERE name='provider'")?
            .exists([])?
        {
            c.execute_batch(
                "ALTER TABLE usage_log ADD COLUMN provider TEXT NOT NULL DEFAULT 'legacy';
        ALTER TABLE usage_log ADD COLUMN currency TEXT NOT NULL DEFAULT 'unknown';
        ALTER TABLE usage_log ADD COLUMN cached INTEGER;
        ALTER TABLE usage_log ADD COLUMN reasoning INTEGER;
        ALTER TABLE usage_log ADD COLUMN allowance REAL;
        CREATE INDEX IF NOT EXISTS usage_scope ON usage_log(provider,model,currency);",
            )?;
        }
        c.execute_batch("COMMIT;")?;
    }
    Ok(c)
}
pub fn config(root: &Path) -> Result<Config> {
    let p = root.join("config.json");
    let c = if p.exists() {
        serde_json::from_value(read(&p)?)?
    } else {
        Config::default()
    };
    providers::effective(root, c)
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
pub fn name(s: &str) -> Result<&str> {
    ensure!(
        !s.is_empty()
            && s.len() <= 220
            && !s.ends_with([' ', '.'])
            && !s.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|'])
            && !s.chars().any(char::is_control),
        "无效的文件名"
    );
    let stem = s.split('.').next().unwrap_or("").trim().to_uppercase();
    ensure!(
        !matches!(
            stem.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONOUT$" | "CONIN$"
        ) && !((stem.starts_with("COM") || stem.starts_with("LPT")) && stem.chars().count() == 4),
        "设备名不可用"
    );
    Ok(s)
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
pub fn lang(c: &Config) -> Result<PathBuf> {
    let p = Path::new(&c.game);
    ensure!(
        p.is_absolute()
            && p.join("LimbusCompany.exe").is_file()
            && p.join("LimbusCompany_Data").is_dir(),
        "请先在设置中选择有效的游戏目录"
    );
    Ok(p.join("LimbusCompany_Data/lang"))
}
pub fn plain(p: &Path) -> Result<()> {
    use std::os::windows::fs::MetadataExt;
    for a in p.ancestors() {
        match fs::symlink_metadata(a) {
            Ok(m) => ensure!(m.file_attributes() & 0x400 == 0, "路径包含链接或重解析点"),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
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
