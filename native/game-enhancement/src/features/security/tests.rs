use super::x01::{self, Engine, Mode, MAX_COUNT, MAX_WINDOW_MS};
use super::*;
use crate::hooks::{Abi, PatchGate, PatchGuard, Target};
use crate::runtime::{
    Build, Capabilities, Class, Collection, Error, Field, Method, Object, Receiver, Result,
    Runtime, Slot, Type, Value,
};
use crate::features::{FeatureId, Features};
use neo_game_enhancement::{CoverageStatus, ModId, Options, SecurityId, SecurityReadback, X01Mode};
use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn nz(value: usize) -> NonZeroUsize {
    NonZeroUsize::new(value).expect("nonzero")
}

// ---------------------------------------------------------------------------
// X01 pure engine
// ---------------------------------------------------------------------------

fn manual(counts: [u32; 4], window_ms: u32, jitter_ms: u32) -> X01Mode {
    X01Mode::Manual {
        counts,
        window_ms,
        jitter_ms,
    }
}

#[test]
fn x01_validation_bounds() {
    assert!(Engine::validate(&X01Mode::Off).is_ok());
    assert!(Engine::validate(&X01Mode::Auto).is_ok());
    assert!(Engine::validate(&manual([0; 4], 1, 0)).is_ok());
    assert!(Engine::validate(&manual([MAX_COUNT; 4], MAX_WINDOW_MS, 30_000)).is_ok());
    assert!(Engine::validate(&manual([MAX_COUNT + 1, 0, 0, 0], 1000, 0)).is_err());
    assert!(Engine::validate(&manual([0; 4], 0, 0)).is_err());
    assert!(Engine::validate(&manual([0; 4], MAX_WINDOW_MS + 1, 0)).is_err());
    assert!(Engine::validate(&manual([0; 4], 1000, 501)).is_err());
    assert!(Engine::validate(&manual([0; 4], 1000, 500)).is_ok());
}

#[test]
fn x01_manual_window_monotonic_bounded_and_seeded() {
    let base = [1000u32, 100, 500, 0];
    let mut engine = Engine::new(42);
    engine.apply(&manual(base, 100, 50), 0).unwrap();
    assert_eq!(engine.mode(), Mode::Manual);
    assert_eq!(engine.sample(0), base);
    assert_eq!(engine.sample(99), base);
    let second = engine.sample(100);
    assert_eq!(second[3], 0, "zero base never grows");
    assert!(second[0] >= base[0] && second[1] >= base[1] && second[2] >= base[2]);
    assert!(second[0] > base[0], "first window should add a non-zero step");
    let mut previous = second;
    for window in 2..=70u64 {
        let value = engine.sample(window * 100);
        for index in 0..4 {
            assert!(value[index] >= previous[index], "counts must be monotonic");
            assert!(value[index] <= MAX_COUNT);
            let drift = (u64::from(base[index]) * 50 / 100) as u32;
            assert!(
                value[index] <= base[index].saturating_add(drift),
                "jitter <= 50%"
            );
        }
        previous = value;
    }
    // Window index is capped; further time does not change the snapshot.
    assert_eq!(engine.sample(70 * 100), engine.sample(1_000 * 100));

    // Non-fixed seed: two engines differ over the same window schedule.
    let mut a = Engine::new(1);
    let mut b = Engine::new(2);
    a.apply(&manual([100_000; 4], 100, 50), 0).unwrap();
    b.apply(&manual([100_000; 4], 100, 50), 0).unwrap();
    let differ = (0..8).any(|window| a.sample(window * 100) != b.sample(window * 100));
    assert!(differ, "seed must influence the drift schedule");

    // Zero jitter keeps the configured snapshot for every window.
    let mut fixed = Engine::new(7);
    fixed.apply(&manual(base, 100, 0), 0).unwrap();
    for window in 0..10 {
        assert_eq!(fixed.sample(window * 100), base);
    }
    // Increments are not all a single constant (varied step schedule).
    let mut varied = Engine::new(9);
    varied
        .apply(&manual([100_000, 100_000, 100_000, 100_000], 100, 50), 0)
        .unwrap();
    let samples: Vec<_> = (0..=8).map(|w| varied.sample(w * 100)[0]).collect();
    let steps: BTreeSet<u32> = samples.windows(2).map(|pair| pair[1] - pair[0]).collect();
    assert!(steps.len() > 1, "step schedule should not be constant: {steps:?}");
}

