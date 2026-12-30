//! Real injected host: readiness gate, state machine, named-pipe control
//! loop and the `NeoGame_AttachV1` entry point.
#![cfg(windows)]
use crate::bindings::{BindError, Il2CppApi, WinModuleResolver};
use crate::events::{EventBus, EventKind};
use crate::hooks::{HookCall, HookError, HookRegistry, HookSubscriber, Phase as HookPhase};
use crate::members::MemberResolver;
use crate::state::StateStore;
use neo_game_enhancement::attach::{
    attach_status_name, format_uuid, read_utf16, AttachPayload, AttachRequestV1, ATTACH_ABI,
    ATTACH_ERR_ALREADY_ATTACHED, ATTACH_ERR_BAD_ABI, ATTACH_ERR_BAD_ARG, ATTACH_ERR_BAD_PAYLOAD,
    ATTACH_ERR_BAD_SIZE, ATTACH_ERR_BIND_INVALID, ATTACH_ERR_BIND_MISSING, ATTACH_ERR_GA_MISSING,
    ATTACH_ERR_GA_PATH, ATTACH_ERR_HOOK_CONFLICT, ATTACH_ERR_INTERNAL, ATTACH_ERR_SESSION_MISMATCH,
    ATTACH_ERR_THREAD, ATTACH_OK,
};
use neo_game_enhancement::pipe::{PipeClient, StopEvent};
use neo_game_enhancement::{Command, Options, Phase as ProtoPhase, Request, Snapshot, ABI};
use std::collections::HashSet;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RealStage {
    WaitingInit,
    InitObserved,
    Ready,
    Active,
    Stopping,
    Inert,
    Fault,
}

impl RealStage {
    pub fn name(self) -> &'static str {
        match self {
            RealStage::WaitingInit => "waiting_init",
            RealStage::InitObserved => "init_observed",
            RealStage::Ready => "ready",
            RealStage::Active => "active",
            RealStage::Stopping => "stopping",
            RealStage::Inert => "inert",
            RealStage::Fault => "fault",
        }
    }
    fn proto(self) -> ProtoPhase {
        match self {
            RealStage::WaitingInit | RealStage::InitObserved => ProtoPhase::Loading,
            RealStage::Ready => ProtoPhase::Ready,
            RealStage::Active => ProtoPhase::Active,
            RealStage::Stopping => ProtoPhase::Stopping,
            RealStage::Inert => ProtoPhase::Inert,
            RealStage::Fault => ProtoPhase::Fault,
        }
    }
}

struct Status {
    stage: RealStage,
    seq: u32,
    revision: u32,
    options: Options,
    error: Option<String>,
    detail: Option<String>,
}

struct InitGate {
    observed: AtomicBool,
    shutdown: Arc<AtomicBool>,
    events: Arc<EventBus>,
}

struct InitSubscriber {
    gate: Arc<InitGate>,
}

impl HookSubscriber for InitSubscriber {
    fn on_phase(&self, call: &HookCall) {
        // HookRegistry only delivers callbacks for the outermost call; a
        // nested/reentrant init call is passed straight to the trampoline.
        if call.phase == HookPhase::Return && !self.gate.observed.swap(true, Ordering::AcqRel) {
            self.gate.events.publish(EventKind::RuntimeInitReturned);
        }
    }
}

struct ShutdownSubscriber {
    gate: Arc<InitGate>,
}

impl HookSubscriber for ShutdownSubscriber {
    fn on_phase(&self, call: &HookCall) {
        if call.phase == HookPhase::Enter && !self.gate.shutdown.swap(true, Ordering::AcqRel) {
            self.gate.events.publish(EventKind::RuntimeStopping);
        }
    }
}

pub struct RealSession {
    pub session_id: String,
    pub pipe_name: String,
    pub stop_event_name: String,
    api: Arc<Il2CppApi>,
    hooks: Arc<HookRegistry>,
    members: Arc<MemberResolver>,
    features: crate::features::Modules,
    state: StateStore,
    events: Arc<EventBus>,
    gate: Arc<InitGate>,
    status: Mutex<Status>,
    dispatch_enabled: AtomicBool,
    stop_latched: AtomicBool,
    ready_timeout_ms: u64,
    lease_timeout_ms: u64,
    started: Instant,
    last_count: AtomicUsize,
    stable_samples: AtomicU32,
}

impl RealSession {
    /// Synchronous part of `NeoGame_AttachV1`. Installs the init observation
    /// hooks and returns without calling any `il2cpp_*` API.
    pub fn start(
        api: Arc<Il2CppApi>,
        payload: &AttachPayload,
        pipe_name: String,
        stop_event_name: String,
    ) -> Result<Arc<Self>, (u32, String)> {
        Self::start_with_identity(
            api,
            payload.session_id.clone(),
            payload.ready_timeout_ms as u64,
            payload.lease_timeout_ms as u64,
            pipe_name,
            stop_event_name,
            Some(payload.build.ga_sha256.clone()),
        )
    }

    pub fn start_with(
        api: Arc<Il2CppApi>,
        session_id: String,
        ready_timeout_ms: u64,
        lease_timeout_ms: u64,
        pipe_name: String,
        stop_event_name: String,
    ) -> Result<Arc<Self>, (u32, String)> {
        Self::start_with_identity(
            api,
            session_id,
            ready_timeout_ms,
            lease_timeout_ms,
            pipe_name,
            stop_event_name,
            None,
        )
    }

