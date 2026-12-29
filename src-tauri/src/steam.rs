//! Edit only the LaunchOptions entry for app 1973530. Refuse ambiguous or live files.
use super::*;
use std::os::windows::process::CommandExt;
fn config_path() -> Result<PathBuf> {
    let steam: String = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
        .open_subkey("Software\\Valve\\Steam")?
        .get_value("SteamPath")?;
    let steam = PathBuf::from(steam);
    let login = fs::read_to_string(steam.join("config/loginusers.vdf"))?;
    let re = regex::Regex::new(r#"(?is)"(\d{17})"\s*\{[^{}]*?"MostRecent"\s*"1""#)?;
    let id = re.captures(&login).context("未找到最近使用的 Steam 帐户")?[1].parse::<u64>()? as u32;
    let path = steam
        .join("userdata")
        .join(id.to_string())
        .join("config/localconfig.vdf");
    plain(&path)?;
    Ok(path)
}
fn revise(s: &str, cmd: Option<&str>) -> Result<(String, Option<String>)> {
    let token = regex::Regex::new(r#"(?m)//[^\n]*|"(?:[^"\\]|\\.)*"|[{}]"#)?;
    let mut stack = vec![];
    let mut label = None;
    let mut block = None;
    let mut field = None;
    for m in token.find_iter(s) {
        let t = m.as_str();
        match t {
            "{" => {
                stack.push(label.take().context("VDF 结构异常")?);
                if stack.ends_with(&["apps".to_owned(), "1973530".to_owned()]) {
                    ensure!(block.is_none(), "多个游戏记录");
                    block = Some(m.end())
                }
            }
            "}" => {
                stack.pop().context("VDF 括号不配对")?;
                label = None;
            }
            _ if t.starts_with("//") => (),
            _ => {
                if let Some(key) = label.take() {
                    if stack.len() >= 2
                        && stack[stack.len() - 2] == "apps"
                        && stack.last().unwrap() == "1973530"
                        && key == "launchoptions"
                    {
                        ensure!(field.is_none(), "多个启动项");
                        field = Some(m.range());
                    }
                } else {
                    label = Some(t.trim_matches('"').to_ascii_lowercase())
                }
            }
        }
    }
    ensure!(stack.is_empty(), "VDF 文件不完整");
    let pos = block.context("当前 Steam 帐号未发现游戏，请先通过 Steam 启动一次")?;
    let previous = field.clone().map(|r| s[r].to_string());
    let mut result = s.to_string();
    if let Some(r) = field {
        if let Some(command) = cmd {
            result.replace_range(r, command)
        } else {
            let start = s[..r.start]
                .to_ascii_lowercase()
                .rfind("\"launchoptions\"")
                .context("未找到启动项")?;
            result.replace_range(start..r.end, "");
        }
    } else if let Some(command) = cmd {
        result.insert_str(
            pos,
            &format!("\n\t\t\t\t\t\t\"LaunchOptions\"\t\t{command}"),
        )
    }
    Ok((result, previous))
}
pub fn status(root: &Path) -> Value {
    let path = config_path();
    let saved = read(&root.join("backups/steam-option.json")).ok();
    let Ok(path) = path else {
        return json!({"state":"unknown","backup":saved.is_some()});
    };
    let account = path
        .parent()
        .and_then(Path::parent)
        .and_then(Path::file_name)
        .and_then(|x| x.to_str())
        .unwrap_or_default();
    let current = fs::read_to_string(&path)
        .ok()
        .and_then(|s| revise(&s, None).ok());
    let Ok(cmd) = steam_arg().and_then(|s| Ok(serde_json::to_string(&s)?)) else {
        return Value::Null;
    };
    let state = match &current {
        None => "unknown",
        Some((_, old)) if old.as_deref() == Some(cmd.as_str()) => "ready",
        Some((_, old))
            if saved
                .as_ref()
                .is_some_and(|s| s["path"] == json!(path) && s["written"] == json!(old)) =>
        {
            "moved"
        }
        _ if saved.is_some() => "conflict",
        _ => "available",
    };
    json!({"state":state,"account":account,"backup":saved.is_some(),"existing":current.is_some_and(|(_,old)|old.is_some_and(|s|s!="\"\""))})
}
pub fn edit(root: &Path, restore: bool) -> Result<Value> {
    let tasklist = PathBuf::from(std::env::var_os("SystemRoot").context("缺少 SystemRoot")?)
        .join("System32/tasklist.exe");
    let tasks = Command::new(tasklist)
        .args(["/FI", "IMAGENAME eq steam.exe", "/NH"])
        .creation_flags(0x08000000)
        .output()?;
    ensure!(
        tasks.status.success()
            && !String::from_utf8_lossy(&tasks.stdout)
                .to_lowercase()
                .contains("steam.exe"),
        "请先完全退出 Steam 再修改启动项"
    );
    let target = config_path()?;
    let file = fs::read_to_string(&target)?;
    let save_path = root.join("backups/steam-option.json");
    let command = serde_json::to_string(&steam_arg()?)?;
    let (output, old) = if restore {
        let prev = read(&save_path).context("没有可恢复的 Steam 启动项")?;
        ensure!(prev["path"] == json!(target), "Steam 账号已变化");
        let (modified, current) = revise(&file, prev["previous"].as_str())?;
        ensure!(
            prev["written"] == json!(current),
            "启动项已被其他程序修改，已保留现状"
        );
        (modified, current)
    } else {
        revise(&file, Some(&command))?
    };
    if output == file {
        return Ok(json!({"message":"启动项已是当前设置"}));
    }
    if !restore {
        if save_path.exists() {
            bail!("已有启动项备份，请先恢复原设置")
        }
        save(
            &save_path,
            &json!({"path":target,"previous":old,"written":command}),
        )?;
    }
    ensure!(fs::read_to_string(&target)? == file, "文件已被其他程序修改");
    write(&target, output.as_bytes())?;
    if restore {
        fs::rename(
            &save_path,
            root.join(format!("backups/steam-restored-{}.json", stamp())),
        )?
    }
    Ok(json!({"message":if restore{"已恢复原 Steam 启动项"}else{"已写入并备份 Steam 启动项"}}))
}
#[test]
fn vdf_roundtrip() -> Result<()> {
    let original = r#""Apps" { "123" {"LaunchOptions" "other"} "1973530" { "LastPlayed" "8" "LaunchOptions" "old" "Nested" { "LaunchOptions" "keep" } } }"#;
    let (changed, prev) = revise(
        original,
        Some(r#""\"D:\\LCTA Neo.exe\" -launcher %command%""#),
    )?;
    assert!(changed.contains("\"other\""));
    assert_eq!(prev.as_deref(), Some("\"old\""));
    assert_eq!(revise(&changed, prev.as_deref())?.0, original);
    let simple = r#""apps"{"1973530"{}}"#;
    let (new, old) = revise(simple, Some("\"cmd\""))?;
    assert!(old.is_none());
    assert!(!revise(&new, None)?.0.contains("LaunchOptions"));
    assert!(revise("{}", None).is_err());
    Ok(())
}
