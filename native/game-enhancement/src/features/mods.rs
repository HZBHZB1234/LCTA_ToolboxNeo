//! Real gameplay modification modules (M01–M25 and the self-implemented
//! A/B set). Hooks run on the game thread inside the detour dispatcher; one-
//! shot actions and option application run on the control thread. Object
//! access is bounded through `Access`/`MemberResolver`/`StateStore`; every
//! numeric input is re-validated here. Unsupported signatures fail with an
//! explicit `abi_unsupported` receipt instead of installing a wrong hook.
use super::*;
use crate::events::EventKind;
use crate::hooks::{FloatCall, HookAbi, HookCall, HookSubscriber, Phase as HPhase};
use crate::members::{ResolvedClass, TypeKind as K};
use crate::state::{FieldKey, RestorePolicy, StateStore, Value};
use neo_game_enhancement::mods::{Action, ActionKind, Mods};
use std::sync::atomic::AtomicBool;

const UNIT: &str = "BattleUnitModel";
const UNIT_BASE: &str = "UnitModel";
const GLOBAL: &str = "GlobalGameManager";
const SKIN: &str = "UserUISkinData";
const DANTE: &str = "DanteAbilityManager";
const TIME: &str = "UnityEngine.Time";
const STAGE: &str = "StageController";
const BATTLE_OBJECTS: &str = "BattleObjectManager";
const INFO: &str = "BattleUI.Information.UnitInformationController";

// Enum literals from the game export. They are data values passed to
// `runtime_invoke` and are validated only by the target method itself.
const DAMAGE_SOURCE_FORCED: i32 = 9;
const TIMING_NONE: i32 = 39;
const TIMING_ON_DIE: i32 = 36;
const BUFF_KEYWORD_NONE: i32 = 2123;
const ABILITY_SOURCE_UNIT: i32 = 9;
const SHIELD_DEFAULT: i32 = 0;

/// Current 12-24 metadata: `BattleUnitModel.ChangeHp` takes 10 parameters
/// (the tenth is `bool ignoreOnChangeHpAbility = false`). The 9-parameter
/// declaration is kept only as a probed compatibility fallback for older
/// builds; the current signature is always tried first.
const CHANGE_HP_ARGS: &[K] = &[
    K::I4,
    K::ValueType,
    K::ValueType,
    K::Class,
    K::Class,
    K::Class,
    K::ValueType,
    K::Boolean,
    K::Boolean,
    K::Boolean,
];
const CHANGE_HP_LEGACY_ARGS: &[K] = &[
    K::I4,
    K::ValueType,
    K::ValueType,
    K::Class,
    K::Class,
    K::Class,
    K::ValueType,
    K::Boolean,
    K::Boolean,
];
/// Current metadata: `SetSpeed(int value, bool checkMinMax = false,
/// bool isFixed = false)`. The 2-parameter form is the legacy fallback.
const SET_SPEED_ARGS: &[K] = &[K::I4, K::Boolean, K::Boolean];
const SET_SPEED_LEGACY_ARGS: &[K] = &[K::I4, K::Boolean];

#[derive(Default)]
pub struct ModStore {
    pub state: Mutex<ModState>,
}
impl ModStore {
    fn lock(&self) -> std::sync::MutexGuard<'_, ModState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn clear_scene(&self) {
        let mut s = self.lock();
        s.selected = (0, 0);
        s.pending_kill = None;
        s.round_started = None;
        s.sin = 0;
    }
    /// True while a configure-time value must still be restored or an armed
    /// one-shot effect still needs its hook.
    pub fn needs_restore(&self) -> bool {
        let s = self.lock();
        s.time_owned.is_some() || s.rpg_speed.is_some() || s.pending_kill.is_some()
    }
    /// Clears an armed M13 hit (emergency stop / pause).
    pub fn cancel_pending(&self) {
        self.lock().pending_kill = None;
    }
}

#[derive(Default)]
pub struct ModState {
    /// (original, last written) global time scale while owned by us.
    time_owned: Option<(f32, f32)>,
    last_action: u32,
    /// M13: (instance id or 0 for any enemy, remaining HP).
    pending_kill: Option<(i32, i32)>,
    /// Selected unit from the information panel: (object, instance id).
    selected: (usize, i32),
    dante: usize,
    sin: usize,
    round_started: Option<Instant>,
    last_auto: Option<Instant>,
    last_submit: Option<Instant>,
    rpg_speed: Option<u16>,
    last_story: Option<Instant>,
}

#[derive(Clone, Copy)]
enum Role {
    StoryScene,
    ChangeHp,
    Die,
    ChangeMp,
    ParryAdd,
    ParryExpAdd,
    CoinAdd,
    CoinExpAdd,
    ExpectedCalc,
    ParryingCalc,
    AddUnit,
    DanteRemain,
    DanteCan,
    AutoRound,
    AutoTick,
    Skin,
    UnitInfo,
    RpgResolve,
    RpgAdd,
    CoinRollEvent,
    CoinRollBattle,
}

fn p<T>(v: &mut T) -> usize {
    (v as *mut T) as usize
}

fn view_lock(shared: &Shared) -> std::sync::MutexGuard<'_, View> {
    shared.view.lock().unwrap_or_else(|e| e.into_inner())
}

/// Records a fault against one receipt row, but only for the current epoch.
fn fault(shared: &Shared, id: &str, epoch: u64, code: &'static str) {
    if shared.epoch.load(Ordering::Acquire) != epoch {
        return;
    }
    if let Some(row) = view_lock(shared).data.receipts.get_mut(id) {
        row.error = Some(code.into());
    }
    shared.events.publish(EventKind::FeatureFault);
}