#[test]
fn x01_modes_ratio_reset_and_readback() {
    let mut engine = Engine::new(11);
    // Off: no override, empty readback.
    assert_eq!(engine.synthetic(true, 0), None);
    assert_eq!(engine.ratio(true, 0), None);
    assert_eq!(engine.interception(), None);
    assert_eq!(engine.readback(0), SecurityReadback::default());

    // Auto: real passes through, everything synthetic/interception is zero.
    engine.apply(&X01Mode::Auto, 0).unwrap();
    assert_eq!(engine.synthetic(true, 0), Some(0));
    assert_eq!(engine.ratio(true, 0), Some(0.0));
    assert_eq!(engine.ratio(false, 0), Some(0.0));
    assert_eq!(engine.interception(), Some(0));
    assert_eq!(
        engine.readback(0),
        SecurityReadback {
            counts: Some([0; 4]),
            window_ms: None,
            jitter_ms: None,
        }
    );

    // Manual: ratio uses observed real count, fallback configured real base.
    engine
        .apply(&manual([1000, 100, 0, 0], 1000, 0), 0)
        .unwrap();
    let fallback = engine.ratio(true, 0).unwrap();
    assert!((fallback - 100.0f32 / 1100.0).abs() < 1e-6);
    assert_eq!(engine.ratio(false, 0), Some(0.0), "zero denominator -> 0");
    engine.observe_real(true, 400);
    let observed = engine.ratio(true, 0).unwrap();
    assert!((observed - 100.0f32 / 500.0).abs() < 1e-6);
    assert_eq!(engine.synthetic(true, 0), Some(100));
    assert_eq!(engine.interception(), Some(0));
    assert_eq!(
        engine.readback(0),
        SecurityReadback {
            counts: Some([1000, 100, 0, 0]),
            window_ms: Some(1000),
            jitter_ms: Some(0),
        }
    );

    // Duration semantics: sample advances snapshot, reset restores window 0.
    let mut drifting = Engine::new(3);
    drifting
        .apply(&manual([1000, 100, 500, 0], 100, 50), 100)
        .unwrap();
    assert_eq!(drifting.sample(100), [1000, 100, 500, 0]);
    let grown = drifting.sample(300);
    assert!(grown[0] > 1000);
    drifting.reset(300);
    assert_eq!(drifting.sample(300), [1000, 100, 500, 0]);
    assert_eq!(drifting.sample(399), [1000, 100, 500, 0]);
    assert!(drifting.sample(400)[0] > 1000);
    // Reset also clears observed real (fallback base again).
    drifting.observe_real(false, 50_000);
    assert_ne!(drifting.ratio(false, 400), None);
    drifting.reset(400);
    assert_eq!(drifting.ratio(false, 400), Some(0.0));
}

#[test]
fn scene_token_is_bounded_and_ascii() {
    assert_eq!(super::domains::normalize_scene("  Battle  "), "Battle");
    assert_eq!(super::domains::normalize_scene("\u{1}bad\tscene"), "badscene");
    assert_eq!(super::domains::normalize_scene(""), "Unknown");
    let long = "a".repeat(200);
    assert_eq!(super::domains::normalize_scene(&long).len(), 64);
}

// ---------------------------------------------------------------------------
// Coverage data
// ---------------------------------------------------------------------------

#[test]
fn security_json_is_valid_and_complete() {
    let data = neo_game_enhancement::load_security().expect("security.json must parse");
    let expected_domains = [
        SecurityId::X02In,
        SecurityId::X02Battle,
        SecurityId::X02Settle,
        SecurityId::X02Stage,
        SecurityId::X02Rpg,
        SecurityId::X02Other,
    ];
    let ids: Vec<SecurityId> = data.domains.iter().map(|domain| domain.id).collect();
    assert_eq!(ids, expected_domains);
    for domain in &data.domains {
        assert!(!domain.title.trim().is_empty());
        assert!(!domain.description.trim().is_empty());
    }

    let mut seen = BTreeSet::new();
    let mut counts = (0usize, 0usize, 0usize, 0usize);
    for row in &data.rows {
        assert!(ModId::ALL.contains(&row.mod_id), "{:?} unknown", row.mod_id);
        assert!(seen.insert(row.mod_id), "{:?} duplicated", row.mod_id);
        assert!(!row.mod_title.trim().is_empty());
        assert!(!row.fields.is_empty());
        assert!(row.fields.iter().all(|field| !field.trim().is_empty()));
        assert!(!row.sanitize.trim().is_empty());
        assert!(!row.evidence.trim().is_empty());
        match row.status {
            CoverageStatus::Covered => counts.0 += 1,
            CoverageStatus::Partial => counts.1 += 1,
            CoverageStatus::Na => counts.2 += 1,
            CoverageStatus::Uncovered => counts.3 += 1,
        }
    }
    for id in ModId::ALL {
        assert!(seen.contains(id), "missing coverage row for {id:?}");
    }
    assert_eq!(data.rows.len(), ModId::ALL.len());
    assert_eq!(data.rows.len(), 36);
    // Honest statuses: no old partial item was upgraded to covered.
    assert_eq!(counts, (0, 30, 5, 1));

    let raw = include_str!("../../../../../crates/game-enhancement/data/security.json");
    let mut forbidden: Vec<String> = Vec::new();
    let specs: [(&str, &[u32]); 4] = [
        ("E", &[5, 6, 9, 10, 11, 12]),
        ("M", &[3]),
        ("A", &[1, 2, 9, 10, 13, 14, 15, 16, 22, 23, 26, 27, 28, 32, 33, 34, 35]),
        (
            "B",
            &[14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26],
        ),
    ];
    for (prefix, numbers) in specs {
        for number in numbers {
            forbidden.push(format!("{prefix}{number:02}"));
        }
    }
    for token in &forbidden {
        assert!(
            !raw.contains(token),
            "forbidden ID {token} in security.json"
        );
    }
}

// ---------------------------------------------------------------------------
// Feature lifecycle against the fail-closed stub runtime
// ---------------------------------------------------------------------------

