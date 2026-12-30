//! Desktop wire format for the eight game_enhancement_* commands.
//! Every success returns Page. The wrapper is camelCase. Options, drafts,
//! ApplyRequest, Feedback and catalog entries keep the shared crate's wire
//! keys (including snake_case). A rejected command returns Error. A stop
//! always returns the page so the caller can inspect individual stopErrors.
//! The UI syncs only edited controls. A revocation invalidates queued edits.
//! state, preflight, stop, clear_safety take no arguments. Save accepts
//! {draft, revocation, gameDir} or {realEnabled, gameDir?} for consent.
//! Apply takes {request: ApplyRequest}, pause {paused}, hotkey {enabled?}.
//! Read session.active only when connected/paused. restoreReceived means
//! that a terminal snapshot was received, not that restoration succeeded.

mod environment;
mod hotkey;
mod inject;
mod pipe;
mod session;
mod settings;
#[cfg(test)]
mod tests;

use environment::{Environment, Game, Probe};
use neo_game_enhancement::{
    load_mods, load_security, ApplyRequest, DisplayId, FieldError, ModDescriptor, Options,
    OptionsDraft, SecurityData, SKILL_ZOOM_ON_PERCENT,
};
use neo_portable_lethe::Readiness;
use serde::Serialize;
use session::{Client, Operation, Phase, Session};
use settings::{Consent, Preferences};
use std::{path::PathBuf, sync::Arc, time::Duration};
use tokio::sync::Mutex;

#[derive(Clone, Debug, Serialize)]
pub(crate) struct Error {
    code: &'static str,
    message: String,
    fields: Vec<FieldError>,
    status: Option<u32>,
}

impl Error {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            fields: vec![],
            status: None,
        }
    }
    fn storage(e: impl std::fmt::Display) -> Self {
        Self::new("storage", format!("游戏增强设置读写失败：{e}"))
    }
    fn worker(e: impl std::fmt::Display) -> Self {
        Self::new("worker", format!("后台任务失败：{e}"))
    }
    fn validation(fields: Vec<FieldError>) -> Self {
        Self {
            fields,
            ..Self::new("validation", "请检查输入值和本次确认")
        }
    }
    fn not_ready() -> Self {
        Self::new("not_ready", "尚未连接游戏，请检查许可和会话状态")
    }
}

#[derive(Serialize)]
struct DisplayItem {
    id: DisplayId,
    title: &'static str,
    description: &'static str,
}