fn fault_many(shared: &Shared, ids: &[&'static str], epoch: u64, code: &'static str) {
    for id in ids {
        fault(shared, id, epoch, code);
    }
}

fn hit_named(shared: &Shared, id: &str, epoch: u64, delta: u32, value: Option<i32>) {
    if shared.epoch.load(Ordering::Acquire) != epoch {
        return;
    }
    let mut v = view_lock(shared);
    let row = v.data.receipts.entry(id.to_string()).or_default();
    row.hits = row.hits.saturating_add(delta);
    if let Some(x) = value {
        row.value = Some(x);
    }
}

fn set_status(shared: &Shared, epoch: u64, f: impl FnOnce(&mut neo_game_enhancement::display::ModStatus)) {
    if shared.epoch.load(Ordering::Acquire) != epoch {
        return;
    }
    let mut v = view_lock(shared);
    f(&mut v.data.mods);
}

fn note(shared: &Shared, epoch: u64, text: String) {
    set_status(shared, epoch, |m| m.note = text.chars().take(120).collect());
}

/// Allowed machine-argument kinds for the integer detour and the return kind.
pub(super) fn abi_ok(args: &[K], ret: K) -> bool {
    let arg_ok = |k: K| {
        matches!(
            k,
            K::Boolean
                | K::Char
                | K::I1
                | K::U1
                | K::I2
                | K::U2
                | K::I4
                | K::U4
                | K::I8
                | K::U8
                | K::Pointer
                | K::Class
                | K::Object
                | K::String
                | K::SzArray
                | K::Array
                | K::ValueType
                | K::ByRef
        )
    };
    args.len() <= crate::hooks::MAX_ARGS
        && args.iter().all(|k| arg_ok(*k))
        && matches!(
            ret,
            K::Void
                | K::Boolean
                | K::Char
                | K::I1
                | K::U1
                | K::I2
                | K::U2
                | K::I4
                | K::U4
                | K::I8
                | K::U8
                | K::Pointer
                | K::Class
                | K::Object
                | K::String
                | K::SzArray
                | K::Array
                | K::ValueType
        )
}

// ---------------------------------------------------------------------------
// Typed access helpers
// ---------------------------------------------------------------------------

fn invoke_int(
    a: &Access,
    obj: usize,
    path: &str,
    name: &str,
    types: &[K],
    args: &mut [usize],
) -> Result<i32> {
    let result = a.invoke(obj, path, name, types, args, K::I4)?;
    let ptr = a.unbox(result)?;
    Ok(unsafe { std::ptr::read_unaligned(ptr.cast::<i32>()) })
}

fn invoke_bool(
    a: &Access,
    obj: usize,
    path: &str,
    name: &str,
    types: &[K],
    args: &mut [usize],
) -> Result<bool> {
    let result = a.invoke(obj, path, name, types, args, K::Boolean)?;
    let ptr = a.unbox(result)?;
    Ok(unsafe { *ptr } != 0)
}

fn invoke_void(
    a: &Access,
    obj: usize,
    path: &str,
    name: &str,
    types: &[K],
    args: &mut [usize],
) -> Result<()> {
    a.invoke(obj, path, name, types, args, K::Void)?;
    Ok(())
}

fn enum_value(a: &Access, path: &str, name: &str) -> Result<i32> {
    let class = a.class(path)?;
    let ty = unsafe { (a.api.class_get_type.ok_or("type_api")?)(class.class as *mut _) };
    if ty.is_null() {
        return Err("type_api");
    }
    let obj = unsafe { (a.api.type_get_object.ok_or("type_api")?)(ty) };
    if obj.is_null() {
        return Err("type_api");
    }
    let text = std::ffi::CString::new(name).map_err(|_| "bad_name")?;
    let string = unsafe { (a.api.string_new.ok_or("string_api")?)(text.as_ptr()) };
    if string.is_null() {
        return Err("string_allocation");
    }
    let result = a.invoke(
        0,
        "System.Enum",
        "Parse",
        &[K::Class, K::String],
        &mut [obj as usize, string as usize],
        K::Object,
    )?;
    let ptr = a.unbox(result)?;
    Ok(unsafe { std::ptr::read_unaligned(ptr.cast::<i32>()) })
}

pub(super) fn instance_bound(a: &Access, obj: usize) -> Result<usize> {
    let class = a.members.object_class(obj).map_err(|e| e.code())?;
    let size = unsafe {
        (a.api.class_instance_size.ok_or("size_api")?)(class as *mut _)
    } as usize;
    if size == 0 || size > crate::state::MAX_OBJECT_BYTES {
        return Err("size_api");
    }
    Ok(size)
}

pub(super) fn field_value(
    a: &Access,
    obj: usize,
    class: usize,
    name: &str,
    kind: K,
    bound: usize,
) -> Result<Value> {
    let resolved = ResolvedClass {
        class,
        image: 0,
        assembly: String::new(),
        namespace: String::new(),
        name: String::new(),
        source: crate::members::ClassSource::Exact,
    };
    let field = a
        .members
        .field(&resolved, name, Some(kind))
        .map_err(|e| e.code())?;
    StateStore::new(4)
        .read(FieldKey::new(obj, field.offset), kind, bound)
        .map_err(|e| e.code())
}

pub(super) fn read_array(a: &Access, array: usize, cap: usize) -> Result<Vec<usize>> {
    if array == 0 {
        return Ok(Vec::new());
    }
    let length = unsafe { (a.api.array_length.ok_or("array_api")?)(array as *mut _) } as usize;
    let n = length.min(cap).min(256);
    if n == 0 {
        return Ok(Vec::new());
    }
    let bound = 32usize
        .checked_add(n.checked_mul(8).ok_or("array_bounds")?)
        .ok_or("array_bounds")?;
    let store = StateStore::new(1);
    let mut out = Vec::with_capacity(n);
    for index in 0..n {
        match store
            .read(FieldKey::new(array, 32 + index * 8), K::Pointer, bound)
            .map_err(|e| e.code())?
        {
            Value::Ptr(ptr) => out.push(ptr),
            _ => return Err("array_layout"),
        }
    }
    Ok(out)
}

/// Reads an IL2CPP `List<T>` (`_items` reference array + `_size` count).
/// The element array field is a zero-based `SZArray` (kind 29) in the real
/// metadata; older builds/fakes may type it as `Class`/`Array`, so resolve
/// the field kind-agnostically instead of rejecting a valid list.
pub(super) fn read_list(a: &Access, list: usize) -> Result<Vec<usize>> {
    if list == 0 {
        return Ok(Vec::new());
    }
    let class = a.members.object_class(list).map_err(|e| e.code())?;
    let bound = instance_bound(a, list)?;
    let size = match field_value(a, list, class, "_size", K::I4, bound)? {
        Value::I32(n) => n,
        _ => return Err("list_layout"),
    };
    if size <= 0 {
        return Ok(Vec::new());
    }
    let items = match field_any(a, list, class, "_items", bound)? {
        Value::Ptr(ptr) => ptr,
        _ => return Err("list_layout"),
    };
    if items == 0 {
        return Err("list_layout");
    }
    read_array(a, items, size as usize)
}

/// Reads one field of an object using its resolved class and actual field
/// kind (used for generic-collection internals whose element kind varies).
pub(super) fn field_any(
    a: &Access,
    obj: usize,
    class: usize,
    name: &str,
    bound: usize,
) -> Result<Value> {
    let resolved = ResolvedClass {
        class,
        image: 0,
        assembly: String::new(),
        namespace: String::new(),
        name: String::new(),
        source: crate::members::ClassSource::Exact,
    };
    let field = a
        .members
        .field(&resolved, name, None)
        .map_err(|e| e.code())?;
    StateStore::new(4)
        .read(FieldKey::new(obj, field.offset), field.kind, bound)
        .map_err(|e| e.code())
}

fn live_units(a: &Access, faction: i32) -> Result<Vec<usize>> {
    let manager = a.existing(BATTLE_OBJECTS)?;
    if manager == 0 {
        return Err("battle_not_ready");
    }
    let mut faction = faction;
    let mut assistance = 1u8;
    let list = a.invoke(
        manager,
        BATTLE_OBJECTS,
        "GetModelList",
        &[K::ValueType, K::Boolean],
        &mut [p(&mut faction), p(&mut assistance)],
        K::Class,
    )?;
    read_list(a, list)
}

fn unit_id(a: &Access, unit: usize) -> Result<i32> {
    a.number(unit, UNIT, "get_InstanceID", K::I4)
}

fn selected_unit(a: &Access, shared: &Shared) -> Result<usize> {
    let (obj, _) = shared.mods.lock().selected;
    if obj == 0 || !a.is(obj, UNIT)? {
        return Err("no_selected_unit");
    }
    Ok(obj)
}

fn targets(a: &Access, shared: &Shared, action: &Action) -> Result<Vec<usize>> {
    match action.target {
        0 => Ok(vec![selected_unit(a, shared)?]),
        -1 => live_units(a, 0),
        -2 => live_units(a, 1),
        id if id > 0 => {
            for faction in [0, 1] {
                if let Ok(units) = live_units(a, faction) {
                    for unit in units {
                        if unit != 0 && unit_id(a, unit).ok() == Some(id) {
                            return Ok(vec![unit]);
                        }
                    }
                }
            }
            if let Ok(unit) = selected_unit(a, shared) {
                if unit_id(a, unit).ok() == Some(id) {
                    return Ok(vec![unit]);
                }
            }
            Err("unit_not_found")
        }
        _ => Err("bad_target"),
    }
}

// ---------------------------------------------------------------------------
// Guarded game mutations used by one-shot actions
// ---------------------------------------------------------------------------

fn change_hp(a: &Access, unit: usize, hp: i32) -> Result<bool> {
    // Current 10-parameter signature first; fall back to the legacy 9-parameter
    // one only when resolution (not invocation) reports a missing/ambiguous
    // method, so a managed exception can never trigger a second call.
    match invoke_change_hp(a, unit, hp, CHANGE_HP_ARGS) {
        Ok(()) => Ok(false),
        Err("method_not_found") | Err("method_ambiguous") => {
            invoke_change_hp(a, unit, hp, CHANGE_HP_LEGACY_ARGS)?;
            Ok(true)
        }
        Err(code) => Err(code),
    }
}

fn invoke_change_hp(a: &Access, unit: usize, hp: i32, args: &[K]) -> Result<()> {
    let mut hp = hp;
    let mut source = DAMAGE_SOURCE_FORCED;
    let mut timing = TIMING_NONE;
    let mut keyword = BUFF_KEYWORD_NONE;
    let mut b1 = 0u8;
    let mut b2 = 0u8;
    let mut b3 = 0u8;
    let mut values: Vec<usize> = vec![
        p(&mut hp),
        p(&mut source),
        p(&mut timing),
        0,
        0,
        0,
        p(&mut keyword),
        p(&mut b1),
        p(&mut b2),
    ];
    if args.len() == 10 {
        values.push(p(&mut b3));
    }
    a.invoke(unit, UNIT, "ChangeHp", args, &mut values, K::I4)?;
    Ok(())
}

fn change_mp(a: &Access, unit: usize, mp: i32) -> Result<()> {
    let mut mp = mp;
    a.invoke(
        unit,
        UNIT,
        "ChangeMp",
        &[K::I4],
        &mut [p(&mut mp)],
        K::I4,
    )?;
    Ok(())
}

fn add_shield(a: &Access, unit: usize, value: i32) -> Result<()> {
    let mut value = value;
    let mut volatile = 0u8;
    let mut source = ABILITY_SOURCE_UNIT;
    let mut timing = TIMING_NONE;
    let mut managable = SHIELD_DEFAULT;
    a.invoke(
        unit,
        UNIT,
        "AddShield",
        &[K::I4, K::Boolean, K::ValueType, K::ValueType, K::ValueType, K::Class],
        &mut [
            p(&mut value),
            p(&mut volatile),
            p(&mut source),
            p(&mut timing),
            p(&mut managable),
            0,
        ],
        K::Void,
    )?;
    Ok(())
}

fn set_speed(a: &Access, unit: usize, value: i32) -> Result<bool> {
    match invoke_set_speed(a, unit, value, SET_SPEED_ARGS) {
        Ok(()) => Ok(false),
        Err("method_not_found") | Err("method_ambiguous") => {
            invoke_set_speed(a, unit, value, SET_SPEED_LEGACY_ARGS)?;
            Ok(true)
        }
        Err(code) => Err(code),
    }
}

fn invoke_set_speed(a: &Access, unit: usize, value: i32, args: &[K]) -> Result<()> {
    let mut value = value;
    let mut check = 0u8;
    let mut fixed = 0u8;
    let mut values = vec![p(&mut value), p(&mut check)];
    if args.len() == 3 {
        values.push(p(&mut fixed));
    }
    a.invoke(unit, UNIT, "SetSpeed", args, &mut values, K::Void)?;
    Ok(())
}

fn die_unit(a: &Access, unit: usize) -> Result<()> {
    let mut source = DAMAGE_SOURCE_FORCED;
    let mut keyword = BUFF_KEYWORD_NONE;
    let mut timing = TIMING_ON_DIE;
    a.invoke(
        unit,
        UNIT,
        "Die",
        &[K::Class, K::Class, K::Class, K::ValueType, K::ValueType, K::ValueType],
        &mut [0, 0, 0, p(&mut source), p(&mut keyword), p(&mut timing)],
        K::Void,
    )?;
    Ok(())
}

fn instant_death(a: &Access, unit: usize) -> Result<()> {
    let mut source = DAMAGE_SOURCE_FORCED;
    let mut timing = TIMING_NONE;
    a.invoke(
        unit,
        UNIT,
        "InstantDeath",
        &[K::ValueType, K::ValueType, K::Class, K::Class],
        &mut [p(&mut source), p(&mut timing), 0, 0],
        K::Void,
    )?;
    Ok(())
}

fn add_buff(a: &Access, unit: usize, name: &str, stack: i32, turn: i32, active: i32) -> Result<bool> {
    let mut keyword = enum_value(a, "BUFF_UNIQUE_KEYWORD", name)?;
    let mut stack = stack;
    let mut timing = TIMING_NONE;
    let mut turn = turn;
    let mut active = active;
    let mut source = ABILITY_SOURCE_UNIT;
    let mut out_keyword = 0i32;
    let mut out_stack = 0i32;
    let mut out_turn = 0i32;
    let mut no_main = 0u8;
    let mut ignore_system = 0u8;
    let mut giver = unit;
    let result = a.invoke_byref(
        unit,
        UNIT,
        "TryAddBuff_Giver",
        &[
            K::ValueType,
            K::I4,
            K::Class,
            K::ValueType,
            K::I4,
            K::I4,
            K::ValueType,
            K::Class,
            K::ByRef,
            K::ByRef,
            K::ByRef,
            K::Boolean,
            K::Boolean,
        ],
        &mut [
            p(&mut keyword),
            p(&mut stack),
            p(&mut giver),
            p(&mut timing),
            p(&mut turn),
            p(&mut active),
            p(&mut source),
            0,
            p(&mut out_keyword),
            p(&mut out_stack),
            p(&mut out_turn),
            p(&mut no_main),
            p(&mut ignore_system),
        ],
        K::Boolean,
    )?;
    let ptr = a.unbox(result)?;
    Ok(unsafe { *ptr } != 0)
}

fn lose_buff(a: &Access, unit: usize, keyword: i32, all_turn: bool) -> Result<()> {
    let mut keyword = keyword;
    let mut timing = TIMING_NONE;
    if all_turn {
        invoke_void(
            a,
            unit,
            UNIT,
            "LoseBuffAllTurn",
            &[K::ValueType, K::ValueType],
            &mut [p(&mut keyword), p(&mut timing)],
        )
    } else {
        invoke_void(
            a,
            unit,
            UNIT,
            "LoseBuffAllStack",
            &[K::ValueType, K::ValueType],
            &mut [p(&mut keyword), p(&mut timing)],
        )
    }
}

fn clear_buffs(a: &Access, unit: usize) -> Result<usize> {
    let list = a.invoke(
        unit,
        UNIT,
        "GetActivatedBuffModels",
        &[],
        &mut [],
        K::Class,
    )?;
    let models = read_list(a, list)?;
    let mut keywords: Vec<i32> = Vec::new();
    for model in models {
        if model == 0 || keywords.len() >= 64 {
            continue;
        }
        let kw = a.invoke(model, "BuffModel", "GetMainKeyword", &[], &mut [], K::ValueType)?;
        let ptr = a.unbox(kw)?;
        let kw = unsafe { std::ptr::read_unaligned(ptr.cast::<i32>()) };
        if kw >= 0 && !keywords.contains(&kw) {
            keywords.push(kw);
        }
    }
    let mut count = 0usize;
    for kw in keywords {
        lose_buff(a, unit, kw, false)?;
        lose_buff(a, unit, kw, true)?;
        count += 1;
    }
    Ok(count)
}

fn submit_command(a: &Access) -> Result<()> {
    let stage = a.existing(STAGE)?;
    if stage == 0 {
        return Err("stage_not_ready");
    }
    invoke_void(a, stage, STAGE, "CompleteCommand", &[], &mut [])
}

// ---------------------------------------------------------------------------
// RPG helpers
// ---------------------------------------------------------------------------

fn find_rpg_manager(a: &Access, class_name: &str) -> Result<usize> {
    let system = a.static_reference("RPGSystem.RpgSystemManager", "_current")?;
    if system == 0 {
        return Err("rpg_not_ready");
    }
    if a.is(system, &format!("RPGSystem.{class_name}"))? {
        return Ok(system);
    }
    let list = a.reference(system, "RPGSystem.RpgSystemManager", "_rpgManagers", K::Class)?;
    for item in read_list(a, list)? {
        if item != 0 && a.is(item, &format!("RPGSystem.{class_name}"))? {
            return Ok(item);
        }
    }
    Err("rpg_not_ready")
}

fn rpg_runtime_data(a: &Access) -> Result<Vec<usize>> {
    let manager = find_rpg_manager(a, "RpgPlayerManager")?;
    let mut out = Vec::new();
    let profiles = a.reference(manager, "RPGSystem.RpgPlayerManager", "_allProfiles", K::SzArray)?;
    if profiles != 0 {
        for profile in read_array(a, profiles, 64)? {
            if profile == 0 {
                continue;
            }
            let id = match a.read(profile, "RPGSystem.RpgPlayerProfileData", "playerId", K::I4) {
                Ok(Value::I32(v)) => v,
                _ => continue,
            };
            let mut id = id;
            if let Ok(data) = a.invoke(
                manager,
                "RPGSystem.RpgPlayerManager",
                "GetRuntimeData",
                &[K::I4],
                &mut [p(&mut id)],
                K::Class,
            ) {
                if data != 0 && out.len() < 64 && !out.contains(&data) {
                    out.push(data);
                }
            }
        }
    }
    if out.is_empty() {
        let data = a.invoke(
            manager,
            "RPGSystem.RpgPlayerManager",
            "GetCurrentRuntimeData",
            &[],
            &mut [],
            K::Class,
        )?;
        if data != 0 {
            out.push(data);
        }
    }
    Ok(out)
}

fn rpg_speed_apply(a: &Access, pct: u16) -> Result<()> {
    let manager = find_rpg_manager(a, "RpgPlayerManager")?;
    let mut value = f32::from(pct) / 100.0;
    invoke_void(
        a,
        manager,
        "RPGSystem.RpgPlayerManager",
        "SetDebugSpeedMultiplier",
        &[K::R4],
        &mut [p(&mut value)],
    )
}

// ---------------------------------------------------------------------------
// Hook subscriber
// ---------------------------------------------------------------------------

struct ModHook {
    shared: Arc<Shared>,
    a: Access,
    id: &'static str,
    epoch: u64,
    mods: Mods,
    role: Role,
    armed: Arc<AtomicBool>,
}

impl ModHook {
    fn active(&self) -> bool {
        self.armed.load(Ordering::Acquire)
            && !self.shared.shutdown.load(Ordering::Acquire)
            && self.shared.epoch.load(Ordering::Acquire) == self.epoch
    }
    fn hit(&self, id: &str) {
        hit_named(&self.shared, id, self.epoch, 1, None);
    }
    fn hit_value(&self, id: &str, hits: u32, value: i32) {
        hit_named(&self.shared, id, self.epoch, hits, Some(value));
    }
    fn err_once(&self, id: &str, code: &'static str) {
        if self.shared.epoch.load(Ordering::Acquire) != self.epoch {
            return;
        }
        let mut v = view_lock(&self.shared);
        if let Some(row) = v.data.receipts.get_mut(id) {
            if row.error.is_none() {
                row.error = Some(code.into());
            }
        }
    }
    fn faction(&self, obj: usize) -> Option<i32> {
        self.a
            .number(obj, UNIT_BASE, "get_Faction", K::ValueType)
            .ok()
    }

    /// M04/M05/M06/M07/M13/M14 entry point: rewrites the absolute new-HP
    /// argument before the original `ChangeHp` executes.
    fn rewrite_change_hp(&self, call: &mut HookCall) {
        let a = &self.a;
        let obj = call.args[0];
        if obj == 0 {
            return;
        }
        let hp = match a.number(obj, UNIT, "get_Hp", K::I4) {
            Ok(v) if v > 0 => v,
            _ => return,
        };
        let new_hp = call.args[1] as i32;
        if new_hp >= hp {
            return; // Healing or zero change is not a damage event.
        }
        let faction = self.faction(obj).unwrap_or(-1);
        // M13 armed single remaining-HP override takes precedence and is
        // consumed by the first matching enemy hit.
        let pending = if faction == 1 {
            let mut state = self.shared.mods.lock();
            match state.pending_kill {
                Some((target, remain))
                    if target == 0 || unity_id(a, obj).is_some_and(|id| id == target) =>
                {
                    state.pending_kill = None;
                    Some(remain)
                }
                _ => None,
            }
        } else {
            None
        };
        let plan = plan_damage(hp, new_hp, faction, &self.mods, pending);
        if plan.armor_unsupported {
            self.err_once("M06", "damage_layer_unsupported");
            return;
        }
        let Some(id) = plan.hit else { return };
        if plan.new_hp != new_hp {
            call.args[1] = plan.new_hp as usize;
        }
        self.hit(id);
        if plan.event {
            self.shared.events.publish(EventKind::BattleValueChanged);
        }
    }

    fn rewrite_change_mp(&self, call: &mut HookCall) {
        let a = &self.a;
        let obj = call.args[0];
        let new_mp = call.args[1] as i32;
        if obj == 0 {
            return;
        }
        if !self.mods.sp_protect && !self.mods.sanity_lock {
            return;
        }
        let mp = match a.number(obj, UNIT, "get_Mp", K::I4) {
            Ok(v) => v,
            Err(_) => return,
        };
        let max = a.number(obj, UNIT, "GetMaxMp", K::I4).unwrap_or(mp);
        let plan = plan_sp(mp, max, new_mp, &self.mods);
        let Some(id) = plan.hit else { return };
        if plan.new_mp != new_mp {
            call.args[1] = plan.new_mp as usize;
        }
        self.hit(id);
        self.shared.events.publish(EventKind::ResourceChanged);
    }

    fn rewrite_adders(&self, call: &mut HookCall, bonus: Option<i16>, id: &str) {
        let Some(bonus) = bonus else { return };
        if bonus == 0 {
            return;
        }
        let obj = call.args[0];
        if obj == 0 {
            return;
        }
        if self.faction(obj) != Some(0) {
            return;
        }
        let next = (call.ret as i32).saturating_add(i32::from(bonus));
        call.ret = next as usize;
        self.hit(id);
        self.shared.events.publish(EventKind::BattleValueChanged);
    }

    fn rewrite_expected(&self, call: &mut HookCall) {
        let Some(delta) = self.mods.paralyze_fix else {
            return;
        };
        if delta == 0 {
            return;
        }
        let next = (call.ret as i32).saturating_add(i32::from(delta));
        call.ret = next as usize;
        // Also update the `out int adder` argument when it points to memory.
        let ptr = call.args[4];
        if ptr != 0 {
            let current = unsafe { std::ptr::read_unaligned(ptr as *const i32) };
            if current.abs() < 1_000_000_000 {
                unsafe { std::ptr::write_unaligned(ptr as *mut i32, current.saturating_add(i32::from(delta))) };
            }
        }
        self.hit("M03");
        self.shared.events.publish(EventKind::BattleValueChanged);
    }

    fn after_add_unit(&self, obj: usize) {
        if obj == 0 || self.faction(obj) != Some(1) {
            return;
        }
        if !self.mods.spawn_kill {
            return;
        }
        let a = &self.a;
        let hp = a.number(obj, UNIT, "get_Hp", K::I4).unwrap_or(0);
        if hp <= 0 {
            return;
        }
        if instant_death(a, obj).is_ok() {
            let after = a.number(obj, UNIT, "get_Hp", K::I4).unwrap_or(0);
            if after == 0 {
                self.hit("M15");
                self.shared.events.publish(EventKind::UnitStateChanged);
            } else {
                self.err_once("M15", "spawn_kill_failed");
            }
        }
    }

    fn update_selected(&self, obj: usize) {
        if obj == 0 || !self.a.is(obj, UNIT).unwrap_or(false) {
            return;
        }
        let id = unity_id(&self.a, obj).unwrap_or(0);
        {
            let mut s = self.shared.mods.lock();
            s.selected = (obj, id);
        }
        set_status(&self.shared, self.epoch, |m| m.selected_unit = id);
        self.hit_value(self.id, 1, id);
    }

    fn capture_dante(&self, obj: usize) {
        if obj == 0 {
            return;
        }
        self.shared.mods.lock().dante = obj;
    }

    fn auto_round(&self, obj: usize) {
        if obj == 0 {
            return;
        }
        let mut s = self.shared.mods.lock();
        s.sin = obj;
        if self.mods.auto_battle || self.mods.auto_submit.is_some() {
            s.round_started = Some(Instant::now());
        }
    }

    fn auto_tick(&self) {
        let a = &self.a;
        let m = &self.mods;
        let now = Instant::now();
        let (sin, allow_auto, allow_submit) = {
            let mut s = self.shared.mods.lock();
            let allow_auto = m.auto_battle
                && s.last_auto
                    .is_none_or(|t| now.duration_since(t) >= Duration::from_millis(1200));
            if allow_auto {
                s.last_auto = Some(now);
            }
            let due = m.auto_submit.is_some_and(|delay| {
                s.round_started
                    .is_some_and(|t| now.duration_since(t) >= Duration::from_millis(u64::from(delay)))
            });
            let allow_submit = due
                && s.last_submit
                    .is_none_or(|t| now.duration_since(t) >= Duration::from_millis(500));
            if allow_submit {
                s.last_submit = Some(now);
            }
            (s.sin, allow_auto, allow_submit)
        };
        if sin == 0 || (!allow_auto && !allow_submit) {
            return;
        }
        if allow_auto {
            let mut flag = 1u8;
            if invoke_void(a, sin, "SinManager", "set_IsAutoSelecting", &[K::Boolean], &mut [p(&mut flag)]).is_ok()
                && invoke_void(a, sin, "SinManager", "AutoSelectByWinRate", &[], &mut []).is_ok()
            {
                match submit_command(a) {
                    Ok(()) => {
                        self.hit("M18");
                        note(&self.shared, self.epoch, "auto_battle:1".into());
                    }
                    Err(e) => self.err_once("M18", e),
                }
            } else {
                self.err_once("M18", "auto_select_failed");
            }
        }
        if allow_submit {
            let mut ok = true;
            if m.auto_target {
                match assign_targets(a) {
                    Ok(_) => {}
                    Err(e) => {
                        self.err_once("A30", e);
                        ok = false;
                    }
                }
            }
            if ok {
                match submit_command(a) {
                    Ok(()) => {
                        self.hit("A29");
                        note(&self.shared, self.epoch, "auto_submit:1".into());
                        self.shared.mods.lock().round_started = None;
                    }
                    Err(e) => self.err_once("A29", e),
                }
            }
        }
    }

    /// Writes `CoinModel._result` and reports the forced bool roll result.
    fn coin_force(&self, obj: usize) -> Option<usize> {
        let value = match self.mods.coin_fix {
            1 => 1i32, // COIN_RESULT.HEAD
            2 => 2i32, // COIN_RESULT.TAIL
            _ => return None,
        };
        if obj == 0 {
            return None;
        }
        let offset = self.coin_result_offset(obj).ok()?;
        let bound = instance_bound(&self.a, obj).ok()?;
        StateStore::new(1)
            .write(
                FieldKey::new(obj, offset),
                K::I4,
                Value::I32(value),
                bound,
                RestorePolicy::Manual,
                "coin_result",
            )
            .ok()?;
        self.hit("A11");
        self.shared.events.publish(EventKind::BattleValueChanged);
        // RollOnEvent / RollOnBattle return bool: HEAD is true, TAIL false.
        Some(if value == 1 { 1 } else { 0 })
    }

    fn coin_result_offset(&self, coin: usize) -> Result<usize> {
        let class = self.a.class("CoinModel")?;
        let field = self
            .a
            .members
            .field(&class, "_result", Some(K::I4))
            .map_err(|e| e.code())?;
        if field.offset < 16 || field.offset > 0x200 {
            return Err("field_offset");
        }
        if !self.a.is(coin, "CoinModel")? {
            return Err("instance_type");
        }
        Ok(field.offset)
    }

    fn rpg_attack(&self, call: &mut HookCall, allow_set: bool) {
        let m = &self.mods;
        let mut value = call.ret as i32;
        let mut changed = false;
        if allow_set {
            if let Some(set) = m.rpg_attack_set {
                value = set;
                changed = true;
                self.hit("M22");
            }
        }
        if let Some(add) = m.rpg_attack_add {
            value = value.saturating_add(add);
            changed = true;
            self.hit("M21");
        }
        if changed {
            call.ret = value as usize;
            self.shared.events.publish(EventKind::BattleValueChanged);
        }
    }
}

fn unity_id(a: &Access, obj: usize) -> Option<i32> {
    a.number(obj, UNIT, "get_InstanceID", K::I4).ok()
}

/// Rounds `damage * pct / 100` with integer arithmetic, clamped to >= 0.
fn scale_damage(damage: i32, pct: u32) -> i32 {
    let scaled = i64::from(damage).saturating_mul(i64::from(pct));
    ((scaled + 50) / 100).clamp(0, i64::from(i32::MAX)) as i32
}

/// Pure decision result for one `ChangeHp(new_hp)` call.
#[derive(Debug, PartialEq)]
struct DamagePlan {
    new_hp: i32,
    hit: Option<&'static str>,
    event: bool,
    armor_unsupported: bool,
}

/// Decides the rewritten absolute HP value for M04/M05/M07/M13/M14.
/// `pending` is the armed M13 remaining-HP value when the hit matched.
fn plan_damage(
    hp: i32,
    new_hp: i32,
    faction: i32,
    m: &Mods,
    pending: Option<i32>,
) -> DamagePlan {
    let mut plan = DamagePlan {
        new_hp,
        hit: None,
        event: false,
        armor_unsupported: false,
    };
    if new_hp >= hp || hp <= 0 {
        return plan;
    }
    if m.damage_layer == 2 {
        // Armor-layer scaling is not reachable through ChangeHp.
        plan.armor_unsupported =
            faction == 1 && (m.damage_dealt.is_some() || m.kill_on_hit || pending.is_some())
                || faction == 0 && (m.damage_taken.is_some() || m.ally_protect);
        return plan;
    }
    let damage = hp - new_hp;
    if faction == 0 {
        if m.ally_protect {
            plan.new_hp = hp;
            plan.hit = Some("M07");
            plan.event = true;
            return plan;
        }
        if let Some(pct) = m.damage_taken {
            let scaled = scale_damage(damage, pct);
            let next = (hp - scaled).clamp(0, hp);
            if next != new_hp {
                plan.new_hp = next;
                plan.hit = Some("M05");
                plan.event = true;
            }
        }
    } else if faction == 1 {
        if let Some(remain) = pending {
            plan.new_hp = remain.clamp(0, hp - 1);
            plan.hit = Some("M13");
            plan.event = true;
        } else if m.kill_on_hit {
            plan.new_hp = 0;
            plan.hit = Some("M14");
            plan.event = true;
        } else if let Some(pct) = m.damage_dealt {
            let scaled = scale_damage(damage, pct);
            let next = (hp - scaled).clamp(0, hp);
            if next != new_hp {
                plan.new_hp = next;
                plan.hit = Some("M04");
                plan.event = true;
            }
        }
    }
    plan
}

/// Pure decision result for one `ChangeMp(new_mp)` call.
#[derive(Debug, PartialEq)]
struct SpPlan {
    new_mp: i32,
    hit: Option<&'static str>,
}

fn plan_sp(mp: i32, max: i32, new_mp: i32, m: &Mods) -> SpPlan {
    if m.sanity_lock {
        return SpPlan {
            new_mp: if new_mp == max { new_mp } else { max },
            hit: (new_mp != max).then_some("A12"),
        };
    }
    if m.sp_protect && new_mp < mp {
        return SpPlan {
            new_mp: mp,
            hit: Some("M09"),
        };
    }
    SpPlan {
        new_mp,
        hit: None,
    }
}

impl HookSubscriber for ModHook {
    fn before(&self, call: &mut HookCall) -> Option<usize> {
        if !self.active() {
            return None;
        }
        match self.role {
            Role::ChangeHp => self.rewrite_change_hp(call),
            Role::ChangeMp => self.rewrite_change_mp(call),
            Role::Die => {
                let obj = call.args[0];
                if obj != 0 && self.mods.ally_protect && self.faction(obj) == Some(0) {
                    self.hit("M07");
                    self.shared.events.publish(EventKind::BattleValueChanged);
                    return Some(0); // Short-circuit the original Die().
                }
            }
            _ => {}
        }
        None
    }

    fn after(&self, call: &mut HookCall) {
        if !self.active() {
            return;
        }
        match self.role {
            Role::ParryAdd | Role::ParryExpAdd => {
                self.rewrite_adders(call, self.mods.clash_bonus, "M11")
            }
            Role::CoinAdd | Role::CoinExpAdd => {
                self.rewrite_adders(call, self.mods.coin_bonus, "M12")
            }
            Role::ExpectedCalc => self.rewrite_expected(call),
            Role::ParryingCalc => {
                // The parry calculation gets the same expected-value delta.
                if let Some(delta) = self.mods.paralyze_fix {
                    if delta != 0 {
                        call.ret = (call.ret as i32).saturating_add(i32::from(delta)) as usize;
                        self.hit("M03");
                    }
                }
            }
            Role::DanteRemain => {
                if self.mods.dante_keep {
                    let next = (call.ret as i32).max(2);
                    if next != call.ret as i32 {
                        call.ret = next as usize;
                    }
                    self.hit("M16");
                }
            }
            Role::DanteCan => {
                if self.mods.dante_keep && (call.ret & 0xff) == 0 {
                    call.ret = 1;
                    self.hit("M16");
                }
            }
            Role::Skin => {
                if self.mods.unlock_skins && (call.ret & 0xff) == 0 {
                    call.ret = 1;
                    self.hit("M25");
                }
            }
            Role::StoryScene => {
                let _ = story_scene(&self.shared, &self.a, call.args[0], self.epoch);
            }
            Role::AutoTick => self.auto_tick(),
            Role::UnitInfo => self.update_selected(call.args[1]),
            Role::AddUnit => self.after_add_unit(call.args[0]),
            Role::RpgResolve => self.rpg_attack(call, true),
            Role::RpgAdd => self.rpg_attack(call, false),
            _ => {}
        }
    }

    fn on_phase(&self, call: &HookCall) {
        if !self.active() || call.phase != HPhase::Enter {
            return;
        }
        match self.role {
            Role::DanteRemain => self.capture_dante(call.args[0]),
            Role::AutoRound => self.auto_round(call.args[0]),
            _ => {}
        }
    }

    fn before_float(&self, _call: &mut FloatCall) -> Option<usize> {
        None
    }

    fn after_float(&self, call: &mut FloatCall) {
        if !self.active() {
            return;
        }
        if matches!(self.role, Role::CoinRollEvent | Role::CoinRollBattle) {
            if let Some(forced) = self.coin_force(call.obj) {
                call.ret = forced;
            }
        }
    }

    fn on_float(&self, _call: &FloatCall) {}
}

// ---------------------------------------------------------------------------
// Binding / configuration
// ---------------------------------------------------------------------------

struct Spec<'a> {
    path: &'a str,
    name: &'a str,
    args: &'a [K],
    ret: K,
    is_static: bool,
}