    /// Same as `start_with` but binds the optional obfuscation alias table to
    /// the GameAssembly digest reported in the attach payload.
    pub fn start_with_identity(
        api: Arc<Il2CppApi>,
        session_id: String,
        ready_timeout_ms: u64,
        lease_timeout_ms: u64,
        pipe_name: String,
        stop_event_name: String,
        ga_sha256: Option<String>,
    ) -> Result<Arc<Self>, (u32, String)> {
        let events = Arc::new(EventBus::new());
        let gate = Arc::new(InitGate {
            observed: AtomicBool::new(false),
            shutdown: Arc::new(AtomicBool::new(false)),
            events: events.clone(),
        });
        let hooks = Arc::new(HookRegistry::new());
        let mut init_targets: HashSet<usize> = HashSet::new();
        let mut init_source = None;
        let init_entries: [(&str, Option<usize>); 2] = [
            ("il2cpp_init", api.init.map(|f| f as usize)),
            ("il2cpp_init_utf16", api.init_utf16.map(|f| f as usize)),
        ];
        for (source, target) in init_entries {
            let Some(target) = target else { continue };
            if !init_targets.insert(target) {
                continue;
            }
            if let Err(error) = hooks.subscribe(
                target,
                Arc::new(InitSubscriber { gate: gate.clone() }) as Arc<dyn HookSubscriber>,
            ) {
                let _ = hooks.restore_all();
                let code = hook_error_code(&error);
                return Err((code, format!("{source}: {error}")));
            }
            if init_source.is_none() {
                init_source = Some(source);
            }
        }
        if init_targets.is_empty() || init_source.is_none() {
            let _ = hooks.restore_all();
            return Err((ATTACH_ERR_BIND_MISSING, "no init export bound".into()));
        }
        events.set_supported(
            EventKind::RuntimeInitReturned,
            init_source.unwrap_or("il2cpp_init"),
        );
        events.set_supported(EventKind::RuntimeReady, "domain_assemblies");
        events.set_supported(EventKind::ConfigCommitted, "control");
        events.set_supported(EventKind::SessionStopping, "control");
        events.set_supported(EventKind::FeatureFault, "host_state");
        if let Some(shutdown) = api.shutdown {
            let target = shutdown as usize;
            let installed = hooks.subscribe(
                target,
                Arc::new(ShutdownSubscriber { gate: gate.clone() }) as Arc<dyn HookSubscriber>,
            );
            if installed.is_ok() {
                events.set_supported(EventKind::RuntimeStopping, "il2cpp_shutdown");
            }
        }
        let members = Arc::new(MemberResolver::with_build(api.clone(), ga_sha256));
        Ok(Arc::new(Self {
            session_id,
            pipe_name,
            stop_event_name,
            api,
            hooks,
            features: crate::features::Modules::new(events.clone(), gate.shutdown.clone()),
            members,
            state: StateStore::default(),
            events,
            gate,
            status: Mutex::new(Status {
                stage: RealStage::WaitingInit,
                seq: 0,
                revision: 0,
                options: Options::default(),
                error: None,
                detail: None,
            }),
            dispatch_enabled: AtomicBool::new(true),
            stop_latched: AtomicBool::new(false),
            ready_timeout_ms,
            lease_timeout_ms,
            started: Instant::now(),
            last_count: AtomicUsize::new(0),
            stable_samples: AtomicU32::new(0),
        }))
    }

    pub fn events(&self) -> &Arc<EventBus> {
        &self.events
    }

    pub fn members(&self) -> &MemberResolver {
        &self.members
    }

    /// Desensitized alias/structural mapping status for logs and snapshots.
    pub fn mapping_diagnostic(&self) -> String {
        self.members.mapping_diagnostic()
    }

    pub fn state(&self) -> &StateStore {
        &self.state
    }

    pub fn api(&self) -> &Arc<Il2CppApi> {
        &self.api
    }

    pub fn is_init_observed(&self) -> bool {
        self.gate.observed.load(Ordering::Acquire)
    }

    pub fn stop_latched(&self) -> bool {
        self.stop_latched.load(Ordering::Acquire)
    }

    pub fn stage(&self) -> RealStage {
        self.status
            .lock()
            .map(|s| s.stage)
            .unwrap_or(RealStage::Fault)
    }

    pub fn error(&self) -> Option<String> {
        self.status.lock().ok().and_then(|s| s.error.clone())
    }

    pub fn error_detail(&self) -> Option<String> {
        self.status.lock().ok().and_then(|s| s.detail.clone())
    }

    fn stage_is_waiting(&self) -> bool {
        matches!(
            self.stage(),
            RealStage::WaitingInit | RealStage::InitObserved
        )
    }

    /// Timeout check used by the control thread and timeout tests. Returns
    /// true when the session transitioned to `init_unobserved`.
    pub fn tick_timeout(&self) -> bool {
        if self.gate.observed.load(Ordering::Acquire) || self.stop_latched() {
            return false;
        }
        if self.started.elapsed() < Duration::from_millis(self.ready_timeout_ms) {
            return false;
        }
        self.fail("init_unobserved", Some("no il2cpp_init return observed"));
        true
    }

