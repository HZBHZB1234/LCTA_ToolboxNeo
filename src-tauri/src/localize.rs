//! Synchronize only the official PC Localize tree. User language packs live
//! under a separate "lang" directory and are never patch destinations.
use super::*;
use md5::{Digest, Md5};
use reqwest::blocking::Client;
use std::{
    collections::{BTreeMap, HashSet},
    io::Read,
    sync::atomic::AtomicUsize,
    time::Duration,
};
mod install;
#[cfg(test)]
mod tests;

const PREFIX: &str = "Assets/Resources_moved/Localize/";
const LANGS: [&str; 3] = ["kr", "en", "jp"];
const INDEX: &str = "RemoteLocalizeFileList.json";
const MAX_FILE: u64 = 32 << 20;
const LOG: &str = "logs/localize.json";

pub fn language_dir(c: &Config) -> Result<PathBuf> {
    ensure!(LANGS.contains(&c.lang.as_str()), "原文语种无效");
    Ok(game_originals(c)?.join(&c.lang))
}

pub fn require_closed() -> Result<()> {
    ensure!(!packages::game_running()?, "请先退出游戏，再更新官方原文");
    Ok(())
}

fn version(data: &Path) -> Result<String> {
    let bytes = fs::read(data.join("resources.assets"))?;
    let re =
        regex::bytes::Regex::new(r"downloadcommon\.limbuscompanycdn\.org/(l\d{8}_[A-Za-z0-9_-]+)")?;
    re.captures_iter(&bytes)
        .map(|cap| String::from_utf8_lossy(&cap[1]).to_string())
        .max()
        .context("未识别本地游戏原文版本")
}

#[derive(Deserialize, PartialEq, Clone)]
#[serde(rename_all = "PascalCase")]
struct Fingerprint {
    hash: String,
    size: u64,
}
impl Fingerprint {
    fn of(bytes: &[u8]) -> Self {
        let hash = Md5::digest(bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        Self {
            hash,
            size: bytes.len() as u64,
        }
    }
}
struct Entry {
    relative: String,
    expected: Fingerprint,
}
struct Change<'a> {
    entry: &'a Entry,
    before: Option<Fingerprint>,
}

fn parse(bytes: &[u8]) -> Result<Vec<Entry>> {
    #[derive(Deserialize)]
    struct Patch {
        #[serde(rename = "Files")]
        files: BTreeMap<String, Fingerprint>,
    }
    let patch: Patch = serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes))
        .context("无法读取官方原文清单")?;
    ensure!(
        !patch.files.is_empty() && patch.files.len() <= 50000,
        "原文清单条目数异常"
    );
    let mut seen = HashSet::new();
    let mut total = 0;
    let mut entries = Vec::new();
    for (key, mut expected) in patch.files {
        let relative = key
            .strip_prefix(PREFIX)
            .context("原文路径不在游戏 Localize 目录中")?;
        ensure!(
            relative.ends_with(".json")
                && relative
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_./-".contains(&b))
                && seen.insert(relative.to_ascii_lowercase()),
            "原文路径无效或重复：{relative}"
        );
        for part in relative.split('/') {
            name(part)?;
        }
        ensure!(
            expected.hash.len() == 32
                && expected.hash.bytes().all(|b| b.is_ascii_hexdigit())
                && (1..=MAX_FILE).contains(&expected.size),
            "原文大小或摘要无效：{relative}"
        );
        total += expected.size;
        ensure!(total <= 512 << 20, "原文清单总量异常");
        expected.hash.make_ascii_lowercase();
        entries.push(Entry {
            relative: relative.into(),
            expected,
        });
    }
    Ok(entries)
}

fn manifest(client: &Client, base: &str, j: &Job) -> Result<Vec<Entry>> {
    const MAX: u64 = 16 << 20;
    j.check()?;
    let response = client
        .get(format!(
            "{base}/Assets/LocalizePatch/LocalizePatchInfo.json"
        ))
        .timeout(Duration::from_secs(30))
        .send()?
        .error_for_status()?;
    let mut bytes = Vec::new();
    response.take(MAX + 1).read_to_end(&mut bytes)?;
    j.check()?;
    ensure!(bytes.len() <= MAX as usize, "原文清单过大");
    parse(&bytes)
}