fn display_item(id: DisplayId) -> DisplayItem {
    use DisplayId::*;
    let (title, description) = match id {
        E01 => ("精确胜率", "显示更精确的胜率。"),
        E02 => ("画面震动", "震动强度为 0% 至 100%，100% 为原始强度。"),
        E03 => ("锁定技能镜头", "锁定技能演出时的镜头缩放。"),
        E04 => ("技能镜头缩放", "可设为 0% 至 150%，关闭时使用游戏默认值。"),
        E07 => (
            "隐藏界面",
            "分别隐藏战斗界面、状态、拼点、总伤害和演出边框。",
        ),
        E08 => ("解除自动帧率限制", "解除自动帧率限制可能增加设备负载。"),
        M01 => ("自动跳过剧情", "启用后可能错过剧情内容。"),
    };
    DisplayItem {
        id,
        title,
        description,
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Page {
    environment: Environment,
    real_enabled: bool,
    revocation: u64,
    saved: Options,
    session: Session,
    hotkey: hotkey::Status,
    mods: Vec<ModDescriptor>,
    security: SecurityData,
    enhancements: Vec<DisplayItem>,
    skill_zoom_on_percent: i32,
    hints: [&'static str; 3],
    errors: Vec<Error>,
}

type Response = Result<Page, Error>;

struct Manager {
    database: PathBuf,
    prefs: Preferences,
    consent: Consent,
    errors: Vec<Error>,
    env: Environment,
    exe: Option<PathBuf>,
    game: Option<Game>,
    client: Option<Client>,
    idle: Session,
    revocation: u64,
    scanned: bool,
}

impl Manager {
    fn new(database: PathBuf) -> Self {
        let mut errors = vec![];
        let prefs = Preferences::read(&database).unwrap_or_else(|e| {
            errors.push(e);
            Preferences::default()
        });
        let consent = Consent::read(&database).unwrap_or_else(|e| {
            errors.push(e);
            Consent::default()
        });
        Self {
            database,
            prefs,
            consent,
            errors,
            env: Environment::default(),
            exe: None,
            game: None,
            client: None,
            idle: Session::default(),
            revocation: 0,
            scanned: false,
        }
    }

    fn enabled(&self) -> bool {
        self.consent.permits(self.exe.as_deref())
    }
    fn session(&self) -> Session {
        self.client
            .as_ref()
            .map(Client::snapshot)
            .unwrap_or_else(|| self.idle.clone())
    }

    async fn disconnect(&mut self, emergency: bool) {
        if let Some(client) = self.client.take() {
            self.idle = client.stop(emergency).await;
        }
    }

    async fn reconcile(&mut self, probe: &Probe, env: Environment) {
        let changed = self.game != probe.game || self.exe != probe.exe;
        if changed {
            self.disconnect(false).await;
            self.game = probe.game.clone();
            self.exe = probe.exe.clone();
            if self.game.is_some() || self.idle.phase != Phase::Stopped {
                self.idle = Session::default();
            }
        }
        self.env = env;
        self.scanned = true;
        self.sync_client().await;
    }

    // Keep failed clients as records for this process identity. Periodic checks
    // never retry a failed session or replay an action.
    async fn sync_client(&mut self) {
        if !self.enabled() {
            self.disconnect(false).await;
            if self.idle.phase != Phase::Stopped {
                self.idle.error = None;
                self.idle.phase = if self.game.is_some() {
                    Phase::WaitingConsent
                } else {
                    Phase::NotRunning
                };
            }
            return;
        }
        let Some(game) = &self.game else { return };
        if self.client.is_some() {
            return;
        }
        let Some(dll) = &self.env.native_path else {
            self.idle
                .fail(Error::new("native_missing", "未找到 neo_game_native.dll"));
            return;
        };
        // Reuse the background monitor. The user can stay on the mode picker
        // indefinitely without starting a connection deadline or a stop channel.
        self.idle = Session::default();
        match &self.env.readiness {
            Some(Ok(Readiness::Missing)) => self.idle.phase = Phase::WaitingForLoader,
            Some(Ok(Readiness::Pending)) => self.idle.phase = Phase::WaitingForMode,
            Some(Ok(Readiness::Ready | Readiness::Independent)) => {
                self.client = Some(Client::start(game.clone(), dll.clone()));
            }
            Some(Err(e)) => self.idle.fail(e.clone()),
            None => self
                .idle
                .fail(Error::new("process_check", "无法确认游戏进程")),
        }
    }

    async fn revoke(&mut self) -> Result<(), Error> {
        self.revocation += 1;
        self.disconnect(false).await;
        self.consent.set(&self.database, None)
    }

    fn check_grant(&self, started: u64) -> Result<(), Error> {
        if self.revocation != started {
            return Err(Error::new("grant_cancelled", "许可已被撤销，请重新确认"));
        }
        Ok(())
    }

    // A global stop may have happened while the webview was still editing.
    fn check_edit(&self, revocation: Option<u64>, dir: Option<&str>) -> Result<(), Error> {
        if revocation != Some(self.revocation) || dir != Some(self.env.game_dir.as_str()) {
            return Err(Error::new(
                "edits_cancelled",
                "连接状态已变化，本次更改已取消",
            ));
        }
        Ok(())
    }

    fn persist(&mut self, next: Preferences) -> Result<(), Error> {
        next.save(&self.database)?;
        self.prefs = next;
        Ok(())
    }

    async fn save(
        &mut self,
        draft: OptionsDraft,
        real_enabled: Option<bool>,
        game_dir: Option<String>,
    ) -> Result<(), Error> {
        let options = self
            .prefs
            .options
            .merge_draft(&draft)
            .map_err(Error::validation)?;
        if real_enabled == Some(true)
            && (self.exe.is_none() || game_dir.as_ref() != Some(&self.env.game_dir))
        {
            return Err(Error::new(
                "installation_changed",
                "请预检并确认当前游戏目录后再授权",
            ));
        }
        if real_enabled == Some(false) {
            self.revoke().await?;
        }
        self.persist(Preferences {
            options,
            ..self.prefs
        })?;
        if real_enabled == Some(true) {
            self.consent.set(&self.database, self.exe.as_deref())?;
        }
        Ok(())
    }

    async fn emergency(&mut self) {
        self.revocation += 1;
        if self.client.is_none() {
            self.idle.error = None;
        }
        self.disconnect(true).await;
        self.idle.phase = Phase::Stopped;
        self.idle.active = None;
        self.prefs.options.mods = Default::default();
        self.prefs.options.security = Default::default();
        for error in [
            self.consent.set(&self.database, None),
            self.prefs.save(&self.database),
        ]
        .into_iter()
        .filter_map(Result::err)
        {
            if !self
                .idle
                .stop_errors
                .iter()
                .any(|e| e.message == error.message)
            {
                self.idle.stop_errors.push(error);
            }
        }
    }
}

struct Service {
    root: PathBuf,
    scan: Mutex<Probe>,
    manager: Arc<Mutex<Manager>>,
    hotkey: hotkey::Hotkey,
}

pub(crate) struct Desktop(Arc<Service>);

impl Desktop {
    pub fn new(root: PathBuf, monitor: bool) -> Self {
        let manager = Manager::new(root.join("database/game-enhancement"));
        let enabled = manager.prefs.hotkey_enabled && monitor;
        let manager = Arc::new(Mutex::new(manager));
        let target = Arc::downgrade(&manager);
        let hotkey = hotkey::Hotkey::start(enabled, move || {
            if let Some(manager) = target.upgrade() {
                tauri::async_runtime::spawn(async move { manager.lock().await.emergency().await });
            }
        });
        let service = Arc::new(Service {
            root,
            scan: Mutex::new(Probe::default()),
            manager,
            hotkey,
        });
        if monitor {
            let weak = Arc::downgrade(&service);
            tauri::async_runtime::spawn(async move {
                while let Some(service) = weak.upgrade() {
                    if let Err(e) = service.refresh(false).await {
                        service.manager.lock().await.env.errors = vec![e];
                    }
                    drop(service);
                    tokio::time::sleep(Duration::from_secs(2)).await;
                }
            });
        }
        Self(service)
    }
}

impl Service {
    async fn refresh(&self, force: bool) -> Result<(), Error> {
        // Hashing and process enumeration never hold the session/stop lock.
        let mut scan = self.scan.lock().await;
        let mut probe = scan.clone();
        let root = self.root.clone();
        let database = root.join("database/game-enhancement");
        let (next, env) = tokio::task::spawn_blocking(move || {
            let env = probe.scan(&root, &database, force);
            (probe, env)
        })
        .await
        .map_err(Error::worker)?;
        *scan = next;
        self.manager.lock().await.reconcile(&scan, env).await;
        Ok(())
    }

    async fn page(&self) -> Response {
        let mods = load_mods().map_err(Error::storage)?;
        let security = load_security().map_err(Error::storage)?;
        let state = self.manager.lock().await;
        Ok(Page {
            environment: state.env.clone(),
            real_enabled: state.enabled(),
            revocation: state.revocation,
            saved: state.prefs.options,
            session: state.session(),
            hotkey: self.hotkey.status(),
            mods,
            security,
            enhancements: DisplayId::ALL.iter().copied().map(display_item).collect(),
            skill_zoom_on_percent: SKILL_ZOOM_ON_PERCENT,
            hints: [
                "许可仅适用于当前游戏安装。启用后会在游戏运行时尝试连接，不会启动游戏。",
                "设置更改后自动生效，可能影响账号和存档。一次性操作需单独确认。",
                "急停会撤销许可并关闭修改和安全项。请检查还原回执，一次性动作可能无法撤回。",
            ],
            errors: state.errors.clone(),
        })
    }

    async fn execute(&self, op: Operation) -> Response {
        let sender = {
            let manager = self.manager.lock().await;
            let session = manager.session();
            if !manager.enabled() || !matches!(session.phase, Phase::Connected | Phase::Paused) {
                return Err(session.error.unwrap_or_else(Error::not_ready));
            }
            manager
                .client
                .as_ref()
                .ok_or_else(Error::not_ready)?
                .commands
                .clone()
        };
        session::execute(sender, op).await?;
        self.page().await
    }
}

#[tauri::command]
pub(crate) async fn game_enhancement_state(state: tauri::State<'_, Desktop>) -> Response {
    if !state.0.manager.lock().await.scanned {
        state.0.refresh(false).await?;
    }
    state.0.page().await
}

#[tauri::command]
pub(crate) async fn game_enhancement_preflight(state: tauri::State<'_, Desktop>) -> Response {
    state.0.refresh(true).await?;
    state.0.page().await
}

#[tauri::command]
pub(crate) async fn game_enhancement_save(
    state: tauri::State<'_, Desktop>,
    draft: Option<OptionsDraft>,
    revocation: Option<u64>,
    real_enabled: Option<bool>,
    game_dir: Option<String>,
) -> Response {
    let service = &state.0;
    let started = if real_enabled == Some(true) {
        let epoch = service.manager.lock().await.revocation;
        service.refresh(false).await?;
        Some(epoch)
    } else {
        None
    };
    let mut manager = service.manager.lock().await;
    if let Some(epoch) = started {
        manager.check_grant(epoch)?;
    }
    if draft.is_some() {
        manager.check_edit(revocation, game_dir.as_deref())?;
    }
    manager
        .save(draft.unwrap_or_default(), real_enabled, game_dir)
        .await?;
    manager.sync_client().await;
    drop(manager);
    service.page().await
}

#[tauri::command]
pub(crate) async fn game_enhancement_apply(
    state: tauri::State<'_, Desktop>,
    request: ApplyRequest,
) -> Response {
    state.0.execute(Operation::Apply(request)).await
}

#[tauri::command]
pub(crate) async fn game_enhancement_pause(
    state: tauri::State<'_, Desktop>,
    paused: bool,
) -> Response {
    state.0.execute(Operation::Pause(paused)).await
}

#[tauri::command]
pub(crate) async fn game_enhancement_stop(state: tauri::State<'_, Desktop>) -> Response {
    state.0.manager.lock().await.emergency().await;
    state.0.page().await
}

#[tauri::command]
pub(crate) async fn game_enhancement_clear_safety(state: tauri::State<'_, Desktop>) -> Response {
    let service = &state.0;
    let mut manager = service.manager.lock().await;
    let mut next = manager.prefs;
    next.options.security = Default::default();
    manager.persist(next)?;
    let phase = manager.session().phase;
    // Paused and failed sessions reject Apply. Do not resume them implicitly.
    if matches!(phase, Phase::Paused | Phase::Failed) {
        manager.revoke().await?;
    }
    if phase == Phase::Connected {
        drop(manager);
        return service.execute(Operation::Clear).await;
    }
    manager.idle.clear_feedback();
    drop(manager);
    service.page().await
}

#[tauri::command]
pub(crate) async fn game_enhancement_hotkey(
    state: tauri::State<'_, Desktop>,
    enabled: Option<bool>,
) -> Response {
    if let Some(enabled) = enabled {
        let mut manager = state.0.manager.lock().await;
        let next = Preferences {
            hotkey_enabled: enabled,
            ..manager.prefs
        };
        manager.persist(next)?;
        state.0.hotkey.set(enabled).await?;
    }
    state.0.page().await
}