#[test]
fn register_configure_and_failure_receipts() {
    let mut features =
        Features::initialize(Arc::new(crate::features::tests::Ready), Duration::from_secs(1))
            .unwrap();
    register(&mut features).unwrap();
    features.configure(&Options::default()).unwrap();
    let data = features.feedback();
    for id in SecurityId::ALL {
        let receipt = &data.receipts[&FeatureId::Security(*id)];
        assert_eq!(receipt.hits, 0);
        assert_eq!(receipt.error, None);
    }
    assert_eq!(data.security, SecurityReadback::default());

    // Invalid manual values are rejected before touching the runtime.
    let mut options = Options::default();
    options.security.x01 = manual([0; 4], 0, 0);
    assert_eq!(features.configure(&options), Err(Error::InvalidArgument));
    let data = features.feedback();
    let receipt = &data.receipts[&FeatureId::Security(SecurityId::X01)];
    assert_eq!(receipt.error.as_deref(), Some("invalid_argument"));
    assert!(receipt.message.as_deref().unwrap_or("").contains("窗口"));
    assert_eq!(
        data.receipts[&FeatureId::Security(SecurityId::X02In)].error,
        None
    );

    // Valid X01 enable on an unbound runtime reports runtime_unavailable.
    options.security.x01 = X01Mode::Auto;
    assert_eq!(features.configure(&options), Err(Error::RuntimeUnavailable));
    assert_eq!(
        features.feedback().receipts[&FeatureId::Security(SecurityId::X01)]
            .error
            .as_deref(),
        Some("runtime_unavailable")
    );
    features.rollback(&Options::default()).unwrap();

    // X02 domain on the unbound runtime likewise fails closed.
    let mut options = Options::default();
    options.security.x02_other = true;
    assert_eq!(features.configure(&options), Err(Error::RuntimeUnavailable));
    assert_eq!(
        features.feedback().receipts[&FeatureId::Security(SecurityId::X02Other)]
            .error
            .as_deref(),
        Some("runtime_unavailable")
    );
    features.rollback(&Options::default()).unwrap();
    // Rollback restores the previous (default) configuration while keeping
    // the failed attempt's receipt error visible until the next configure.
    assert_eq!(
        features.feedback().receipts[&FeatureId::Security(SecurityId::X02Other)]
            .error
            .as_deref(),
        Some("runtime_unavailable")
    );
    features.configure(&Options::default()).unwrap();
    assert_eq!(
        features.feedback().receipts[&FeatureId::Security(SecurityId::X02Other)].error,
        None
    );
}

struct EmptyRuntime;

impl Runtime for EmptyRuntime {
    fn wait_ready(&self, _: Duration) -> Result<()> {
        Ok(())
    }
    fn build(&self) -> Result<Build> {
        Ok(Build {
            ga_sha256: [0; 32],
            capabilities: Capabilities {
                hooks: true,
                ..Capabilities::default()
            },
        })
    }
    fn class(&self, _: &str, _: &str) -> Result<Class> {
        Err(Error::ClassNotFound)
    }
}

#[test]
fn missing_class_fails_configure_with_receipt() {
    let mut features = Features::initialize(Arc::new(EmptyRuntime), Duration::from_secs(1)).unwrap();
    register(&mut features).unwrap();
    features.configure(&Options::default()).unwrap();
    for domain in [
        SecurityId::X02In,
        SecurityId::X02Battle,
        SecurityId::X02Settle,
        SecurityId::X02Stage,
        SecurityId::X02Rpg,
    ] {
        let mut options = Options::default();
        match domain {
            SecurityId::X02In => options.security.x02_in = true,
            SecurityId::X02Battle => options.security.x02_battle = true,
            SecurityId::X02Settle => options.security.x02_settle = true,
            SecurityId::X02Stage => options.security.x02_stage = true,
            SecurityId::X02Rpg => options.security.x02_rpg = true,
            _ => unreachable!(),
        }
        assert_eq!(features.configure(&options), Err(Error::ClassNotFound));
        assert_eq!(
            features.feedback().receipts[&FeatureId::Security(domain)]
                .error
                .as_deref(),
            Some("class_not_found"),
            "{domain:?}"
        );
        features.rollback(&Options::default()).unwrap();
    }
}

// ---------------------------------------------------------------------------
// X01 CommonLib hooks against dummy exports
// ---------------------------------------------------------------------------

static X01_LOCK: Mutex<()> = Mutex::new(());
static X01_RESET_CALLS: AtomicU32 = AtomicU32::new(0);
static X01_START_CALLS: AtomicU32 = AtomicU32::new(0);

extern "system" fn dummy_mouse_real() -> i32 {
    100
}
extern "system" fn dummy_mouse_synth() -> i32 {
    7
}
extern "system" fn dummy_mouse_ratio() -> f32 {
    0.5
}
extern "system" fn dummy_key_real() -> i32 {
    40
}
extern "system" fn dummy_key_synth() -> i32 {
    9
}
extern "system" fn dummy_key_ratio() -> f32 {
    0.25
}
extern "system" fn dummy_interception() -> i32 {
    1
}
extern "system" fn dummy_reset() -> i32 {
    X01_RESET_CALLS.fetch_add(1, Ordering::SeqCst);
    0
}
extern "system" fn dummy_start() -> i32 {
    X01_START_CALLS.fetch_add(1, Ordering::SeqCst);
    1
}

struct ExportGuard;
impl Drop for ExportGuard {
    fn drop(&mut self) {
        *x01::TEST_EXPORTS.lock().unwrap_or_else(|p| p.into_inner()) = None;
    }
}

struct HookRuntime;
impl Runtime for HookRuntime {
    fn wait_ready(&self, _: Duration) -> Result<()> {
        Ok(())
    }
    fn build(&self) -> Result<Build> {
        Ok(Build {
            ga_sha256: [0; 32],
            capabilities: Capabilities {
                hooks: true,
                ..Capabilities::default()
            },
        })
    }
}

