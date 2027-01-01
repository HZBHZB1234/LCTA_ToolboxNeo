//! One dedicated thread owns the session, token rotation, custody and the
//! Windows client mutex. Neither passwords nor session data enter Neo's jobs.
use crate::storage::{crypt_with_entropy, find_game, plain, read, save, write};
use anyhow::{anyhow, bail, ensure, Context, Result};
use neo_engine::stamp;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs,
    path::PathBuf,
    time::{Duration, Instant},
};
use uuid::Uuid;
use zeroize::Zeroizing;

mod api;
mod browser;
pub mod desktop;
mod steam;
mod store;
#[cfg(test)]
mod tests;
pub use steam::child_main;

fn now() -> u64 {
    (stamp() / 1000) as u64
}
fn required<'a>(v: &'a Value, k: &str) -> Result<&'a str> {
    v[k].as_str()
        .filter(|s| !s.is_empty())
        .context("镜之种响应缺少必要字段")
}
#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "camelCase", deny_unknown_fields)]
pub enum Request {
    Init,
    State,
    Refresh,
    Credentials,
    Diagnose,
    Steam,
    Browser { provider: String },
    Workbench,
    Finish,
    Logout,
    Cancel,
    Password { account: String, password: String },
    Register { account: String, password: String },
    Reauth { interrupt: bool },
    Delete { account: String, confirm: bool },
    Preference { key: String, on: bool },
    Disconnect,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
struct Game {
    has_binding: bool,
    auth_provider: Option<String>,
    can_auto_renew: bool,
    masked_game_uid: Option<String>,
    session_status: Option<String>,
    last_verified_at: Option<String>,
    session_game_version: Option<String>,
    current_game_version: Option<String>,
    session_version_outdated: bool,
    automation_paused: bool,
    pause_reasons: Vec<String>,
}
impl Game {
    fn provider(&self) -> &str {
        self.auth_provider.as_deref().unwrap_or("steam")
    }
    fn status(&self) -> &str {
        self.session_status.as_deref().unwrap_or("NONE")
    }
    fn recoverable(&self) -> bool {
        matches!(self.status(), "EXPIRING" | "EXPIRED")
    }
    fn can_renew_now(&self) -> bool {
        self.has_binding
            && matches!(self.provider(), "google" | "apple")
            && self.can_auto_renew
            && self.recoverable()
            && !self.pause_reasons.iter().any(|r| r == "ADMIN")
    }
    fn can_resume(&self, owned: bool) -> bool {
        self.automation_paused
            && self.status() == "ACTIVE"
            && (self.pause_reasons.iter().any(|r| r == "CUSTODY")
                || (owned && self.pause_reasons.is_empty()))
    }
}
struct Client {
    store: store::Store,
    api: api::Api,
    prefs: Value,
    custody: Value,
    compatible: bool,
    initialized: bool,
    account: String,
    game: Game,
    stale: bool,
    pending: Option<(Zeroizing<String>, String)>,
    pending_provider: Option<String>,
    browser: Option<browser::BrowserWait>,
    next_sync: u64,
    closed: Option<Instant>,
    notified: bool,
    error: String,
    note: String,
    last_tick: Instant,
}
impl Client {
    fn new(store: store::Store) -> Result<Self> {
        let prefs = store.load("appsettings.json")?;
        let custody = store.load("custody.json")?;
        Ok(Self {
            store,
            api: api::Api::new()?,
            prefs,
            custody,
            compatible: false,
            initialized: false,
            account: String::new(),
            game: Game::default(),
            stale: false,
            pending: None,
            pending_provider: None,
            browser: None,
            next_sync: 0,
            closed: None,
            notified: false,
            error: String::new(),
            note: String::new(),
            last_tick: Instant::now(),
        })
    }
    fn signed(&self) -> bool {
        !self.api.access.is_empty()
    }
    fn hosting(&self) -> bool {
        self.prefs["custody_enabled"].as_bool().unwrap_or(true)
    }
    fn onboarded(&self) -> bool {
        self.prefs["onboarding_completed"] == true
    }
    fn phase(&self) -> &'static str {
        if self.pending.is_some() {
            "register"
        } else if !self.signed() {
            "login"
        } else if !self.onboarded() {
            "welcome"
        } else {
            "session"
        }
    }
    fn state(&self) -> Value {
        let processes = steam::processes().ok();
        let uid = self
            .pending
            .as_ref()
            .map(|p| p.1.as_str())
            .or(self.game.masked_game_uid.as_deref());
        json!({
            "phase": self.phase(), "account": self.account, "uid": uid, "game": self.game,
            "providers": self.api.providers, "pendingProvider":self.pending_provider,
            "browser": self.browser.as_ref().map(|b|b.public_state()),
            "stale": self.stale, "connected": self.api.latency.is_some(),
            "latency": self.api.latency, "compatible": self.compatible,
            "running": processes.map(|p|p.0), "steam": processes.map(|p|p.1),
            "installed": steam::dll().is_ok(),
            "settings": {
                "hosting": self.hosting(), "auto": self.prefs["auto_reauth"]==true,
                "minimize": self.prefs["minimize_to_tray"]==true,
                "start": store::autostart(), "reduced": self.prefs["reduce_motion"]==true
            },
            "error":self.error, "note":self.note
        })
    }
    fn set(&mut self, key: &str, value: Value) -> Result<()> {
        let mut prefs = self.prefs.clone();
        prefs[key] = value;
        save(&self.store.dir.join("appsettings.json"), &prefs)?;
        self.prefs = prefs;
        Ok(())
    }
    fn capabilities(&mut self) -> Result<()> {
        self.compatible = false;
        self.api.capabilities()?;
        self.compatible = true;
        Ok(())
    }
    fn restore(&mut self) -> Result<()> {
        self.initialized = true;
        self.capabilities()?;
        if self.store.refresh()?.is_some() {
            self.renew()?;
            self.sync()?;
        }
        Ok(())
    }
    fn forget(&mut self) -> Result<()> {
        self.api.forget();
        self.pending_provider = None;
        self.browser = None;
        self.pending = None;
        self.account.clear();
        self.game = Game::default();
        self.note.clear();
        self.notified = false;
        self.stale = false;
        self.closed = None;
        self.custody = json!({});
        self.store.clear()?;
        self.persist_custody()
    }
    fn renew(&mut self) -> Result<()> {
        if let Err(e) = self.api.renew(&self.store) {
            if matches!(
                api::code(&e),
                "UNAUTHENTICATED" | "REFRESH_TOKEN_REVOKED" | "REFRESH_TOKEN_EXPIRED"
            ) {
                self.forget()?;
            }
            return Err(e);
        }
        Ok(())
    }
    fn auth(&mut self) -> Result<()> {
        ensure!(self.signed(), "请先登录镜之种");
        if now() + 60 >= self.api.expiry {
            self.renew()?
        }
        Ok(())
    }
    fn sync(&mut self) -> Result<()> {
        self.next_sync = now() + 60;
        self.stale = true;
        self.auth()?;
        let data = match self.api.send("/me", None, None) {
            Err(e) if api::code(&e) == "UNAUTHENTICATED" => {
                self.renew()?;
                self.api.send("/me", None, None)?
            }
            other => other?,
        };
        let me = &data["me"];
        let name = required(&me["account"], "account_name")?;
        let game: Game =
            serde_json::from_value(me["game_account"].clone()).context("游戏账号信息无效")?;
        if let Some(routes) = me["capabilities_hint"]["enabled_routes"]
            .as_array()
            .filter(|r| !r.is_empty())
        {
            self.api.invalidate = routes.iter().any(|v| v == "/me/game-session/invalidate");
        }
        self.account = name.to_owned();
        self.game = game;
        self.stale = false;
        Ok(())
    }
    fn login(&mut self, response: &Value) -> Result<()> {
        self.api.install(&self.store, response)?;
        self.pending_provider = None;
        self.pending = None;
        self.game = Game::default();
        self.account.clear();
        self.notified = false;
        self.closed = None;
        self.sync()?;
        self.recovered()
    }
    fn challenge(&mut self, scope: &str, session: &steam::Session) -> Result<Value> {
        if required(&self.prefs, "client_installation_id").is_err() {
            self.set("client_installation_id", json!(Uuid::new_v4().to_string()))?;
        }
        let body = json!({
            "flow_scope":scope,
            "client_installation_id":self.prefs["client_installation_id"]
        });
        let data = self.api.send("/session-challenges", Some(body), None)?;
        let c = &data["challenge"];
        let path = if scope == "FIRST_BINDING" {
            "/game-sessions/verify"
        } else {
            "/auth/session-login"
        };
        let body = json!({
            "challenge_id": required(c,"challenge_id")?,
            "challenge": required(c,"challenge")?,
            "session_payload": session
        });
        self.api.send(path, Some(body), None)
    }
    fn steam(&mut self, interrupt: bool) -> Result<()> {
        if !self.compatible {
            self.capabilities()?
        }
        let signed = self.signed();
        if signed {
            ensure!(self.game.provider() == "steam", "请使用原绑定方式");
            self.auth()?
        }
        let session = steam::acquire(&mut self.api, interrupt && signed)?;
        if signed {
            let proof = self.api.send("/auth/session-proofs", None, None)?;
            self.api.send(
                "/me/game-session/refresh",
                Some(json!({"session_payload":session})),
                Some(required(&proof["session_proof"], "proof")?),
            )?;
            self.sync()?;
            return self.recovered();
        }
        if !signed {
            let data = self.challenge("FIRST_BINDING", &session)?;
            let check = &data["verification"];
            if !check["has_binding"].as_bool().context("缺少绑定状态")? {
                let token =
                    required(check, "binding_token").context("已验证游戏身份，当前未开放注册")?;
                self.pending_provider = Some("steam".into());
                self.pending = Some((
                    Zeroizing::new(token.to_owned()),
                    required(check, "masked_game_uid")?.into(),
                ));
                return Ok(());
            }
        }
        let result = self.challenge("SESSION_LOGIN", &session)?;
        self.login(&result)
    }
    fn credentials(&mut self, account: String, password: String, register: bool) -> Result<()> {
        let password = Zeroizing::new(password);
        let account = account.trim();
        ensure!(
            !self.signed() && self.pending.is_some() == register,
            "当前登录状态已改变"
        );
        ensure!(
            !account.is_empty()
                && !password.is_empty()
                && account.len() <= 64
                && password.len() <= 4096,
            "请检查账号和密码长度"
        );
        if !self.compatible {
            self.capabilities()?
        }
        let mut body = json!({"account_name":account,"password":password.as_str()});
        let path = if let Some((token, _)) = &self.pending {
            ensure!(
                account.len() >= 3
                    && account
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
                    && password.chars().count() >= 8,
                "请检查注册账号格式和密码长度"
            );
            body["binding_token"] = json!(token.as_str());
            "/accounts/complete-binding"
        } else {
            "/auth/password-login"
        };
        let response = match self.api.send(path, Some(body), None) {
            Err(e)
                if register
                    && matches!(
                        api::code(&e),
                        "BINDING_CONFLICT"
                            | "UID_PROOF_UNAVAILABLE"
                            | "STATE_CONFLICT"
                            | "FEATURE_NOT_AVAILABLE"
                            | "BINDING_REQUIRED"
                    ) =>
            {
                self.pending = None;
                self.pending_provider = None;
                if matches!(api::code(&e), "FEATURE_NOT_AVAILABLE" | "BINDING_REQUIRED") {
                    bail!("当前服务暂未开放此方式注册，请稍后重试。");
                }
                bail!("本次绑定已失效或账号状态已改变，请用原登录方式重新验证。");
            }
            Err(e) if register && api::code(&e) == "VALIDATION_FAILED" => {
                bail!("请检查注册信息。若账号名已被占用，可换一个名字再试。");
            }
            other => other?,
        };
        let expected = self.pending_provider.clone();
        let expected_uid = self.pending.as_ref().map(|(_, uid)| uid.clone());
        self.login(&response)?;
        if register && matches!(expected.as_deref(), Some("google" | "apple")) {
            ensure!(
                self.game.has_binding
                    && self.game.auth_provider == expected
                    && self.game.masked_game_uid == expected_uid
                    && self.game.automation_paused,
                "注册已提交，尚未确认绑定和暂停状态，请刷新核对。"
            );
        }
        Ok(())
    }
    fn act(&mut self, request: Request) -> Result<()> {
        if self.browser.is_some() && !matches!(request, Request::Cancel | Request::State) {
            bail!("请先完成或取消浏览器授权");
        }
        match request {
            Request::Init if !self.initialized => self.restore()?,
            Request::State | Request::Init => {}
            Request::Refresh if self.signed() => self.sync()?,
            Request::Refresh if self.pending.is_none() => self.restore()?,
            Request::Refresh | Request::Diagnose => self.capabilities()?,
            Request::Password { account, password } => {
                self.credentials(account, password, false)?
            }
            Request::Register { account, password } => self.credentials(account, password, true)?,
            Request::Steam => {
                ensure!(self.phase() == "login", "已登录或正在注册");
                self.steam(false)?;
            }
            Request::Browser { provider } => {
                ensure!(self.phase() == "login", "当前登录状态已改变");
                self.start_browser(&provider, false)?;
            }
            Request::Cancel => {
                self.cancel_browser()?;
                self.pending = None;
                self.pending_provider = None;
            }
            Request::Reauth { interrupt } => {
                ensure!(self.signed(), "请先登录");
                if self.game.provider() == "steam" {
                    self.steam(interrupt)?;
                } else if self.game.can_renew_now() {
                    self.renew_game(interrupt)?;
                } else {
                    self.start_browser(&self.game.provider().to_owned(), interrupt)?;
                }
            }
            Request::Finish => {
                ensure!(self.phase() == "welcome", "当前无需引导");
                self.set("onboarding_completed", json!(true))?;
            }
            Request::Credentials => {
                ensure!(self.signed(), "请先登录");
                self.renew()?;
                self.sync()?;
            }
            Request::Logout => {
                ensure!(self.signed(), "当前未登录");
                let response =
                    self.api
                        .send("/auth/logout", Some(json!({"all_devices":false})), None);
                self.forget()?;
                response.context("已清除本机登录，服务端退出未确认")?;
            }
            Request::Delete { account, confirm } => {
                ensure!(
                    confirm && !account.is_empty() && self.account == account,
                    "请输入完整账号名"
                );
                self.sync()?;
                ensure!(account == self.account, "登录账号已变化");
                let p = self.api.send("/auth/session-proofs", None, None)?;
                self.api.send(
                    "/me/delete",
                    Some(json!({"confirm":true,"acknowledge_irreversible":true,"reason":null})),
                    Some(required(&p["session_proof"], "proof")?),
                )?;
                self.forget()?;
            }
            Request::Preference { key, on } => {
                if key == "start" {
                    store::set_start(on)?;
                    return Ok(());
                }
                let pref = match key.as_str() {
                    "auto" => "auto_reauth",
                    "minimize" => "minimize_to_tray",
                    "hosting" => "custody_enabled",
                    "reduced" => "reduce_motion",
                    _ => bail!("未知设置"),
                };
                self.set(pref, json!(on))?;
                if key == "hosting" {
                    self.closed = None;
                    self.notified = false;
                    self.note.clear();
                }
            }
            Request::Workbench | Request::Disconnect => bail!("不支持的镜之种命令"),
        }
        Ok(())
    }
    fn persist_custody(&self) -> Result<()> {
        save(&self.store.dir.join("custody.json"), &self.custody)
    }
    fn notify_game(&mut self) -> Result<()> {
        self.auth()?;
        let paused = self.game.automation_paused;
        if self.api.invalidate {
            match self.api.send(
                "/me/game-session/invalidate",
                Some(json!({"reason":"GAME_LAUNCHED"})),
                None,
            ) {
                Err(e)
                    if matches!(
                        api::code(&e),
                        "NOT_FOUND" | "FEATURE_NOT_AVAILABLE" | "SESSION_PROOF_REQUIRED"
                    ) =>
                {
                    self.api.invalidate = false
                }
                other => {
                    other?;
                }
            }
        }
        if !self.api.invalidate {
            self.api.send(
                "/me/pause-automation",
                Some(json!({"reason":"custody:GAME_LAUNCHED"})),
                None,
            )?;
        }
        self.notified = true;
        if !paused {
            self.custody["custody_owns_pause"] = json!(true);
            self.persist_custody()?;
        }
        self.sync()
    }
    fn recovered(&mut self) -> Result<()> {
        if self.game.status() != "ACTIVE" || self.stale {
            return Ok(());
        }
        if self.hosting()
            && self
                .game
                .can_resume(self.custody["custody_owns_pause"] == true)
            && !steam::processes()?.0
        {
            self.auth()?;
            self.api.send(
                "/me/resume-automation",
                Some(json!({"reason":"custody:resumed"})),
                None,
            )?;
            self.sync()?;
            ensure!(!self.game.can_resume(false), "托管暂停尚未解除，稍后会重试");
        }
        if !self.game.automation_paused || !self.game.pause_reasons.is_empty() {
            self.custody["custody_owns_pause"] = json!(false);
        }
        self.custody["consecutive_failures"] = json!(0);
        self.custody["last_failure"] = Value::Null;
        self.custody["capability_retry_at"] = Value::Null;
        self.persist_custody()
    }
    fn tick(&mut self) -> Result<()> {
        if self.browser.is_some() {
            if let Err(err) = self.poll_browser() {
                self.error = err.to_string();
            }
            return Ok(());
        }
        if !self.signed() {
            return Ok(());
        }
        let elapsed = self.last_tick.elapsed();
        self.last_tick = Instant::now();
        if elapsed > Duration::from_secs(20) {
            self.closed = None;
        }
        if now() >= self.next_sync {
            self.sync()?;
        }
        if !self.hosting() || !self.onboarded() || self.stale {
            return Ok(());
        }
        let (running, steam) = steam::processes().inspect_err(|_| self.closed = None)?;
        if running {
            self.closed = None;
            self.note = "游戏运行中，已停止自动认证".into();
            if !self.notified && matches!(self.game.status(), "ACTIVE" | "EXPIRING") {
                self.notify_game()?;
            }
            return Ok(());
        }
        self.notified = false;
        let stable = self
            .closed
            .get_or_insert_with(Instant::now)
            .elapsed()
            .as_secs();
        if self.game.status() == "ACTIVE" {
            self.note.clear();
            if self
                .game
                .can_resume(self.custody["custody_owns_pause"] == true)
                && stable >= 60
                && now() + 55 >= self.next_sync
            {
                self.sync()?;
                self.recovered()?;
            }
            return Ok(());
        }
        if self.prefs["auto_reauth"] != true || !self.game.recoverable() {
            self.note.clear();
            return Ok(());
        }
        let retry = retry_at(&self.custody);
        self.note = if stable < 60 {
            format!("游戏退出满 60 秒后重试（还需 {} 秒）", 60 - stable)
        } else if self.custody["last_failure"] == "Terminal" {
            "请手动更新游戏认证".into()
        } else if self.game.provider() != "steam" && !self.game.can_renew_now() {
            "请在浏览器中重新授权".into()
        } else if !steam && self.game.provider() == "steam" {
            "等待 Steam 启动".into()
        } else if now() < retry {
            format!("将在 {} 秒后重试", retry.saturating_sub(now()))
        } else {
            self.sync()?;
            if !self.game.recoverable() {
                return Ok(());
            }
            self.custody["last_attempt_at"] = json!(store::iso(now()));
            self.persist_custody()?;
            let renewal = if self.game.provider() == "steam" {
                self.steam(false)
            } else {
                self.renew_game(false)
            };
            if let Err(e) = renewal {
                let count = self.custody["consecutive_failures"]
                    .as_u64()
                    .unwrap_or(0)
                    .saturating_add(1);
                let kind = match api::code(&e) {
                    "RATE_LIMITED" => "RateLimited",
                    "UID_PROOF_UNAVAILABLE" | "FEATURE_NOT_AVAILABLE" => "ServerCapabilityMissing",
                    "SESSION_REQUIRED" | "SESSION_EXPIRED" => "ReauthRequired",
                    "BINDING_REQUIRED" | "BINDING_CONFLICT" | "FORBIDDEN" | "UNAUTHENTICATED" => {
                        "Terminal"
                    }
                    _ if e.to_string().contains("Steam") => "SteamUnavailable",
                    _ => "Transient",
                };
                self.custody["last_failure"] = json!(kind);
                self.custody["last_failure_at"] = json!(store::iso(now()));
                self.custody["consecutive_failures"] = json!(count);
                if kind == "ServerCapabilityMissing" {
                    self.custody["capability_retry_at"] = json!(store::iso(
                        now() + (600 << count.saturating_sub(1).min(6)).min(21600)
                    ));
                }
                self.persist_custody()?;
                return Err(e);
            }
            "游戏认证已更新".into()
        };
        Ok(())
    }
}

fn retry_at(state: &Value) -> u64 {
    let n = state["consecutive_failures"].as_u64().unwrap_or(0).min(6) as usize;
    let cooldown = [600, 60, 120, 300, 600, 1800, 3600][n];
    let min = match state["last_failure"].as_str() {
        Some("RateLimited") => 300,
        Some("SteamUnavailable") => 900,
        Some("ReauthRequired") => 600,
        _ => 0,
    };
    (store::seconds(&state["last_attempt_at"]) + cooldown.max(min))
        .max(store::seconds(&state["capability_retry_at"]))
}