fn observed(path: &Path) -> Result<Option<Fingerprint>> {
    plain(path)?;
    match fs::metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
        Ok(info) => {
            ensure!(
                info.is_file() && info.len() <= MAX_FILE,
                "原文位置已有异常文件：{}",
                path.display()
            );
            Ok(Some(Fingerprint::of(&fs::read(path)?)))
        }
    }
}

fn diff<'a>(dir: &Path, entries: &'a [Entry], j: &Job) -> Result<Vec<Change<'a>>> {
    plain(dir)?;
    let changes = Mutex::new(Vec::new());
    let checked = AtomicUsize::new(0);
    let refs = entries.iter().collect::<Vec<_>>();
    staging::for_each(&refs, j, |&entry| {
        let before = observed(&dir.join(&entry.relative))
            .with_context(|| format!("检查原文失败：{}", entry.relative))?;
        if before.as_ref() != Some(&entry.expected) {
            changes.lock().unwrap().push(Change { entry, before });
        }
        let n = checked.fetch_add(1, Ordering::Relaxed) + 1;
        if n % 128 == 0 || n == entries.len() {
            j.set(
                &format!("核对官方原文 {n} / {}", entries.len()),
                (5 + n * 35 / entries.len()) as u32,
            );
        }
        Ok(())
    })?;
    let mut changes = changes.into_inner().unwrap();
    changes.sort_by_key(|c| (c.entry.relative == INDEX, c.entry.relative.as_str()));
    Ok(changes)
}

pub fn last_report(root: &Path, c: &Config) -> Option<Value> {
    read(&root.join(LOG)).ok().filter(|v| v["game"] == c.game)
}
pub fn run(root: &Path, c: &Config, j: &Job, perform: bool) -> Result<Value> {
    if perform {
        require_closed()?
    }
    let result = sync(root, c, j, perform, require_closed);
    let mut report = match &result {
        Ok(v) => v.clone(),
        Err(e) => json!({"error":format!("{e:#}")}),
    };
    report["game"] = json!(c.game);
    report["time"] = json!(stamp() as u64);
    let _ = save(&root.join(LOG), &report);
    result
}

fn sync(
    root: &Path,
    c: &Config,
    j: &Job,
    perform: bool,
    check: fn() -> Result<()>,
) -> Result<Value> {
    j.set("读取官方原文清单", 1);
    let data = lang(c)?.parent().unwrap().to_owned();
    let dir = game_originals(c)?;
    let resource = data.join("resources.assets");
    let modified = resource.metadata()?.modified()?;
    let ver = version(&data)?;
    let base = format!("https://downloadcommon.limbuscompanycdn.org/{ver}");
    let client = network::resource_client(false)?;
    let entries = manifest(&client, &base, j)?;
    let changes = diff(&dir, &entries, j)?;
    let n = changes.len();
    let bytes = changes.iter().map(|c| c.entry.expected.size).sum::<u64>();
    let mut received = 0;
    let message = if n == 0 {
        "官方原文已是最新".to_owned()
    } else if !perform {
        format!(
            "官方原文需补齐 {n} 个文件（{:.2} KiB）",
            bytes as f64 / 1024.
        )
    } else {
        check()?;
        let tmp = tempfile::tempdir_in(root.join("temp"))?;
        let stage = tempfile::Builder::new()
            .prefix(".neo-localize-")
            .tempdir_in(&data)?;
        received = install::stage(&changes, stage.path(), tmp.path(), j, |relative, out| {
            transfer::get(
                root,
                &client,
                &format!("{base}/{PREFIX}{relative}"),
                out,
                j,
                false,
            )
        })?;
        ensure!(
            resource.metadata()?.modified()? == modified,
            "游戏版本已变化，请重新扫描"
        );
        install::commit(&dir, &changes, stage, j, check)?;
        format!("已校验并写入 {n} 个官方原文文件")
    };
    j.check()?;
    j.set(&message, 100);
    Ok(
        json!({"message":message,"version":ver,"total":entries.len(),"missing":if perform{0}else{n},
        "written":if perform{n}else{0},"bytes":bytes,"received":received}),
    )
}
