//! Security modules (X01 input statistics correction, X02 outbound
//! normalisation). Input getters are hooked by module export name on
//! `CommonLib.dll`; game member hooks use `MemberResolver`/`Access` like the
//! other modules. All detours share `HookRegistry` conflict detection and are
//! restored when the option is switched off. Every security option defaults
//! to off; receipts and the `Feedback.security` block are the only state
//! written back to the panel.
use super::*;
use crate::events::EventKind;
use crate::hooks::{HookAbi, HookCall, HookSubscriber};
use crate::members::TypeKind as K;
use crate::state::{FieldKey, RestorePolicy, StateStore, Value};
use neo_game_enhancement::mods::Mods;
use neo_game_enhancement::sanitize::{
    self, reconcile_abnormality_kill, reconcile_damage_stat, reconcile_dante_usage,
    reconcile_gift_counters, reconcile_kills, reconcile_mission_value, reconcile_rpg_count,
    reconcile_rpg_player_mp, reconcile_stock, reconcile_unit_vitals, BattleReport,
};
use neo_game_enhancement::security::{
    manual_snapshot, sanitize_analytics, sanitize_clear_turn, sanitize_dante_count,
    synthetic_ratio, AnalyticsFields, InputStats, Outbound, Security, INPUT_AUTO, INPUT_MANUAL,
    WINDOW_MS,
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const COMMONLIB: &str = "CommonLib.dll";
const ANALYTICS: &str = "Server.MirrorDungeonInputAnalytics";
const BATTLE_LOG_PACKET: &str = "Server.ReqPacket_SubAccountLog";
const SETTLEMENT_PACKET: &str = "Server.ReqPacket_ExitMirrorDungeonMapNode";
const UPDATE_MIRROR_NODE: &str = "Server.ReqPacket_UpdateMirrorDungeonMapNode";
const UPDATE_MIRROR_UNITS: &str = "Server.ReqPacket_UpdateMirrorDungeonUnits";
const EXIT_STAGE: &str = "Server.ReqPacket_ExitStageBattle";
const EXIT_STORY_NODE: &str = "Server.ReqPacket_ExitStoryDungeonMapNode";
const EXIT_RAILWAY_NODE: &str = "Server.ReqPacket_ExitRailwayDungeonNode";
const RPG_INJECTOR: &str = "RPGSystem.RpgSaveInjector";
const RPG_METHOD: &str = "SendAsync";
const SPEED_HACK: &str = "Security.SpeedHackHandler";

// Referenced sub-object class paths for the settlement sanitizers.
const BP_PARAMS: &str = "Server.BattlePassParameterFormat";
const STAT_FORMAT: &str = "Server.DungeonStatisticsDataFormat";
const STAGE_STAT_FORMAT: &str = "Server.StageDamageStatisticFormat";
const RAIL_STAT_FORMAT: &str = "Server.RailwayStatisticsDataFormat";
const AB_UNLOCK: &str = "Server.AbnormalityUnlockInformationFormat";
const EGO_STOCK: &str = "Server.DungeonEgoSkillStockFormat";
const RAIL_EGO_STOCK: &str = "Server.RailwayEGOStockFormat";
const EGO_GIFT: &str = "Server.DungeonMapEgoGiftFormat";
const DANTE_LOG: &str = "Server.DanteAbilityUsedLogFormat";
const MISSION_CTX: &str = "Server.MissionConditionContextFormat";
const UNIT_BASE: &str = "Server.DungeonSaveUnitInfoFormat";
const MIRROR_UNIT: &str = "Server.MirrorDungeonSaveUnitInfoFormat";
const STORY_UNIT: &str = "Server.StoryDungeonSaveUnitInfoFormat";
const MAP_NODE: &str = "Server.DungeonMapNodeFormat";
const CHOICE_EVENT: &str = "Server.DungeonChoiceEventSaveDataFormat";
const STAGE_UNIT: &str = "Server.UserStageStatisticPersonalityFormat";
const STAGE_EGO: &str = "Server.UserStageStatisticEgoFormat";
const RAIL_UNIT: &str = "Server.RailwayUnitStatusFormat";
const RPG_PACKET: &str = "Server.ReqPacket_Chapter10RPGUpdateSaveData";
const RPG_ITEM: &str = "Server.RpgItemRow";
const RPG_PLAYER: &str = "Server.RpgPlayerRow";
const RPG_EGO_STOCK: &str = "Server.RpgEgoStockRow";
const RPG_FIELD_DROP: &str = "Server.RpgFieldDropRow";
const RPG_NPC_KILL: &str = "Server.RpgNpcKillRow";
/// Bound for the serialized `BattleLogSet` JSON read from the managed string.
const MAX_BATTLE_LOG_CHARS: usize = 4 * 1024 * 1024;

/// Nine CommonLib exports: four counters, two ratio getters, the interception
/// probe, and the two lifecycle resets. All are resolved by export name; any
/// missing or already-occupied entry aborts the whole group without leaving a
/// partial detour behind.
const INPUT_EXPORTS: [(&str, InputKind, HookAbi); 9] = [
    ("RawInput_GetMouseReal", InputKind::MouseReal, HookAbi::Int),
    ("RawInput_GetMouseSynthetic", InputKind::MouseSynth, HookAbi::Int),
    ("RawInput_GetMouseSyntheticRatio", InputKind::MouseRatio, HookAbi::FloatRet),
    ("RawInput_GetKeyReal", InputKind::KeyReal, HookAbi::Int),
    ("RawInput_GetKeySynthetic", InputKind::KeySynth, HookAbi::Int),
    ("RawInput_GetKeySyntheticRatio", InputKind::KeyRatio, HookAbi::FloatRet),
    ("RawInput_IsInterceptionDetected", InputKind::Interception, HookAbi::Int),
    ("RawInput_Reset", InputKind::Reset, HookAbi::Int),
    ("RawInput_Start", InputKind::Start, HookAbi::Int),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InputKind {
    MouseReal,
    MouseSynth,
    MouseRatio,
    KeyReal,
    KeySynth,
    KeyRatio,
    Interception,
    Reset,
    Start,
}

#[derive(Clone, Copy, Debug)]
struct InputPolicy {
    base: InputStats,
    seed: u64,
}

/// Pure input-stats state machine. All getters read the same window snapshot;
/// no getter independently clamps a ratio. Timestamps are passed in so tests
/// can drive window transitions deterministically.
#[derive(Debug)]
struct InputRuntime {
    policy: InputPolicy,
    base_ms: u64,
    window: u64,
    last: InputStats,
}

impl InputRuntime {
    fn new(seed: u64) -> Self {
        let policy = InputPolicy {
            base: InputStats::default(),
            seed,
        };
        Self {
            policy,
            base_ms: 0,
            window: 0,
            last: InputStats::default(),
        }
    }
    fn configure(&mut self, base: InputStats, now_ms: u64) {
        self.policy.base = base;
        self.reset(now_ms);
    }
    fn reset(&mut self, now_ms: u64) {
        self.base_ms = now_ms;
        self.window = 0;
        self.last = self.compute(0);
    }
    fn compute(&self, window: u64) -> InputStats {
        match self.policy.base.mode {
            INPUT_MANUAL => manual_snapshot(&self.policy.base, self.policy.seed, window),
            INPUT_AUTO => InputStats {
                mode: INPUT_AUTO,
                ..Default::default()
            },
            _ => InputStats::default(),
        }
    }
    fn sample(&mut self, now_ms: u64) -> InputStats {
        if self.policy.base.mode != INPUT_MANUAL {
            return self.last;
        }
        let window = now_ms.saturating_sub(self.base_ms) / WINDOW_MS;
        let window = window.min(64);
        if window != self.window {
            self.window = window;
            self.last = self.compute(window);
        }
        self.last
    }
    fn real_override(&mut self, now_ms: u64, mouse: bool) -> Option<i64> {
        match self.policy.base.mode {
            INPUT_MANUAL => {
                let s = self.sample(now_ms);
                Some(if mouse { s.mouse_real } else { s.key_real })
            }
            _ => None,
        }
    }
    fn synth_override(&mut self, now_ms: u64, mouse: bool) -> Option<i64> {
        match self.policy.base.mode {
            INPUT_AUTO => Some(0),
            INPUT_MANUAL => {
                let s = self.sample(now_ms);
                Some(if mouse { s.mouse_synth } else { s.key_synth })
            }
            _ => None,
        }
    }
    fn ratio_override(&mut self, now_ms: u64, mouse: bool) -> Option<f32> {
        match self.policy.base.mode {
            INPUT_AUTO => Some(0.0),
            INPUT_MANUAL => {
                let s = self.sample(now_ms);
                Some(if mouse {
                    synthetic_ratio(s.mouse_real, s.mouse_synth) as f32
                } else {
                    synthetic_ratio(s.key_real, s.key_synth) as f32
                })
            }
            _ => None,
        }
    }
}

pub struct SecStore {
    runtime: Mutex<InputRuntime>,
    installed: Mutex<Vec<usize>>,
    mods_touched: AtomicBool,
    report: Mutex<Option<BattleReport>>,
    started: Instant,
}
impl Default for SecStore {
    fn default() -> Self {
        let seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x9E37_79B9_7F4A_7C15)
            ^ 0xD1B5_4A32_D192_ED03;
        let seed = if seed == 0 { 0xA5A5_5A5A_1234_5678 } else { seed };
        Self {
            runtime: Mutex::new(InputRuntime::new(seed)),
            installed: Mutex::default(),
            mods_touched: AtomicBool::new(false),
            report: Mutex::new(None),
            started: Instant::now(),
        }
    }
}
impl SecStore {
    fn now_ms(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }
    fn policy(&self) -> InputStats {
        self.runtime
            .lock()
            .map(|r| r.policy.base)
            .unwrap_or_default()
    }
    pub(super) fn needs_cleanup(&self) -> bool {
        self.installed
            .lock()
            .map(|v| !v.is_empty())
            .unwrap_or(false)
    }
    fn installed(&self) -> Vec<usize> {
        self.installed.lock().map(|v| v.clone()).unwrap_or_default()
    }
    fn set_installed(&self, targets: Vec<usize>) {
        if let Ok(mut v) = self.installed.lock() {
            *v = targets;
        }
    }
    pub(super) fn mark_mods(&self, mods: &Mods) {
        if mods.active() || mods.action.is_some() {
            self.mods_touched.store(true, Ordering::Release);
        }
    }
    pub fn mods_touched(&self) -> bool {
        self.mods_touched.load(Ordering::Acquire)
    }
    /// Bounded summary of the latest sanitised battle log, consumed by the
    /// settlement sanitisers so statistics / mission conditions / the log are
    /// derived from one view.
    pub fn set_report(&self, report: BattleReport) {
        if let Ok(mut slot) = self.report.lock() {
            *slot = Some(report);
        }
    }
    pub fn report(&self) -> Option<BattleReport> {
        self.report.lock().ok().and_then(|slot| slot.clone())
    }
}

fn view_lock(shared: &Shared) -> std::sync::MutexGuard<'_, View> {
    shared.view.lock().unwrap_or_else(|e| e.into_inner())
}

