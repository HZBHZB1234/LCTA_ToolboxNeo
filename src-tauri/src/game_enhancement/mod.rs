//! Read-only game discovery, an explicitly started isolated offline demo and
//! the explicitly consented real host session.
mod host;
mod hotkey;
mod inject;
mod real;
mod session;
use anyhow::{anyhow, bail, ensure, Context, Result};
pub use host::{host, verify_bundle};
use neo_game_enhancement::security as sec;
use neo_game_enhancement::*;
use serde::{Deserialize, Serialize};
use serde_json::json;
use session::{wait_reply, Session};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::Mutex,
};
use tauri::{Manager, WebviewWindow};

#[derive(Default)]
pub struct Client {
    session: Mutex<Option<Session>>,
    store: Mutex<()>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Preferences {
    schema: u32,
    config_revision: u32,
    installation_id: String,
    display: Display,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    running: bool,
    installed: bool,
    traces: Vec<&'static str>,
    native_available: bool,
    preferences: Preferences,
    /// Offline demo snapshot when present, otherwise the real session state.
    session: Option<Snapshot>,
    /// Real session view is kept separately so the UI can distinguish it from
    /// the offline demo even when both records exist in the same user root.
    real: Option<real::RealView>,
    real_enabled: bool,
    /// S06 risk environment assessment (unknown loaders / unknown online state).
    risk: RiskView,
    /// S07 global emergency-stop hotkey registration state.
    hotkey: hotkey::HotkeyStatus,
}
#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RiskView {
    /// `ok`, `caution` or `blocked`.
    level: &'static str,
    reasons: Vec<&'static str>,
}
/// S06 policy: a real session with a third-party loader trace is an
/// unverified environment and rejects modification options; a real session
/// without traces (likely online) or a loader trace without a real session is
/// only a caution. The network state itself cannot be observed reliably.
pub fn risk_policy(traces: &[&'static str], real_live: bool) -> RiskView {
    if !traces.is_empty() && real_live {
        RiskView {
            level: "blocked",
            reasons: vec!["unverified_loader"],
        }
    } else if !traces.is_empty() {
        RiskView {
            level: "caution",
            reasons: vec!["loader_trace"],
        }
    } else if real_live {
        RiskView {
            level: "caution",
            reasons: vec!["online_unverified"],
        }
    } else {
        RiskView {
            level: "ok",
            reasons: Vec::new(),
        }
    }
}
fn traces_for(dir: &Path) -> Vec<&'static str> {
    ["PortableLethe", "BepInEx"]
        .into_iter()
        .filter(|name| dir.is_absolute() && dir.join(name).is_dir())
        .collect()
}
/// Audit log whitelist: only lower-case identifier tokens are written, never
/// free text, account data, tokens, raw keys or request bodies.
fn audit(root: &Path, action: &'static str) {
    if action.len() > 48
        || action.is_empty()
        || !action
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    {
        return;
    }
    let dir = root.join("logs/game-enhancement");
    if fs::create_dir_all(&dir).is_err() {
        return;
    }
    let path = dir.join("offline.log");
    if path.metadata().is_ok_and(|m| m.len() > 65536) {
        let _ = fs::rename(&path, dir.join("previous.log"));
    }
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{} {action}", neo_engine::stamp());
    }
}
/// Security audit entries must additionally be in the fixed vocabulary.
pub(super) fn audit_security(root: &Path, token: &str) {
    if let Some(token) = neo_game_enhancement::security::audit_token(token) {
        audit(root, token);
    }
}
fn audit_security_change(root: &Path, old: Security, new: Security) {
    if old.input.mode != new.input.mode {
        audit_security(
            root,
            match new.input.mode {
                sec::INPUT_AUTO => "input_auto",
                sec::INPUT_MANUAL => "input_manual",
                _ => "input_off",
            },
        );
    }
    if old.outbound.input != new.outbound.input && new.outbound.input {
        audit_security(root, "outbound_input");
    }
    if old.outbound.battle_report != new.outbound.battle_report && new.outbound.battle_report {
        audit_security(root, "outbound_battle");
    }
    if old.outbound.settlement != new.outbound.settlement && new.outbound.settlement {
        audit_security(root, "outbound_settlement");
    }
    if old.outbound.stage != new.outbound.stage && new.outbound.stage {
        audit_security(root, "outbound_stage");
    }
    if old.outbound.rpg != new.outbound.rpg && new.outbound.rpg {
        audit_security(root, "outbound_rpg");
    }
    if old.outbound.other != new.outbound.other && new.outbound.other {
        audit_security(root, "outbound_other");
    }
    if old.panel_check != new.panel_check {
        audit_security(root, "panel_check");
    }
    if new != old {
        audit_security(root, "security_changed");
    }
}
/// Starts the global emergency hotkey once for the main window process.
pub fn start_panel_hotkey(handle: tauri::AppHandle, root: PathBuf) {
    #[cfg(windows)]
    {
        let enabled = hotkey::read_config(&root).enabled;
        let callback = handle.clone();
        hotkey::start(root, enabled, move || {
            let _ = emergency_stop_any(&callback);
        });
    }
    #[cfg(not(windows))]
    {
        let _ = (handle, root);
    }
}
/// Synchronous emergency stop used by the global hotkey. It bypasses the
/// Tauri command queue and control files and stops whichever session is live.
pub fn emergency_stop_any(handle: &tauri::AppHandle) -> Result<&'static str, String> {
    use tauri::Manager;
    let root = handle.state::<crate::App>().root.clone();
    let client = handle.state::<Client>();
    let offline = client
        .session
        .lock()
        .map_err(|_| "状态锁异常".to_string())?
        .as_ref()
        .map(|s| s.snapshot())
        .filter(|s| !s.finished())
        .map(|s| s.session_id);
    if let Some(id) = offline {
        let guard = client.session.lock().map_err(|_| "状态锁异常".to_string())?;
        if let Some(session) = guard.as_ref() {
            session.stop(&id).map_err(|e| e.to_string())?;
            drop(guard);
            audit(&root, "hotkey_stop");
            return Ok("offline");
        }
    }
    if let Some(status) = real::read_status(&root) {
        if status.active {
            let result = real::stop_session(&root, &status.session_id);
            audit(&root, "hotkey_stop");
            return result.map(|_| "real");
        }
    }
    Ok("none")
}
pub(super) fn installation_id(name: &str) -> String {
    let name = name.replace('/', "\\").to_lowercase();
    format!("{:x}", Sha256::digest(name.as_bytes()))
}
fn installation(root: &Path) -> Result<(PathBuf, String)> {
    let path = PathBuf::from(crate::storage::config(root)?.game);
    let id = installation_id(&path.to_string_lossy());
    Ok((path, id))
}
fn prefs_path(root: &Path, id: &str) -> PathBuf {
    root.join("database/game-enhancement")
        .join(id)
        .join("preferences.json")
}
fn read_prefs(root: &Path, id: &str) -> Result<Preferences> {
    let file = prefs_path(root, id);
    if !file.try_exists().map_err(|_| anyhow!("无法检查显示偏好"))? {
        return Ok(Preferences {
            schema: 1,
            installation_id: id.into(),
            config_revision: 0,
            display: Display::default(),
        });
    }
    let p: Preferences = fs::read(file)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .context("显示偏好损坏，已保留原文件")?;
    ensure!(
        p.schema == 1 && p.display.shake <= 100 && p.installation_id == id,
        "偏好版本或内容无效，已保留原文件"
    );
    Ok(p)
}
fn save_prefs(root: &Path, id: &str, revision: u32, display: Display) -> Result<Preferences> {
    ensure!(display.shake <= 100, "震动幅度超出范围");
    let mut p = read_prefs(root, id)?;
    ensure!(p.config_revision == revision, "偏好已变化，请刷新");
    p.config_revision = revision.checked_add(1).context("偏好版本超限")?;
    p.display = display;
    neo_engine::storage::save(&prefs_path(root, id), &p)
        .map_err(|_| anyhow!("无法保存显示偏好"))?;
    Ok(p)
}
fn main_window(window: &WebviewWindow) -> Result<PathBuf, String> {
    if window.label() != "main" {
        return Err("仅主窗口可用".into());
    }
    Ok(window.state::<crate::App>().root.clone())
}
async fn work<T: Send + 'static>(
    f: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|_| "演练任务异常".to_owned())?
        .map_err(|e| e.to_string())
}
#[tauri::command]
pub async fn game_enhancement_state(window: WebviewWindow) -> Result<View, String> {
    let root = main_window(&window)?;
    work(move || {
        let client = window.state::<Client>();
        let (dir, id) = installation(&root).map_err(|_| anyhow!("无法读取游戏设置"))?;
        let valid = dir.is_absolute();
        let installed = valid
            && ["LimbusCompany.exe", "GameAssembly.dll", "UnityPlayer.dll"]
                .iter()
                .all(|name| dir.join(name).is_file());
        let traces = traces_for(&dir);
        let running = crate::packages::game_running().map_err(|_| anyhow!("无法检查游戏进程"))?;
        let preferences = read_prefs(&root, &id)?;
        let offline = client
            .session
            .lock()
            .unwrap()
            .as_ref()
            .map(Session::snapshot);
        let real_view = real::view(&root);
        let real_live = real_view
            .as_ref()
            .is_some_and(|r| r.active && matches!(r.phase, Phase::Ready | Phase::Active));
        let risk = risk_policy(&traces, real_live);
        let session = select_session(offline, real::session_snapshot(&root));
        let real_enabled = real::read_consent(&root, &id)
            .map(|c| c.enabled)
            .unwrap_or(false);
        Ok(View {
            installed,
            traces,
            running,
            native_available: cfg!(feature = "game-enhancement-embedded"),
            preferences,
            session,
            real: real_view,
            real_enabled,
            risk,
            hotkey: hotkey::status(),
        })
    })
    .await
}
#[tauri::command]
pub async fn game_enhancement_preflight(window: WebviewWindow) -> Result<View, String> {
    main_window(&window)?;
    verify_bundle().map_err(|e| e.to_string())?;
    game_enhancement_state(window).await
}
fn select_session(offline: Option<Snapshot>, real: Option<Snapshot>) -> Option<Snapshot> {
    match (&offline, &real) {
        (_, Some(s)) if !s.finished() => real,
        (Some(_), _) => offline,
        _ => real,
    }
}
#[tauri::command]
pub fn game_enhancement_session(window: WebviewWindow) -> Result<Option<Snapshot>, String> {
    let root = main_window(&window)?;
    let snapshot = window
        .state::<Client>()
        .session
        .lock()
        .unwrap()
        .as_ref()
        .map(Session::snapshot);
    Ok(select_session(snapshot, real::session_snapshot(&root)))
}
#[tauri::command]
pub async fn game_enhancement_save(
    window: WebviewWindow,
    installation_id: String,
    expected_config_revision: u32,
    display: Display,
) -> Result<Preferences, String> {
    let root = main_window(&window)?;
    work(move || {
        let client = window.state::<Client>();
        let _serial = client.store.lock().unwrap();
        let (_, id) = installation(&root).map_err(|_| anyhow!("无法读取游戏设置"))?;
        ensure!(installation_id == id, "游戏目录已变化，请刷新");
        save_prefs(&root, &id, expected_config_revision, display)
    })
    .await
}
#[tauri::command]
pub fn game_enhancement_preview(window: WebviewWindow) -> Result<Snapshot, String> {
    let root = main_window(&window)?;
    let client = window.state::<Client>();
    if real::read_status(&root).is_some_and(|s| s.active) {
        return Err("真实游戏会话正在运行".into());
    }
    let mut slot = client.session.lock().unwrap();
    if slot.as_ref().is_some_and(|s| !s.snapshot().finished()) {
        return Err("演练正在运行".into());
    }
    let session = Session::start(root).map_err(|_| "无法启动演练组件".to_string())?;
    let snapshot = session.snapshot();
    *slot = Some(session);
    Ok(snapshot)
}
async fn change_session(
    window: WebviewWindow,
    change: Change,
    pause: bool,
) -> Result<Snapshot, String> {
    let root = main_window(&window)?;
    work(move || {
        let client = window.state::<Client>();
        let has_offline = client
            .session
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|s| s.snapshot().session_id == change.session_id);
        if has_offline {
            ensure!(
                change.options.features == Default::default()
                    && change.options.mods == Default::default()
                    && change.options.security == Security::default(),
                "离线演练不接受实机参数"
            );
            let result = client
                .session
                .lock()
                .unwrap()
                .as_ref()
                .context("请先开始演练")?
                .submit(change, pause);
            if result.is_err() {
                audit(&root, "rejected")
            }
            return wait_reply(result?);
        }
        // Real session path: validate against the status file, then route the
        // request through the supervisor's control file.
        ensure!(change.trial.is_none(), "演练选项只能用于离线会话");
        let status = real::read_status(&root).context("请先开始演练")?;
        if !status.active {
            bail!("请先开始演练");
        }
        ensure!(change.session_id == status.session_id, "会话已变更，请刷新");
        ensure!(
            change.expected_revision == status.revision,
            "会话已变更，请刷新"
        );
        if !pause {
            let (dir, id) = installation(&root)?;
            ensure!(
                status.installation_id == id,
                "游戏目录已变化，当前会话只能停用"
            );
            // S06: a real session with a third-party loader trace is an
            // unverified environment; modification options are rejected.
            let risk = risk_policy(&traces_for(&dir), true);
            if risk.level == "blocked"
                && (change.options.mods.active() || change.options.mods.action.is_some())
            {
                audit_security(&root, "risk_blocked");
                bail!("风险环境：检测到未验证的加载器，已限制修改项");
            }
            ensure!(
                change.options.pace == 1
                    && !change.options.self_check
                    && change.allowed(&status.options),
                "参数、操作确认或自检条件不符"
            );
        }
        let request_id = uuid::Uuid::new_v4().to_string();
        match real::submit_control(
            &root,
            &change.session_id,
            change.expected_revision,
            change.options,
            pause,
            request_id,
        ) {
            Ok(snapshot) => {
                if !pause {
                    audit_security_change(&root, status.options.security, change.options.security);
                }
                Ok(snapshot)
            }
            Err(error) => {
                audit(&root, "rejected");
                bail!(error)
            }
        }
    })
    .await
}
#[tauri::command]
pub async fn game_enhancement_apply(
    window: WebviewWindow,
    change: Change,
) -> Result<Snapshot, String> {
    change_session(window, change, false).await
}
#[tauri::command]
pub async fn game_enhancement_pause(
    window: WebviewWindow,
    session_id: String,
    expected_revision: u32,
) -> Result<Snapshot, String> {
    change_session(
        window,
        Change {
            trial: None,
            session_id,
            expected_revision,
            options: Options::default(),
            confirmed: false,
        },
        true,
    )
    .await
}
#[tauri::command]
pub fn game_enhancement_stop(
    window: WebviewWindow,
    session_id: String,
) -> Result<Snapshot, String> {
    let root = main_window(&window)?;
    let client = window.state::<Client>();
    let slot = client.session.lock().unwrap();
    if let Some(session) = slot.as_ref() {
        if session.snapshot().session_id == session_id {
            return session.stop(&session_id).map_err(|e| e.to_string());
        }
    }
    drop(slot);
    if let Some(status) = real::read_status(&root) {
        if status.session_id == session_id {
            return real::stop_session(&root, &session_id);
        }
    }
    if let Some(session) = client.session.lock().unwrap().as_ref() {
        return session.stop(&session_id).map_err(|e| e.to_string());
    }
    Err("无活动演练".into())
}