    /// Validates the post-init domain/assembly state and publishes Ready only
    /// after two consecutive stable samples. Never called before the init
    /// hook has observed the outermost original return.
    pub fn try_validate_ready(&self) -> bool {
        if self.stop_latched() {
            return false;
        }
        match self.stage() {
            RealStage::Ready | RealStage::Active => return true,
            RealStage::Stopping | RealStage::Inert | RealStage::Fault => return false,
            RealStage::WaitingInit | RealStage::InitObserved => {}
        }
        if !self.gate.observed.load(Ordering::Acquire) {
            return false;
        }
        // Mark that the init return was observed; probing starts only now.
        {
            let Ok(mut status) = self.status.lock() else {
                return false;
            };
            if status.stage == RealStage::WaitingInit {
                status.stage = RealStage::InitObserved;
            }
        }
        let domain = unsafe { (self.api.domain_get)() };
        if domain.is_null() {
            self.stable_samples.store(0, Ordering::Release);
            self.last_count.store(0, Ordering::Release);
            return false;
        }
        let mut count = 0usize;
        let assemblies = unsafe { (self.api.domain_get_assemblies)(domain, &mut count) };
        if assemblies.is_null() || count == 0 || count > 4096 {
            self.stable_samples.store(0, Ordering::Release);
            self.last_count.store(0, Ordering::Release);
            return false;
        }
        if let Some(image_get_name) = self.api.image_get_name {
            let mut found = false;
            let list = unsafe { std::slice::from_raw_parts(assemblies, count) };
            for assembly in list {
                let image = unsafe { (self.api.assembly_get_image)(*assembly as *const _) };
                if image.is_null() {
                    continue;
                }
                let name = unsafe { image_get_name(image as *mut _) };
                if name.is_null() {
                    continue;
                }
                let name = unsafe { std::ffi::CStr::from_ptr(name) }
                    .to_string_lossy()
                    .to_ascii_lowercase();
                if name.trim_end_matches(".dll") == "assembly-csharp" {
                    found = true;
                    break;
                }
            }
            if !found {
                self.stable_samples.store(0, Ordering::Release);
                self.last_count.store(0, Ordering::Release);
                return false;
            }
        }
        let previous = self.last_count.load(Ordering::Acquire);
        if previous != count {
            self.last_count.store(count, Ordering::Release);
            self.stable_samples.store(1, Ordering::Release);
            return false;
        }
        let stable = self.stable_samples.fetch_add(1, Ordering::AcqRel) + 1;
        if stable < 2 {
            return false;
        }
        if self.stop_latched() {
            return false;
        }
        let Ok(mut status) = self.status.lock() else {
            return false;
        };
        if status.stage != RealStage::InitObserved && status.stage != RealStage::WaitingInit {
            return matches!(status.stage, RealStage::Ready | RealStage::Active);
        }
        status.stage = RealStage::Ready;
        drop(status);
        self.events.publish(EventKind::RuntimeReady);
        true
    }

    pub fn snapshot(&self) -> Snapshot {
        let Ok(mut status) = self.status.lock() else {
            return Snapshot::loading(self.session_id.clone());
        };
        status.seq = status.seq.wrapping_add(1);
        Snapshot {
            practice: None,
            feedback: Some(self.features.feedback()),
            session_id: self.session_id.clone(),
            phase: status.stage.proto(),
            seq: status.seq,
            revision: status.revision,
            options: status.options.clone(),
            events: self.events.total(),
            error: status.error.clone(),
        }
    }

    pub fn apply(&self, options: Options) -> bool {
        if self.stop_latched() || !options.valid() || options.pace != 1 || options.self_check {
            return false;
        }
        let Ok(mut status) = self.status.lock() else {
            return false;
        };
        if !matches!(status.stage, RealStage::Ready | RealStage::Active) {
            return false;
        }
        let Some(next) = status.revision.checked_add(1) else {
            return false;
        };
        status.revision = next;
        self.features
            .configure(&self.hooks, self.members.clone(), options.clone());
        status.options = options;
        status.stage = RealStage::Active;
        drop(status);
        self.events.publish(EventKind::ConfigCommitted);
        true
    }

    pub fn pause(&self) -> bool {
        if self.stop_latched() {
            return false;
        }
        let Ok(mut status) = self.status.lock() else {
            return false;
        };
        if !matches!(status.stage, RealStage::Ready | RealStage::Active) {
            return false;
        }
        let Some(next) = status.revision.checked_add(1) else {
            return false;
        };
        status.revision = next;
        self.features.cancel_mods();
        self.features
            .configure(&self.hooks, self.members.clone(), Options::default());
        status.options = Options::default();
        status.stage = RealStage::Ready;
        drop(status);
        self.events.publish(EventKind::ConfigCommitted);
        true
    }

    /// Latches stop, disables subscriber dispatch (original paths stay
    /// intact), restores owned writes in reverse order and records the error.
    fn latch_stop(&self, code: &str, detail: Option<&str>, fault: bool) {
        if self.stop_latched.swap(true, Ordering::AcqRel) {
            return;
        }
        self.dispatch_enabled.store(false, Ordering::Release);
        let restored = self.features.stop(&self.hooks, self.members.clone());
        self.hooks.set_dispatch_enabled(false);
        let report = self.state.restore_all();
        let restore_incomplete = !restored || !report.complete;
        self.members.invalidate();
        self.events.publish(EventKind::SessionStopping);
        if let Ok(mut status) = self.status.lock() {
            status.stage = if fault {
                RealStage::Fault
            } else {
                RealStage::Inert
            };
            status.error = Some(if restore_incomplete && code != "init_unobserved" {
                "restore_incomplete".to_string()
            } else {
                code.to_string()
            });
            status.detail = detail.map(str::to_owned).or_else(|| {
                restore_incomplete.then(|| {
                    format!(
                        "restored={} skipped={} failed={}",
                        report.restored, report.skipped, report.failed
                    )
                })
            });
            status.options = Options::default();
        }
    }

    pub fn stop(&self, code: &str) {
        self.latch_stop(code, None, false);
    }

    pub fn fail(&self, code: &str, detail: Option<&str>) {
        self.latch_stop(code, detail, true);
    }

    /// Restores the physical hooks; used when AttachV1 fails after session
    /// creation or by tests that must leave test function bytes pristine.
    pub fn abort_start(&self) {
        self.stop_latched.store(true, Ordering::Release);
        self.dispatch_enabled.store(false, Ordering::Release);
        self.hooks.set_dispatch_enabled(false);
        let _ = self.hooks.restore_all();
    }

    /// Test/cleanup helper: physically restore hooks while keeping state.
    pub fn restore_hooks(&self) -> bool {
        self.hooks.set_dispatch_enabled(false);
        self.hooks.restore_all()
    }

    pub fn dispatch_enabled(&self) -> bool {
        self.dispatch_enabled.load(Ordering::Acquire)
    }
}

