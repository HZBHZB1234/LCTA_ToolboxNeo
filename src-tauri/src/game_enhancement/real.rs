//! Real game session supervision: explicit consent, resolver gate, restricted
//! remote loading, named-pipe control loop, heartbeat/lease and status file.
//! The offline demo session remains a separate code path in `session.rs`.
#![cfg(windows)]
use super::inject::{self, ProcessIdentity};
use super::*;
use neo_game_enhancement::attach::{
    attach_status_name, pipe_name, stop_event_name, AttachPayload, ATTACH_SCHEMA,
    DEFAULT_BIND_TIMEOUT_MS, DEFAULT_LEASE_TIMEOUT_MS, DEFAULT_READY_TIMEOUT_MS,
};
use neo_game_enhancement::pipe::{PipeServer, StopEvent};
use neo_game_enhancement::resolve::{resolve_default, Resolution, ResolveError};
use std::io::ErrorKind;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const STATUS_SCHEMA: u32 = 1;
pub const CONTROL_SCHEMA: u32 = 1;
pub const CONSENT_SCHEMA: u32 = 1;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RealConsent {
    pub schema: u32,
    pub installation_id: String,
    pub enabled: bool,
}

pub fn consent_path(root: &Path, installation_id: &str) -> PathBuf {
    root.join("database/game-enhancement")
        .join(installation_id)
        .join("real-consent.json")
}

pub fn read_consent(root: &Path, installation_id: &str) -> Result<RealConsent> {
    let file = consent_path(root, installation_id);
    if !file
        .try_exists()
        .map_err(|_| anyhow!("无法检查真实会话许可"))?
    {
        return Ok(RealConsent {
            schema: CONSENT_SCHEMA,
            installation_id: installation_id.into(),
            enabled: false,
        });
    }
    let p: RealConsent = fs::read(&file)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .context("真实会话许可损坏，已保留原文件")?;
    ensure!(
        p.schema == CONSENT_SCHEMA && p.installation_id == installation_id,
        "真实会话许可版本或内容无效"
    );
    Ok(p)
}

pub fn set_consent_for(root: &Path, installation_id: &str, enabled: bool) -> Result<RealConsent> {
    let consent = RealConsent {
        schema: CONSENT_SCHEMA,
        installation_id: installation_id.to_string(),
        enabled,
    };
    neo_engine::storage::save(&consent_path(root, installation_id), &consent)
        .map_err(|_| anyhow!("无法保存真实会话许可"))?;
    Ok(consent)
}

pub fn set_consent(root: &Path, enabled: bool) -> Result<RealConsent> {
    let (_, id) = installation(root)?;
    set_consent_for(root, &id, enabled)
}

pub fn consent_enabled(root: &Path, game_dir: &Path) -> bool {
    let id = super::installation_id(&game_dir.to_string_lossy());
    read_consent(root, &id).map(|c| c.enabled).unwrap_or(false)
}

pub fn status_path(root: &Path) -> PathBuf {
    root.join("logs/game-enhancement/real-session.json")
}