fn ensure_receipt(shared: &Shared, id: &str) {
    if let Ok(mut v) = shared.view.lock() {
        v.data.receipts.entry(id.to_string()).or_default();
    }
}

fn hit(shared: &Shared, id: &str, epoch: u64) {
    if shared.epoch.load(Ordering::Acquire) != epoch {
        return;
    }
    if let Ok(mut v) = shared.view.lock() {
        if let Some(row) = v.data.receipts.get_mut(id) {
            row.hits = row.hits.saturating_add(1);
        }
    }
}

fn err_once(shared: &Shared, id: &str, epoch: u64, code: &'static str) {
    if shared.epoch.load(Ordering::Acquire) != epoch {
        return;
    }
    if let Ok(mut v) = shared.view.lock() {
        let row = v.data.receipts.entry(id.to_string()).or_default();
        if row.error.is_none() {
            row.error = Some(code.to_owned());
        }
    }
}

fn publish_readback(shared: &Arc<Shared>, epoch: u64, policy: InputStats, ready: bool) {
    if shared.epoch.load(Ordering::Acquire) != epoch {
        return;
    }
    let snapshot = shared
        .security
        .runtime
        .lock()
        .map(|mut r| r.sample(shared.security.now_ms()))
        .unwrap_or_default();
    if let Ok(mut v) = shared.view.lock() {
        let s = &mut v.data.security;
        s.input_mode = policy.mode;
        s.input_ready = ready;
        if policy.mode == INPUT_MANUAL {
            s.mouse_real = snapshot.mouse_real;
            s.mouse_synth = snapshot.mouse_synth;
            s.key_real = snapshot.key_real;
            s.key_synth = snapshot.key_synth;
        } else {
            s.mouse_real = 0;
            s.mouse_synth = 0;
            s.key_real = 0;
            s.key_synth = 0;
        }
        s.jitter = policy.jitter;
    }
}

fn publish_outbound_flags(shared: &Arc<Shared>, epoch: u64, outbound: &Outbound, bound: &[bool; 6]) {
    if shared.epoch.load(Ordering::Acquire) != epoch {
        return;
    }
    if let Ok(mut v) = shared.view.lock() {
        let s = &mut v.data.security;
        s.outbound_input = outbound.input && bound[0];
        s.outbound_battle = outbound.battle_report && bound[1];
        s.outbound_settlement = outbound.settlement && bound[2];
        s.outbound_stage = outbound.stage && bound[3];
        s.outbound_rpg = outbound.rpg && bound[4];
        s.outbound_other = outbound.other && bound[5];
    }
}

struct InputHook {
    shared: Arc<Shared>,
    epoch: u64,
    kind: InputKind,
}

impl InputHook {
    fn active(&self) -> bool {
        !self.shared.shutdown.load(Ordering::Acquire)
            && self.shared.epoch.load(Ordering::Acquire) == self.epoch
            && self.shared.security.policy().active()
    }
    fn hit(&self) {
        hit(&self.shared, "X01", self.epoch);
    }
    fn refresh(&self) {
        let policy = self.shared.security.policy();
        publish_readback(&self.shared, self.epoch, policy, true);
    }
}