fn hook_error_code(error: &HookError) -> u32 {
    match error {
        HookError::NullTarget | HookError::NotExecutable => ATTACH_ERR_BIND_INVALID,
        _ => ATTACH_ERR_HOOK_CONFLICT,
    }
}

fn control_loop(session: Arc<RealSession>) {
    let client = match PipeClient::connect(&session.pipe_name, 5000) {
        Ok(client) => client,
        Err(error) => {
            session.fail("pipe_unavailable", Some(&error.to_string()));
            return;
        }
    };
    let stop_event = match StopEvent::open(&session.stop_event_name) {
        Ok(event) => event,
        Err(error) => {
            session.fail("stop_event_unavailable", Some(&error.to_string()));
            return;
        }
    };
    let mut expected_seq: u32 = 0;
    let mut handshaken = false;
    let mut last_frame = Instant::now();
    let connected_at = Instant::now();
    loop {
        if session.stop_latched() {
            let _ = client.write_frame(&session.snapshot(), 500);
            break;
        }
        if stop_event.is_set(0) {
            session.stop("stop_event");
            let _ = client.write_frame(&session.snapshot(), 500);
            break;
        }
        if session.gate.shutdown.load(Ordering::Acquire) {
            session.stop("runtime_shutdown");
            let _ = client.write_frame(&session.snapshot(), 500);
            break;
        }
        if session.is_init_observed() && session.stage_is_waiting() {
            if session.try_validate_ready() && handshaken {
                let _ = client.write_frame(&session.snapshot(), 500);
            }
        }
        if session.tick_timeout() {
            let _ = client.write_frame(&session.snapshot(), 500);
            break;
        }
        match client.read_frame::<Request>(50) {
            Ok(request) => {
                if request.abi != ABI || request.session_id != session.session_id {
                    session.fail("protocol_error", Some("abi or session mismatch"));
                    let _ = client.write_frame(&session.snapshot(), 500);
                    break;
                }
                let expected = expected_seq.wrapping_add(1);
                if request.seq != expected {
                    session.fail("protocol_error", Some("sequence mismatch"));
                    let _ = client.write_frame(&session.snapshot(), 500);
                    break;
                }
                if expected_seq == 0 {
                    if !matches!(request.command, Command::Hello) || request.seq != 1 {
                        session.fail("handshake_required", None);
                        let _ = client.write_frame(&session.snapshot(), 500);
                        break;
                    }
                    handshaken = true;
                } else if matches!(request.command, Command::Hello) {
                    session.fail("protocol_error", Some("duplicate hello"));
                    let _ = client.write_frame(&session.snapshot(), 500);
                    break;
                }
                expected_seq = request.seq;
                last_frame = Instant::now();
                let mut finish = false;
                match request.command {
                    Command::Hello | Command::Heartbeat => {}
                    Command::Apply(options) => {
                        if session
                            .status
                            .lock()
                            .is_ok_and(|s| s.revision == request.revision)
                        {
                            let _ = session.apply(options);
                        }
                    }
                    Command::Pause => {
                        if session
                            .status
                            .lock()
                            .is_ok_and(|s| s.revision == request.revision)
                        {
                            let _ = session.pause();
                        }
                    }
                    Command::Stop => {
                        session.stop("stop_command");
                        finish = true;
                    }
                }
                let snapshot = session.snapshot();
                if client.write_frame(&snapshot, 500).is_err() {
                    session.stop("pipe_disconnected");
                    break;
                }
                if finish {
                    break;
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::TimedOut => {
                if !handshaken
                    && connected_at.elapsed()
                        > Duration::from_millis(session.lease_timeout_ms.max(1000))
                {
                    session.stop("handshake_timeout");
                    break;
                }
                if handshaken
                    && last_frame.elapsed() > Duration::from_millis(session.lease_timeout_ms)
                {
                    session.stop("lease_expired");
                    let _ = client.write_frame(&session.snapshot(), 500);
                    break;
                }
            }
            Err(_) => {
                session.stop("pipe_disconnected");
                break;
            }
        }
    }
}

fn spawn_control_thread(session: Arc<RealSession>) -> Result<(), String> {
    std::thread::Builder::new()
        .name("neo-game-control".into())
        .spawn(move || control_loop(session))
        .map(|_| ())
        .map_err(|e| e.to_string())
}

static REAL: Mutex<Option<Arc<RealSession>>> = Mutex::new(None);
static ATTACHING: AtomicBool = AtomicBool::new(false);

/// `NeoGame_AttachV1(request)` implementation. Returns an `ATTACH_*` code.
/// Never panics; all failures report a stable code.
pub fn attach_entry(request: *const AttachRequestV1) -> u32 {
    if request.is_null() {
        return ATTACH_ERR_BAD_ARG;
    }
    let req = unsafe { *request };
    if req.size != AttachRequestV1::size() {
        return ATTACH_ERR_BAD_SIZE;
    }
    if req.abi != ATTACH_ABI {
        return ATTACH_ERR_BAD_ABI;
    }
    if req.pipe_name_chars == 0
        || req.pipe_name_chars > 1024
        || req.stop_event_chars == 0
        || req.stop_event_chars > 1024
        || req.payload_len == 0
        || req.payload_len > 64 * 1024
        || req.pipe_name_utf16.is_null()
        || req.stop_event_utf16.is_null()
        || req.payload.is_null()
    {
        return ATTACH_ERR_BAD_ARG;
    }
    let Some(pipe_name) = read_utf16(req.pipe_name_utf16, req.pipe_name_chars) else {
        return ATTACH_ERR_BAD_ARG;
    };
    let Some(stop_name) = read_utf16(req.stop_event_utf16, req.stop_event_chars) else {
        return ATTACH_ERR_BAD_ARG;
    };
    if !pipe_name.starts_with(r"\\.\pipe\neo-game-enhancement-") || pipe_name.len() > 240 {
        return ATTACH_ERR_BAD_ARG;
    }
    if !stop_name.starts_with(r"Local\NeoGameEnhancementStop-") || stop_name.len() > 240 {
        return ATTACH_ERR_BAD_ARG;
    }
    let payload_bytes =
        unsafe { std::slice::from_raw_parts(req.payload, req.payload_len as usize) };
    let payload = match AttachPayload::decode(payload_bytes) {
        Ok(payload) => payload,
        Err(_) => return ATTACH_ERR_BAD_PAYLOAD,
    };
    if format_uuid(&req.session_bytes) != payload.session_id {
        return ATTACH_ERR_SESSION_MISMATCH;
    }
    if REAL.lock().map(|slot| slot.is_some()).unwrap_or(false) {
        return ATTACH_ERR_ALREADY_ATTACHED;
    }
    if ATTACHING
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return ATTACH_ERR_ALREADY_ATTACHED;
    }
    let result = attach_after_parse(req, payload, pipe_name, stop_name);
    ATTACHING.store(false, Ordering::Release);
    result
}

fn attach_after_parse(
    _req: AttachRequestV1,
    payload: AttachPayload,
    pipe_name: String,
    stop_name: String,
) -> u32 {
    let start = Instant::now();
    let module = loop {
        if let Some(module) = crate::win::module_handle("GameAssembly.dll") {
            break module;
        }
        if start.elapsed() >= Duration::from_millis(payload.bind_timeout_ms as u64) {
            return ATTACH_ERR_GA_MISSING;
        }
        crate::win::sleep_ms(5);
    };
    let Some(path) = crate::win::module_path(module) else {
        return ATTACH_ERR_GA_PATH;
    };
    if !crate::win::same_directory(&path, &payload.expected_game_dir) {
        return ATTACH_ERR_GA_PATH;
    }
    let resolver = match WinModuleResolver::new(module) {
        Ok(resolver) => resolver,
        Err(_) => return ATTACH_ERR_BIND_INVALID,
    };
    let api = match Il2CppApi::bind(&payload.mapping, &resolver) {
        Ok(api) => api,
        Err(error) => {
            let code = match &error {
                BindError::MappingMissing { .. } | BindError::NoInitExport => {
                    ATTACH_ERR_BIND_MISSING
                }
                BindError::MappingInvalid { reason, .. } => match reason {
                    crate::bindings::ExportError::Missing => ATTACH_ERR_BIND_MISSING,
                    _ => ATTACH_ERR_BIND_INVALID,
                },
            };
            return code;
        }
    };
    if !api.has_callable_init() {
        return ATTACH_ERR_BIND_MISSING;
    }
    let session = match RealSession::start(Arc::new(api), &payload, pipe_name, stop_name) {
        Ok(session) => session,
        Err((code, _detail)) => return code,
    };
    if let Err(_error) = spawn_control_thread(session.clone()) {
        session.abort_start();
        return ATTACH_ERR_THREAD;
    }
    match REAL.lock() {
        Ok(mut slot) => {
            if slot.is_some() {
                session.stop("already_attached");
                return ATTACH_ERR_ALREADY_ATTACHED;
            }
            *slot = Some(session);
            ATTACH_OK
        }
        Err(_) => {
            session.stop("internal_lock");
            ATTACH_ERR_INTERNAL
        }
    }
}

/// Human-readable status name for logging/tests.
pub fn status_name(code: u32) -> &'static str {
    attach_status_name(code)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bindings::tests::{fake_fn_resolver, fake_mapping};
    use neo_game_enhancement::attach::{
        pipe_name as make_pipe_name, stop_event_name as make_stop_name, AttachBuildIdentity,
        ATTACH_SCHEMA, DEFAULT_BIND_TIMEOUT_MS, DEFAULT_LEASE_TIMEOUT_MS, DEFAULT_READY_TIMEOUT_MS,
    };
    use neo_game_enhancement::pipe::PipeServer;
    use neo_game_enhancement::resolve::{canonical_names, Strategy};
    use neo_game_enhancement::{Display, Phase as ProtoPhase};
    use std::ffi::{c_char, CStr, CString};
    use std::sync::atomic::AtomicUsize;

    static REAL_TEST_LOCK: Mutex<()> = Mutex::new(());
    fn real_guard() -> std::sync::MutexGuard<'static, ()> {
        REAL_TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner())
    }

    static DOMAIN_GET_CALLS: AtomicUsize = AtomicUsize::new(0);
    static ASSEMBLY_CALLS: AtomicUsize = AtomicUsize::new(0);
    static INIT_CALLS: AtomicUsize = AtomicUsize::new(0);
    static FAKE_DOMAIN: AtomicUsize = AtomicUsize::new(0x1000);
    static ASSEMBLY_LIST: [usize; 1] = [0x6000];

    unsafe extern "system" fn counted_domain_get() -> *mut c_void {
        DOMAIN_GET_CALLS.fetch_add(1, Ordering::SeqCst);
        FAKE_DOMAIN.load(Ordering::SeqCst) as *mut c_void
    }
    unsafe extern "system" fn counted_domain_get_assemblies(
        _domain: *mut c_void,
        count: *mut usize,
    ) -> *const *mut c_void {
        ASSEMBLY_CALLS.fetch_add(1, Ordering::SeqCst);
        *count = ASSEMBLY_LIST.len();
        ASSEMBLY_LIST.as_ptr() as *const *mut c_void
    }
    unsafe extern "system" fn counted_assembly_get_image(_assembly: *const c_void) -> *mut c_void {
        0x5000usize as *mut c_void
    }
    unsafe extern "system" fn counted_image_get_name(_image: *mut c_void) -> *const c_char {
        b"Assembly-CSharp.dll\0".as_ptr() as *const c_char
    }

    macro_rules! make_init {
        ($name:ident) => {
            #[inline(never)]
            unsafe extern "system" fn $name(_domain: *const c_char) {
                INIT_CALLS.fetch_add(1, Ordering::SeqCst);
                std::hint::black_box(INIT_CALLS.load(Ordering::SeqCst));
            }
        };
    }
    make_init!(real_init_a);
    make_init!(real_init_b);
    make_init!(real_init_c);
    make_init!(real_init_d);

    fn reset_world() {
        DOMAIN_GET_CALLS.store(0, Ordering::SeqCst);
        ASSEMBLY_CALLS.store(0, Ordering::SeqCst);
        INIT_CALLS.store(0, Ordering::SeqCst);
        FAKE_DOMAIN.store(0x1000, Ordering::SeqCst);
    }

    fn fake_api(init: Option<unsafe extern "system" fn(*const c_char)>) -> Arc<Il2CppApi> {
        let resolver = fake_fn_resolver();
        let mapping = fake_mapping();
        let mut api = Il2CppApi::bind(&mapping, &resolver).unwrap();
        api.domain_get = counted_domain_get;
        api.domain_get_assemblies = counted_domain_get_assemblies;
        api.assembly_get_image = counted_assembly_get_image;
        api.image_get_name = Some(counted_image_get_name);
        api.init = init;
        api.init_utf16 = None;
        api.shutdown = None;
        Arc::new(api)
    }

    #[test]
    fn readiness_needs_init_return_and_never_calls_before() {
        let _guard = real_guard();
        reset_world();
        let api = fake_api(Some(real_init_a));
        let session = RealSession::start_with(
            api.clone(),
            "test-session".into(),
            500,
            600,
            "\\\\.\\pipe\\neo-test-a".into(),
            "Local\\NeoTestA".into(),
        )
        .unwrap();
        assert_eq!(session.stage(), RealStage::WaitingInit);
        assert!(!session.is_init_observed());
        // Before the init hook returns, readiness probing must not touch any
        // il2cpp_* API (domain_get especially).
        assert!(!session.try_validate_ready());
        assert_eq!(DOMAIN_GET_CALLS.load(Ordering::SeqCst), 0);
        assert_eq!(ASSEMBLY_CALLS.load(Ordering::SeqCst), 0);
        assert_eq!(session.snapshot().phase, ProtoPhase::Loading);
        // Directly invoke the hooked init target; the hook observes return.
        let init = api.init.unwrap();
        unsafe { init(c"test".as_ptr()) };
        assert!(session.is_init_observed());
        assert_eq!(INIT_CALLS.load(Ordering::SeqCst), 1);
        assert_eq!(session.events().count(EventKind::RuntimeInitReturned), 1);
        assert_eq!(session.events().count(EventKind::RuntimeReady), 0);
        // First stable sample is not enough; second one publishes Ready.
        assert!(!session.try_validate_ready());
        assert!(session.try_validate_ready());
        assert_eq!(session.stage(), RealStage::Ready);
        assert_eq!(session.events().count(EventKind::RuntimeReady), 1);
        assert_eq!(DOMAIN_GET_CALLS.load(Ordering::SeqCst), 2);
        assert_eq!(ASSEMBLY_CALLS.load(Ordering::SeqCst), 2);
        // Apply/pause semantics mirror the offline protocol.
        let options = Options {
            features: Default::default(),
            display: Display {
                precise: true,
                shake: 40,
            },
            pace: 1,
            self_check: false,
            mods: Default::default(),
            security: Default::default(),
        };
        assert!(session.apply(options));
        assert_eq!(session.stage(), RealStage::Active);
        assert_eq!(session.snapshot().options, options);
        let feedback = session.snapshot().feedback.unwrap();
        assert_eq!(
            feedback.receipts["E01"].error.as_deref(),
            Some("thread_api")
        );
        assert_eq!(
            feedback.receipts["E02"].error.as_deref(),
            Some("thread_api")
        );
        assert!(!session.apply(Options {
            self_check: true,
            ..options
        }));
        assert!(session.pause());
        assert_eq!(session.stage(), RealStage::Ready);
        assert_eq!(session.snapshot().options, Options::default());
        // Stop disables dispatch but preserves the original call path.
        session.stop("test_stop");
        assert_eq!(session.stage(), RealStage::Inert);
        assert!(session.stop_latched());
        assert!(!session.dispatch_enabled());
        let before = session.events().count(EventKind::RuntimeInitReturned);
        unsafe { init(c"test".as_ptr()) };
        assert_eq!(INIT_CALLS.load(Ordering::SeqCst), 2);
        assert_eq!(
            session.events().count(EventKind::RuntimeInitReturned),
            before
        );
        assert!(!session.apply(options));
        assert_eq!(session.error().as_deref(), Some("test_stop"));
        assert!(session.restore_hooks());
    }

    #[test]
    fn init_timeout_is_fault_with_zero_api_calls() {
        let _guard = real_guard();
        reset_world();
        let api = fake_api(Some(real_init_b));
        let session = RealSession::start_with(
            api,
            "timeout-session".into(),
            1,
            600,
            "\\\\.\\pipe\\neo-test-b".into(),
            "Local\\NeoTestB".into(),
        )
        .unwrap();
        std::thread::sleep(Duration::from_millis(5));
        assert!(session.tick_timeout());
        assert_eq!(session.stage(), RealStage::Fault);
        assert_eq!(session.error().as_deref(), Some("init_unobserved"));
        assert_eq!(DOMAIN_GET_CALLS.load(Ordering::SeqCst), 0);
        assert_eq!(ASSEMBLY_CALLS.load(Ordering::SeqCst), 0);
        assert_eq!(session.snapshot().phase, ProtoPhase::Fault);
        assert!(session.restore_hooks());
    }

    #[test]
    fn control_loop_handshake_init_apply_and_stop_event() {
        let _guard = real_guard();
        reset_world();
        let id = "11111111-1111-4111-8111-111111111111";
        let pipe = format!(r"\\.\pipe\neo-test-c-{}", std::process::id());
        let stop_name = format!(r"Local\NeoTestC-{}", std::process::id());
        let server = PipeServer::create(&pipe).unwrap();
        let stop_event = StopEvent::create(&stop_name).unwrap();
        let api = fake_api(Some(real_init_c));
        let session = RealSession::start_with(
            api.clone(),
            id.into(),
            5000,
            500,
            pipe.clone(),
            stop_name.clone(),
        )
        .unwrap();
        let thread_session = session.clone();
        let control = std::thread::spawn(move || control_loop(thread_session));
        server.connect(2000).unwrap();
        let hello = Request {
            abi: ABI,
            session_id: id.into(),
            seq: 1,
            revision: 0,
            command: Command::Hello,
        };
        server.write_frame(&hello, 1000).unwrap();
        let welcome: Snapshot = server.read_frame(1000).unwrap();
        assert_eq!(welcome.session_id, id);
        assert_eq!(welcome.phase, ProtoPhase::Loading);
        // Trigger the observed init return; control loop should publish Ready.
        let init = api.init.unwrap();
        unsafe { init(c"x".as_ptr()) };
        let ready = loop {
            let snap: Snapshot = server.read_frame(2000).unwrap();
            if snap.phase == ProtoPhase::Ready {
                break snap;
            }
        };
        assert!(ready.revision == 0);
        // Heartbeat then Apply then stop via the independent event.
        server
            .write_frame(
                &Request {
                    abi: ABI,
                    session_id: id.into(),
                    seq: 2,
                    revision: 0,
                    command: Command::Heartbeat,
                },
                1000,
            )
            .unwrap();
        let hb: Snapshot = server.read_frame(1000).unwrap();
        assert_eq!(hb.phase, ProtoPhase::Ready);
        let options = Options {
            features: Default::default(),
            display: Display {
                precise: true,
                shake: 55,
            },
            pace: 1,
            self_check: false,
            mods: Default::default(),
            security: Default::default(),
        };
        server
            .write_frame(
                &Request {
                    abi: ABI,
                    session_id: id.into(),
                    seq: 3,
                    revision: 0,
                    command: Command::Apply(options),
                },
                1000,
            )
            .unwrap();
        let applied: Snapshot = server.read_frame(1000).unwrap();
        assert_eq!(applied.phase, ProtoPhase::Active);
        assert_eq!(applied.options, options);
        assert_eq!(applied.revision, 1);
        stop_event.set().unwrap();
        let stopped = loop {
            let snap: Snapshot = server.read_frame(2000).unwrap();
            if snap.phase == ProtoPhase::Inert {
                break snap;
            }
        };
        assert_eq!(stopped.error.as_deref(), Some("stop_event"));
        control.join().unwrap();
        assert!(session.stop_latched());
        assert!(session.restore_hooks());
        drop(server);
    }

    #[test]
    fn control_loop_lease_expiry_stops_without_host_frames() {
        let _guard = real_guard();
        reset_world();
        let id = "22222222-2222-4222-8222-222222222222";
        let pipe = format!(r"\\.\pipe\neo-test-d-{}", std::process::id());
        let stop_name = format!(r"Local\NeoTestD-{}", std::process::id());
        let server = PipeServer::create(&pipe).unwrap();
        let _stop_event = StopEvent::create(&stop_name).unwrap();
        let api = fake_api(None);
        // `fake_api(None)` has no init; start_with must reject with bind missing.
        assert!(RealSession::start_with(
            api,
            id.into(),
            5000,
            150,
            pipe.clone(),
            stop_name.clone(),
        )
        .is_err());
        let api2 = fake_api(Some(real_init_d));
        let session =
            RealSession::start_with(api2, id.into(), 5000, 150, pipe.clone(), stop_name.clone())
                .unwrap();
        let thread_session = session.clone();
        let control = std::thread::spawn(move || control_loop(thread_session));
        server.connect(2000).unwrap();
        server
            .write_frame(
                &Request {
                    abi: ABI,
                    session_id: id.into(),
                    seq: 1,
                    revision: 0,
                    command: Command::Hello,
                },
                1000,
            )
            .unwrap();
        let _welcome: Snapshot = server.read_frame(1000).unwrap();
        // Do not send heartbeats; lease expiry must latch stop.
        let stopped = loop {
            match server.read_frame::<Snapshot>(1000) {
                Ok(snap) if snap.phase == ProtoPhase::Inert => break snap,
                Ok(_) => continue,
                Err(_) => panic!("control loop did not publish Inert snapshot"),
            }
        };
        assert_eq!(stopped.error.as_deref(), Some("lease_expired"));
        control.join().unwrap();
        assert!(session.restore_hooks());
    }

    fn valid_payload(init_session: &str) -> AttachPayload {
        let canonical = canonical_names();
        let mut mapping = std::collections::BTreeMap::new();
        mapping.insert("il2cpp_init".into(), "sym0".into());
        // Give the mapping one valid canonical name; binding never reaches
        // GameAssembly in the no-game tests below.
        mapping.insert(canonical[1].clone(), "sym1".into());
        AttachPayload {
            schema: ATTACH_SCHEMA,
            session_id: init_session.into(),
            build: AttachBuildIdentity {
                ga_sha256: "a".repeat(64),
                up_sha256: "b".repeat(64),
                canonical_sha256: "c".repeat(64),
                pairing_digest: "d".repeat(64),
                parser_version: neo_game_enhancement::resolve::PARSER_VERSION,
                strategy: Strategy::OrderedLea,
                export_count: 251,
                reference_count: 234,
                canonical_count: 234,
            },
            mapping,
            expected_game_dir: r"C:\NoSuchGameDirectory".into(),
            bind_timeout_ms: 1,
            ready_timeout_ms: 200,
            lease_timeout_ms: 600,
        }
    }

    fn attach_call(
        payload: &AttachPayload,
        pipe: &str,
        stop: &str,
        session_bytes: [u8; 16],
    ) -> u32 {
        let payload_bytes = payload.encode().unwrap();
        let pipe_w: Vec<u16> = pipe.encode_utf16().collect();
        let stop_w: Vec<u16> = stop.encode_utf16().collect();
        let request = AttachRequestV1 {
            size: AttachRequestV1::size(),
            abi: ATTACH_ABI,
            session_bytes,
            ticket: 7,
            pipe_name_utf16: pipe_w.as_ptr(),
            pipe_name_chars: pipe_w.len() as u32,
            stop_event_utf16: stop_w.as_ptr(),
            stop_event_chars: stop_w.len() as u32,
            payload: payload_bytes.as_ptr(),
            payload_len: payload_bytes.len() as u32,
            reserved: 0,
        };
        attach_entry(&request)
    }

    #[test]
    fn attach_entry_validates_arguments_and_missing_gameassembly() {
        let session_id = "33333333-3333-4333-8333-333333333333";
        let bytes = neo_game_enhancement::attach::parse_uuid(session_id).unwrap();
        let payload = valid_payload(session_id);
        let payload_bytes = payload.encode().unwrap();
        let pipe = make_pipe_name(session_id);
        let stop = make_stop_name(session_id);
        let pipe_w: Vec<u16> = pipe.encode_utf16().collect();
        let stop_w: Vec<u16> = stop.encode_utf16().collect();
        let base = AttachRequestV1 {
            size: AttachRequestV1::size(),
            abi: ATTACH_ABI,
            session_bytes: bytes,
            ticket: 7,
            pipe_name_utf16: pipe_w.as_ptr(),
            pipe_name_chars: pipe_w.len() as u32,
            stop_event_utf16: stop_w.as_ptr(),
            stop_event_chars: stop_w.len() as u32,
            payload: payload_bytes.as_ptr(),
            payload_len: payload_bytes.len() as u32,
            reserved: 0,
        };
        assert_eq!(attach_entry(std::ptr::null()), ATTACH_ERR_BAD_ARG);
        let bad_size = AttachRequestV1 {
            size: base.size + 4,
            ..base
        };
        assert_eq!(attach_entry(&bad_size), ATTACH_ERR_BAD_SIZE);
        let bad_abi = AttachRequestV1 { abi: 99, ..base };
        assert_eq!(attach_entry(&bad_abi), ATTACH_ERR_BAD_ABI);
        let null_payload = AttachRequestV1 {
            payload: std::ptr::null(),
            ..base
        };
        assert_eq!(attach_entry(&null_payload), ATTACH_ERR_BAD_ARG);
        let bad_pipe = AttachRequestV1 {
            pipe_name_chars: 3,
            ..base
        };
        assert_eq!(attach_entry(&bad_pipe), ATTACH_ERR_BAD_ARG);
        // Session bytes mismatch payload session id.
        let mut wrong_session = bytes;
        wrong_session[0] ^= 0xff;
        let mismatch = AttachRequestV1 {
            session_bytes: wrong_session,
            ..base
        };
        assert_eq!(attach_entry(&mismatch), ATTACH_ERR_SESSION_MISMATCH);
        // Malformed payload JSON.
        let garbage = b"{not-json";
        let bad_payload = AttachRequestV1 {
            payload: garbage.as_ptr(),
            payload_len: garbage.len() as u32,
            ..base
        };
        assert_eq!(attach_entry(&bad_payload), ATTACH_ERR_BAD_PAYLOAD);
        // Valid request in a process without GameAssembly: specific failure,
        // no panic, and no attachment is latched.
        assert_eq!(
            attach_call(&payload, &pipe, &stop, bytes),
            ATTACH_ERR_GA_MISSING
        );
        // A second attempt is still allowed to report the same error.
        assert_eq!(
            attach_call(&payload, &pipe, &stop, bytes),
            ATTACH_ERR_GA_MISSING
        );
        assert_eq!(status_name(ATTACH_ERR_GA_MISSING), "gameassembly_missing");
    }

    #[test]
    fn payload_validation_rejects_untrusted_shapes() {
        let id = "44444444-4444-4444-8444-444444444444";
        let mut payload = valid_payload(id);
        assert!(payload.validate().is_ok());
        payload.build.strategy = Strategy::Unknown;
        assert!(payload.validate().is_err());
        payload.build.strategy = Strategy::OrderedLea;
        payload.mapping.insert("not_il2cpp".into(), "sym".into());
        assert!(payload.validate().is_err());
        payload.mapping.remove("not_il2cpp");
        payload
            .mapping
            .insert("il2cpp_init".into(), "bad name".into());
        assert!(payload.validate().is_err());
        payload.mapping.insert("il2cpp_init".into(), "sym0".into());
        payload.bind_timeout_ms = 0;
        assert!(payload.validate().is_err());
        payload.bind_timeout_ms = DEFAULT_BIND_TIMEOUT_MS;
        payload.ready_timeout_ms = DEFAULT_READY_TIMEOUT_MS;
        payload.lease_timeout_ms = DEFAULT_LEASE_TIMEOUT_MS;
        assert!(payload.validate().is_ok());
        // Roundtrip JSON decode also validates.
        let bytes = payload.encode().unwrap();
        let decoded = AttachPayload::decode(&bytes).unwrap();
        assert_eq!(decoded, payload);
        let mut bad = payload.clone();
        bad.schema = 99;
        assert!(AttachPayload::decode(&bad.encode().unwrap()).is_err());
        let _ = CString::new("x");
        let _ = CStr::from_bytes_with_nul(b"x\0");
    }
}
