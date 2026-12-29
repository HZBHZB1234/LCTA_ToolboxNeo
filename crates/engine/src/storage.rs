use super::*;
use std::io::Write;
pub(crate) fn stage_write(path: &Path, bytes: &[u8]) -> Result<tempfile::NamedTempFile> {
    let parent = path.parent().context("无上层目录")?;
    fs::create_dir_all(parent)?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    Ok(tmp)
}
pub fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    stage_write(path, bytes)?.persist(path)?;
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
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct LocalStyle {
    pub details: bool,
    pub gifts: bool,
    pub buffs: bool,
    pub ego: bool,
    pub skills: bool,
    pub skill_rate: u8,
    pub bubble: String,
    pub bubble_rate: u8,
    pub voices: bool,
    pub events: bool,
    pub tips: bool,
    pub replacements: bool,
}
impl Default for LocalStyle {
    fn default() -> Self {
        Self {
            details: false,
            gifts: false,
            buffs: false,
            ego: false,
            skills: false,
            skill_rate: 4,
            bubble: "original".into(),
            bubble_rate: 4,
            voices: false,
            events: false,
            tips: false,
            replacements: false,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Config {
    #[serde(skip)]
    pub credential: Option<fn(&Path, &Config) -> Result<String>>,
    #[serde(skip)]
    pub key_env: String,
    #[serde(skip)]
    pub account_name: String,
    #[serde(skip)]
    pub routes: Vec<Config>,
    #[serde(skip)]
    pub parallel: bool,
    #[serde(skip)]
    pub raw: Option<PathBuf>,
    #[serde(skip)]
    pub cooked: Option<PathBuf>,
    pub game: String,
    pub theme: String,
    pub translation_canvas: bool,
    pub command_palette: bool,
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
    pub style: LocalStyle,
    pub optimize_cdn: bool,
    pub configured: bool,
    pub preload: bool,
    pub bundles: bool,
    pub progress_window: bool,
    pub crash_logs: bool,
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
            credential: None,
            key_env: String::new(),
            account_name: String::new(),
            routes: vec![],
            parallel: false,
            raw: None,
            cooked: None,
            game: String::new(),
            theme: "dark".into(),
            translation_canvas: false,
            command_palette: false,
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
            style: LocalStyle::default(),
            optimize_cdn: true,
            configured: false,
            preload: false,
            bundles: false,
            progress_window: true,
            crash_logs: true,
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
    #[cfg(windows)]
    use std::os::windows::fs::MetadataExt;
    for a in p.ancestors() {
        match fs::symlink_metadata(a) {
            Ok(m) => {
                #[cfg(windows)]
                ensure!(m.file_attributes() & 0x400 == 0, "路径包含重解析点");
                ensure!(!m.file_type().is_symlink(), "路径包含符号链接");
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}
pub fn paths(c: &Config) -> Result<(PathBuf, PathBuf)> {
    if let (Some(raw), Some(cooked)) = (&c.raw, &c.cooked) {
        return Ok((raw.clone(), cooked.clone()));
    }
    let l = lang(c)?;
    let id = read(&l.join("config.json"))?;
    Ok((
        l.parent().unwrap().join("Assets/Resources_moved/Localize"),
        l.join(name(id["lang"].as_str().context("无当前汉化")?)?),
    ))
}
fn key_impl(c: &Config) -> Result<String> {
    if c.key_env.is_empty() {
        return Ok(String::new());
    }
    let v = std::env::var(&c.key_env).unwrap_or_default();
    ensure!(!v.trim().is_empty(), "供应商未配置凭据");
    Ok(v.trim().into())
}
pub fn key(root: &Path, c: &Config) -> Result<String> {
    match c.credential {
        Some(f) => f(root, c),
        None => key_impl(c),
    }
}