/// Explicit consent for real loading on this installation. Default is off;
/// only the main window may change it.
#[tauri::command]
pub async fn game_enhancement_real_consent(
    window: WebviewWindow,
    enabled: bool,
) -> Result<real::RealConsent, String> {
    let root = main_window(&window)?;
    work(move || {
        let client = window.state::<Client>();
        let _serial = client.store.lock().unwrap();
        real::set_consent(&root, enabled)
    })
    .await
}

/// S07 global emergency-stop hotkey switch. The setting is persisted per user;
/// default is enabled. The combo itself is fixed (`Ctrl+Alt+Backspace`).
#[tauri::command]
pub async fn game_enhancement_hotkey(
    window: WebviewWindow,
    enabled: bool,
) -> Result<hotkey::HotkeyStatus, String> {
    let root = main_window(&window)?;
    work(move || {
        hotkey::write_config(&root, enabled).map_err(|e| anyhow!(e))?;
        hotkey::set_enabled(enabled);
        audit_security(
            &root,
            if enabled {
                "hotkey_registered"
            } else {
                "hotkey_disabled"
            },
        );
        Ok(hotkey::status())
    })
    .await
}

/// Called by the launcher after spawning the game child. Starts real session
/// supervision only when the user explicitly enabled it for this installation.
pub fn spawn_real_supervisor(
    root: &Path,
    game_dir: &str,
    game_exe: &Path,
    pid: u32,
) -> Option<real::SupervisorHandle> {
    real::spawn_if_enabled(
        root.to_path_buf(),
        PathBuf::from(game_dir),
        game_exe.to_path_buf(),
        pid,
    )
}