#[test]
fn x01_hooks_auto_manual_reset_and_restore() {
    let _lock = X01_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    *x01::TEST_EXPORTS.lock().unwrap_or_else(|p| p.into_inner()) = Some(vec![
        ("RawInput_GetMouseReal", dummy_mouse_real as *const () as usize),
        ("RawInput_GetMouseSynthetic", dummy_mouse_synth as *const () as usize),
        (
            "RawInput_GetMouseSyntheticRatio",
            dummy_mouse_ratio as *const () as usize,
        ),
        ("RawInput_GetKeyReal", dummy_key_real as *const () as usize),
        ("RawInput_GetKeySynthetic", dummy_key_synth as *const () as usize),
        ("RawInput_GetKeySyntheticRatio", dummy_key_ratio as *const () as usize),
        ("RawInput_IsInterceptionDetected", dummy_interception as *const () as usize),
        ("RawInput_Reset", dummy_reset as *const () as usize),
        ("RawInput_Start", dummy_start as *const () as usize),
    ]);
    let _guard = ExportGuard;

    let mut features =
        Features::initialize(Arc::new(HookRuntime), Duration::from_secs(1)).unwrap();
    register(&mut features).unwrap();
    features.configure(&Options::default()).unwrap();

    // Auto: real getters pass through, synthetic/ratio/interception are zero.
    let mut options = Options::default();
    options.security.x01 = X01Mode::Auto;
    features.configure(&options).unwrap();
    assert_eq!(dummy_mouse_real(), 100);
    assert_eq!(dummy_key_real(), 40);
    assert_eq!(dummy_mouse_synth(), 0);
    assert_eq!(dummy_key_synth(), 0);
    assert_eq!(dummy_mouse_ratio(), 0.0);
    assert_eq!(dummy_key_ratio(), 0.0);
    assert_eq!(dummy_interception(), 0);
    let data = features.feedback();
    assert_eq!(
        data.security,
        SecurityReadback {
            counts: Some([0; 4]),
            window_ms: None,
            jitter_ms: None,
        }
    );
    assert!(data.receipts[&FeatureId::Security(SecurityId::X01)].hits > 0);

    // Manual: synthetic counters come from the configured snapshot and ratios
    // use the real getter values actually observed.
    options.security.x01 = manual([100, 10, 40, 4], 1000, 0);
    features.configure(&options).unwrap();
    assert_eq!(dummy_mouse_real(), 100);
    assert_eq!(dummy_key_real(), 40);
    assert_eq!(dummy_mouse_synth(), 10);
    assert_eq!(dummy_key_synth(), 4);
    let mouse_ratio = dummy_mouse_ratio();
    assert!((mouse_ratio - 10.0 / 110.0).abs() < 1e-5, "{mouse_ratio}");
    let key_ratio = dummy_key_ratio();
    assert!((key_ratio - 4.0 / 44.0).abs() < 1e-5, "{key_ratio}");
    assert_eq!(dummy_interception(), 0);
    let data = features.feedback();
    assert_eq!(
        data.security,
        SecurityReadback {
            counts: Some([100, 10, 40, 4]),
            window_ms: Some(1000),
            jitter_ms: Some(0),
        }
    );
    assert_eq!(
        data.receipts[&FeatureId::Security(SecurityId::X01)]
            .value
            .as_ref()
            .and_then(|value| value["mode"].as_str()),
        Some("manual")
    );

    // Reset/Start run the original export and restart the window.
    let before_reset = X01_RESET_CALLS.load(Ordering::SeqCst);
    let before_start = X01_START_CALLS.load(Ordering::SeqCst);
    assert_eq!(dummy_reset(), 0);
    assert_eq!(dummy_start(), 1);
    assert_eq!(X01_RESET_CALLS.load(Ordering::SeqCst), before_reset + 1);
    assert_eq!(X01_START_CALLS.load(Ordering::SeqCst), before_start + 1);
    assert_eq!(dummy_mouse_synth(), 10);

    // Off: every export behaves like the original dummy again.
    features.configure(&Options::default()).unwrap();
    assert_eq!(dummy_mouse_real(), 100);
    assert_eq!(dummy_mouse_synth(), 7);
    assert_eq!(dummy_mouse_ratio(), 0.5);
    assert_eq!(dummy_key_synth(), 9);
    assert_eq!(dummy_key_ratio(), 0.25);
    assert_eq!(dummy_interception(), 1);
    let data = features.feedback();
    assert_eq!(data.security, SecurityReadback::default());
    features.stop().unwrap();
}

// ---------------------------------------------------------------------------
// X02 callbacks against a minimal in-memory runtime + dummy entry points
// ---------------------------------------------------------------------------

static FAKE_LOCK: Mutex<()> = Mutex::new(());
static ANALYTICS_CALLS: AtomicU32 = AtomicU32::new(0);
static BATTLE_CALLS: AtomicU32 = AtomicU32::new(0);
static BATTLE_LOG_PTR: AtomicUsize = AtomicUsize::new(0);
static SPEED_CALLS: AtomicU32 = AtomicU32::new(0);
static RPG_CALLS: AtomicU32 = AtomicU32::new(0);