pub fn control_path(root: &Path) -> PathBuf {
    root.join("database/game-enhancement/real-control.json")
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RealStatusFile {
    #[serde(default)]
    pub installation_id: String,
    #[serde(default)]
    pub receipts: std::collections::BTreeMap<String, neo_game_enhancement::display::Receipt>,
    #[serde(default)]
    pub mods: neo_game_enhancement::display::ModStatus,
    #[serde(default)]
    pub security: neo_game_enhancement::display::SecurityStatus,
    #[serde(default)]
    pub notice: Option<String>,
    #[serde(skip)]
    panel: neo_game_enhancement::display::Panel,
    pub schema: u32,
    pub session_id: String,
    pub phase: Phase,
    pub stage: String,
    pub revision: u32,
    pub seq: u32,
    pub events: u32,
    pub options: Options,
    pub error: Option<String>,
    pub detail: Option<String>,
    pub active: bool,
    pub updated_at: u64,
    pub attach_code: Option<u32>,
    pub last_request_id: Option<String>,
    pub last_request_ok: Option<bool>,
    pub last_request_error: Option<String>,
}

impl RealStatusFile {
    fn new(session_id: String) -> Self {
        Self {
            receipts: Default::default(),
            mods: Default::default(),
            security: Default::default(),
            notice: None,
            panel: Default::default(),
            installation_id: String::new(),
            schema: STATUS_SCHEMA,
            session_id,
            phase: Phase::Loading,
            stage: "preflight".into(),
            revision: 0,
            seq: 0,
            events: 0,
            options: Options::default(),
            error: None,
            detail: None,
            active: false,
            updated_at: now_ms(),
            attach_code: None,
            last_request_id: None,
            last_request_ok: None,
            last_request_error: None,
        }
    }
    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            practice: None,
            feedback: Some(neo_game_enhancement::Feedback {
                receipts: self.receipts.clone(),
                panel: self.panel.clone(),
                mods: self.mods.clone(),
                security: self.security.clone(),
            }),
            session_id: self.session_id.clone(),
            phase: self.phase,
            seq: self.seq,
            revision: self.revision,
            options: self.options,
            events: self.events,
            error: self.error.clone().or_else(|| self.detail.clone()),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RealView {
    pub session_id: String,
    pub phase: Phase,
    pub stage: String,
    pub revision: u32,
    pub seq: u32,
    pub events: u32,
    pub options: Options,
    pub error: Option<String>,
    pub detail: Option<String>,
    pub notice: Option<String>,
    pub active: bool,
    pub updated_at: u64,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn read_status(root: &Path) -> Option<RealStatusFile> {
    let bytes = fs::read(status_path(root)).ok()?;
    let mut status: RealStatusFile = serde_json::from_slice(&bytes).ok()?;
    if status.schema != STATUS_SCHEMA {
        return None;
    }
    if (status.active || status.phase == Phase::Loading)
        && now_ms().abs_diff(status.updated_at) > if status.active { 5500 } else { 120000 }
    {
        status.active = false;
        status.phase = Phase::Fault;
        status.error = Some("stale_status".into());
        status.options = Options::default();
    }
    if status.active && matches!(status.phase, Phase::Active) {
        if let Ok(bytes) = fs::read(panel_path(root)) {
            if let Ok((sid, seq, panel)) =
                serde_json::from_slice::<(String, u32, neo_game_enhancement::display::Panel)>(
                    &bytes,
                )
            {
                if sid == status.session_id && seq == status.seq {
                    status.panel = panel;
                }
            }
        }
    }
    Some(status)
}

fn panel_path(root: &Path) -> PathBuf {
    root.join("cache/game-enhancement/live-panel.json")
}
fn write_status(root: &Path, status: &mut RealStatusFile) {
    status.updated_at = now_ms();
    let path = panel_path(root);
    if status.active && status.phase == Phase::Active && status.panel != Default::default() {
        let _ = neo_engine::storage::save(&path, &(&status.session_id, status.seq, &status.panel));
    } else if path.is_file() {
        let _ = fs::remove_file(path);
    }
    if matches!(status.phase, Phase::Fault | Phase::Inert) {
        status.options = Options::default();
    }
    let _ = neo_engine::storage::save(&status_path(root), status);
}

pub fn view(root: &Path) -> Option<RealView> {
    read_status(root).map(|s| RealView {
        session_id: s.session_id,
        phase: s.phase,
        stage: s.stage,
        revision: s.revision,
        seq: s.seq,
        events: s.events,
        options: s.options,
        error: s.error,
        detail: s.detail,
        notice: s.notice,
        active: s.active,
        updated_at: s.updated_at,
    })
}

pub fn session_snapshot(root: &Path) -> Option<Snapshot> {
    read_status(root).map(|s| s.snapshot())
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RealControl {
    schema: u32,
    session_id: String,
    request_id: String,
    kind: String,
    expected_revision: u32,
    options: Options,
}

fn write_control(root: &Path, control: &RealControl) {
    let _ = neo_engine::storage::save(&control_path(root), control);
}

fn take_control(root: &Path) -> Option<RealControl> {
    let path = control_path(root);
    let bytes = fs::read(&path).ok()?;
    let _ = fs::remove_file(&path);
    let control: RealControl = serde_json::from_slice(&bytes).ok()?;
    (control.schema == CONTROL_SCHEMA).then_some(control)
}

fn wait_for_request(root: &Path, session_id: &str, request_id: &str) -> Result<Snapshot, String> {
    let deadline = Instant::now() + Duration::from_millis(2600);
    loop {
        if let Some(status) = read_status(root) {
            if status.session_id != session_id {
                return Err("会话已更换".into());
            }
            if status.last_request_id.as_deref() == Some(request_id) {
                if status.last_request_ok == Some(true) {
                    return Ok(status.snapshot());
                }
                return Err(status
                    .last_request_error
                    .unwrap_or_else(|| "请求被拒绝".into()));
            }
            if !status.active && matches!(status.phase, Phase::Inert | Phase::Fault) {
                return Err("真实会话已结束".into());
            }
        }
        if Instant::now() >= deadline {
            return Err("未收到确认，请刷新状态".into());
        }
        thread::sleep(Duration::from_millis(25));
    }
}

/// Submits apply/pause to a running real session through the supervisor's
/// small control file and waits for the resulting snapshot.
pub fn submit_control(
    root: &Path,
    session_id: &str,
    expected_revision: u32,
    options: Options,
    pause: bool,
    request_id: String,
) -> Result<Snapshot, String> {
    let status = read_status(root).ok_or("无活动真实会话")?;
    if !status.active {
        return Err("无活动真实会话".into());
    }
    if status.session_id != session_id {
        return Err("会话已更换".into());
    }
    if !matches!(status.phase, Phase::Ready | Phase::Active) {
        return Err("真实会话尚未就绪".into());
    }
    if status.revision != expected_revision {
        return Err("会话版本已更换，请刷新".into());
    }
    let control = RealControl {
        schema: CONTROL_SCHEMA,
        session_id: session_id.into(),
        request_id: request_id.clone(),
        kind: if pause {
            "pause".into()
        } else {
            "apply".into()
        },
        expected_revision,
        options: if pause { Options::default() } else { options },
    };
    write_control(root, &control);
    wait_for_request(root, session_id, &request_id)
}

/// Emergency stop: directly sets the independent stop event, then waits
/// briefly for the supervisor status update. Works even when the control
/// pipeline is blocked.
pub fn stop_session(root: &Path, session_id: &str) -> Result<Snapshot, String> {
    let status = read_status(root).ok_or("无活动真实会话")?;
    if status.session_id != session_id {
        return Err("会话已更换".into());
    }
    if matches!(status.phase, Phase::Inert | Phase::Fault) {
        return Ok(status.snapshot());
    }
    let event = StopEvent::open(&stop_event_name(session_id)).map_err(|_| "急停事件不可用")?;
    event.set().map_err(|_| "无法置位急停事件")?;
    let deadline = Instant::now() + Duration::from_millis(1500);
    loop {
        if let Some(status) = read_status(root) {
            if status.session_id == session_id && !status.active {
                return Ok(status.snapshot());
            }
        }
        if Instant::now() >= deadline {
            let mut stop = status.snapshot();
            stop.phase = Phase::Stopping;
            stop.seq = stop.seq.wrapping_add(1);
            return Ok(stop);
        }
        thread::sleep(Duration::from_millis(25));
    }
}

pub struct SupervisorHandle {
    exited: Arc<AtomicBool>,
    join: Option<thread::JoinHandle<()>>,
}

impl SupervisorHandle {
    /// Signals game exit and waits for the supervisor to write its final
    /// status. The supervisor loop uses bounded waits so this returns quickly.
    pub fn finish(mut self) {
        self.exited.store(true, Ordering::SeqCst);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

impl Drop for SupervisorHandle {
    fn drop(&mut self) {
        self.exited.store(true, Ordering::SeqCst);
    }
}

/// Starts the real supervisor only if the user explicitly enabled real
/// loading for this installation. Never called for smoke/fixture launches.
pub fn spawn_if_enabled(
    root: PathBuf,
    game_dir: PathBuf,
    game_exe: PathBuf,
    pid: u32,
) -> Option<SupervisorHandle> {
    if !consent_enabled(&root, &game_dir) {
        return None;
    }
    let exited = Arc::new(AtomicBool::new(false));
    let flag = exited.clone();
    let join = thread::Builder::new()
        .name("neo-game-real".into())
        .spawn(move || run_supervisor(root, game_dir, game_exe, pid, flag))
        .ok()?;
    Some(SupervisorHandle {
        exited,
        join: Some(join),
    })
}

fn stage_for_phase(phase: Phase) -> &'static str {
    match phase {
        Phase::Loading => "waiting_init",
        Phase::Ready => "ready",
        Phase::Active => "active",
        Phase::Stopping => "stopping",
        Phase::Inert => "inert",
        Phase::Fault => "fault",
    }
}

fn update_from_snapshot(status: &mut RealStatusFile, snap: &Snapshot) {
    let feedback = snap.feedback.clone().unwrap_or_default();
    status.receipts = feedback.receipts;
    status.panel = feedback.panel;
    status.mods = feedback.mods;
    status.security = feedback.security;
    status.phase = snap.phase;
    status.stage = stage_for_phase(snap.phase).into();
    status.revision = snap.revision;
    status.seq = snap.seq;
    status.events = snap.events;
    status.options = snap.options;
    if snap.error.is_some() {
        status.error = snap.error.clone();
        status.stage = "fault".into();
    }
}

fn fail_status(
    root: &Path,
    status: &mut RealStatusFile,
    code: &str,
    detail: String,
    attach_code: Option<u32>,
) {
    status.phase = Phase::Fault;
    status.stage = "fault".into();
    status.error = Some(code.into());
    status.detail = Some(detail);
    status.active = false;
    status.attach_code = attach_code;
    write_status(root, status);
    audit(root, "real_failed");
}

/// Real-session panel self-check: when enabled, a fault receipt on any
/// currently requested modification or security module triggers one automatic
/// pause (all options return to defaults). Pure so it can be unit tested.
pub(super) fn auto_pause_reason(
    options: &Options,
    receipts: &std::collections::BTreeMap<String, neo_game_enhancement::display::Receipt>,
) -> Option<&'static str> {
    if !options.security.panel_check {
        return None;
    }
    if options
        .mods
        .enabled_ids()
        .into_iter()
        .chain(options.security.enabled_ids())
        .any(|id| receipts.get(id).is_some_and(|row| row.error.is_some()))
    {
        return Some("auto_pause_receipt_error");
    }
    None
}

struct PendingRequest {
    request_id: String,
    kind: String,
    expected_options: Options,
    prev_revision: u32,
    sent_at: Instant,
}

fn pending_ok(pending: &PendingRequest, snap: &Snapshot) -> bool {
    match pending.kind.as_str() {
        "apply" => {
            snap.phase == Phase::Active
                && snap.options == pending.expected_options
                && snap.revision == pending.prev_revision.wrapping_add(1)
        }
        "pause" => {
            snap.phase == Phase::Ready
                && snap.options == Options::default()
                && snap.revision == pending.prev_revision.wrapping_add(1)
        }
        "stop" => matches!(snap.phase, Phase::Inert | Phase::Fault | Phase::Stopping),
        _ => false,
    }
}

fn finish_pending(
    status: &mut RealStatusFile,
    pending: PendingRequest,
    ok: bool,
    error: Option<&str>,
) {
    status.last_request_id = Some(pending.request_id);
    status.last_request_ok = Some(ok);
    status.last_request_error = error.map(str::to_owned);
}

fn run_supervisor(
    root: PathBuf,
    game_dir: PathBuf,
    game_exe: PathBuf,
    pid: u32,
    exited: Arc<AtomicBool>,
) {
    let session_id = uuid::Uuid::new_v4().to_string();
    let mut status = RealStatusFile::new(session_id.clone());
    status.installation_id = super::installation_id(&game_dir.to_string_lossy());
    write_status(&root, &mut status);
    if !cfg!(feature = "game-enhancement-embedded") {
        fail_status(
            &root,
            &mut status,
            "native_unavailable",
            "当前构建未嵌入原生宿主".into(),
            None,
        );
        return;
    }
    let cache_dir = root.join("cache/game-enhancement/exports");
    let resolution = resolve_default(&game_dir, Some(&cache_dir), false);
    if !resolution.callable {
        let code = match &resolution.error {
            Some(ResolveError::BuildUnknown) | None => "build_unknown",
            Some(ResolveError::PairingDigestMismatch { .. }) => "export_mismatch",
            Some(other) => other.code_name(),
        };
        let detail = resolution
            .error
            .as_ref()
            .map(|e| e.to_string())
            .unwrap_or_default();
        fail_status(&root, &mut status, code, detail, None);
        return;
    }
    let payload = match build_payload(&resolution, &session_id, &game_dir) {
        Ok(payload) => payload,
        Err(error) => {
            fail_status(&root, &mut status, "resolve_failed", error, None);
            return;
        }
    };
    let identity = match ProcessIdentity::capture_pid(pid, &game_exe) {
        Ok(identity) => identity,
        Err(error) => {
            fail_status(&root, &mut status, error.code(), error.to_string(), None);
            return;
        }
    };
    let (dll_path, _dll_guard) = match super::host::prepare(&root) {
        Ok(pair) => pair,
        Err(error) => {
            fail_status(
                &root,
                &mut status,
                "native_prepare_failed",
                format!("{error:#}"),
                None,
            );
            return;
        }
    };
    let pipe = pipe_name(&session_id);
    let stop = stop_event_name(&session_id);
    let server = match PipeServer::create(&pipe) {
        Ok(server) => server,
        Err(error) => {
            fail_status(
                &root,
                &mut status,
                "pipe_create_failed",
                error.to_string(),
                None,
            );
            return;
        }
    };
    let stop_event = match StopEvent::create(&stop) {
        Ok(event) => event,
        Err(error) => {
            fail_status(
                &root,
                &mut status,
                "stop_event_create_failed",
                error.to_string(),
                None,
            );
            return;
        }
    };
    status.phase = Phase::Loading;
    status.stage = "loading".into();
    write_status(&root, &mut status);
    audit(&root, "real_loading");
    let injected = inject::inject_and_attach(
        &identity,
        &dll_path,
        &payload,
        &pipe,
        &stop,
        DEFAULT_BIND_TIMEOUT_MS + 3000,
    );
    if let Err(error) = injected {
        let attach_code = match &error {
            inject::InjectError::AttachRejected(code) => Some(*code),
            _ => None,
        };
        let code = match &error {
            inject::InjectError::AttachRejected(_) => "attach_rejected",
            _ => error.code(),
        };
        let detail = match &error {
            inject::InjectError::AttachRejected(code) => {
                format!("{} ({})", attach_status_name(*code), code)
            }
            _ => error.to_string(),
        };
        fail_status(&root, &mut status, code, detail, attach_code);
        return;
    }
    status.stage = "binding".into();
    write_status(&root, &mut status);
    // Accept the DLL control connection with a bounded polling loop.
    let accept_deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if exited.load(Ordering::SeqCst) {
            status.phase = Phase::Inert;
            status.stage = "exited".into();
            status.error = Some("game_exited".into());
            write_status(&root, &mut status);
            return;
        }
        match server.connect(150) {
            Ok(()) => break,
            Err(error) if error.kind() == ErrorKind::TimedOut => {
                if Instant::now() >= accept_deadline {
                    fail_status(
                        &root,
                        &mut status,
                        "handshake_timeout",
                        "宿主控制线程未连接".into(),
                        None,
                    );
                    return;
                }
            }
            Err(error) => {
                fail_status(
                    &root,
                    &mut status,
                    "pipe_connect_failed",
                    error.to_string(),
                    None,
                );
                return;
            }
        }
    }
    let hello = Request {
        abi: ABI,
        session_id: session_id.clone(),
        seq: 1,
        revision: 0,
        command: Command::Hello,
    };
    if let Err(error) = server.write_frame(&hello, 1000) {
        fail_status(
            &root,
            &mut status,
            "handshake_failed",
            error.to_string(),
            None,
        );
        return;
    }
    let handshake_deadline = Instant::now() + Duration::from_secs(3);
    let mut latest: Snapshot = loop {
        match server.read_frame::<Snapshot>(300) {
            Ok(snap) => {
                if snap.session_id != session_id {
                    fail_status(
                        &root,
                        &mut status,
                        "handshake_failed",
                        "会话标识不符".into(),
                        None,
                    );
                    return;
                }
                break snap;
            }
            Err(error) if error.kind() == ErrorKind::TimedOut => {
                if exited.load(Ordering::SeqCst) || Instant::now() >= handshake_deadline {
                    fail_status(
                        &root,
                        &mut status,
                        "handshake_timeout",
                        "未收到宿主握手快照".into(),
                        None,
                    );
                    return;
                }
            }
            Err(error) => {
                fail_status(
                    &root,
                    &mut status,
                    "handshake_failed",
                    error.to_string(),
                    None,
                );
                return;
            }
        }
    };
    status.active = true;
    update_from_snapshot(&mut status, &latest);
    write_status(&root, &mut status);
    audit(&root, "real_ready_host");
    let mut seq: u32 = 1;
    let mut last_tx = Instant::now();
    let mut last_rx = Instant::now();
    let mut pending: Option<PendingRequest> = None;
    let mut stop_requested = false;
    let mut stop_sent_at: Option<Instant> = None;
    let mut stop_sent = false;
    loop {
        if exited.load(Ordering::SeqCst) {
            status.active = false;
            status.phase = if matches!(latest.phase, Phase::Inert | Phase::Fault) {
                latest.phase
            } else {
                Phase::Inert
            };
            status.stage = "exited".into();
            status.error = Some("game_exited".into());
            write_status(&root, &mut status);
            audit(&root, "real_exited");
            return;
        }
        if stop_event.is_set(0) {
            stop_requested = true;
        }
        // Read any pending snapshot/unsolicited state update.
        match server.read_frame::<Snapshot>(100) {
            Ok(snap) => {
                if snap.session_id != session_id {
                    fail_status(
                        &root,
                        &mut status,
                        "protocol_error",
                        "会话标识不符".into(),
                        None,
                    );
                    return;
                }
                latest = snap;
                last_rx = Instant::now();
                if let Some(current) = pending.take() {
                    if pending_ok(&current, &latest) {
                        let was_stop = current.kind == "stop";
                        finish_pending(&mut status, current, true, None);
                        if was_stop {
                            stop_sent = true;
                        }
                    } else if current.sent_at.elapsed() > Duration::from_millis(700)
                        || matches!(latest.phase, Phase::Inert | Phase::Fault)
                    {
                        let error = if matches!(latest.phase, Phase::Inert | Phase::Fault) {
                            "session_stopped"
                        } else {
                            "rejected_or_timeout"
                        };
                        finish_pending(&mut status, current, false, Some(error));
                    } else {
                        pending = Some(current);
                    }
                }
                update_from_snapshot(&mut status, &latest);
                write_status(&root, &mut status);
                if matches!(latest.phase, Phase::Inert | Phase::Fault) {
                    if let Some(current) = pending.take() {
                        finish_pending(&mut status, current, true, None);
                    }
                    status.active = false;
                    status.phase = latest.phase;
                    status.stage = stage_for_phase(latest.phase).into();
                    if latest.error.is_some() {
                        status.error = latest.error.clone();
                    }
                    write_status(&root, &mut status);
                    audit(&root, "real_stopped");
                    return;
                }
            }
            Err(error) if error.kind() == ErrorKind::TimedOut => {}
            Err(_) => {
                if exited.load(Ordering::SeqCst) {
                    status.active = false;
                    status.phase = Phase::Inert;
                    status.stage = "exited".into();
                    status.error = Some("game_exited".into());
                } else {
                    status.active = false;
                    status.phase = Phase::Fault;
                    status.stage = "fault".into();
                    status.error = Some("pipe_disconnected".into());
                }
                write_status(&root, &mut status);
                audit(&root, "real_fault");
                return;
            }
        }
        // Panel self-check: on a fault receipt of an enabled module, send a
        // Pause once so the session returns to defaults.
        if pending.is_none()
            && !stop_requested
            && status.notice.is_none()
            && matches!(latest.phase, Phase::Active)
        {
            let reason = latest
                .feedback
                .as_ref()
                .and_then(|f| auto_pause_reason(&latest.options, &f.receipts));
            if let Some(reason) = reason {
                seq = seq.wrapping_add(1).max(1);
                let request = Request {
                    abi: ABI,
                    session_id: session_id.clone(),
                    seq,
                    revision: latest.revision,
                    command: Command::Pause,
                };
                if server.write_frame(&request, 500).is_ok() {
                    last_tx = Instant::now();
                    status.notice = Some(reason.into());
                    write_status(&root, &mut status);
                    audit(&root, "auto_pause");
                    pending = Some(PendingRequest {
                        request_id: format!("auto:{reason}"),
                        kind: "pause".into(),
                        expected_options: Options::default(),
                        prev_revision: latest.revision,
                        sent_at: Instant::now(),
                    });
                }
            }
        }
        // Process one control-file request while idle.
        if pending.is_none() && !stop_requested {
            if let Some(control) = take_control(&root) {
                if control.session_id == session_id && status.active {
                    if control.expected_revision != latest.revision
                        || !matches!(latest.phase, Phase::Ready | Phase::Active)
                    {
                        status.last_request_id = Some(control.request_id);
                        status.last_request_ok = Some(false);
                        status.last_request_error = Some("stale_revision".into());
                        write_status(&root, &mut status);
                    } else {
                        let command = match control.kind.as_str() {
                            "apply" => Command::Apply(control.options),
                            "pause" => Command::Pause,
                            "stop" => Command::Stop,
                            _ => Command::Heartbeat,
                        };
                        let kind = control.kind.clone();
                        if kind == "apply" || kind == "pause" {
                            status.notice = None;
                        }
                        let expected_options = if kind == "apply" {
                            control.options
                        } else {
                            Options::default()
                        };
                        seq = seq.wrapping_add(1).max(1);
                        let request = Request {
                            abi: ABI,
                            session_id: session_id.clone(),
                            seq,
                            revision: latest.revision,
                            command,
                        };
                        if server.write_frame(&request, 1000).is_err() {
                            status.last_request_id = Some(control.request_id);
                            status.last_request_ok = Some(false);
                            status.last_request_error = Some("pipe_write_failed".into());
                            write_status(&root, &mut status);
                            status.active = false;
                            status.phase = Phase::Fault;
                            status.error = Some("pipe_disconnected".into());
                            write_status(&root, &mut status);
                            return;
                        }
                        last_tx = Instant::now();
                        pending = Some(PendingRequest {
                            request_id: control.request_id,
                            kind,
                            expected_options,
                            prev_revision: latest.revision,
                            sent_at: Instant::now(),
                        });
                    }
                }
            }
        }
        if let Some(current) = pending.take() {
            if current.sent_at.elapsed() > Duration::from_millis(700) {
                let error = if matches!(latest.phase, Phase::Inert | Phase::Fault) {
                    "session_stopped"
                } else {
                    "rejected_or_timeout"
                };
                finish_pending(&mut status, current, false, Some(error));
                write_status(&root, &mut status);
            } else {
                pending = Some(current);
            }
        }
        // Independent stop path: send one Stop command and wait a bounded
        // time for the DLL's final snapshot.
        if stop_requested && pending.is_none() && !stop_sent {
            seq = seq.wrapping_add(1).max(1);
            let request = Request {
                abi: ABI,
                session_id: session_id.clone(),
                seq,
                revision: latest.revision,
                command: Command::Stop,
            };
            let _ = server.write_frame(&request, 500);
            last_tx = Instant::now();
            stop_sent_at = Some(Instant::now());
            stop_sent = true;
        }
        if let Some(sent_at) = stop_sent_at {
            if sent_at.elapsed() > Duration::from_millis(1500) {
                status.active = false;
                status.phase = Phase::Inert;
                status.stage = "inert".into();
                status.error = Some("stop_unconfirmed".into());
                write_status(&root, &mut status);
                audit(&root, "real_stop_unconfirmed");
                return;
            }
        }
        // Heartbeat roughly once per second while idle.
        if pending.is_none() && !stop_requested && last_tx.elapsed() > Duration::from_millis(800) {
            seq = seq.wrapping_add(1).max(1);
            let request = Request {
                abi: ABI,
                session_id: session_id.clone(),
                seq,
                revision: latest.revision,
                command: Command::Heartbeat,
            };
            if server.write_frame(&request, 500).is_err() {
                status.active = false;
                status.phase = Phase::Fault;
                status.stage = "fault".into();
                status.error = Some("pipe_disconnected".into());
                write_status(&root, &mut status);
                return;
            }
            last_tx = Instant::now();
        }
        // Host-side stale detection: the DLL lease is ~3s; if we receive
        // nothing for five seconds treat the channel as lost.
        if last_rx.elapsed() > Duration::from_millis(5000) {
            status.active = false;
            status.phase = Phase::Fault;
            status.stage = "fault".into();
            status.error = Some("heartbeat_timeout".into());
            write_status(&root, &mut status);
            audit(&root, "real_fault");
            return;
        }
    }
}

fn build_payload(
    resolution: &Resolution,
    session_id: &str,
    game_dir: &Path,
) -> Result<AttachPayload, String> {
    let identity = &resolution.identity;
    let payload = AttachPayload {
        schema: ATTACH_SCHEMA,
        session_id: session_id.to_string(),
        build: neo_game_enhancement::attach::AttachBuildIdentity {
            ga_sha256: identity.ga_sha256.clone(),
            up_sha256: identity.up_sha256.clone(),
            canonical_sha256: identity.canonical_sha256.clone(),
            pairing_digest: identity.pairing_digest.clone(),
            parser_version: identity.parser_version,
            strategy: identity.strategy,
            export_count: identity.export_count,
            reference_count: identity.reference_count,
            canonical_count: identity.canonical_count,
        },
        mapping: resolution.mapping.clone(),
        expected_game_dir: game_dir.to_string_lossy().into_owned(),
        bind_timeout_ms: DEFAULT_BIND_TIMEOUT_MS,
        ready_timeout_ms: DEFAULT_READY_TIMEOUT_MS,
        lease_timeout_ms: DEFAULT_LEASE_TIMEOUT_MS,
    };
    payload.validate()?;
    Ok(payload)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_panel_is_separate_expires_and_clears() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut s = RealStatusFile::new("demo".into());
        s.active = true;
        s.phase = Phase::Active;
        s.panel.exploration = Some("visible_sample".into());
        write_status(root, &mut s);
        assert!(!fs::read_to_string(status_path(root))
            .unwrap()
            .contains("visible_sample"));
        assert_eq!(read_status(root).unwrap().panel, s.panel);
        s.updated_at = 0;
        neo_engine::storage::save(&status_path(root), &s).unwrap();
        let expired = read_status(root).unwrap();
        assert_eq!(expired.phase, Phase::Fault);
        assert_eq!(expired.panel, Default::default());
        s.active = false;
        s.phase = Phase::Inert;
        write_status(root, &mut s);
        assert!(!panel_path(root).exists());
    }
    #[test]
    fn consent_is_installation_scoped_and_defaults_off() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let game = root.join("game");
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join("LimbusCompany.exe"), b"x").unwrap();
        let (_dir, id) = {
            let path = game.to_string_lossy().into_owned();
            (
                std::path::PathBuf::from(&path),
                super::super::installation_id(&path),
            )
        };
        assert!(!read_consent(root, &id).unwrap().enabled);
        assert!(!consent_enabled(root, &game));
        let saved = set_consent_for(root, &id, true).unwrap();
        assert!(saved.enabled);
        assert_eq!(saved.installation_id, id);
        assert!(consent_enabled(root, &game));
        assert!(consent_path(root, &id).is_file());
        // Corruption is rejected without overwriting the file.
        fs::write(consent_path(root, &id), b"bad").unwrap();
        assert!(read_consent(root, &id).is_err());
        assert_eq!(fs::read(consent_path(root, &id)).unwrap(), b"bad");
        // Different installation is unaffected.
        assert!(read_consent(root, "other").is_ok());
    }

    #[test]
    fn status_roundtrip_and_clear_offline_priority() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut status = RealStatusFile::new("sess".into());
        status.phase = Phase::Active;
        status.stage = "active".into();
        status.revision = 2;
        status.options = Options {
            features: Default::default(),
            display: Display {
                precise: true,
                shake: 10,
            },
            pace: 1,
            self_check: true,
            mods: Default::default(),
            security: Default::default(),
        };
        status.active = true;
        write_status(root, &mut status);
        let read = read_status(root).unwrap();
        assert_eq!(read.revision, 2);
        assert_eq!(read.snapshot().phase, Phase::Active);
        let view = view(root).unwrap();
        assert_eq!(view.session_id, "sess");
        assert!(view.active);
        assert!(view.updated_at > 0);
        // Corrupted or schema-mismatched status is ignored.
        fs::write(status_path(root), b"{}").unwrap();
        assert!(read_status(root).is_none());
        let mut bad = status.clone();
        bad.schema = 99;
        neo_engine::storage::save(&status_path(root), &bad).unwrap();
        assert!(read_status(root).is_none());
    }

    #[test]
    fn supervisor_requires_consent_and_reports_fault_without_game_files() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let game = root.join("game");
        fs::create_dir_all(&game).unwrap();
        let id = super::super::installation_id(&game.to_string_lossy());
        // Disabled by default: no thread, no status file.
        assert!(spawn_if_enabled(
            root.to_path_buf(),
            game.clone(),
            game.join("LimbusCompany.exe"),
            424242,
        )
        .is_none());
        assert!(read_status(root).is_none());
        set_consent_for(root, &id, true).unwrap();
        let handle = spawn_if_enabled(
            root.to_path_buf(),
            game.clone(),
            game.join("LimbusCompany.exe"),
            424242,
        )
        .expect("consent enabled must spawn supervisor");
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(status) = read_status(root) {
                if status.phase == Phase::Fault && !status.active {
                    assert!(
                        if cfg!(feature = "game-enhancement-embedded") {
                            matches!(
                                status.error.as_deref(),
                                Some("io") | Some("image") | Some("build_unknown")
                            )
                        } else {
                            status.error.as_deref() == Some("native_unavailable")
                        },
                        "unexpected supervisor error: {:?}",
                        status.error
                    );
                    assert!(status.attach_code.is_none());
                    break;
                }
            }
            if Instant::now() >= deadline {
                panic!("supervisor did not write a fault status");
            }
            thread::sleep(Duration::from_millis(10));
        }
        handle.finish();
    }

    #[test]
    fn control_file_roundtrip_and_stale_revision() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut status = RealStatusFile::new("sess".into());
        status.phase = Phase::Ready;
        status.active = true;
        write_status(root, &mut status);
        let control = RealControl {
            schema: CONTROL_SCHEMA,
            session_id: "sess".into(),
            request_id: "req1".into(),
            kind: "pause".into(),
            expected_revision: 0,
            options: Options::default(),
        };
        write_control(root, &control);
        assert!(control_path(root).is_file());
        let taken = take_control(root).unwrap();
        assert_eq!(taken.request_id, "req1");
        assert!(!control_path(root).exists());
        // Wrong revision is rejected before writing anything.
        let err =
            submit_control(root, "sess", 9, Options::default(), true, "req2".into()).unwrap_err();
        assert!(err.contains("版本"));
        // Wrong session is rejected.
        assert!(submit_control(root, "other", 0, Options::default(), true, "r".into()).is_err());

        // A background fake supervisor acknowledges the request and updates status.
        let root2 = root.to_path_buf();
        let worker = thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(2);
            loop {
                if let Some(control) = take_control(&root2) {
                    let mut status = read_status(&root2).unwrap();
                    status.last_request_id = Some(control.request_id);
                    status.last_request_ok = Some(true);
                    status.last_request_error = None;
                    status.revision += 1;
                    status.phase = Phase::Ready;
                    write_status(&root2, &mut status);
                    return;
                }
                if Instant::now() >= deadline {
                    return;
                }
                thread::sleep(Duration::from_millis(10));
            }
        });
        let applied =
            submit_control(root, "sess", 0, Options::default(), true, "req3".into()).unwrap();
        assert_eq!(applied.revision, 1);
        worker.join().unwrap();
    }

    #[test]
    fn self_check_auto_pauses_on_enabled_fault_receipts() {
        use std::collections::BTreeMap;
        let mut receipts = BTreeMap::new();
        receipts.insert(
            "M04".to_string(),
            neo_game_enhancement::display::Receipt {
                hits: 0,
                error: Some("method_not_found".into()),
                value: None,
            },
        );
        receipts.insert("X01".to_string(), Default::default());
        let mut options = Options::default();
        // Self-check off: no automatic pause.
        assert_eq!(super::auto_pause_reason(&options, &receipts), None);
        options.security.panel_check = true;
        // No modification enabled: the M04 fault is irrelevant.
        assert_eq!(super::auto_pause_reason(&options, &receipts), None);
        options.mods.damage_dealt = Some(200);
        assert_eq!(
            super::auto_pause_reason(&options, &receipts),
            Some("auto_pause_receipt_error")
        );
        // A security receipt fault also triggers the pause.
        receipts.insert(
            "X01".to_string(),
            neo_game_enhancement::display::Receipt {
                hits: 0,
                error: Some("module_not_loaded".into()),
                value: None,
            },
        );
        let mut clean = Options::default();
        clean.security.panel_check = true;
        clean.security.input.mode = 1;
        assert_eq!(
            super::auto_pause_reason(&clean, &receipts),
            Some("auto_pause_receipt_error")
        );
        // Clean receipts never pause.
        receipts.insert("X01".to_string(), Default::default());
        assert_eq!(
            super::auto_pause_reason(&clean, &receipts),
            None
        );
    }
}