pub fn smoke(root: &Path) -> Result<()> {
    use std::{
        thread,
        time::{Duration, Instant},
    };
    let wait = |session: &Session, phase| {
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            let s = session.snapshot();
            if s.phase == phase {
                return Ok::<_, anyhow::Error>(s);
            }
            ensure!(
                s.phase != Phase::Fault && Instant::now() < end,
                "离线演练失败 {:?}",
                s.error
            );
            thread::sleep(Duration::from_millis(25));
        }
    };
    // Exercise cache recovery only in a private temporary directory.
    let temp = tempfile::tempdir_in(root.join("temp"))?;
    let (file, guard) = host::prepare(temp.path())?;
    drop(guard);
    fs::write(&file, b"broken")?;
    drop(host::prepare(temp.path())?);
    drop(host::prepare(root)?);
    let session = Session::start(root.into())?;
    let ready = wait(&session, Phase::Ready)?;
    let id = ready.session_id;
    let options = Options {
        features: Default::default(),
        display: Display {
            precise: true,
            shake: 50,
        },
        ..Default::default()
    };
    let mut change = Change {
        trial: None,
        session_id: id.clone(),
        expected_revision: 0,
        options,
        confirmed: false,
    };
    let applied = wait_reply(session.submit(change.clone(), false)?)?;
    ensure!(
        applied.options == options && applied.phase == Phase::Active,
        "演练应用失败"
    );
    ensure!(
        session.submit(change.clone(), false).is_err(),
        "过期写入未拒绝"
    );
    change.expected_revision = applied.revision;
    change.options.self_check = true;
    change.options.pace = 5;
    change.confirmed = true;
    let checked = wait_reply(session.submit(change.clone(), false)?)?;
    ensure!(checked.practice.is_some(), "演练未就绪");
    change.expected_revision = checked.revision;
    change.trial = Some(practice::Edit {
        id: "M04".into(),
        choice: Some(practice::Choice {
            value: 200,
            mode: 0,
        }),
    });
    let enabled = wait_reply(session.submit(change.clone(), false)?)?;
    ensure!(
        enabled
            .practice
            .as_ref()
            .is_some_and(|run| run.settings["M04"].value == 200),
        "未收到演练单项回执"
    );
    change.expected_revision = enabled.revision;
    change.trial.as_mut().unwrap().id = "M25".into();
    ensure!(
        session.submit(change.clone(), false).is_err(),
        "未拒绝目录外编号"
    );
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        let now = session.snapshot();
        let run = now.practice.context("心跳丢失演练状态")?;
        ensure!(
            run.settings.len() == 1 && run.settings.contains_key("M04"),
            "单项拒绝影响已有配置"
        );
        if run.elapsed_ms >= 5000 {
            break;
        }
        ensure!(Instant::now() < end, "演练心跳未推进虚拟时间");
        thread::sleep(Duration::from_millis(25));
    }
    change.trial = None;
    let paused = wait_reply(session.submit(change, true)?)?;
    ensure!(
        paused.phase == Phase::Ready
            && paused.options == Options::default()
            && paused.practice.is_none(),
        "演练恢复失败"
    );
    session.stop(&id)?;
    let done = wait(&session, Phase::Inert)?;
    neo_engine::storage::save(
        &root.join("logs/game-enhancement-smoke.json"),
        &json!({"abi":ABI,"events":done.events,"stopped":true,"restored":done.options==Options::default() && done.practice.is_none(),"practice":true}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn atomic_revision_and_installation_scope() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let display = Display {
            precise: true,
            shake: 20,
        };
        let saved = save_prefs(root, "one", 0, display).unwrap();
        assert!(save_prefs(root, "one", 0, Display::default()).is_err());
        assert_eq!(read_prefs(root, "one").unwrap(), saved);
        assert_eq!(read_prefs(root, "two").unwrap().config_revision, 0);
        assert!(save_prefs(
            root,
            "one",
            1,
            Display {
                shake: 101,
                ..display
            }
        )
        .is_err());
    }
    #[test]
    fn damaged_or_newer_preferences_are_preserved() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let file = prefs_path(root, "one");
        for bad in [
            "bad",
            r#"{"schema":2,"installationId":"one","configRevision":0,"display":{"precise":false,"shake":100}}"#,
        ] {
            neo_engine::storage::write(&file, bad.as_bytes()).unwrap();
            assert!(save_prefs(root, "one", 0, Display::default()).is_err());
            assert_eq!(fs::read_to_string(&file).unwrap(), bad);
        }
    }
    #[cfg(feature = "game-enhancement-embedded")]
    #[test]
    fn bundle_repair_and_read_lock() {
        let dir = tempfile::tempdir().unwrap();
        let (path, file) = host::prepare(dir.path()).unwrap();
        assert!(fs::write(&path, b"bad").is_err());
        drop(file);
        fs::write(&path, b"bad").unwrap();
        assert!(host::prepare(dir.path()).is_ok());
    }

    #[test]
    fn risk_policy_blocks_only_unverified_real_environment() {
        assert_eq!(risk_policy(&[], false).level, "ok");
        assert_eq!(risk_policy(&[], true).level, "caution");
        assert_eq!(risk_policy(&["BepInEx"], false).level, "caution");
        let blocked = risk_policy(&["PortableLethe", "BepInEx"], true);
        assert_eq!(blocked.level, "blocked");
        assert_eq!(blocked.reasons, vec!["unverified_loader"]);
        // Unknown network state is never silently treated as offline.
        assert_eq!(risk_policy(&[], true).reasons, vec!["online_unverified"]);
    }

    #[test]
    fn audit_log_only_accepts_identifier_tokens() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        audit_security(root, "input_auto");
        audit_security(root, "raw_key=65");
        audit_security(root, "account:123");
        audit(root, "line\ninjected");
        let text = fs::read_to_string(root.join("logs/game-enhancement/offline.log")).unwrap();
        assert!(text.contains("input_auto"));
        assert!(!text.contains("raw_key"));
        assert!(!text.contains("account"));
        assert!(!text.contains("injected"));
    }

    #[test]
    fn offline_change_allows_no_security_options() {
        let mut options = Options::default();
        options.security.input.mode = 1;
        assert!(options.valid());
        assert!(options.has_security());
        let mut change = Change {
            trial: None,
            session_id: "s".into(),
            expected_revision: 0,
            options,
            confirmed: true,
        };
        // The offline path checks features/mods/security equality directly;
        // the shared Change::allowed gate still requires confirmation.
        change.confirmed = false;
        assert!(!change.allowed(&Options::default()));
        change.confirmed = true;
        assert!(change.allowed(&Options::default()));
        assert_ne!(change.options.security, Security::default());
    }
}