extern "system" fn dummy_analytics_ctor(_this: usize, _detector: usize) {
    ANALYTICS_CALLS.fetch_add(1, Ordering::SeqCst);
}
extern "system" fn dummy_battle_ctor(_this: usize, _uuid: usize, log: usize, _platform: i32) {
    BATTLE_CALLS.fetch_add(1, Ordering::SeqCst);
    BATTLE_LOG_PTR.store(log, Ordering::SeqCst);
}
extern "system" fn dummy_speed_report(_this: usize) {
    SPEED_CALLS.fetch_add(1, Ordering::SeqCst);
}
extern "system" fn dummy_rpg_command_ctor(_this: usize, _packet: usize) {
    RPG_CALLS.fetch_add(1, Ordering::SeqCst);
}

struct FakeGate(Mutex<bool>);

struct FakeGuard<'a>(&'a FakeGate);

impl PatchGuard for FakeGuard<'_> {}

impl Drop for FakeGuard<'_> {
    fn drop(&mut self) {
        *self.0 .0.lock().unwrap_or_else(|p| p.into_inner()) = false;
    }
}

impl PatchGate for FakeGate {
    fn enter(&self) -> Result<Box<dyn PatchGuard + '_>> {
        let mut busy = self.0.lock().map_err(|_| Error::HookConflict)?;
        if *busy {
            return Err(Error::HookConflict);
        }
        *busy = true;
        Ok(Box::new(FakeGuard(self)))
    }
}

struct FakeRuntime {
    field_ids: Mutex<BTreeMap<String, usize>>,
    values: Mutex<BTreeMap<(usize, usize), Value>>,
    strings: Mutex<BTreeMap<usize, String>>,
    lists: Mutex<BTreeMap<usize, Vec<usize>>>,
    next_string: AtomicUsize,
    #[allow(dead_code)]
    writes: AtomicU64,
    gate: Arc<FakeGate>,
}

impl FakeRuntime {
    fn new() -> Self {
        Self {
            field_ids: Mutex::new(BTreeMap::new()),
            values: Mutex::new(BTreeMap::new()),
            strings: Mutex::new(BTreeMap::new()),
            lists: Mutex::new(BTreeMap::new()),
            next_string: AtomicUsize::new(0),
            writes: AtomicU64::new(0),
            gate: Arc::new(FakeGate(Mutex::new(false))),
        }
    }

    fn field_id(&self, name: &str) -> usize {
        let mut ids = self.field_ids.lock().unwrap();
        if let Some(id) = ids.get(name) {
            return *id;
        }
        let id = ids.len() + 1;
        ids.insert(name.to_owned(), id);
        id
    }

    fn set(&self, object: usize, name: &str, value: Value) {
        let field = self.field_id(name);
        self.values.lock().unwrap().insert((object, field), value);
    }

    fn get(&self, object: usize, name: &str) -> Value {
        let field = self.field_id(name);
        self.values
            .lock()
            .unwrap()
            .get(&(object, field))
            .cloned()
            .unwrap_or(Value::Void)
    }

    fn string_at(&self, address: usize) -> String {
        self.strings
            .lock()
            .unwrap()
            .get(&address)
            .cloned()
            .unwrap_or_default()
    }

    fn set_scene(&self, object: usize, scene: &str) {
        self.set(object, "isReported", Value::Bool(false));
        self.set(object, "scene", Value::String(Some(scene.to_owned())));
    }

    fn set_list(&self, owner: usize, name: &str, list_addr: usize, elements: &[usize]) {
        self.lists
            .lock()
            .unwrap()
            .insert(list_addr, elements.to_vec());
        self.set(
            owner,
            name,
            Value::Object(Some(Object(nz(list_addr)))),
        );
    }
}

static FN_ANALYTICS: AtomicUsize = AtomicUsize::new(0);
static FN_BATTLE: AtomicUsize = AtomicUsize::new(0);
static FN_SPEED: AtomicUsize = AtomicUsize::new(0);
static FN_RPG: AtomicUsize = AtomicUsize::new(0);

fn dummy_addresses() -> (usize, usize, usize) {
    (
        dummy_analytics_ctor as *const () as usize,
        dummy_battle_ctor as *const () as usize,
        dummy_speed_report as *const () as usize,
    )
}