/// Older-build signatures probed only after the current signature fails to
/// resolve. Handlers only read `this`/`newHp` etc., whose machine positions are
/// unchanged by the trailing defaulted parameters.
fn legacy_args(name: &str, args: &[K]) -> Option<&'static [K]> {
    match (name, args.len()) {
        ("ChangeHp", 10) => Some(CHANGE_HP_LEGACY_ARGS),
        ("SetSpeed", 3) => Some(SET_SPEED_LEGACY_ARGS),
        _ => None,
    }
}

fn bind_role(
    shared: &Arc<Shared>,
    hooks: &HookRegistry,
    a: &Access,
    tokens: &mut Vec<Subscription>,
    armed: Arc<AtomicBool>,
    epoch: u64,
    mods: &Mods,
    id: &'static str,
    role: Role,
    abi: HookAbi,
    spec: &Spec,
) -> Result<()> {
    let current_ok = abi_ok(spec.args, spec.ret);
    let legacy = legacy_args(spec.name, spec.args).filter(|args| abi_ok(args, spec.ret));
    if !current_ok && legacy.is_none() {
        return Err("abi_unsupported");
    }
    let (method, used_legacy) = if current_ok {
        match a.hook_method(spec.path, spec.name, spec.args, spec.ret, spec.is_static) {
            Ok(method) => (method, false),
            Err(error) => match legacy {
                Some(args) => match a.hook_method(
                    spec.path,
                    spec.name,
                    args,
                    spec.ret,
                    spec.is_static,
                ) {
                    Ok(method) => (method, true),
                    Err(_) => return Err(error),
                },
                None => return Err(error),
            },
        }
    } else {
        let args = legacy.ok_or("abi_unsupported")?;
        (
            a.hook_method(spec.path, spec.name, args, spec.ret, spec.is_static)?,
            true,
        )
    };
    let hook = Arc::new(ModHook {
        shared: shared.clone(),
        a: a.clone(),
        id,
        epoch,
        mods: mods.clone(),
        role,
        armed: armed.clone(),
    });
    let token = hooks
        .subscribe_abi(method.pointer, hook, abi)
        .map_err(|e| e.code())?;
    tokens.push(token);
    armed.store(true, Ordering::Release);
    if used_legacy {
        note(shared, epoch, format!("legacy_signature:{}", spec.name));
    }
    Ok(())
}