impl HookSubscriber for InputHook {
    fn on_phase(&self, _: &HookCall) {}
    fn before(&self, _call: &mut HookCall) -> Option<usize> {
        if !self.active() {
            return None;
        }
        match self.kind {
            InputKind::MouseReal => {
                let now = self.shared.security.now_ms();
                let value = {
                    let mut r = self.shared.security.runtime.lock().ok()?;
                    r.real_override(now, true)?
                };
                self.hit();
                self.refresh();
                Some(value as usize)
            }
            InputKind::KeyReal => {
                let now = self.shared.security.now_ms();
                let value = {
                    let mut r = self.shared.security.runtime.lock().ok()?;
                    r.real_override(now, false)?
                };
                self.hit();
                self.refresh();
                Some(value as usize)
            }
            InputKind::MouseSynth => {
                let now = self.shared.security.now_ms();
                let value = {
                    let mut r = self.shared.security.runtime.lock().ok()?;
                    r.synth_override(now, true)?
                };
                self.hit();
                self.refresh();
                Some(value as usize)
            }
            InputKind::KeySynth => {
                let now = self.shared.security.now_ms();
                let value = {
                    let mut r = self.shared.security.runtime.lock().ok()?;
                    r.synth_override(now, false)?
                };
                self.hit();
                self.refresh();
                Some(value as usize)
            }
            InputKind::Interception => {
                self.hit();
                Some(0)
            }
            InputKind::Reset | InputKind::Start => {
                let now = self.shared.security.now_ms();
                if let Ok(mut r) = self.shared.security.runtime.lock() {
                    r.reset(now);
                }
                self.hit();
                self.refresh();
                None
            }
            InputKind::MouseRatio | InputKind::KeyRatio => None,
        }
    }
    fn float_ret(&self, _original: f32) -> Option<f32> {
        if !self.active() {
            return None;
        }
        let mouse = self.kind == InputKind::MouseRatio;
        let now = self.shared.security.now_ms();
        let value = {
            let mut r = self.shared.security.runtime.lock().ok()?;
            r.ratio_override(now, mouse)?
        };
        self.hit();
        self.refresh();
        Some(value)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum OutRole {
    Analytics,
    BattleLog,
    MirrorSettle,
    MirrorNode,
    MirrorUnits,
    StageBattle,
    StageStory,
    StageRailway,
    Rpg,
    SpeedHack,
}

struct OutboundHook {
    shared: Arc<Shared>,
    a: Access,
    epoch: u64,
    role: OutRole,
    flags: Outbound,
    armed: Arc<AtomicBool>,
}

impl OutboundHook {
    fn active(&self) -> bool {
        self.armed.load(Ordering::Acquire)
            && !self.shared.shutdown.load(Ordering::Acquire)
            && self.shared.epoch.load(Ordering::Acquire) == self.epoch
    }
    fn hit(&self, id: &str) {
        hit(&self.shared, id, self.epoch);
    }
    fn err_once(&self, id: &str, code: &'static str) {
        err_once(&self.shared, id, self.epoch, code);
    }
    /// Publishes a report-building event when fields changed and records the
    /// receipt: a failure code keeps the row marked bad, otherwise the hit
    /// counter advances (bounded, no payload).
    fn receipt(&self, id: &str, out: Sanitized) {
        if out.changed {
            self.shared.events.publish(EventKind::ReportBuilding);
        }
        if let Some(code) = out.error {
            self.err_once(id, code);
        } else {
            self.hit(id);
        }
    }
}

/// Result of one packet sanitisation attempt. Every field is attempted even
/// after one failure so a single missing metadata field never disables the
/// remaining fields, while the receipt still carries the first failure code.
struct Sanitized {
    changed: bool,
    error: Option<&'static str>,
}

impl Sanitized {
    fn err(code: &'static str) -> Self {
        Self {
            changed: false,
            error: Some(code),
        }
    }
}

fn write_field(
    a: &Access,
    obj: usize,
    path: &str,
    name: &str,
    kind: K,
    value: Value,
) -> Result<()> {
    let (key, bound) = a.location(obj, path, name, kind)?;
    StateStore::new(1)
        .write(key, kind, value, bound, RestorePolicy::Irreversible, "outbound")
        .map(|_| ())
        .map_err(|_| "field_bounds")
}

fn read_fields(a: &Access, obj: usize) -> Result<AnalyticsFields> {
    let store = StateStore::new(1);
    let field = |name: &str, kind: K| -> Result<Value> {
        let (key, bound) = a.location(obj, ANALYTICS, name, kind)?;
        store.read(key, kind, bound).map_err(|_| "field_bounds")
    };
    let duration = match field("duration", K::R4)? {
        Value::F32(v) => v,
        _ => return Err("field_type"),
    };
    let i32_field = |v: Value| match v {
        Value::I32(n) => Ok(n),
        _ => Err("field_type"),
    };
    let f32_field = |v: Value| match v {
        Value::F32(n) => Ok(n),
        _ => Err("field_type"),
    };
    let mouse_real = i32_field(field("mouseReal", K::I4)?)?;
    let mouse_synth = i32_field(field("mouseSynthetic", K::I4)?)?;
    let mouse_ratio = f32_field(field("mouseSyntheticRatio", K::R4)?)?;
    let key_real = i32_field(field("keyReal", K::I4)?)?;
    let key_synth = i32_field(field("keySynthetic", K::I4)?)?;
    let key_ratio = f32_field(field("keySyntheticRatio", K::R4)?)?;
    let platform_ptr = match field("platform", K::String)? {
        Value::Ptr(p) => p,
        _ => 0,
    };
    let platform = if platform_ptr == 0 {
        String::new()
    } else {
        a.string(platform_ptr, 64)?
    };
    Ok(AnalyticsFields {
        duration,
        mouse_real,
        mouse_synth,
        mouse_ratio,
        key_real,
        key_synth,
        key_ratio,
        platform,
    })
}

/// Returns `(numeric_changed, platform_changed)`.
fn sanitize_analytics_object(
    a: &Access,
    obj: usize,
    zero_synthetic: bool,
    normalize_platform: bool,
) -> Result<(bool, bool)> {
    if obj == 0 {
        return Err("null_object");
    }
    let raw = read_fields(a, obj)?;
    let clean = sanitize_analytics(&raw, zero_synthetic, normalize_platform);
    let mut numeric = false;
    let write_i32 = |name: &str, old: i32, new: i32, changed: &mut bool| -> Result<()> {
        if old != new {
            write_field(a, obj, ANALYTICS, name, K::I4, Value::I32(new))?;
            *changed = true;
        }
        Ok(())
    };
    let write_f32 = |name: &str, old: f32, new: f32, changed: &mut bool| -> Result<()> {
        if old.to_bits() != new.to_bits() {
            write_field(a, obj, ANALYTICS, name, K::R4, Value::F32(new))?;
            *changed = true;
        }
        Ok(())
    };
    write_f32("duration", raw.duration, clean.duration, &mut numeric)?;
    write_i32("mouseReal", raw.mouse_real, clean.mouse_real, &mut numeric)?;
    write_i32(
        "mouseSynthetic",
        raw.mouse_synth,
        clean.mouse_synth,
        &mut numeric,
    )?;
    write_f32(
        "mouseSyntheticRatio",
        raw.mouse_ratio,
        clean.mouse_ratio,
        &mut numeric,
    )?;
    write_i32("keyReal", raw.key_real, clean.key_real, &mut numeric)?;
    write_i32("keySynthetic", raw.key_synth, clean.key_synth, &mut numeric)?;
    write_f32(
        "keySyntheticRatio",
        raw.key_ratio,
        clean.key_ratio,
        &mut numeric,
    )?;
    let mut platform_changed = false;
    if normalize_platform && clean.platform != raw.platform {
        let Ok(cstr) = std::ffi::CString::new(clean.platform.as_str()) else {
            return Err("platform_encode");
        };
        let new_ptr = unsafe { (a.api.string_new.ok_or("string_api")?)(cstr.as_ptr()) };
        if new_ptr.is_null() {
            return Err("string_alloc");
        }
        write_field(
            a,
            obj,
            ANALYTICS,
            "platform",
            K::String,
            Value::Ptr(new_ptr as usize),
        )?;
        platform_changed = true;
    }
    Ok((numeric, platform_changed))
}

// ---------------------------------------------------------------------------
// Outbound packet sanitisation (settlement / stage / RPG wire rows)
// ---------------------------------------------------------------------------

/// Resolves a field by canonical class path (exact / build alias / unique
/// structural hint) and its actual metadata kind. Kind-agnostic on purpose:
/// enum fields (`MissionConditionContextFormat.type`) surface as `ValueType`
/// in IL2CPP metadata while their storage is the 32-bit underlying int.
fn find_field(a: &Access, obj: usize, path: &str, name: &str) -> Result<(usize, K, usize)> {
    if obj == 0 {
        return Err("null_object");
    }
    if !a.is(obj, path)? {
        return Err("instance_type");
    }
    let class = a.class(path)?;
    let field = a.members.field(&class, name, None).map_err(|e| e.code())?;
    let bound = unsafe {
        (a.api.class_instance_size.ok_or("size_api")?)(class.class as *mut _)
    } as usize;
    if field.offset < 16 {
        return Err("field_offset");
    }
    Ok((field.offset, field.kind, bound))
}

fn read_i32(a: &Access, obj: usize, path: &str, name: &str) -> Result<i32> {
    let (offset, kind, bound) = find_field(a, obj, path, name)?;
    let key = FieldKey::new(obj, offset);
    let store = StateStore::new(1);
    let read = |kind: K| store.read(key, kind, bound).map_err(|_| "field_bounds");
    match kind {
        K::I4 | K::ValueType => match read(K::I4)? {
            Value::I32(v) => Ok(v),
            _ => Err("field_type"),
        },
        K::U4 => match read(K::U4)? {
            Value::U32(v) => Ok(v as i32),
            _ => Err("field_type"),
        },
        K::Boolean => match read(K::Boolean)? {
            Value::Bool(v) => Ok(i32::from(v)),
            _ => Err("field_type"),
        },
        _ => Err("field_type"),
    }
}

fn read_u32(a: &Access, obj: usize, path: &str, name: &str) -> Result<u32> {
    let (offset, kind, bound) = find_field(a, obj, path, name)?;
    let key = FieldKey::new(obj, offset);
    let store = StateStore::new(1);
    let read = |kind: K| store.read(key, kind, bound).map_err(|_| "field_bounds");
    match kind {
        K::U4 | K::ValueType => match read(K::U4)? {
            Value::U32(v) => Ok(v),
            _ => Err("field_type"),
        },
        K::I4 => match read(K::I4)? {
            Value::I32(v) => Ok(v as u32),
            _ => Err("field_type"),
        },
        _ => Err("field_type"),
    }
}

fn read_ptr(a: &Access, obj: usize, path: &str, name: &str, _expected: K) -> Result<usize> {
    let (offset, kind, bound) = find_field(a, obj, path, name)?;
    let storage = match kind {
        K::Pointer | K::String | K::Class | K::Array | K::SzArray | K::Object => kind,
        _ => return Err("field_type"),
    };
    match StateStore::new(1)
        .read(FieldKey::new(obj, offset), storage, bound)
        .map_err(|_| "field_bounds")?
    {
        Value::Ptr(v) => Ok(v),
        _ => Err("field_type"),
    }
}

fn write_i32_raw(a: &Access, obj: usize, path: &str, name: &str, value: i32) -> Result<()> {
    let (offset, kind, bound) = find_field(a, obj, path, name)?;
    let (storage, value) = match kind {
        K::I4 => (K::I4, Value::I32(value)),
        K::U4 => (K::U4, Value::U32(value as u32)),
        K::ValueType => (K::I4, Value::I32(value)),
        K::Boolean => (K::Boolean, Value::Bool(value != 0)),
        _ => return Err("field_type"),
    };
    StateStore::new(1)
        .write(
            FieldKey::new(obj, offset),
            storage,
            value,
            bound,
            RestorePolicy::Irreversible,
            "outbound",
        )
        .map_err(|_| "field_write")?;
    Ok(())
}

fn write_u32_raw(a: &Access, obj: usize, path: &str, name: &str, value: u32) -> Result<()> {
    let (offset, kind, bound) = find_field(a, obj, path, name)?;
    let (storage, value) = match kind {
        K::U4 => (K::U4, Value::U32(value)),
        K::I4 => (K::I4, Value::I32(value as i32)),
        K::ValueType => (K::I4, Value::I32(value as i32)),
        _ => return Err("field_type"),
    };
    StateStore::new(1)
        .write(
            FieldKey::new(obj, offset),
            storage,
            value,
            bound,
            RestorePolicy::Irreversible,
            "outbound",
        )
        .map_err(|_| "field_write")?;
    Ok(())
}

/// Tolerant sanitiser accumulator: keeps applying fields after a lookup
/// failure and reports the first failure code for the receipt.
struct San<'a> {
    a: &'a Access,
    changed: bool,
    error: Option<&'static str>,
}

impl<'a> San<'a> {
    fn new(a: &'a Access) -> Self {
        Self {
            a,
            changed: false,
            error: None,
        }
    }
    fn fail(&mut self, code: &'static str) {
        if self.error.is_none() {
            self.error = Some(code);
        }
    }
    fn done(self) -> Sanitized {
        Sanitized {
            changed: self.changed,
            error: self.error,
        }
    }
    fn i32_field(&mut self, obj: usize, path: &str, name: &str) -> Option<i32> {
        match read_i32(self.a, obj, path, name) {
            Ok(v) => Some(v),
            Err(code) => {
                self.fail(code);
                None
            }
        }
    }
    fn u32_field(&mut self, obj: usize, path: &str, name: &str) -> Option<u32> {
        match read_u32(self.a, obj, path, name) {
            Ok(v) => Some(v),
            Err(code) => {
                self.fail(code);
                None
            }
        }
    }
    fn ptr_field(&mut self, obj: usize, path: &str, name: &str, kind: K) -> Option<usize> {
        match read_ptr(self.a, obj, path, name, kind) {
            Ok(v) => Some(v),
            Err(code) => {
                self.fail(code);
                None
            }
        }
    }
    fn write_i32(&mut self, obj: usize, path: &str, name: &str, value: i32) {
        match write_i32_raw(self.a, obj, path, name, value) {
            Ok(()) => self.changed = true,
            Err(code) => self.fail(code),
        }
    }
    fn write_u32(&mut self, obj: usize, path: &str, name: &str, value: u32) {
        match write_u32_raw(self.a, obj, path, name, value) {
            Ok(()) => self.changed = true,
            Err(code) => self.fail(code),
        }
    }
    fn fix_i32(&mut self, obj: usize, path: &str, name: &str, f: impl Fn(i32) -> i32) {
        if let Some(old) = self.i32_field(obj, path, name) {
            let new = f(old);
            if new != old {
                self.write_i32(obj, path, name, new);
            }
        }
    }
    fn fix_u32(&mut self, obj: usize, path: &str, name: &str, f: impl Fn(u32) -> u32) {
        if let Some(old) = self.u32_field(obj, path, name) {
            let new = f(old);
            if new != old {
                self.write_u32(obj, path, name, new);
            }
        }
    }
    /// Resolves a `List<T>` reference field to its element objects. A null
    /// list yields an empty vector; a layout mismatch is a receipt failure.
    fn list_field(&mut self, obj: usize, path: &str, name: &str) -> Option<Vec<usize>> {
        let ptr = self.ptr_field(obj, path, name, K::Class)?;
        self.list_at(ptr)
    }
    fn list_at(&mut self, ptr: usize) -> Option<Vec<usize>> {
        if ptr == 0 {
            return Some(Vec::new());
        }
        match super::mods::read_list(self.a, ptr) {
            Ok(items) => Some(items),
            Err(code) => {
                self.fail(code);
                None
            }
        }
    }
}

fn clean_damage_stats(s: &mut San, items: &[usize], class_path: &str, report: Option<&BattleReport>) {
    for &el in items {
        if el == 0 {
            continue;
        }
        let Some(id) = s.i32_field(el, class_path, "id") else { continue };
        let Some(gd) = s.i32_field(el, class_path, "gd") else { continue };
        let Some(rd) = s.i32_field(el, class_path, "rd") else { continue };
        let (ngd, nrd) = reconcile_damage_stat(id, gd, rd, report);
        if ngd != gd {
            s.write_i32(el, class_path, "gd", ngd);
        }
        if nrd != rd {
            s.write_i32(el, class_path, "rd", nrd);
        }
    }
}

fn clean_battle_pass(s: &mut San, packet: usize, packet_path: &str) {
    let Some(bp) = s.ptr_field(packet, packet_path, "battlePassParameters", K::Class) else {
        return;
    };
    if bp == 0 {
        return;
    }
    let (Some(enemy), Some(ab)) = (
        s.i32_field(bp, BP_PARAMS, "enemyKillCount"),
        s.i32_field(bp, BP_PARAMS, "abnormalityKillCount"),
    ) else {
        return;
    };
    let (ne, na) = reconcile_kills(enemy, ab);
    if ne != enemy {
        s.write_i32(bp, BP_PARAMS, "enemyKillCount", ne);
    }
    if na != ab {
        s.write_i32(bp, BP_PARAMS, "abnormalityKillCount", na);
    }
}

fn clean_mission(s: &mut San, items: &[usize], report: Option<&BattleReport>) {
    for &el in items {
        if el == 0 {
            continue;
        }
        let Some(kind) = s.i32_field(el, MISSION_CTX, "type") else { continue };
        let Some(value) = s.i32_field(el, MISSION_CTX, "value") else { continue };
        let new = reconcile_mission_value(kind, value, report);
        if new != value {
            s.write_i32(el, MISSION_CTX, "value", new);
        }
    }
}

fn clean_abnormality(s: &mut San, items: &[usize]) {
    for &el in items {
        if el == 0 {
            continue;
        }
        s.fix_i32(el, AB_UNLOCK, "k", reconcile_abnormality_kill);
    }
}

fn clean_dante(s: &mut San, items: &[usize], dst: Option<(usize, &str)>) {
    let mut counts = Vec::new();
    for &el in items {
        if el == 0 {
            continue;
        }
        s.fix_i32(el, DANTE_LOG, "abilityId", |v| v.max(0));
        if let Some(count) = s.i32_field(el, DANTE_LOG, "count") {
            let new = reconcile_dante_usage(count);
            if new != count {
                s.write_i32(el, DANTE_LOG, "count", new);
            }
            counts.push(new);
        }
    }
    if let Some((packet, path)) = dst {
        if counts.is_empty() {
            s.fix_i32(packet, path, "usedDanteAbilityCount", sanitize_dante_count);
        } else {
            let total = sanitize::dante_usage_total(&counts);
            s.fix_i32(packet, path, "usedDanteAbilityCount", |_| total);
        }
    }
}

fn clean_ego_stock(s: &mut San, items: &[usize], class_path: &str) {
    for &el in items {
        if el == 0 {
            continue;
        }
        // Fabricate zero stock for unknown sin codes; bounded count otherwise.
        let known = match s.ptr_field(el, class_path, "t", K::String) {
            Some(ptr) if ptr != 0 => match s.a.string(ptr, 8) {
                Ok(code) if sanitize::known_sin_code(&code) => true,
                Ok(_) => false,
                Err(code) => {
                    s.fail(code);
                    continue;
                }
            },
            Some(_) => false,
            None => continue,
        };
        if known {
            s.fix_i32(el, class_path, "n", reconcile_stock);
        } else {
            s.fix_i32(el, class_path, "n", |_| 0);
        }
    }
}

fn clean_gifts(s: &mut San, items: &[usize]) {
    for &el in items {
        if el == 0 {
            continue;
        }
        s.fix_i32(el, EGO_GIFT, "id", |v| v.max(0));
        let (Some(un), Some(ul), Some(sn)) = (
            s.i32_field(el, EGO_GIFT, "un"),
            s.i32_field(el, EGO_GIFT, "ul"),
            s.i32_field(el, EGO_GIFT, "sn"),
        ) else {
            continue;
        };
        let (nun, nul, nsn) = reconcile_gift_counters(un, ul, sn);
        if nun != un {
            s.write_i32(el, EGO_GIFT, "un", nun);
        }
        if nul != ul {
            s.write_i32(el, EGO_GIFT, "ul", nul);
        }
        if nsn != sn {
            s.write_i32(el, EGO_GIFT, "sn", nsn);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum UnitKind {
    Mirror,
    Story,
}

fn clean_units(s: &mut San, items: &[usize], kind: UnitKind) {
    for &el in items {
        if el == 0 {
            continue;
        }
        let (mhos, ch, cm) = (
            s.i32_field(el, UNIT_BASE, "mhos"),
            s.i32_field(el, UNIT_BASE, "ch"),
            s.i32_field(el, UNIT_BASE, "cm"),
        );
        if let (Some(mhos), Some(ch), Some(cm)) = (mhos, ch, cm) {
            let (nm, nch, ncm) = reconcile_unit_vitals(mhos, ch, cm);
            if nm != mhos {
                s.write_i32(el, UNIT_BASE, "mhos", nm);
            }
            if nch != ch {
                s.write_i32(el, UNIT_BASE, "ch", nch);
            }
            if ncm != cm {
                s.write_i32(el, UNIT_BASE, "cm", ncm);
            }
        }
        s.fix_i32(el, UNIT_BASE, "pid", |v| v.max(0));
        s.fix_i32(el, UNIT_BASE, "l", |v| {
            v.clamp(1, sanitize::MAX_LEVEL as i32)
        });
        s.fix_i32(el, UNIT_BASE, "g", |v| {
            v.clamp(0, sanitize::MAX_UPTIE as i32)
        });
        s.fix_i32(el, UNIT_BASE, "isp", |v| v.clamp(0, 1));
        s.fix_i32(el, UNIT_BASE, "sid", |v| v.max(0));
        match kind {
            UnitKind::Mirror => s.fix_i32(el, MIRROR_UNIT, "mlos", |v| {
                v.clamp(0, sanitize::MAX_MLOS as i32)
            }),
            UnitKind::Story => {
                s.fix_i32(el, STORY_UNIT, "sp", |v| v.clamp(0, 1));
                s.fix_i32(el, STORY_UNIT, "gi", |v| v.clamp(0, 1));
                s.fix_i32(el, STORY_UNIT, "order", |v| {
                    v.clamp(-1, sanitize::MAX_UNITS as i32)
                });
            }
        }
    }
}

fn clean_relay_units(s: &mut San, items: &[usize]) {
    for &el in items {
        if el == 0 {
            continue;
        }
        s.fix_i32(el, RAIL_UNIT, "hp", |v| {
            v.clamp(0, sanitize::MAX_HP as i32)
        });
        s.fix_i32(el, RAIL_UNIT, "mp", |v| {
            v.clamp(sanitize::MIN_SP as i32, sanitize::MAX_SP as i32)
        });
        s.fix_i32(el, RAIL_UNIT, "pid", |v| v.max(0));
        s.fix_i32(el, RAIL_UNIT, "isp", |v| v.clamp(0, 1));
        s.fix_i32(el, RAIL_UNIT, "sp", |v| v.clamp(0, 1));
        s.fix_i32(el, RAIL_UNIT, "lv", |v| {
            v.clamp(1, sanitize::MAX_LEVEL as i32)
        });
        s.fix_i32(el, RAIL_UNIT, "g", |v| {
            v.clamp(0, sanitize::MAX_UPTIE as i32)
        });
        s.fix_i32(el, RAIL_UNIT, "sid", |v| v.max(0));
        s.fix_i32(el, RAIL_UNIT, "pord", |v| {
            v.clamp(-1, sanitize::MAX_UNITS as i32)
        });
    }
}

fn clean_stage_units(s: &mut San, items: &[usize]) {
    for &el in items {
        if el == 0 {
            continue;
        }
        s.fix_i32(el, STAGE_UNIT, "id", |v| v.max(0));
        s.fix_i32(el, STAGE_UNIT, "level", |v| {
            v.clamp(1, sanitize::MAX_LEVEL as i32)
        });
        s.fix_i32(el, STAGE_UNIT, "gacksung", |v| {
            v.clamp(0, sanitize::MAX_UPTIE as i32)
        });
        s.fix_i32(el, STAGE_UNIT, "order", |v| {
            v.clamp(-1, sanitize::MAX_UNITS as i32)
        });
        s.fix_i32(el, STAGE_UNIT, "isrental", |v| v.clamp(0, 1));
        s.fix_i32(el, STAGE_UNIT, "isdead", |v| v.clamp(0, 1));
        s.fix_i32(el, STAGE_UNIT, "skinId", |v| v.max(0));
        if let Some(egos) = s.list_field(el, STAGE_UNIT, "egos") {
            for e in egos {
                if e != 0 {
                    s.fix_i32(e, STAGE_EGO, "id", |v| v.max(0));
                    s.fix_i32(e, STAGE_EGO, "gacksung", |v| {
                        v.clamp(0, sanitize::MAX_UPTIE as i32)
                    });
                }
            }
        }
    }
}

fn clean_node_fields(s: &mut San, packet: usize, packet_path: &str) {
    if let Some(node) = s.ptr_field(packet, packet_path, "currentnode", K::Class) {
        if node != 0 {
            s.fix_i32(node, MAP_NODE, "f", |v| v.max(0));
            s.fix_i32(node, MAP_NODE, "s", |v| v.max(0));
            s.fix_i32(node, MAP_NODE, "nid", |v| v.max(0));
        }
    }
    let choice_key = "choiceEventData";
    if let Some(choice) = s.ptr_field(packet, packet_path, choice_key, K::Class) {
        if choice != 0 {
            s.fix_i32(choice, CHOICE_EVENT, "cs", |v| {
                v.clamp(-1, sanitize::MAX_KILLS as i32)
            });
            s.fix_i32(choice, CHOICE_EVENT, "ri", |v| {
                v.clamp(-1, sanitize::MAX_KILLS as i32)
            });
        }
    }
}

fn sanitize_mirror_settlement(
    a: &Access,
    obj: usize,
    report: Option<&BattleReport>,
) -> Sanitized {
    if obj == 0 {
        return Sanitized::err("null_object");
    }
    if !a.is(obj, SETTLEMENT_PACKET).unwrap_or(false) {
        return Sanitized::err("instance_type");
    }
    let mut s = San::new(a);
    // The captured real client always sends clearTurn = 0 (the constructor
    // never assigns it); fabricated canonical value replaces any injected turn.
    s.fix_i32(obj, SETTLEMENT_PACKET, "clearTurn", |_| 0);
    s.fix_i32(obj, SETTLEMENT_PACKET, "usedDanteAbilityCount", sanitize_dante_count);
    s.fix_i32(obj, SETTLEMENT_PACKET, "noderesult", |v| v.clamp(0, 1));
    s.fix_i32(obj, SETTLEMENT_PACKET, "isupdatedEgoSkillStock", |v| v.clamp(0, 1));
    if let Some(items) = s.list_field(obj, SETTLEMENT_PACKET, "danteAbilityUsageLogs") {
        clean_dante(&mut s, &items, Some((obj, SETTLEMENT_PACKET)));
    }
    if let Some(items) = s.list_field(obj, SETTLEMENT_PACKET, "statistics") {
        clean_damage_stats(&mut s, &items, STAT_FORMAT, report);
    }
    clean_battle_pass(&mut s, obj, SETTLEMENT_PACKET);
    if let Some(items) = s.list_field(obj, SETTLEMENT_PACKET, "missionConditionContexts") {
        clean_mission(&mut s, &items, report);
    }
    if let Some(items) = s.list_field(obj, SETTLEMENT_PACKET, "abnormalityLogs") {
        clean_abnormality(&mut s, &items);
    }
    if let Some(items) = s.list_field(obj, SETTLEMENT_PACKET, "egoSkillStockList") {
        clean_ego_stock(&mut s, &items, EGO_STOCK);
    }
    if let Some(items) = s.list_field(obj, SETTLEMENT_PACKET, "updatedEgoGifts") {
        clean_gifts(&mut s, &items);
    }
    if let Some(items) = s.list_field(obj, SETTLEMENT_PACKET, "dungeonunitlist") {
        clean_units(&mut s, &items, UnitKind::Mirror);
    }
    clean_node_fields(&mut s, obj, SETTLEMENT_PACKET);
    if let Some(ptr) = s.ptr_field(obj, SETTLEMENT_PACKET, "inputAnalytics", K::Class) {
        if ptr != 0 {
            match sanitize_analytics_object(a, ptr, true, true) {
                Ok((numeric, platform)) => {
                    if numeric || platform {
                        s.changed = true;
                    }
                }
                Err(code) => s.fail(code),
            }
        }
    }
    s.done()
}

fn sanitize_stage_battle(a: &Access, obj: usize, report: Option<&BattleReport>) -> Sanitized {
    if obj == 0 {
        return Sanitized::err("null_object");
    }
    if !a.is(obj, EXIT_STAGE).unwrap_or(false) {
        return Sanitized::err("instance_type");
    }
    let mut s = San::new(a);
    s.fix_i32(obj, EXIT_STAGE, "turn", |v| {
        v.clamp(0, sanitize::MAX_TURN as i32)
    });
    s.fix_i32(obj, EXIT_STAGE, "usedDanteAbilityCount", sanitize_dante_count);
    clean_battle_pass(&mut s, obj, EXIT_STAGE);
    if let Some(items) = s.list_field(obj, EXIT_STAGE, "abnormalityLogs") {
        clean_abnormality(&mut s, &items);
    }
    if let Some(items) = s.list_field(obj, EXIT_STAGE, "missionConditionContexts") {
        clean_mission(&mut s, &items, report);
    }
    if let Some(items) = s.list_field(obj, EXIT_STAGE, "danteAbilityUsageLogs") {
        clean_dante(&mut s, &items, Some((obj, EXIT_STAGE)));
    }
    if let Some(items) = s.list_field(obj, EXIT_STAGE, "damageStatistics") {
        clean_damage_stats(&mut s, &items, STAGE_STAT_FORMAT, report);
    }
    if let Some(items) = s.list_field(obj, EXIT_STAGE, "unitInfo") {
        clean_stage_units(&mut s, &items);
    }
    s.done()
}

fn sanitize_story_node(a: &Access, obj: usize, report: Option<&BattleReport>) -> Sanitized {
    if obj == 0 {
        return Sanitized::err("null_object");
    }
    if !a.is(obj, EXIT_STORY_NODE).unwrap_or(false) {
        return Sanitized::err("instance_type");
    }
    let mut s = San::new(a);
    s.fix_u32(obj, EXIT_STORY_NODE, "noderesult", |v| v.min(1));
    s.fix_i32(obj, EXIT_STORY_NODE, "isupdatedEgoSkillStock", |v| v.clamp(0, 1));
    s.fix_i32(obj, EXIT_STORY_NODE, "clearTurn", sanitize_clear_turn);
    if let Some(items) = s.list_field(obj, EXIT_STORY_NODE, "dungeonunitlist") {
        clean_units(&mut s, &items, UnitKind::Story);
    }
    clean_battle_pass(&mut s, obj, EXIT_STORY_NODE);
    if let Some(items) = s.list_field(obj, EXIT_STORY_NODE, "abnormalityLogs") {
        clean_abnormality(&mut s, &items);
    }
    if let Some(items) = s.list_field(obj, EXIT_STORY_NODE, "egoSkillStockList") {
        clean_ego_stock(&mut s, &items, EGO_STOCK);
    }
    if let Some(items) = s.list_field(obj, EXIT_STORY_NODE, "updatedEgoGifts") {
        clean_gifts(&mut s, &items);
    }
    if let Some(items) = s.list_field(obj, EXIT_STORY_NODE, "statistics") {
        clean_damage_stats(&mut s, &items, STAT_FORMAT, report);
    }
    if let Some(items) = s.list_field(obj, EXIT_STORY_NODE, "danteAbilityUsageLogs") {
        clean_dante(&mut s, &items, None);
    }
    s.done()
}

fn sanitize_railway_node(a: &Access, obj: usize, report: Option<&BattleReport>) -> Sanitized {
    if obj == 0 {
        return Sanitized::err("null_object");
    }
    if !a.is(obj, EXIT_RAILWAY_NODE).unwrap_or(false) {
        return Sanitized::err("instance_type");
    }
    let mut s = San::new(a);
    s.fix_i32(obj, EXIT_RAILWAY_NODE, "clearTurn", sanitize_clear_turn);
    clean_battle_pass(&mut s, obj, EXIT_RAILWAY_NODE);
    if let Some(items) = s.list_field(obj, EXIT_RAILWAY_NODE, "abnormalityLogs") {
        clean_abnormality(&mut s, &items);
    }
    if let Some(items) = s.list_field(obj, EXIT_RAILWAY_NODE, "egoSkillStockList") {
        clean_ego_stock(&mut s, &items, RAIL_EGO_STOCK);
    }
    if let Some(items) = s.list_field(obj, EXIT_RAILWAY_NODE, "statistics") {
        clean_damage_stats(&mut s, &items, RAIL_STAT_FORMAT, report);
    }
    if let Some(items) = s.list_field(obj, EXIT_RAILWAY_NODE, "danteAbilityUsageLogs") {
        clean_dante(&mut s, &items, None);
    }
    if let Some(items) = s.list_field(obj, EXIT_RAILWAY_NODE, "unitStatusList") {
        clean_relay_units(&mut s, &items);
    }
    s.done()
}

fn sanitize_mirror_node(a: &Access, obj: usize) -> Sanitized {
    if obj == 0 {
        return Sanitized::err("null_object");
    }
    if !a.is(obj, UPDATE_MIRROR_NODE).unwrap_or(false) {
        return Sanitized::err("instance_type");
    }
    let mut s = San::new(a);
    if let Some(items) = s.list_field(obj, UPDATE_MIRROR_NODE, "dungeonUnitList") {
        clean_units(&mut s, &items, UnitKind::Mirror);
    }
    if let Some(items) = s.list_field(obj, UPDATE_MIRROR_NODE, "updatedEgoGifts") {
        clean_gifts(&mut s, &items);
    }
    clean_node_fields(&mut s, obj, UPDATE_MIRROR_NODE);
    s.done()
}

fn sanitize_mirror_units(a: &Access, obj: usize) -> Sanitized {
    if obj == 0 {
        return Sanitized::err("null_object");
    }
    if !a.is(obj, UPDATE_MIRROR_UNITS).unwrap_or(false) {
        return Sanitized::err("instance_type");
    }
    let mut s = San::new(a);
    if let Some(items) = s.list_field(obj, UPDATE_MIRROR_UNITS, "dungeonunitlist") {
        clean_units(&mut s, &items, UnitKind::Mirror);
    }
    s.done()
}

fn sanitize_rpg(a: &Access, obj: usize) -> Sanitized {
    if obj == 0 {
        return Sanitized::err("null_object");
    }
    if !a.is(obj, RPG_PACKET).unwrap_or(false) {
        return Sanitized::err("instance_type");
    }
    let mut s = San::new(a);
    if let Some(items) = s.list_field(obj, RPG_PACKET, "items") {
        for &el in &items {
            if el == 0 {
                continue;
            }
            s.fix_i32(el, RPG_ITEM, "itemId", |v| v.max(0));
            s.fix_i32(el, RPG_ITEM, "count", reconcile_rpg_count);
            s.fix_i32(el, RPG_ITEM, "enabled", |v| v.clamp(0, 1));
        }
    }
    if let Some(items) = s.list_field(obj, RPG_PACKET, "player") {
        for &el in &items {
            if el == 0 {
                continue;
            }
            s.fix_i32(el, RPG_PLAYER, "playerId", |v| v.max(0));
            s.fix_i32(el, RPG_PLAYER, "mp", reconcile_rpg_player_mp);
        }
    }
    if let Some(items) = s.list_field(obj, RPG_PACKET, "egoStocks") {
        for &el in &items {
            if el == 0 {
                continue;
            }
            s.fix_i32(el, RPG_EGO_STOCK, "attributeType", |v| v.clamp(0, 12));
            s.fix_i32(el, RPG_EGO_STOCK, "count", reconcile_stock);
        }
    }
    if let Some(items) = s.list_field(obj, RPG_PACKET, "fieldDrops") {
        for &el in &items {
            if el == 0 {
                continue;
            }
            s.fix_i32(el, RPG_FIELD_DROP, "count", reconcile_rpg_count);
        }
    }
    if let Some(items) = s.list_field(obj, RPG_PACKET, "npcKills") {
        for &el in &items {
            if el == 0 {
                continue;
            }
            s.fix_i32(el, RPG_NPC_KILL, "killed", |v| {
                v.clamp(0, sanitize::MAX_KILLS as i32)
            });
        }
    }
    s.done()
}

impl HookSubscriber for OutboundHook {
    fn on_phase(&self, _: &HookCall) {}
    fn before(&self, call: &mut HookCall) -> Option<usize> {
        if !self.active() {
            return None;
        }
        match self.role {
            OutRole::BattleLog => {
                // Never suppress the upload: the serialized BattleLogSet is
                // sanitised/fabricated and the original constructor, command
                // and network send proceed with the rewritten log argument
                // (`this`, uuid, log, platform).
                if !battle_log_rewrite_allowed(
                    self.flags.battle_report,
                    self.shared.security.mods_touched(),
                ) {
                    return None;
                }
                let ptr = call.args[2];
                if ptr == 0 {
                    self.err_once("X02-battle", "battle_log_null");
                    return None;
                }
                let text = match self.a.string(ptr, MAX_BATTLE_LOG_CHARS) {
                    Ok(text) => text,
                    Err(code) => {
                        self.err_once("X02-battle", code);
                        return None;
                    }
                };
                match sanitize::sanitize_battle_log(&text) {
                    Ok((clean, report)) => {
                        self.shared.security.set_report(report);
                        if clean != text {
                            let Ok(cstr) = std::ffi::CString::new(clean.as_str()) else {
                                self.err_once("X02-battle", "battle_log_encode");
                                return None;
                            };
                            let Some(alloc) = self.a.api.string_new else {
                                self.err_once("X02-battle", "string_api");
                                return None;
                            };
                            let new_ptr = unsafe { alloc(cstr.as_ptr()) };
                            if new_ptr.is_null() {
                                self.err_once("X02-battle", "string_alloc");
                                return None;
                            }
                            call.args[2] = new_ptr as usize;
                            self.shared.events.publish(EventKind::ReportBuilding);
                        }
                        self.hit("X02-battle");
                    }
                    Err(code) => self.err_once("X02-battle", code),
                }
                None
            }
            OutRole::SpeedHack => {
                if self.shared.security.mods_touched() {
                    self.hit("X02-other");
                    self.shared.events.publish(EventKind::ReportSending);
                    Some(0)
                } else {
                    None
                }
            }
            OutRole::Rpg => {
                // `RpgSaveInjector.SendAsync(ReqPacket_Chapter10RPGUpdateSaveData)`
                // returns `UniTask<bool>` (a 16-byte struct), so the x64 ABI
                // passes a hidden return buffer in the first integer slot
                // (rcx), `this` in rdx and the packet in r8. Only read the
                // packet slot: probing the other slot would dereference an
                // arbitrary register value if the return convention differed.
                let packet = call.args[2];
                let out = if packet == 0 {
                    Sanitized::err("rpg_args")
                } else {
                    sanitize_rpg(&self.a, packet)
                };
                self.receipt("X02-rpg", out);
                None
            }
            _ => None,
        }
    }
    fn after(&self, call: &mut HookCall) {
        if !self.active() {
            return;
        }
        let obj = call.args[0];
        let report = self.shared.security.report();
        match self.role {
            OutRole::Analytics => {
                match sanitize_analytics_object(&self.a, obj, self.flags.input, self.flags.other) {
                    Ok((numeric, platform)) => {
                        if self.flags.input {
                            self.hit("X02-in");
                            if numeric {
                                self.shared.events.publish(EventKind::ReportBuilding);
                            }
                        }
                        if self.flags.other {
                            self.hit("X02-other");
                            if platform {
                                self.shared.events.publish(EventKind::ReportBuilding);
                            }
                        }
                    }
                    Err(code) => {
                        if self.flags.input {
                            self.err_once("X02-in", code);
                        }
                        if self.flags.other {
                            self.err_once("X02-other", code);
                        }
                    }
                }
            }
            OutRole::MirrorSettle => {
                let out = sanitize_mirror_settlement(&self.a, obj, report.as_ref());
                self.receipt("X02-settle", out);
            }
            OutRole::MirrorNode => {
                let out = sanitize_mirror_node(&self.a, obj);
                self.receipt("X02-settle", out);
            }
            OutRole::MirrorUnits => {
                let out = sanitize_mirror_units(&self.a, obj);
                self.receipt("X02-settle", out);
            }
            OutRole::StageBattle => {
                let out = sanitize_stage_battle(&self.a, obj, report.as_ref());
                self.receipt("X02-stage", out);
            }
            OutRole::StageStory => {
                let out = sanitize_story_node(&self.a, obj, report.as_ref());
                self.receipt("X02-stage", out);
            }
            OutRole::StageRailway => {
                let out = sanitize_railway_node(&self.a, obj, report.as_ref());
                self.receipt("X02-stage", out);
            }
            _ => {}
        }
    }
}

fn cleanup_input(shared: &Arc<Shared>, hooks: &HookRegistry, epoch: u64) {
    let targets = shared.security.installed();
    let mut failed = false;
    for target in targets.into_iter().rev() {
        if hooks.uninstall(target).is_err() {
            failed = true;
        }
    }
    shared.security.set_installed(Vec::new());
    let policy = shared.security.policy();
    publish_readback(shared, epoch, policy, false);
    if failed {
        err_once(shared, "X01", epoch, "restore_incomplete");
    }
}

fn configure_input(
    shared: &Arc<Shared>,
    hooks: &HookRegistry,
    o: &Security,
    epoch: u64,
    tokens: &mut Vec<Subscription>,
) {
    let wanted = o.input.active();
    let old = shared.security.installed();
    if !wanted {
        if !old.is_empty() {
            // Detach subscribers first (tokens were already drained by the
            // caller), then restore the original export bytes.
            cleanup_input(shared, hooks, epoch);
        } else {
            let now = shared.security.now_ms();
            if let Ok(mut r) = shared.security.runtime.lock() {
                r.configure(InputStats::default(), now);
            }
            publish_readback(shared, epoch, InputStats::default(), false);
        }
        return;
    }
    // Resolve every export before touching any code byte.
    let mut resolved: Vec<(&'static str, InputKind, HookAbi, usize)> = Vec::new();
    for (name, kind, abi) in INPUT_EXPORTS {
        match crate::win::module_export(COMMONLIB, name) {
            Ok(addr) => resolved.push((name, kind, abi, addr)),
            Err(reason) => {
                if !old.is_empty() {
                    cleanup_input(shared, hooks, epoch);
                }
                shared.security.set_installed(Vec::new());
                if let Ok(mut r) = shared.security.runtime.lock() {
                    r.configure(InputStats::default(), shared.security.now_ms());
                }
                publish_readback(shared, epoch, o.input, false);
                err_once(shared, "X01", epoch, reason);
                return;
            }
        }
    }
    let new_targets: Vec<usize> = resolved.iter().map(|(_, _, _, a)| *a).collect();
    // If the set changed (e.g. CommonLib reloaded), restore the old set.
    if !old.is_empty() && old != new_targets {
        cleanup_input(shared, hooks, epoch);
    }
    let mark = tokens.len();
    let mut added: Vec<usize> = Vec::new();
    let mut failure: Option<(&'static str, &'static str)> = None;
    for (name, kind, abi, target) in resolved {
        let fresh = !shared.security.installed().contains(&target);
        let subscriber: Arc<dyn HookSubscriber> = Arc::new(InputHook {
            shared: shared.clone(),
            epoch,
            kind,
        });
        match hooks.subscribe_abi(target, subscriber, abi) {
            Ok(token) => {
                tokens.push(token);
                if fresh {
                    added.push(target);
                }
            }
            Err(error) => {
                failure = Some((name, error.code()));
                break;
            }
        }
    }
    if let Some((_, code)) = failure {
        while tokens.len() > mark {
            if let Some(token) = tokens.pop() {
                hooks.unsubscribe(&token);
            }
        }
        for target in added.into_iter().rev() {
            let _ = hooks.uninstall(target);
        }
        if !shared.security.installed().is_empty() && old == new_targets {
            // The previous detours were already ours; restore them so a
            // failed re-subscribe never leaves stale hooks behind.
            for target in shared.security.installed().into_iter().rev() {
                let _ = hooks.uninstall(target);
            }
        }
        shared.security.set_installed(Vec::new());
        if let Ok(mut r) = shared.security.runtime.lock() {
            r.configure(InputStats::default(), shared.security.now_ms());
        }
        publish_readback(shared, epoch, o.input, false);
        err_once(shared, "X01", epoch, code);
        return;
    }
    shared.security.set_installed(new_targets);
    let now = shared.security.now_ms();
    if let Ok(mut r) = shared.security.runtime.lock() {
        r.configure(o.input, now);
    }
    publish_readback(shared, epoch, o.input, true);
    shared
        .events
        .set_supported(EventKind::InputStatsUpdated, "commonlib_export");
    shared.events.publish(EventKind::InputStatsUpdated);
}

/// Gate for the battle-log content rewrite: the option must be bound and at
/// least one modification must have been configured in this session (the
/// same `mods_touched` flag the previous suppression design used). The upload
/// itself is never suppressed: when the gate is open the serialised log is
/// sanitised/fabricated in place and the original send proceeds.
fn battle_log_rewrite_allowed(option: bool, mods_touched: bool) -> bool {
    option && mods_touched
}

fn bind_outbound(
    shared: &Arc<Shared>,
    hooks: &HookRegistry,
    a: &Access,
    tokens: &mut Vec<Subscription>,
    epoch: u64,
    flags: Outbound,
    role: OutRole,
    path: &str,
    name: &str,
    args: &[K],
    ret: K,
    ids: &[&'static str],
) -> bool {
    let method = match a.hook_method(path, name, args, ret, false) {
        Ok(m) => m,
        Err(code) => {
            for id in ids {
                err_once(shared, id, epoch, code);
            }
            return false;
        }
    };
    let armed = Arc::new(AtomicBool::new(false));
    let subscriber: Arc<dyn HookSubscriber> = Arc::new(OutboundHook {
        shared: shared.clone(),
        a: a.clone(),
        epoch,
        role,
        flags,
        armed: armed.clone(),
    });
    match hooks.subscribe_abi(method.pointer, subscriber, HookAbi::Int) {
        Ok(token) => {
            tokens.push(token);
            armed.store(true, Ordering::Release);
            true
        }
        Err(error) => {
            for id in ids {
                err_once(shared, id, epoch, error.code());
            }
            false
        }
    }
}

/// Entry point called from `Modules::configure` after display/mod hooks were
/// re-evaluated. Guarantees that input detours are restored when the option is
/// off and that a partial outbound binding never marks a domain as active.
pub(super) fn configure(
    shared: &Arc<Shared>,
    hooks: &HookRegistry,
    attached: Result<&Access>,
    o: &Security,
    mods: &Mods,
    epoch: u64,
    tokens: &mut Vec<Subscription>,
) {
    shared.security.mark_mods(mods);
    if o.input.active() {
        ensure_receipt(shared, "X01");
    }
    configure_input(shared, hooks, o, epoch, tokens);
    let out = o.outbound;
    // Ensure receipt rows exist for each requested domain.
    {
        let mut v = view_lock(shared);
        for id in out.ids() {
            v.data.receipts.entry(id.to_string()).or_default();
        }
    }
    let mut bound = [false; 6];
    if out.any() {
        match attached {
            Err(code) => {
                for id in out.ids() {
                    err_once(shared, id, epoch, code);
                }
            }
            Ok(a) => {
                if out.input || out.other {
                    let mut ids: Vec<&'static str> = Vec::new();
                    if out.input {
                        ids.push("X02-in");
                    }
                    if out.other {
                        ids.push("X02-other");
                    }
                    let ok = bind_outbound(
                        shared,
                        hooks,
                        a,
                        tokens,
                        epoch,
                        out,
                        OutRole::Analytics,
                        ANALYTICS,
                        ".ctor",
                        &[K::Class],
                        K::Void,
                        &ids,
                    );
                    if ok {
                        if out.input {
                            bound[0] = true;
                        }
                        if out.other {
                            bound[5] = true;
                        }
                        shared
                            .events
                            .set_supported(EventKind::ReportBuilding, "il2cpp_member");
                    }
                }
                if out.battle_report {
                    // Every battle-log command (normal/story/mirror/railway/
                    // bossraid) constructs ReqPacket_SubAccountLog(uuid, log,
                    // platform); rewriting the ctor argument keeps the ordinary
                    // upload path intact instead of suppressing SendLog.
                    let ok = bind_outbound(
                        shared,
                        hooks,
                        a,
                        tokens,
                        epoch,
                        out,
                        OutRole::BattleLog,
                        BATTLE_LOG_PACKET,
                        ".ctor",
                        &[K::String, K::String, K::I4],
                        K::Void,
                        &["X02-battle"],
                    );
                    bound[1] = ok;
                    if ok {
                        shared
                            .events
                            .set_supported(EventKind::ReportBuilding, "il2cpp_member");
                    }
                }
                if out.settlement {
                    let settle_args = [
                        K::U4,
                        K::Class,
                        K::Class,
                        K::I4,
                        K::Class,
                        K::I4,
                        K::I4,
                        K::Class,
                        K::Boolean,
                        K::Class,
                        K::Class,
                        K::Class,
                        K::Class,
                        K::Class,
                        K::Class,
                        K::I4,
                        K::Class,
                    ];
                    let ok_main = bind_outbound(
                        shared,
                        hooks,
                        a,
                        tokens,
                        epoch,
                        out,
                        OutRole::MirrorSettle,
                        SETTLEMENT_PACKET,
                        ".ctor",
                        &settle_args,
                        K::Void,
                        &["X02-settle"],
                    );
                    let ok_node = bind_outbound(
                        shared,
                        hooks,
                        a,
                        tokens,
                        epoch,
                        out,
                        OutRole::MirrorNode,
                        UPDATE_MIRROR_NODE,
                        ".ctor",
                        &[K::U4, K::Class, K::Class, K::Class, K::Class],
                        K::Void,
                        &["X02-settle"],
                    );
                    let ok_units = bind_outbound(
                        shared,
                        hooks,
                        a,
                        tokens,
                        epoch,
                        out,
                        OutRole::MirrorUnits,
                        UPDATE_MIRROR_UNITS,
                        ".ctor",
                        &[K::U4, K::Class],
                        K::Void,
                        &["X02-settle"],
                    );
                    let ok = ok_main | ok_node | ok_units;
                    bound[2] = ok;
                    if ok {
                        shared
                            .events
                            .set_supported(EventKind::ReportBuilding, "il2cpp_member");
                    }
                }
                if out.stage {
                    let ok_battle = bind_outbound(
                        shared,
                        hooks,
                        a,
                        tokens,
                        epoch,
                        out,
                        OutRole::StageBattle,
                        EXIT_STAGE,
                        ".ctor",
                        &[K::Class],
                        K::Void,
                        &["X02-stage"],
                    );
                    let story_args = [
                        K::U4,
                        K::Class,
                        K::Class,
                        K::Class,
                        K::Class,
                        K::I4,
                        K::Boolean,
                        K::Class,
                        K::Class,
                        K::Class,
                        K::Class,
                        K::I4,
                        K::I4,
                        K::I4,
                        K::Class,
                        K::Class,
                    ];
                    let ok_story = bind_outbound(
                        shared,
                        hooks,
                        a,
                        tokens,
                        epoch,
                        out,
                        OutRole::StageStory,
                        EXIT_STORY_NODE,
                        ".ctor",
                        &story_args,
                        K::Void,
                        &["X02-stage"],
                    );
                    let rail_args = [
                        K::Boolean,
                        K::I4,
                        K::U4,
                        K::I4,
                        K::Class,
                        K::Class,
                        K::Class,
                        K::Class,
                        K::Class,
                        K::Class,
                        K::Class,
                        K::Class,
                        K::Class,
                        K::Class,
                    ];
                    let ok_rail = bind_outbound(
                        shared,
                        hooks,
                        a,
                        tokens,
                        epoch,
                        out,
                        OutRole::StageRailway,
                        EXIT_RAILWAY_NODE,
                        ".ctor",
                        &rail_args,
                        K::Void,
                        &["X02-stage"],
                    );
                    let ok = ok_battle | ok_story | ok_rail;
                    bound[3] = ok;
                    if ok {
                        shared
                            .events
                            .set_supported(EventKind::ReportBuilding, "il2cpp_member");
                    }
                }
                if out.rpg {
                    let ok = bind_outbound(
                        shared,
                        hooks,
                        a,
                        tokens,
                        epoch,
                        out,
                        OutRole::Rpg,
                        RPG_INJECTOR,
                        RPG_METHOD,
                        &[K::Class],
                        K::ValueType,
                        &["X02-rpg"],
                    );
                    bound[4] = ok;
                    if ok {
                        shared
                            .events
                            .set_supported(EventKind::ReportBuilding, "il2cpp_member");
                    }
                }
                if out.other {
                    let ok = bind_outbound(
                        shared,
                        hooks,
                        a,
                        tokens,
                        epoch,
                        out,
                        OutRole::SpeedHack,
                        SPEED_HACK,
                        "SendReportIfNotReported",
                        &[],
                        K::Void,
                        &["X02-other"],
                    );
                    if ok {
                        bound[5] = true;
                        shared
                            .events
                            .set_supported(EventKind::ReportSending, "il2cpp_member");
                    }
                }
            }
        }
    }
    publish_outbound_flags(shared, epoch, &out, &bound);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> InputStats {
        InputStats {
            mode: INPUT_MANUAL,
            mouse_real: 120,
            mouse_synth: 8,
            key_real: 40,
            key_synth: 4,
            jitter: 25,
        }
    }

    #[test]
    fn battle_log_rewrites_instead_of_suppressing() {
        // With the switch bound and any modification configured, the log is
        // rewritten in place and the upload proceeds. Without the switch (or
        // without any touch) the original argument passes through untouched.
        assert!(battle_log_rewrite_allowed(true, true));
        assert!(!battle_log_rewrite_allowed(true, false));
        assert!(!battle_log_rewrite_allowed(false, true));
        assert!(!battle_log_rewrite_allowed(false, false));
    }

    #[test]
    fn input_modes_override_only_what_they_promise() {
        let mut r = InputRuntime::new(7);
        r.configure(InputStats::default(), 0);
        assert_eq!(r.real_override(100, true), None);
        assert_eq!(r.synth_override(100, true), None);
        assert_eq!(r.ratio_override(100, true), None);

        let mut auto = InputStats::default();
        auto.mode = INPUT_AUTO;
        r.configure(auto, 0);
        // Physical counts pass through; synthetic counters and ratios read 0.
        assert_eq!(r.real_override(100, true), None);
        assert_eq!(r.real_override(100, false), None);
        assert_eq!(r.synth_override(100, true), Some(0));
        assert_eq!(r.synth_override(100, false), Some(0));
        assert_eq!(r.ratio_override(100, true), Some(0.0));
        assert_eq!(r.ratio_override(100, false), Some(0.0));

        r.configure(base(), 500);
        assert_eq!(r.real_override(500, true), Some(120));
        assert_eq!(r.synth_override(500, true), Some(8));
        assert_eq!(r.real_override(500, false), Some(40));
        assert_eq!(r.synth_override(500, false), Some(4));
    }

    #[test]
    fn manual_window_is_consistent_and_monotonic_across_getters() {
        let mut r = InputRuntime::new(0x1234_5678);
        r.configure(base(), 1000);
        let sample0 = r.sample(1000);
        assert_eq!(sample0.mouse_real, 120);
        assert_eq!(sample0.key_synth, 4);
        // Same window (0..999ms) returns the exact same snapshot for all getters.
        for now in [1000u64, 1100, 1999] {
            assert_eq!(r.real_override(now, true), Some(sample0.mouse_real));
            assert_eq!(r.synth_override(now, true), Some(sample0.mouse_synth));
            assert_eq!(r.real_override(now, false), Some(sample0.key_real));
            assert_eq!(r.synth_override(now, false), Some(sample0.key_synth));
            let ratio = r.ratio_override(now, true).unwrap();
            assert!((ratio as f64 - synthetic_ratio(sample0.mouse_real, sample0.mouse_synth)).abs() < 1e-6);
        }
        let mut previous = sample0;
        for window in 1..=6u64 {
            let now = 1000 + window * WINDOW_MS;
            let now_sample = r.sample(now);
            assert!(now_sample.mouse_real >= previous.mouse_real);
            assert!(now_sample.mouse_synth >= previous.mouse_synth);
            assert!(now_sample.key_real >= previous.key_real);
            assert!(now_sample.key_synth >= previous.key_synth);
            assert!(now_sample.mouse_real <= 150);
            assert!(now_sample.mouse_synth <= 10);
            let ratio = r.ratio_override(now, true).unwrap();
            let expect = synthetic_ratio(now_sample.mouse_real, now_sample.mouse_synth) as f32;
            assert_eq!(ratio, expect);
            // Counts and ratio getters at the same instant belong to one window.
            assert_eq!(r.real_override(now, true), Some(now_sample.mouse_real));
            assert_eq!(r.synth_override(now, true), Some(now_sample.mouse_synth));
            previous = now_sample;
        }
        // RawInput_Reset restarts the window from the base counts.
        r.reset(8000);
        assert_eq!(r.real_override(8000, true), Some(120));
        assert_eq!(r.sample(8600 + 1000).mouse_real, r.sample(9000).mouse_real);
    }

    #[test]
    fn manual_zero_and_extreme_counts_stay_bounded() {
        let mut input = InputStats {
            mode: INPUT_MANUAL,
            mouse_real: 0,
            mouse_synth: 0,
            key_real: neo_game_enhancement::security::MAX_COUNT,
            key_synth: 1,
            jitter: 50,
        };
        let mut r = InputRuntime::new(99);
        r.configure(input, 0);
        let s = r.sample(10 * WINDOW_MS);
        assert_eq!((s.mouse_real, s.mouse_synth), (0, 0));
        assert_eq!(s.key_real, neo_game_enhancement::security::MAX_COUNT);
        assert!(s.key_real >= input.key_real);
        assert!(s.key_synth <= 2);
        input.mode = 9;
        assert_eq!(input.valid(), false);
    }
}