impl Runtime for FakeRuntime {
    fn wait_ready(&self, _: Duration) -> Result<()> {
        Ok(())
    }
    fn build(&self) -> Result<Build> {
        Ok(Build {
            ga_sha256: [0; 32],
            capabilities: Capabilities {
                hooks: true,
                ..Capabilities::default()
            },
        })
    }
    fn class(&self, _: &str, name: &str) -> Result<Class> {
        match name {
            "MirrorDungeonInputAnalytics" => Ok(Class(nz(1))),
            "ReqPacket_SubAccountLog" => Ok(Class(nz(2))),
            "SpeedHackHandler" => Ok(Class(nz(3))),
            "HttpChapter10RPGUpdateSaveDataCommand" => Ok(Class(nz(4))),
            "ReqPacket_Chapter10RPGUpdateSaveData" => Ok(Class(nz(5))),
            "RpgItemRow" => Ok(Class(nz(6))),
            "RpgPlayerRow" => Ok(Class(nz(7))),
            "RpgEgoStockRow" => Ok(Class(nz(8))),
            "RpgFieldDropRow" => Ok(Class(nz(9))),
            "RpgNpcKillRow" => Ok(Class(nz(10))),
            _ => Err(Error::ClassNotFound),
        }
    }
    fn method_by_arity(
        &self,
        class: Class,
        name: &str,
        arguments: usize,
        _returns: Option<Type>,
    ) -> Result<Method> {
        match (class.0.get(), name, arguments) {
            (1, ".ctor", 1) => Ok(Method(nz(1))),
            (2, ".ctor", 3) => Ok(Method(nz(2))),
            (4, ".ctor", 1) => Ok(Method(nz(4))),
            _ => Err(Error::MethodNotFound),
        }
    }
    fn method(&self, class: Class, name: &str, _: &[Type], _: Type) -> Result<Method> {
        match (class.0.get(), name) {
            (3, "SendReportIfNotReported") => Ok(Method(nz(3))),
            _ => Err(Error::MethodNotFound),
        }
    }
    fn field(&self, _: Class, name: &str) -> Result<Field> {
        Ok(Field(nz(self.field_id(name))))
    }
    fn target(&self, method: Method) -> Result<Target> {
        let returns = None;
        let address = match method.0.get() {
            1 => FN_ANALYTICS.load(Ordering::SeqCst),
            2 => FN_BATTLE.load(Ordering::SeqCst),
            3 => FN_SPEED.load(Ordering::SeqCst),
            4 => FN_RPG.load(Ordering::SeqCst),
            _ => return Err(Error::MethodNotFound),
        };
        let args: &[Abi] = match method.0.get() {
            1 => &[Abi::Pointer, Abi::Pointer],
            2 => &[Abi::Pointer, Abi::Pointer, Abi::Pointer, Abi::I32],
            3 => &[Abi::Pointer],
            4 => &[Abi::Pointer, Abi::Pointer],
            _ => return Err(Error::MethodNotFound),
        };
        let gate: Arc<dyn PatchGate> = self.gate.clone();
        // SAFETY: tests declare the matching extern "system" dummy functions.
        unsafe { Target::new(nz(address), args, returns, gate) }
    }
    fn read(&self, slot: Slot) -> Result<Value> {
        let Receiver::Instance(object) = slot.on else {
            return Err(Error::InstanceType);
        };
        self.values
            .lock()
            .unwrap()
            .get(&(object.0.get(), slot.field.0.get()))
            .cloned()
            .ok_or(Error::FieldNotFound)
    }
    fn write(&self, slot: Slot, value: &Value) -> Result<()> {
        let Receiver::Instance(object) = slot.on else {
            return Err(Error::InstanceType);
        };
        self.values
            .lock()
            .unwrap()
            .insert((object.0.get(), slot.field.0.get()), value.clone());
        self.writes.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
    fn read_string(&self, object: Object) -> Result<String> {
        self.strings
            .lock()
            .unwrap()
            .get(&object.0.get())
            .cloned()
            .ok_or(Error::InvokeFailed)
    }
    fn new_string(&self, text: &str) -> Result<Object> {
        let index = self.next_string.fetch_add(1, Ordering::SeqCst);
        let address = 0x10000 + index * 0x10;
        self.strings
            .lock()
            .unwrap()
            .insert(address, text.to_owned());
        Ok(Object(nz(address)))
    }
    fn len(&self, collection: Collection) -> Result<usize> {
        match collection {
            Collection::List(object) => self
                .lists
                .lock()
                .unwrap()
                .get(&object.0.get())
                .map(Vec::len)
                .ok_or(Error::InvalidArgument),
            Collection::Array(_) => Err(Error::Unsupported),
        }
    }
    fn element(&self, collection: Collection, index: usize) -> Result<Value> {
        match collection {
            Collection::List(object) => {
                let lists = self.lists.lock().unwrap();
                let items = lists.get(&object.0.get()).ok_or(Error::InvalidArgument)?;
                let item = *items.get(index).ok_or(Error::InvalidArgument)?;
                Ok(Value::Object(Some(Object(nz(item)))))
            }
            Collection::Array(_) => Err(Error::Unsupported),
        }
    }
}

fn seed_analytics(runtime: &FakeRuntime, object: usize) {
    runtime.set(object, "duration", Value::F32(-3.0));
    runtime.set(object, "mouseReal", Value::I32(-5));
    runtime.set(object, "mouseSynthetic", Value::I32(7));
    runtime.set(object, "mouseSyntheticRatio", Value::F32(9.0));
    runtime.set(object, "keyReal", Value::I32(3));
    runtime.set(object, "keySynthetic", Value::I32(2));
    runtime.set(object, "keySyntheticRatio", Value::F32(-1.0));
    runtime.set(
        object,
        "platform",
        Value::String(Some("windows-modded".to_owned())),
    );
}

fn seed_analytics_dirty(runtime: &FakeRuntime, object: usize) {
    runtime.set(object, "duration", Value::F32(-3.0));
    runtime.set(object, "mouseReal", Value::I32(-5));
    runtime.set(object, "mouseSynthetic", Value::I32(7));
    runtime.set(object, "mouseSyntheticRatio", Value::F32(9.0));
    runtime.set(object, "keyReal", Value::I32(3));
    runtime.set(object, "keySynthetic", Value::I32(2));
    runtime.set(object, "keySyntheticRatio", Value::F32(-1.0));
    runtime.set(
        object,
        "platform",
        Value::String(Some("linux-modded-modded".to_owned())),
    );
}

#[test]
fn x02_analytics_and_speed_report_callbacks() {
    let _lock = FAKE_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let (analytics_addr, battle_addr, speed_addr) = dummy_addresses();
    FN_ANALYTICS.store(analytics_addr, Ordering::SeqCst);
    FN_BATTLE.store(battle_addr, Ordering::SeqCst);
    FN_SPEED.store(speed_addr, Ordering::SeqCst);
    ANALYTICS_CALLS.store(0, Ordering::SeqCst);
    BATTLE_CALLS.store(0, Ordering::SeqCst);
    BATTLE_LOG_PTR.store(0, Ordering::SeqCst);
    SPEED_CALLS.store(0, Ordering::SeqCst);

    let runtime = Arc::new(FakeRuntime::new());
    let object = 0x1000usize;
    seed_analytics(&runtime, object);

    let mut features =
        Features::initialize(runtime.clone(), Duration::from_secs(1)).unwrap();
    register(&mut features).unwrap();
    features.configure(&Options::default()).unwrap();

    // X02-in only: all eight analytics fields are sanitised after the ctor.
    let mut options = Options::default();
    options.security.x02_in = true;
    features.configure(&options).unwrap();
    dummy_analytics_ctor(object, 0x99);
    assert_eq!(ANALYTICS_CALLS.load(Ordering::SeqCst), 1);
    assert_eq!(runtime.get(object, "duration"), Value::F32(0.0));
    assert_eq!(runtime.get(object, "mouseReal"), Value::I32(0));
    assert_eq!(runtime.get(object, "mouseSynthetic"), Value::I32(0));
    assert_eq!(runtime.get(object, "mouseSyntheticRatio"), Value::F32(0.0));
    assert_eq!(runtime.get(object, "keyReal"), Value::I32(3));
    assert_eq!(runtime.get(object, "keySynthetic"), Value::I32(0));
    assert_eq!(runtime.get(object, "keySyntheticRatio"), Value::F32(0.0));
    assert_eq!(
        runtime.get(object, "platform"),
        Value::String(Some("windows".to_owned()))
    );
    let data = features.feedback();
    assert_eq!(
        data.receipts[&FeatureId::Security(SecurityId::X02In)].hits,
        1
    );
    assert_eq!(
        data.receipts[&FeatureId::Security(SecurityId::X02Other)].hits,
        0
    );

    // Disable restores the hook; the original ctor runs and fields are left
    // untouched even when dirty.
    features.configure(&Options::default()).unwrap();
    seed_analytics_dirty(&runtime, object);
    dummy_analytics_ctor(object, 0x99);
    assert_eq!(ANALYTICS_CALLS.load(Ordering::SeqCst), 2);
    assert_eq!(runtime.get(object, "platform"), Value::String(Some("linux-modded-modded".to_owned())));
    assert_eq!(runtime.get(object, "mouseSynthetic"), Value::I32(7));

    // X02-other only: platform is normalised (a second -modded is stripped);
    // numeric fields are left alone. The shared hook is owned by X02-in.
    let mut options = Options::default();
    options.security.x02_other = true;
    features.configure(&options).unwrap();
    dummy_analytics_ctor(object, 0x99);
    assert_eq!(
        runtime.get(object, "platform"),
        Value::String(Some("windows".to_owned()))
    );
    assert_eq!(runtime.get(object, "mouseSynthetic"), Value::I32(7));
    assert_eq!(runtime.get(object, "mouseReal"), Value::I32(-5));
    let data = features.feedback();
    assert_eq!(
        data.receipts[&FeatureId::Security(SecurityId::X02In)].hits,
        0
    );
    assert_eq!(
        data.receipts[&FeatureId::Security(SecurityId::X02Other)].hits,
        1
    );

    // Speed-hack report: scene is normalised, report still invokes the
    // original method and the audit counter increases.
    let speed_object = 0x2000usize;
    runtime.set_scene(speed_object, &format!("  Battle\t{}\u{1}", "x".repeat(100)));
    dummy_speed_report(speed_object);
    assert_eq!(SPEED_CALLS.load(Ordering::SeqCst), 1, "report must not be skipped");
    let scene = match runtime.get(speed_object, "scene") {
        Value::String(Some(scene)) => scene,
        other => panic!("unexpected scene value {other:?}"),
    };
    assert_eq!(scene.len(), 64);
    assert!(!scene.contains('\u{1}'));
    assert_eq!(runtime.get(speed_object, "isReported"), Value::Bool(false));
    let data = features.feedback();
    let other = &data.receipts[&FeatureId::Security(SecurityId::X02Other)];
    assert_eq!(other.hits, 2);
    assert_eq!(other.value.as_ref().unwrap()["speed_reports"], 1);
    assert_eq!(other.error, None);

    features.stop().unwrap();
}

#[test]
fn x02_battle_log_rewrites_and_keeps_upload_path() {
    let _lock = FAKE_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let (analytics_addr, battle_addr, speed_addr) = dummy_addresses();
    FN_ANALYTICS.store(analytics_addr, Ordering::SeqCst);
    FN_BATTLE.store(battle_addr, Ordering::SeqCst);
    FN_SPEED.store(speed_addr, Ordering::SeqCst);
    BATTLE_CALLS.store(0, Ordering::SeqCst);
    BATTLE_LOG_PTR.store(0, Ordering::SeqCst);

    let runtime = Arc::new(FakeRuntime::new());
    let mut features =
        Features::initialize(runtime.clone(), Duration::from_secs(1)).unwrap();
    register(&mut features).unwrap();
    let mut options = Options::default();
    options.security.x02_battle = true;
    features.configure(&options).unwrap();

    let uuid = runtime
        .new_string("uuid-abc")
        .unwrap()
        .0
        .get();
    let log = r#"{"v":12,"before":{"un":[{"pid":101,"hp":999999}]},"logs":[{"w":1,"r":1,"ba":[{"uid":11,"id":101,"hp":999999,"mp":100,"bf":[{"id":-1,"va":99999}]}],"sk":[],"egs":[0,0,0,0,0,0,0],"dam":[{"id1":11,"id2":1001,"aid":1,"val":50000,"dst":0,"bfk":-1}]}]}"#;
    let log_ptr = runtime.new_string(log).unwrap().0.get();
    let object = 0x3000usize;
    dummy_battle_ctor(object, uuid, log_ptr, 0);
    assert_eq!(BATTLE_CALLS.load(Ordering::SeqCst), 1);
    let replaced = BATTLE_LOG_PTR.load(Ordering::SeqCst);
    assert_ne!(replaced, log_ptr, "log argument must be rewritten");
    let clean = runtime.string_at(replaced);
    let parsed: serde_json::Value = serde_json::from_str(&clean).expect("clean JSON");
    assert_eq!(parsed["v"], 0);
    assert!(parsed["before"]["un"][0]["hp"].as_i64().unwrap() <= 99999);
    assert!(parsed["logs"][0]["ba"][0]["hp"].as_i64().unwrap() <= 99999);
    assert!(parsed["logs"][0]["ba"][0]["mp"].as_i64().unwrap() <= 45);
    assert!(parsed["logs"][0]["ba"][0]["bf"][0]["va"].as_i64().unwrap() <= 9999);
    assert!(parsed["logs"][0]["dam"][0]["val"].as_i64().unwrap() <= 9999);
    let data = features.feedback();
    let receipt = &data.receipts[&FeatureId::Security(SecurityId::X02Battle)];
    assert_eq!(receipt.hits, 1);
    assert!(receipt.value.as_ref().unwrap()["report_seq"].as_u64().unwrap() >= 1);
    assert_eq!(receipt.value.as_ref().unwrap()["report_uuid_known"], true);
    assert_eq!(receipt.value.as_ref().unwrap()["report_fresh"], true);

    // Malformed log: original text is kept, the constructor still runs, and
    // the error is reported in the receipt.
    let bad_ptr = runtime.new_string("not json").unwrap().0.get();
    dummy_battle_ctor(object, uuid, bad_ptr, 0);
    assert_eq!(BATTLE_CALLS.load(Ordering::SeqCst), 2);
    assert_eq!(BATTLE_LOG_PTR.load(Ordering::SeqCst), bad_ptr);
    let data = features.feedback();
    let receipt = &data.receipts[&FeatureId::Security(SecurityId::X02Battle)];
    assert_eq!(receipt.error.as_deref(), Some("battle_log_json"));
    features.stop().unwrap();
}



#[test]
fn x02_rpg_sanitizes_packet_argument_of_command_ctor() {
    let _lock = FAKE_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let (analytics_addr, battle_addr, speed_addr) = dummy_addresses();
    FN_ANALYTICS.store(analytics_addr, Ordering::SeqCst);
    FN_BATTLE.store(battle_addr, Ordering::SeqCst);
    FN_SPEED.store(speed_addr, Ordering::SeqCst);
    FN_RPG.store(dummy_rpg_command_ctor as *const () as usize, Ordering::SeqCst);
    RPG_CALLS.store(0, Ordering::SeqCst);

    let runtime = Arc::new(FakeRuntime::new());
    let mut features = Features::initialize(runtime.clone(), Duration::from_secs(1)).unwrap();
    register(&mut features).unwrap();
    let mut options = Options::default();
    options.security.x02_rpg = true;
    features.configure(&options).unwrap();

    let command = 0x3f00usize;
    let packet = 0x4000usize;
    let item = 0x6000usize;
    let player = 0x6010usize;
    let ego = 0x6020usize;
    let drop = 0x6030usize;
    let kill = 0x6040usize;
    runtime.set_list(packet, "items", 0x5000, &[item]);
    runtime.set_list(packet, "player", 0x5010, &[player]);
    runtime.set_list(packet, "egoStocks", 0x5020, &[ego]);
    runtime.set_list(packet, "fieldDrops", 0x5030, &[drop]);
    runtime.set_list(packet, "npcKills", 0x5040, &[kill]);
    runtime.set(item, "count", Value::I32(99_999));
    runtime.set(item, "enabled", Value::I32(5));
    runtime.set(player, "mp", Value::I32(i32::MIN));
    runtime.set(ego, "count", Value::I32(99_999));
    runtime.set(ego, "attributeType", Value::I32(99));
    runtime.set(drop, "count", Value::I32(99_999));
    runtime.set(kill, "killed", Value::I32(500));

    dummy_rpg_command_ctor(command, packet);
    assert_eq!(RPG_CALLS.load(Ordering::SeqCst), 1);
    assert_eq!(runtime.get(item, "count"), Value::I32(9999));
    assert_eq!(runtime.get(item, "enabled"), Value::I32(1));
    assert_eq!(
        runtime.get(player, "mp"),
        Value::I32(i32::MIN),
        "int.MinValue sentinel is preserved"
    );
    assert_eq!(runtime.get(ego, "count"), Value::I32(120));
    assert_eq!(runtime.get(ego, "attributeType"), Value::I32(12));
    assert_eq!(runtime.get(drop, "count"), Value::I32(9999));
    assert_eq!(runtime.get(kill, "killed"), Value::I32(99));

    let data = features.feedback();
    let receipt = &data.receipts[&FeatureId::Security(SecurityId::X02Rpg)];
    assert_eq!(receipt.hits, 1);
    assert_eq!(receipt.error, None);
    assert!(receipt.value.as_ref().unwrap()["changed"].as_u64().unwrap() >= 6);
    features.stop().unwrap();
}