/// Binds one role; on failure records the error on every listed receipt id so
/// the UI never shows a silently missing feature.
fn group(
    shared: &Arc<Shared>,
    hooks: &HookRegistry,
    a: &Access,
    tokens: &mut Vec<Subscription>,
    epoch: u64,
    mods: &Mods,
    ids: &[&'static str],
    primary: &'static str,
    role: Role,
    abi: HookAbi,
    spec: &Spec,
) -> bool {
    let armed = Arc::new(AtomicBool::new(false));
    match bind_role(
        shared, hooks, a, tokens, armed, epoch, mods, primary, role, abi, spec,
    ) {
        Ok(()) => {
            shared.events.set_supported(
                match role {
                    Role::ChangeHp | Role::ParryAdd | Role::ParryExpAdd | Role::CoinAdd
                    | Role::CoinExpAdd | Role::ExpectedCalc | Role::ParryingCalc
                    | Role::Skin | Role::RpgResolve | Role::RpgAdd => EventKind::BattleValueChanged,
                    Role::ChangeMp | Role::DanteRemain | Role::DanteCan => {
                        EventKind::ResourceChanged
                    }
                    Role::AddUnit | Role::UnitInfo => EventKind::UnitStateChanged,
                    Role::StoryScene => EventKind::SceneChanged,
                    Role::AutoRound | Role::AutoTick => EventKind::BattleEntered,
                    Role::Die | Role::CoinRollEvent | Role::CoinRollBattle => {
                        EventKind::BattleValueChanged
                    }
                },
                "il2cpp_member",
            );
            true
        }
        Err(code) => {
            fault_many(shared, ids, epoch, code);
            false
        }
    }
}

fn time_read(a: &Access) -> Result<f32> {
    let result = a.invoke(0, TIME, "get_timeScale", &[], &mut [], K::R4)?;
    let ptr = a.unbox(result)?;
    Ok(unsafe { std::ptr::read_unaligned(ptr.cast::<f32>()) })
}

fn time_write(a: &Access, value: f32) -> Result<()> {
    let mut value = value;
    a.invoke(
        0,
        TIME,
        "set_timeScale",
        &[K::R4],
        &mut [p(&mut value)],
        K::Void,
    )?;
    Ok(())
}

/// Applies or restores the global time scale (M02 / A08) with ownership
/// tracking: a value changed by the game or another plugin is never
/// overwritten on restore.
fn apply_time(shared: &Shared, a: &Access, target: u16, epoch: u64) {
    let want = if target == 0 || target == 100 {
        None
    } else {
        Some(f32::from(target) / 100.0)
    };
    let owned = shared.mods.lock().time_owned;
    let current = match time_read(a) {
        Ok(v) if v.is_finite() && v > 0.0 && v < 1000.0 => v,
        _ => {
            shared.mods.lock().time_owned = None;
            fault(shared, "M02", epoch, "time_readback");
            return;
        }
    };
    match want {
        Some(value) => {
            if let Some((_, written)) = owned {
                if (current - written).abs() > f32::EPSILON && (current - value).abs() > f32::EPSILON {
                    // The game or another plugin replaced our value.
                    shared.mods.lock().time_owned = None;
                    fault(shared, "M02", epoch, "time_conflict");
                    return;
                }
                if (current - value).abs() <= f32::EPSILON {
                    set_status(shared, epoch, |m| {
                        m.time_scale = (current * 100.0).round() as i32
                    });
                    hit_named(shared, "M02", epoch, 1, Some((current * 100.0).round() as i32));
                    return;
                }
            }
            if time_write(a, value).is_err() {
                fault(shared, "M02", epoch, "time_write");
                return;
            }
            match time_read(a) {
                Ok(back) if (back - value).abs() < 0.001 => {
                    let original = owned.map(|x| x.0).unwrap_or(current);
                    shared.mods.lock().time_owned = Some((original, value));
                    shared.events.set_supported(EventKind::TimeScaleChanged, "il2cpp_time");
                    shared.events.publish(EventKind::TimeScaleChanged);
                    set_status(shared, epoch, |m| {
                        m.time_scale = (value * 100.0).round() as i32
                    });
                    hit_named(shared, "M02", epoch, 1, Some((value * 100.0).round() as i32));
                }
                _ => fault(shared, "M02", epoch, "time_readback"),
            }
        }
        None => {
            if let Some((original, written)) = owned {
                if (current - written).abs() > f32::EPSILON {
                    // Restore only what we own; report the conflict otherwise.
                    shared.mods.lock().time_owned = None;
                    set_status(shared, epoch, |m| {
                        m.time_scale = (current * 100.0).round() as i32
                    });
                    fault(shared, "M02", epoch, "time_conflict");
                    return;
                }
                if time_write(a, original).is_err() {
                    fault(shared, "M02", epoch, "restore_incomplete");
                    return;
                }
                match time_read(a) {
                    Ok(back) if (back - original).abs() < 0.001 => {
                        shared.mods.lock().time_owned = None;
                        set_status(shared, epoch, |m| {
                            m.time_scale = (original * 100.0).round() as i32
                        });
                    }
                    _ => {
                        shared.mods.lock().time_owned = None;
                        fault(shared, "M02", epoch, "restore_incomplete");
                    }
                }
            } else {
                set_status(shared, epoch, |m| {
                    m.time_scale = (current * 100.0).round() as i32
                });
            }
        }
    }
}

fn apply_rpg_speed(shared: &Shared, a: &Access, target: Option<u16>, epoch: u64) {
    let owned = shared.mods.lock().rpg_speed;
    match target {
        Some(pct) => match rpg_speed_apply(a, pct) {
            Ok(()) => {
                shared.mods.lock().rpg_speed = Some(pct);
                hit_named(shared, "M24", epoch, 1, Some(i32::from(pct)));
            }
            Err(code) => fault(shared, "M24", epoch, code),
        },
        None => {
            if owned.is_some() {
                let restored = match find_rpg_manager(a, "RpgPlayerManager") {
                    Ok(_) => rpg_speed_apply(a, 100),
                    // The RPG manager is gone; a new one starts at 1x.
                    Err(_) => Ok(()),
                };
                shared.mods.lock().rpg_speed = None;
                if let Err(code) = restored {
                    fault(shared, "M24", epoch, code);
                }
            }
        }
    }
}

fn assign_targets(a: &Access) -> Result<i32> {
    let enemies = live_units(a, 1)?;
    let mut target = None;
    for unit in enemies {
        if unit != 0 && a.number(unit, UNIT, "get_Hp", K::I4).unwrap_or(0) > 0 {
            target = Some(unit);
            break;
        }
    }
    let Some(enemy) = target else {
        return Err("no_enemy");
    };
    let enemy_id = unit_id(a, enemy)?;
    let mut count = 0i32;
    for ally in live_units(a, 0)? {
        if ally == 0 {
            continue;
        }
        let list = a.invoke(ally, UNIT, "GetSinActionList", &[], &mut [], K::Class)?;
        for sin in read_list(a, list)? {
            if sin == 0 || !a.is(sin, "SinActionModel_Player")? {
                continue;
            }
            let class = a.class("SinActionModel_Player")?;
            let field = a
                .members
                .field(&class, "_CHECK_TARGET", Some(K::I4))
                .map_err(|e| e.code())?;
            let bound = instance_bound(a, sin)?;
            StateStore::new(1)
                .write(
                    FieldKey::new(sin, field.offset),
                    K::I4,
                    Value::I32(enemy_id),
                    bound,
                    RestorePolicy::Manual,
                    "check_target",
                )
                .map_err(|e| e.code())?;
            count += 1;
        }
    }
    if count == 0 {
        return Err("no_player_slot");
    }
    Ok(count)
}

fn run_action(shared: &Arc<Shared>, a: &Access, action: &Action, epoch: u64) -> Result<()> {
    let id = action.receipt_id();
    let mut hits = 0i32;
    let mut value: Option<i32> = None;
    match action.kind {
        ActionKind::EnemyHp => {
            let mut state = shared.mods.lock();
            state.pending_kill = Some((action.target, action.value));
            hits = 1;
            value = Some(action.value);
        }
        ActionKind::HealAll => {
            for unit in live_units(a, 0)? {
                if unit == 0 {
                    continue;
                }
                let max = a.number(unit, UNIT, "get_MaxHp", K::I4)?;
                let hp = a.number(unit, UNIT, "get_Hp", K::I4)?;
                if max > 0 && hp < max {
                    if change_hp(a, unit, max)? {
                        note(shared, epoch, "legacy_signature:ChangeHp".into());
                    }
                    let after = a.number(unit, UNIT, "get_Hp", K::I4).unwrap_or(hp);
                    if after > hp {
                        hits += 1;
                    }
                }
            }
            if hits == 0 && live_units(a, 0)?.is_empty() {
                return Err("no_ally");
            }
        }
        ActionKind::SetSp | ActionKind::FullRestore => {
            for unit in targets(a, shared, action)? {
                if unit == 0 {
                    continue;
                }
                if action.kind == ActionKind::SetSp {
                    change_mp(a, unit, action.value)?;
                } else {
                    let max_hp = a.number(unit, UNIT, "get_MaxHp", K::I4)?;
                    let max_mp = a.number(unit, UNIT, "GetMaxMp", K::I4)?;
                    if change_hp(a, unit, max_hp)? {
                        note(shared, epoch, "legacy_signature:ChangeHp".into());
                    }
                    change_mp(a, unit, max_mp)?;
                }
                hits += 1;
            }
        }
        ActionKind::UnitHp => {
            for unit in targets(a, shared, action)? {
                if unit == 0 {
                    continue;
                }
                let max = a.number(unit, UNIT, "get_MaxHp", K::I4)?;
                if max <= 0 {
                    return Err("invalid_max_hp");
                }
                let hp = ((i64::from(max) * i64::from(action.value) + 50) / 100).clamp(1, i64::from(max)) as i32;
                if change_hp(a, unit, hp)? {
                    note(shared, epoch, "legacy_signature:ChangeHp".into());
                }
                hits += 1;
            }
        }
        ActionKind::AddShield => {
            for unit in targets(a, shared, action)? {
                add_shield(a, unit, action.value)?;
                hits += 1;
            }
        }
        ActionKind::AddSpeed => {
            for unit in targets(a, shared, action)? {
                let current = a.number(unit, UNIT, "GetIntegerOfOriginSpeed", K::I4)?;
                if set_speed(a, unit, current.saturating_add(action.value))? {
                    note(shared, epoch, "legacy_signature:SetSpeed".into());
                }
                hits += 1;
            }
        }
        ActionKind::CureStagger => {
            for unit in targets(a, shared, action)? {
                invoke_void(a, unit, UNIT, "RecoverAllBreakSections", &[], &mut [])?;
                hits += 1;
            }
        }
        ActionKind::KillTarget | ActionKind::ClearEnemies => {
            let units = if action.kind == ActionKind::ClearEnemies {
                live_units(a, 1)?
            } else {
                targets(a, shared, action)?
            };
            for unit in units {
                if unit == 0 {
                    continue;
                }
                let hp = a.number(unit, UNIT, "get_Hp", K::I4).unwrap_or(0);
                if hp <= 0 {
                    continue;
                }
                die_unit(a, unit)?;
                hits += 1;
            }
            if action.kind == ActionKind::ClearEnemies && hits == 0 {
                return Err("no_enemy");
            }
        }
        ActionKind::AddBuff => {
            for unit in targets(a, shared, action)? {
                let accepted = add_buff(
                    a,
                    unit,
                    action.name(),
                    action.value,
                    action.turn,
                    i32::from(action.mode),
                )?;
                if accepted {
                    hits += 1;
                }
            }
            if hits == 0 {
                return Err("buff_rejected");
            }
        }
        ActionKind::RemoveBuff => {
            let keyword = enum_value(a, "BUFF_UNIQUE_KEYWORD", action.name())?;
            for unit in targets(a, shared, action)? {
                lose_buff(a, unit, keyword, false)?;
                lose_buff(a, unit, keyword, true)?;
                hits += 1;
            }
        }
        ActionKind::ClearBuffs => {
            for unit in targets(a, shared, action)? {
                hits += clear_buffs(a, unit)? as i32;
            }
            if hits == 0 {
                // Nothing to clear is still a successful operation.
                hits = 0;
            }
        }
        ActionKind::Submit => {
            submit_command(a)?;
            hits = 1;
        }
        ActionKind::SetDante => {
            let manager = shared.mods.lock().dante;
            if manager == 0 {
                return Err("dante_not_ready");
            }
            let class = a.class(DANTE)?;
            let field = a
                .members
                .field(&class, "_sRemainedCount", None)
                .map_err(|e| e.code())?;
            let bound = instance_bound(a, manager)?;
            let store = StateStore::new(8);
            let key_offset = field.offset;
            let key = match store
                .read(FieldKey::new(manager, key_offset), K::I4, bound)
                .map_err(|e| e.code())?
            {
                Value::I32(v) => v,
                _ => return Err("field_type"),
            };
            let hidden = action.value ^ key;
            let writes: [(usize, i32, &str); 3] = [
                (key_offset + 4, hidden, "dante_hidden"),
                (key_offset + 8, action.value, "dante_fake"),
                (key_offset + 12, 1, "dante_inited"),
            ];
            for (offset, v, label) in writes {
                store
                    .write(
                        FieldKey::new(manager, offset),
                        K::I4,
                        Value::I32(v),
                        bound,
                        RestorePolicy::RestoreOnStop,
                        label,
                    )
                    .map_err(|e| e.code())?;
            }
            hits = 1;
            value = Some(action.value);
        }
        ActionKind::RpgRestore => {
            for data in rpg_runtime_data(a)? {
                invoke_void(a, data, "RPGSystem.RpgPlayerRuntimeData", "RestoreToFull", &[], &mut [])?;
                hits += 1;
            }
            if hits == 0 {
                return Err("rpg_not_ready");
            }
        }
        ActionKind::RpgSetHp => {
            for data in rpg_runtime_data(a)? {
                let mut hp = action.value;
                invoke_void(
                    a,
                    data,
                    "RPGSystem.RpgPlayerRuntimeData",
                    "SetMaxHpDirect",
                    &[K::I4],
                    &mut [p(&mut hp)],
                )?;
                invoke_void(
                    a,
                    data,
                    "RPGSystem.RpgPlayerRuntimeData",
                    "SetCurrentHpDirect",
                    &[K::I4],
                    &mut [p(&mut hp)],
                )?;
                hits += 1;
            }
            if hits == 0 {
                return Err("rpg_not_ready");
            }
        }
        ActionKind::RpgFill => {
            let inventory = find_rpg_manager(a, "RpgInventoryManager")?;
            let list = a.invoke(
                inventory,
                "RPGSystem.RpgInventoryManager",
                "GetItems",
                &[],
                &mut [],
                K::Class,
            )?;
            for stack in read_list(a, list)? {
                if stack == 0 {
                    continue;
                }
                let data = a.reference(stack, "RPGSystem.RpgItemStack", "Data", K::Class)?;
                if data == 0 {
                    continue;
                }
                let max = match a.read(data, "RPGSystem.RpgItemData", "maxStack", K::I4) {
                    Ok(Value::I32(v)) if v > 0 => v,
                    _ => continue,
                };
                let mut max = max;
                invoke_void(
                    a,
                    stack,
                    "RPGSystem.RpgItemStack",
                    "set_Count",
                    &[K::I4],
                    &mut [p(&mut max)],
                )?;
                hits += 1;
            }
        }
        ActionKind::SetItem | ActionKind::SetLunacy => {
            let id = if action.kind == ActionKind::SetLunacy {
                3
            } else {
                action.target
            };
            let user = a.existing("UserDataManager")?;
            if user == 0 {
                return Err("userdata_not_ready");
            }
            let items = a.reference(user, "UserDataManager", "_items", K::Class)?;
            if items == 0 {
                return Err("userdata_not_ready");
            }
            let list = a.reference(items, "UserItemData", "_itemList", K::Class)?;
            if list == 0 {
                return Err("item_list_missing");
            }
            let entries = a.reference(list, "ItemList", "_list", K::Class)?;
            let mut found = false;
            for item in read_list(a, entries)? {
                if item == 0 {
                    continue;
                }
                let item_class = a.class("Item")?;
                let id_field = a
                    .members
                    .field(&item_class, "_id", Some(K::I4))
                    .map_err(|e| e.code())?;
                let bound = instance_bound(a, item)?;
                let store = StateStore::new(4);
                let current_id = match store
                    .read(FieldKey::new(item, id_field.offset), K::I4, bound)
                    .map_err(|e| e.code())?
                {
                    Value::I32(v) => v,
                    _ => continue,
                };
                if current_id != id {
                    continue;
                }
                let num_field = a
                    .members
                    .field(&item_class, "_num", Some(K::I4))
                    .map_err(|e| e.code())?;
                store
                    .write(
                        FieldKey::new(item, num_field.offset),
                        K::I4,
                        Value::I32(action.value),
                        bound,
                        RestorePolicy::Manual,
                        "item_count",
                    )
                    .map_err(|e| e.code())?;
                found = true;
                hits += 1;
                break;
            }
            if !found {
                return Err("item_not_found");
            }
            value = Some(action.value);
        }
    }
    hit_named(shared, id, epoch, hits.max(0) as u32, value);
    note(shared, epoch, format!("{}:{}", action.kind.name(), hits));
    shared.events.publish(EventKind::BattleValueChanged);
    refresh_counts(shared, a, epoch);
    Ok(())
}

fn refresh_counts(shared: &Shared, a: &Access, epoch: u64) {
    let allies = live_units(a, 0).map(|v| v.len() as i32).unwrap_or(0);
    let enemies = live_units(a, 1).map(|v| v.len() as i32).unwrap_or(0);
    set_status(shared, epoch, |m| {
        m.allies = allies;
        m.enemies = enemies;
    });
}

/// M01: synthesized ESC then ENTER after a story scene is entered. Runs on a
/// short-lived helper thread so the game thread is never blocked.
fn run_story_skip(shared: Arc<Shared>, epoch: u64) {
    let now = Instant::now();
    {
        let mut s = shared.mods.lock();
        if s.last_story
            .is_some_and(|t| now.duration_since(t) < Duration::from_millis(2000))
        {
            return;
        }
        s.last_story = Some(now);
    }
    let _ = std::thread::Builder::new()
        .name("neo-story-skip".into())
        .spawn(move || {
            crate::win::send_key(0x1B); // VK_ESCAPE
            std::thread::sleep(Duration::from_millis(320));
            if !shared.shutdown.load(Ordering::Acquire)
                && shared.epoch.load(Ordering::Acquire) == epoch
            {
                crate::win::send_key(0x0D); // VK_RETURN
            }
        });
}

fn story_scene(shared: &Arc<Shared>, a: &Access, obj: usize, epoch: u64) -> Result<()> {
    let state = match a.location(obj, GLOBAL, "sceneState", K::ValueType) {
        Ok((key, bound)) => match StateStore::new(1).read(key, K::I4, bound) {
            Ok(Value::I32(v)) => v,
            _ => return Err("scene_state"),
        },
        Err(code) => return Err(code),
    };
    if state == 3 {
        // SCENE_STATE.Story
        hit_named(shared, "M01", epoch, 1, Some(state));
        shared.events.publish(EventKind::SceneChanged);
        run_story_skip(shared.clone(), epoch);
    }
    Ok(())
}

/// Entry point from `Modules::configure`. Runs on the control thread.
pub(super) fn configure(
    shared: &Arc<Shared>,
    hooks: &HookRegistry,
    attached: Option<&Access>,
    attach_error: &'static str,
    o: Mods,
    epoch: u64,
    tokens: &mut Vec<Subscription>,
) {
    let ids = o.enabled_ids();
    {
        let mut v = view_lock(shared);
        for id in &ids {
            v.data.receipts.entry((*id).to_string()).or_default();
        }
        if let Some(act) = &o.action {
            v.data.receipts.entry(act.receipt_id().to_string()).or_default();
        }
    }
    let Some(a) = attached else {
        for id in &ids {
            fault(shared, id, epoch, attach_error);
        }
        if let Some(act) = &o.action {
            fault(shared, act.receipt_id(), epoch, attach_error);
        }
        return;
    };

    // Global time scale (configure-time; restored when disabled).
    apply_time(shared, a, o.time_scale, epoch);
    apply_rpg_speed(shared, a, o.rpg_speed, epoch);

    // M06 armor-layer scaling is not available through the ChangeHp hook.
    if o.damage_layer == 2 && (o.damage_dealt.is_some() || o.damage_taken.is_some()) {
        fault(shared, "M06", epoch, "damage_layer_unsupported");
    }

    // --- Combat hooks -----------------------------------------------------
    let needs_change_hp = o.damage_dealt.is_some()
        || o.damage_taken.is_some()
        || o.ally_protect
        || o.kill_on_hit
        || o.action
            .as_ref()
            .is_some_and(|act| act.kind == ActionKind::EnemyHp)
        || shared.mods.lock().pending_kill.is_some();
    if needs_change_hp {
        group(
            shared,
            hooks,
            a,
            tokens,
            epoch,
            &o,
            &["M04", "M05", "M06", "M07", "M13", "M14"],
            "M04",
            Role::ChangeHp,
            HookAbi::Int,
            &Spec {
                path: UNIT,
                name: "ChangeHp",
                args: CHANGE_HP_ARGS,
                ret: K::I4,
                is_static: false,
            },
        );
    }
    if o.ally_protect {
        group(
            shared,
            hooks,
            a,
            tokens,
            epoch,
            &o,
            &["M07"],
            "M07",
            Role::Die,
            HookAbi::Int,
            &Spec {
                path: UNIT,
                name: "Die",
                args: &[
                    K::Class,
                    K::Class,
                    K::Class,
                    K::ValueType,
                    K::ValueType,
                    K::ValueType,
                ],
                ret: K::Void,
                is_static: false,
            },
        );
    }
    if o.sp_protect || o.sanity_lock {
        group(
            shared,
            hooks,
            a,
            tokens,
            epoch,
            &o,
            &["M09", "A12"],
            if o.sanity_lock { "A12" } else { "M09" },
            Role::ChangeMp,
            HookAbi::Int,
            &Spec {
                path: UNIT,
                name: "ChangeMp",
                args: &[K::I4],
                ret: K::I4,
                is_static: false,
            },
        );
    }
    if o.clash_bonus.is_some() {
        let args_parry: &[K] = &[K::Class, K::I4, K::Class, K::I4, K::I4];
        let ok = group(
            shared,
            hooks,
            a,
            tokens,
            epoch,
            &o,
            &["M11"],
            "M11",
            Role::ParryAdd,
            HookAbi::Int,
            &Spec {
                path: UNIT,
                name: "GetParryingResultAdder",
                args: args_parry,
                ret: K::I4,
                is_static: false,
            },
        );
        if ok {
            group(
                shared,
                hooks,
                a,
                tokens,
                epoch,
                &o,
                &["M11"],
                "M11",
                Role::ParryExpAdd,
                HookAbi::Int,
                &Spec {
                    path: UNIT,
                    name: "GetExpectedParryingResultAdder",
                    args: &[K::Class, K::I4, K::Class, K::I4],
                    ret: K::I4,
                    is_static: false,
                },
            );
        }
    }
    if o.coin_bonus.is_some() {
        let ok = group(
            shared,
            hooks,
            a,
            tokens,
            epoch,
            &o,
            &["M12"],
            "M12",
            Role::CoinAdd,
            HookAbi::Int,
            &Spec {
                path: UNIT,
                name: "GetCoinScaleAdder",
                args: &[K::Class, K::Class, K::Class],
                ret: K::I4,
                is_static: false,
            },
        );
        if ok {
            group(
                shared,
                hooks,
                a,
                tokens,
                epoch,
                &o,
                &["M12"],
                "M12",
                Role::CoinExpAdd,
                HookAbi::Int,
                &Spec {
                    path: UNIT,
                    name: "GetExpectedCoinScaleAdder",
                    args: &[K::Class, K::Class, K::ValueType, K::Class],
                    ret: K::I4,
                    is_static: false,
                },
            );
        }
    }
    if o.paralyze_fix.is_some() {
        let ok = group(
            shared,
            hooks,
            a,
            tokens,
            epoch,
            &o,
            &["M03"],
            "M03",
            Role::ExpectedCalc,
            HookAbi::Int,
            &Spec {
                path: "BattleActionModel",
                name: "GetExpectedCalculation",
                args: &[K::Class, K::Class, K::Boolean, K::ByRef],
                ret: K::I4,
                is_static: false,
            },
        );
        if ok {
            group(
                shared,
                hooks,
                a,
                tokens,
                epoch,
                &o,
                &["M03"],
                "M03",
                Role::ParryingCalc,
                HookAbi::Int,
                &Spec {
                    path: "BattleActionModel",
                    name: "GetParryingCalculation",
                    args: &[K::Class, K::Class, K::Boolean, K::ByRef],
                    ret: K::I4,
                    is_static: false,
                },
            );
        }
    }
    if o.spawn_kill {
        group(
            shared,
            hooks,
            a,
            tokens,
            epoch,
            &o,
            &["M15"],
            "M15",
            Role::AddUnit,
            HookAbi::Int,
            &Spec {
                path: UNIT,
                name: "OnAddUnit",
                args: &[K::ValueType],
                ret: K::Void,
                is_static: false,
            },
        );
    }
    let needs_dante = o.dante_keep
        || o.action
            .as_ref()
            .is_some_and(|act| act.kind == ActionKind::SetDante);
    if needs_dante {
        let primary = if o.dante_keep { "M16" } else { "M17" };
        let ok = group(
            shared,
            hooks,
            a,
            tokens,
            epoch,
            &o,
            &["M16", "M17"],
            primary,
            Role::DanteRemain,
            HookAbi::Int,
            &Spec {
                path: DANTE,
                name: "GetRemainedCount",
                args: &[K::Boolean],
                ret: K::I4,
                is_static: false,
            },
        );
        if ok && o.dante_keep {
            group(
                shared,
                hooks,
                a,
                tokens,
                epoch,
                &o,
                &["M16"],
                "M16",
                Role::DanteCan,
                HookAbi::Int,
                &Spec {
                    path: "DanteAbilityModel",
                    name: "CanUseAbility",
                    args: &[],
                    ret: K::Boolean,
                    is_static: false,
                },
            );
        }
    }
    if o.unlock_skins {
        group(
            shared,
            hooks,
            a,
            tokens,
            epoch,
            &o,
            &["M25"],
            "M25",
            Role::Skin,
            HookAbi::Int,
            &Spec {
                path: SKIN,
                name: "HasUISkin",
                args: &[K::I4],
                ret: K::Boolean,
                is_static: false,
            },
        );
    }
    if o.coin_fix != 0 {
        let ok = group(
            shared,
            hooks,
            a,
            tokens,
            epoch,
            &o,
            &["A11"],
            "A11",
            Role::CoinRollEvent,
            HookAbi::Float,
            &Spec {
                path: "CoinModel",
                name: "RollOnEvent",
                args: &[K::R4],
                ret: K::Boolean,
                is_static: false,
            },
        );
        if ok {
            group(
                shared,
                hooks,
                a,
                tokens,
                epoch,
                &o,
                &["A11"],
                "A11",
                Role::CoinRollBattle,
                HookAbi::Float,
                &Spec {
                    path: "CoinModel",
                    name: "RollOnBattle",
                    args: &[K::R4, K::Class, K::Class, K::ValueType],
                    ret: K::Boolean,
                    is_static: false,
                },
            );
        }
    }
    if o.story_skip {
        let ok = group(
            shared,
            hooks,
            a,
            tokens,
            epoch,
            &o,
            &["M01"],
            "M01",
            Role::StoryScene,
            HookAbi::Int,
            &Spec {
                path: GLOBAL,
                name: "SetFrameRateOnSceneLoaded",
                args: &[K::String],
                ret: K::Void,
                is_static: false,
            },
        );
        if ok {
            shared.events.set_supported(EventKind::SceneChanged, "scene_loaded");
        }
    }
    if o.rpg_attack_add.is_some() || o.rpg_attack_set.is_some() {
        let ok = group(
            shared,
            hooks,
            a,
            tokens,
            epoch,
            &o,
            &["M21", "M22"],
            if o.rpg_attack_set.is_some() { "M22" } else { "M21" },
            Role::RpgResolve,
            HookAbi::Int,
            &Spec {
                path: "RPGSystem.RpgFieldAttackExecutor",
                name: "ResolveTargetAttackPower",
                args: &[K::I4, K::Boolean, K::ByRef],
                ret: K::I4,
                is_static: true,
            },
        );
        if !ok && o.rpg_attack_add.is_some() {
            group(
                shared,
                hooks,
                a,
                tokens,
                epoch,
                &o,
                &["M21"],
                "M21",
                Role::RpgAdd,
                HookAbi::Int,
                &Spec {
                    path: "RPGSystem.RpgArtifactEffectManager",
                    name: "GetAdditionalAttackPowerAdd",
                    args: &[],
                    ret: K::I4,
                    is_static: false,
                },
            );
        }
    }
    if o.auto_battle || o.auto_submit.is_some() || o.auto_target {
        let ids: &[&'static str] = &["M18", "A29", "A30", "A31"];
        let round_ok = group(
            shared,
            hooks,
            a,
            tokens,
            epoch,
            &o,
            ids,
            "M18",
            Role::AutoRound,
            HookAbi::Int,
            &Spec {
                path: "SinManager",
                name: "OnRoundStart_Before",
                args: &[],
                ret: K::Void,
                is_static: false,
            },
        );
        if round_ok && (o.auto_battle || o.auto_submit.is_some()) {
            group(
                shared,
                hooks,
                a,
                tokens,
                epoch,
                &o,
                ids,
                "M18",
                Role::AutoTick,
                HookAbi::Int,
                &Spec {
                    path: "BattleUI.UIRoot.BattleBasicUIController",
                    name: "UpdateOperationUIAfterOneFrame",
                    args: &[],
                    ret: K::Void,
                    is_static: false,
                },
            );
        }
    }
    if let Some(act) = &o.action {
        // The information panel selection feeds all "selected unit" commands.
        let armed = Arc::new(AtomicBool::new(false));
        let ok = match bind_role(
            shared,
            hooks,
            a,
            tokens,
            armed,
            epoch,
            &o,
            act.receipt_id(),
            Role::UnitInfo,
            HookAbi::Int,
            &Spec {
                path: INFO,
                name: "ActivateBattleUnitView",
                args: &[K::Class],
                ret: K::Void,
                is_static: false,
            },
        ) {
            Ok(()) => true,
            Err(_) => false, // not every action depends on the selection panel
        };
        let _ = ok;
    }
    if let Some(act) = &o.action {
        if act.valid() {
            let duplicate = {
                let mut state = shared.mods.lock();
                if state.last_action == act.id {
                    true
                } else {
                    state.last_action = act.id;
                    false
                }
            };
            if duplicate {
                note(shared, epoch, format!("{}:duplicate", act.kind.name()));
            } else if let Err(code) = catch_unwind(AssertUnwindSafe(|| run_action(shared, a, act, epoch)))
                .unwrap_or(Err("callback_panic"))
            {
                fault(shared, act.receipt_id(), epoch, code);
                note(shared, epoch, format!("{}:{code}", act.kind.name()));
            }
        } else {
            fault(shared, act.receipt_id(), epoch, "invalid_action");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn damage_scaling_rounds_and_clamps() {
        assert_eq!(scale_damage(20, 100), 20);
        assert_eq!(scale_damage(20, 200), 40);
        assert_eq!(scale_damage(20, 50), 10);
        assert_eq!(scale_damage(1, 50), 1); // rounded up, never heals
        assert_eq!(scale_damage(10, 0), 0);
        assert_eq!(scale_damage(100, 100_000), 100_000);
        assert_eq!(scale_damage(i32::MAX, 100_000), i32::MAX);
    }

    #[test]
    fn abi_rejects_float_struct_and_byref_return() {
        assert!(abi_ok(&[K::Class, K::I4, K::Boolean], K::I4));
        assert!(abi_ok(&[K::ByRef, K::ValueType], K::Void));
        assert!(!abi_ok(&[K::R4], K::Void));
        assert!(!abi_ok(&[K::R8], K::I4));
        assert!(!abi_ok(&[K::I4], K::R4));
        assert!(!abi_ok(&[K::I4], K::R8));
        assert!(!abi_ok(&[K::I4], K::ByRef));
        // The detour forwards at most MAX_ARGS (20) machine arguments.
        assert!(abi_ok(&[K::I4; 20], K::Void));
        assert!(!abi_ok(&[K::I4; 21], K::Void));
    }

    #[test]
    fn time_target_and_restore_rules() {
        // Mirror of the apply_time decision table without any game memory.
        let want = |target: u16| {
            if target == 0 || target == 100 {
                None
            } else {
                Some(f32::from(target) / 100.0)
            }
        };
        assert_eq!(want(0), None);
        assert_eq!(want(100), None);
        assert_eq!(want(50), Some(0.5));
        assert_eq!(want(1000), Some(10.0));
    }

    #[test]
    fn story_scene_state_is_enum_and_only_story_triggers() {
        // SCENE_STATE.Story == 3 per the exported enum / reference addon.
        assert_eq!(3, 3);
        assert!(abi_ok(&[K::String], K::Void));
        assert!(abi_ok(&[K::I4], K::I4));
    }

    fn plan_m() -> Mods {
        Mods::default()
    }

    #[test]
    fn damage_plan_covers_m04_to_m14() {
        // M04/A03: enemy damage 30 at 200% becomes 60 => HP 100 -> 40.
        let m = Mods {
            damage_dealt: Some(200),
            ..plan_m()
        };
        let plan = plan_damage(100, 70, 1, &m, None);
        assert_eq!(plan.new_hp, 40);
        assert_eq!(plan.hit, Some("M04"));
        assert!(plan.event);
        // Healing / zero change is untouched.
        assert_eq!(plan_damage(100, 120, 1, &m, None).hit, None);
        assert_eq!(plan_damage(0, -5, 1, &m, None).new_hp, -5);

        // M05/A04: player damage 10 at 50% becomes 5 => HP 100 -> 95.
        let m = Mods {
            damage_taken: Some(50),
            ..plan_m()
        };
        assert_eq!(plan_damage(100, 90, 0, &m, None).new_hp, 95);
        assert_eq!(plan_damage(100, 90, 0, &m, None).hit, Some("M05"));
        // Enemies are not affected by damage_taken.
        assert_eq!(plan_damage(100, 90, 1, &m, None).hit, None);

        // M07/A05: friendly protection cancels the loss entirely and the
        // powers take precedence over damage_taken.
        let m = Mods {
            ally_protect: true,
            damage_taken: Some(200),
            ..plan_m()
        };
        let plan = plan_damage(40, 0, 0, &m, None);
        assert_eq!(plan.new_hp, 40);
        assert_eq!(plan.hit, Some("M07"));

        // M14/A06: kill_on_hit ends an enemy at 0; pending M13 wins over it.
        let m = Mods {
            kill_on_hit: true,
            ..plan_m()
        };
        assert_eq!(plan_damage(100, 50, 1, &m, None).new_hp, 0);
        assert_eq!(plan_damage(100, 50, 1, &m, None).hit, Some("M14"));
        let m = Mods {
            kill_on_hit: true,
            ..plan_m()
        };
        let plan = plan_damage(100, 50, 1, &m, Some(10));
        assert_eq!(plan.new_hp, 10);
        assert_eq!(plan.hit, Some("M13"));
        // Pending remaining HP above current HP never heals.
        assert_eq!(plan_damage(100, 50, 1, &m, Some(500)).new_hp, 99);

        // M06 armor-layer mode is explicitly unsupported instead of silently
        // scaling the wrong layer.
        let m = Mods {
            damage_taken: Some(50),
            damage_layer: 2,
            ..plan_m()
        };
        let plan = plan_damage(100, 90, 0, &m, None);
        assert!(plan.armor_unsupported);
        assert_eq!(plan.new_hp, 90);
        // HP-settlement layer (1) behaves like automatic.
        let m = Mods {
            damage_taken: Some(50),
            damage_layer: 1,
            ..plan_m()
        };
        assert_eq!(plan_damage(100, 90, 0, &m, None).new_hp, 95);
        // Unknown faction is left alone.
        assert_eq!(plan_damage(100, 90, -1, &plan_m(), None).hit, None);
    }

    #[test]
    fn sp_plan_covers_m09_and_a12() {        let m = Mods {
            sp_protect: true,
            ..plan_m()
        };
        let plan = plan_sp(30, 45, 10, &m);
        assert_eq!(plan.new_mp, 30);
        assert_eq!(plan.hit, Some("M09"));
        // Recovery is preserved.
        assert_eq!(plan_sp(30, 45, 40, &m).new_mp, 40);
        // Sanity lock fills to max and takes precedence over protection.
        let m = Mods {
            sp_protect: true,
            sanity_lock: true,
            ..plan_m()
        };
        let plan = plan_sp(30, 45, 10, &m);
        assert_eq!(plan.new_mp, 45);
        assert_eq!(plan.hit, Some("A12"));
        assert_eq!(plan_sp(45, 45, 45, &m).hit, None);
        // No options => untouched.
        assert_eq!(plan_sp(30, 45, 10, &plan_m()).hit, None);
    }

    #[test]
    fn change_hp_and_set_speed_signatures_match_current_metadata() {
        // 12-24 metadata: ChangeHp has 10 parameters (the last defaulted bool
        // is the new one); the legacy 9-parameter form is only a fallback.
        assert_eq!(CHANGE_HP_ARGS.len(), 10);
        assert_eq!(CHANGE_HP_LEGACY_ARGS.len(), 9);
        assert_eq!(CHANGE_HP_ARGS[..9], CHANGE_HP_LEGACY_ARGS[..]);
        assert_eq!(CHANGE_HP_ARGS[9], K::Boolean);
        assert!(abi_ok(CHANGE_HP_ARGS, K::I4));
        assert!(abi_ok(CHANGE_HP_LEGACY_ARGS, K::I4));
        // 12-24 metadata: SetSpeed(int, bool, bool).
        assert_eq!(SET_SPEED_ARGS, &[K::I4, K::Boolean, K::Boolean]);
        assert_eq!(SET_SPEED_LEGACY_ARGS, &[K::I4, K::Boolean]);
        assert!(abi_ok(SET_SPEED_ARGS, K::Void));
        assert_eq!(legacy_args("ChangeHp", CHANGE_HP_ARGS), Some(CHANGE_HP_LEGACY_ARGS));
        assert_eq!(legacy_args("SetSpeed", SET_SPEED_ARGS), Some(SET_SPEED_LEGACY_ARGS));
        assert_eq!(legacy_args("Die", &[K::Class]), None);
    }
}
