//! In-memory managed handles. Calls exercise production discovery, routing,
//! receipts and the real StateStore. No game, new process or network.
use super::*;
use std::{num::NonZeroUsize, sync::Mutex, time::Duration};

#[cfg(all(windows, target_arch = "x86_64", target_env = "msvc"))]
mod win64;

fn nz(n: usize) -> NonZeroUsize {
    NonZeroUsize::new(n).unwrap()
}

fn object(n: usize) -> Value {
    Value::Object(NonZeroUsize::new(n).map(Object))
}

fn enabled(value: i32) -> NumberOption {
    NumberOption {
        value,
        enabled: true,
    }
}

fn setup(rt: Arc<dyn Runtime>) -> Features {
    let mut features = Features::initialize(rt, Duration::from_secs(1)).unwrap();
    super::super::register(&mut features).unwrap();
    features
}

fn receipt(features: &Features, id: ModId) -> Receipt {
    features.feedback().receipts[&FeatureId::Mod(id)].clone()
}

#[derive(Default)]
struct Game(Mutex<Data>);

struct Data {
    player: usize,
    profiles: Vec<usize>,
    hp: [(i32, i32); 2],
    notifications: usize,
    hp_writes: Vec<usize>,
    ignore_hp: bool,
    power: [i32; 2],
    writes: usize,
    reject_second: bool,
    item_counts: [i32; 4],
    adds: Vec<(usize, i32)>,
    fail_add: bool,
    catalog: usize,
    no_catalog: bool,
    speed: [f32; 2],
    speed_writes: usize,
    fail_speed: bool,
    fallback: bool,
}

impl Default for Data {
    fn default() -> Self {
        Self {
            player: 3,
            profiles: vec![11, 0, 12, 11],
            hp: [(0, 30), (60, 80)],
            notifications: 0,
            hp_writes: vec![],
            ignore_hp: false,
            power: [3, 17],
            writes: 0,
            reject_second: false,
            item_counts: [2, 0, 0, 0],
            adds: vec![],
            fail_add: false,
            catalog: 0,
            no_catalog: false,
            speed: [1.0; 2],
            speed_writes: 0,
            fail_speed: false,
            fallback: false,
        }
    }
}

impl Data {
    fn collection(&self, collection: Collection) -> Result<Vec<usize>> {
        match collection {
            Collection::List(list) => match list.0.get() {
                2 => Ok(vec![self.player, 5]),
                40 => Ok(vec![41]),
                42 => Ok(vec![43]),
                _ => Err(Error::InstanceType),
            },
            Collection::Array(array) => match array.0.get() {
                10 => Ok(self.profiles.clone()),
                71 | 72 if self.no_catalog => Ok(vec![]),
                71 => Ok(vec![31, 31, 32]),
                72 => Ok(vec![51, 52, 53, 54, 52]),
                _ => Err(Error::InstanceType),
            },
        }
    }
}

impl Runtime for Game {
    fn wait_ready(&self, _: Duration) -> Result<()> {
        Ok(())
    }

    fn class(&self, ns: &str, name: &str) -> Result<Class> {
        let n = match (ns, name) {
            ("RPGSystem", "RpgSystemManager") => 1,
            ("RPGSystem", "RpgPlayerManager") => 3,
            ("RPGSystem", "RpgInventoryManager") => 5,
            ("RPGSystem", "RpgPlayerProfileData") => 11,
            ("RPGSystem", "RpgPlayerRuntimeData") => 21,
            ("RPGSystem", "RpgPlayerVitalsAgent") => 23,
            ("RPGSystem", "RpgStaticDataManager") => 30,
            ("RPGSystem", "RpgAttackTypeData") => 31,
            ("RPGSystem", "RpgItemStack") => 41,
            ("RPGSystem", "RpgItemData") => 51,
            ("RPGSystem", "RpgItemAddReason") => 55,
            ("RPGSystem", "RpgFieldAttackExecutor") => 56,
            ("RPGSystem", "RpgArtifactEffectManager") => 57,
            ("System", "Type") => 60,
            ("System", "Object") => 61,
            ("System", "Array") => 62,
            ("System.Reflection", "MethodInfo") => 63,
            ("System.Reflection", "RuntimeMethodInfo") => 64,
            ("System.Reflection", "MethodBase") => 65,
            _ => return Err(Error::ClassNotFound),
        };
        Ok(Class(nz(n)))
    }

    fn is_instance(&self, o: Object, class: Class) -> Result<bool> {
        let id = o.0.get();
        Ok(match class.0.get() {
            3 => (3..=4).contains(&id),
            11 => (11..=12).contains(&id),
            21 => (21..=22).contains(&id),
            31 => (31..=32).contains(&id),
            51 => (51..=54).contains(&id),
            n => id == n,
        })
    }

    fn field(&self, c: Class, name: &str) -> Result<Field> {
        let n = match (c.0.get(), name) {
            (1, "_current") => 1,
            (1, "_rpgManagers") => 2,
            (3, "_allProfiles") => 3,
            (11, "playerId") => 4,
            (30, "_instance") => 5,
            (31, "attackPower") => 6,
            (5, "_items") => 7,
            (41, "Data") => 8,
            (51, "itemId") => 9,
            (51, "maxStack") => 10,
            (51, "inventoryEffects") => 11,
            (51, "replaceGroupKey") => 12,
            (3, "_debugSpeedMultiplier") => 13,
            _ => return Err(Error::FieldNotFound),
        };
        Ok(Field(nz(n)))
    }

    fn read(&self, slot: Slot) -> Result<Value> {
        let state = self.0.lock().unwrap();
        let id = match slot.on {
            Receiver::Static => 0,
            Receiver::Instance(o) => o.0.get(),
        };
        Ok(match (slot.field.0.get(), id) {
            (1, 0) => object(1),
            (2, 1) => object(2),
            (3, 3) => object(10),
            (4, 11..=12) => Value::I32(id as i32),
            (5, 0) => object(30),
            (6, 31..=32) => Value::I32(state.power[id - 31]),
            (7, 5) => object(40),
            (8, 41) => object(51),
            (9, 51..=54) => Value::I32(id as i32),
            (10, 51..=54) => Value::I32(7),
            (11, 52 | 54) => object(42),
            (11, 51 | 53) => object(0),
            (12, 51 | 54) => Value::String(Some("exclusive".into())),
            (12, 52 | 53) => Value::String(None),
            (13, 3..=4) => Value::F32(state.speed[id - 3]),
            _ => return Err(Error::FieldNotFound),
        })
    }

    fn compare_exchange(&self, slot: Slot, expected: &Value, next: &Value) -> Result<bool> {
        let Receiver::Instance(o) = slot.on else {
            return Err(Error::InstanceType);
        };
        assert_eq!(slot.field.0.get(), 6);
        let i = o.0.get() - 31;
        let mut state = self.0.lock().unwrap();
        if expected != &Value::I32(state.power[i]) || (i == 1 && state.reject_second) {
            return Ok(false);
        }
        state.power[i] = integer(next.clone())?;
        state.writes += 1;
        Ok(true)
    }

    fn len(&self, c: Collection) -> Result<usize> {
        Ok(self.0.lock().unwrap().collection(c)?.len())
    }

    fn element(&self, c: Collection, i: usize) -> Result<Value> {
        Ok(object(self.0.lock().unwrap().collection(c)?[i]))
    }

    fn method(&self, c: Class, name: &str, args: &[Type], ret: Type) -> Result<Method> {
        use Type::*;
        let class = |n| Class(nz(n));
        let obj = |n| Object(class(n));
        let n = match (c.0.get(), name, args, ret) {
            (3, "GetRuntimeData", [I32], t) if t == obj(21) => 1,
            (3, "GetCurrentRuntimeData", [], t) if t == obj(21) => 2,
            (21, "get_CurrentHp", [], I32) => 3,
            (21, "get_MaxHp", [], I32) => 4,
            (21, "RestoreToFull", [], Void) => 5,
            (21, "SetCurrentHpDirect", [I32], Void) => 6,
            (21, "SetMaxHpDirect", [I32], Void) => 7,
            (3, "GetVitals", [], t) if t == obj(23) => 8,
            (23, "RaiseOnRestored", [], Void) => 9,
            (5, "GetItemCount", [I32], I32) => 10,
            (5, "AddItem", a, I32) if a == [obj(51), I32, ValueType(class(55))] => 11,
            (3, "Process", [F32], Void) => 12,
            (3, "SetDebugSpeedMultiplier", [F32], Void) => 13,
            (57, "GetAdditionalAttackPowerAdd", [], I32) => 15,
            (60, "GetType", [String], t) if t == obj(60) => 16,
            (60, "GetMethod", [String], t) if t == obj(63) => 17,
            (62, "CreateInstance", a, t) if a == [obj(60), I32] && t == obj(62) => 18,
            (62, "SetValue", a, Void) if a == [obj(61), I32] => 19,
            _ => return Err(Error::MethodNotFound),
        };
        Ok(Method(nz(n)))
    }

    fn method_by_arity(&self, c: Class, name: &str, n: usize, ret: Option<Type>) -> Result<Method> {
        let n = match (c.0.get(), name, n, ret) {
            (56, "ResolveTargetAttackPower", 3, Some(Type::I32))
                if !self.0.lock().unwrap().fallback =>
            {
                14
            }
            (64, "MakeGenericMethod", 1, Some(Type::Object(k))) if k.0.get() == 63 => 20,
            (65, "Invoke", 2, Some(Type::Object(k))) if k.0.get() == 61 => 21,
            _ => return Err(Error::MethodNotFound),
        };
        Ok(Method(nz(n)))
    }

    #[cfg(all(windows, target_arch = "x86_64", target_env = "msvc"))]
    fn target(&self, method: Method) -> Result<hooks::Target> {
        win64::target(method)
    }

    fn call(&self, m: Method, on: Receiver, args: &[Value], mode: CallMode) -> Result<Value> {
        assert_eq!(mode, CallMode::Invoke);
        let mut s = self.0.lock().unwrap();
        let id = match on {
            Receiver::Static => 0,
            Receiver::Instance(o) => o.0.get(),
        };
        let n = m.0.get();
        match (n, id, args) {
            (1, 3, [Value::I32(p)]) => return Ok(object(*p as usize + 10)),
            (2, 3, []) => return Ok(object(21)),
            (3, 21..=22, []) => return Ok(Value::I32(s.hp[id - 21].0)),
            (4, 21..=22, []) => return Ok(Value::I32(s.hp[id - 21].1)),
            (5..=7, 21..=22, _) => {
                s.hp_writes.push(n);
                if s.ignore_hp {
                    return Ok(Value::Void);
                }
                let hp = &mut s.hp[id - 21];
                match n {
                    5 => hp.0 = hp.1,
                    6 => hp.0 = integer(args[0].clone())?,
                    _ => hp.1 = integer(args[0].clone())?,
                }
                assert!(hp.0 <= hp.1);
            }
            (8, 3, []) => return Ok(object(23)),
            (9, 23, []) => s.notifications += 1,
            (10, 5, [Value::I32(id)]) => return Ok(Value::I32(s.item_counts[*id as usize - 51])),
            (
                11,
                5,
                [Value::Object(Some(o)), Value::I32(count), Value::ValueType(reason, bytes)],
            ) => {
                assert_eq!(reason.0.get(), 55);
                assert_eq!(bytes, &0i32.to_le_bytes());
                let key = o.0.get();
                s.adds.push((key, *count));
                if !s.fail_add || key != 52 {
                    s.item_counts[key - 51] += count;
                }
                return Ok(Value::I32(*count));
            }
            (13, 3..=4, [Value::F32(value)]) => {
                if s.fail_speed {
                    return Err(Error::InvokeFailed);
                }
                s.speed_writes += 1;
                s.speed[id - 3] = *value;
            }
            (16, 0, [Value::String(Some(name))]) => {
                return Ok(object(match name.as_str() {
                    "System.Type" => 60,
                    "RPGSystem.RpgStaticDataManager, Assembly-CSharp" => 66,
                    "RPGSystem.RpgAttackTypeData, Assembly-CSharp" => 67,
                    "RPGSystem.RpgItemData, Assembly-CSharp" => 68,
                    _ => return Err(Error::ClassNotFound),
                }))
            }
            (17, 66, [Value::String(Some(name))]) if name == "GetAllAny" => return Ok(object(63)),
            (18, 0, a) if a == [object(60), Value::I32(1)] => return Ok(object(62)),
            (19, 62, [Value::Object(Some(ty)), Value::I32(0)]) => s.catalog = ty.0.get() + 4,
            (20, 63, a) if a == [object(62)] => return Ok(object(64)),
            (21, 64, a) if a == [object(30), object(0)] => return Ok(object(s.catalog)),
            _ => return Err(Error::InvokeFailed),
        }
        Ok(Value::Void)
    }
}

#[test]
fn registration_is_unique_and_defaults_need_no_bindings() {
    let mut f = setup(Arc::new(super::super::tests::Ready));
    f.configure(&Options::default()).unwrap();
    for id in [
        ModId::M19,
        ModId::M20,
        ModId::M21,
        ModId::M22,
        ModId::M23,
        ModId::M24,
    ] {
        assert_eq!(receipt(&f, id), Receipt::default());
        assert_eq!(f.register(Command(id)), Err(Error::DuplicateFeature));
    }
    assert_eq!(f.action(&Action::M19 {}), Err(Error::RuntimeUnavailable));
    assert_eq!(
        receipt(&f, ModId::M19).error.as_deref(),
        Some("runtime_unavailable")
    );
}

#[test]
fn options_enforce_all_ranges_before_binding() {
    let mut f = setup(Arc::new(super::super::tests::Ready));
    for (min, max) in [(0, 999_999), (1, 99_999_999), (10, 2000)] {
        assert_eq!(setting(NumberOption::disabled(max + 1), min, max), Ok(None));
        for valid in [min, max] {
            assert_eq!(setting(enabled(valid), min, max), Ok(Some(valid)));
        }
        for invalid in [min - 1, max + 1] {
            let mut opts = Options::default();
            match min {
                0 => opts.mods.rpg_attack_bonus = enabled(invalid),
                1 => opts.mods.rpg_attack_override = enabled(invalid),
                _ => opts.mods.rpg_move_speed = enabled(invalid),
            }
            assert_eq!(f.configure(&opts), Err(Error::InvalidArgument));
        }
    }
    for value in [0, 100_000_000] {
        assert_eq!(
            f.action(&Action::M20 { value }),
            Err(Error::InvalidArgument)
        );
    }
}

#[test]
fn heal_once_per_runtime_character_and_report_readback_failures() {
    let rt = Arc::new(Game::default());
    let mut f = setup(rt.clone());
    f.action(&Action::M19 {}).unwrap();
    assert_eq!(rt.0.lock().unwrap().hp, [(30, 30), (80, 80)]);
    assert_eq!(rt.0.lock().unwrap().hp_writes, [5, 5]);
    assert_eq!(rt.0.lock().unwrap().notifications, 1);
    let r = receipt(&f, ModId::M19);
    assert_eq!((r.hits, r.value, r.error), (2, Some(2.into()), None));
    rt.0.lock().unwrap().ignore_hp = true;
    rt.0.lock().unwrap().hp[0].0 = 1;
    assert_eq!(f.action(&Action::M19 {}), Err(Error::StateConflict));
    let r = receipt(&f, ModId::M19);
    assert_eq!(r.hits, 1);
    assert_eq!(r.error.as_deref(), Some("state_conflict"));
    assert!(r.message.unwrap().contains("1/2"));
    rt.0.lock().unwrap().player = 0;
    assert_eq!(f.action(&Action::M19 {}), Err(Error::FeatureFailed));
    assert_eq!(receipt(&f, ModId::M19).hits, 0);
}

#[test]
fn hp_preflight_then_order_setters_for_growth_and_shrink() {
    let rt = Arc::new(Game::default());
    let mut f = setup(rt.clone());
    let set = Action::M20 { value: 50 };
    for invalid in [(90, 80), (0, 0), (-1, 40)] {
        rt.0.lock().unwrap().hp[1] = invalid;
        assert_eq!(f.action(&set), Err(Error::StateConflict));
        assert!(rt.0.lock().unwrap().hp_writes.is_empty());
    }
    rt.0.lock().unwrap().hp[1] = (60, 80);
    f.action(&set).unwrap();
    assert_eq!(rt.0.lock().unwrap().hp, [(50, 50); 2]);
    assert_eq!(rt.0.lock().unwrap().hp_writes, [7, 6, 6, 7]);
    assert_eq!(receipt(&f, ModId::M20).value, Some(50.into()));
    rt.0.lock().unwrap().profiles.clear();
    f.action(&Action::M20 { value: 1 }).unwrap();
    assert_eq!(rt.0.lock().unwrap().hp, [(1, 1), (50, 50)]);
    rt.0.lock().unwrap().ignore_hp = true;
    assert_eq!(
        f.action(&Action::M20 { value: 99_999_999 }),
        Err(Error::StateConflict)
    );
    assert_eq!(rt.0.lock().unwrap().hp_writes.last(), Some(&7));
    assert_eq!(receipt(&f, ModId::M20).hits, 0);
}

#[test]
fn override_deduplicates_restores_original_and_retries_conflicts() {
    let rt = Arc::new(Game::default());
    let mut f = setup(rt.clone());
    let mut opts = Options::default();
    opts.mods.rpg_attack_override = enabled(100);
    f.configure(&opts).unwrap();
    f.configure(&opts).unwrap();
    assert_eq!(rt.0.lock().unwrap().writes, 2);
    assert_eq!(rt.0.lock().unwrap().power, [100; 2]);
    assert_eq!(receipt(&f, ModId::M22).hits, 2);
    opts.mods.rpg_attack_override = enabled(200);
    f.configure(&opts).unwrap();
    f.configure(&Options::default()).unwrap();
    assert_eq!(rt.0.lock().unwrap().power, [3, 17]);
    f.configure(&opts).unwrap();
    rt.0.lock().unwrap().power[0] = 42;
    assert_eq!(f.stop(), Err(Error::RestoreIncomplete));
    assert_eq!(rt.0.lock().unwrap().power, [42, 17]);
    rt.0.lock().unwrap().power[0] = 200;
    f.stop().unwrap();
    f.stop().unwrap();
    assert_eq!(rt.0.lock().unwrap().power, [3, 17]);
}

#[test]
fn failed_second_write_rolls_back_first_and_empty_catalog_is_an_error() {
    let rt = Arc::new(Game::default());
    let mut f = setup(rt.clone());
    let mut opts = Options::default();
    opts.mods.rpg_attack_override = enabled(100);
    rt.0.lock().unwrap().reject_second = true;
    assert_eq!(f.configure(&opts), Err(Error::StateConflict));
    assert_eq!(rt.0.lock().unwrap().power, [3, 17]);
    assert_eq!(rt.0.lock().unwrap().writes, 2);
    rt.0.lock().unwrap().no_catalog = true;
    assert_eq!(f.configure(&opts), Err(Error::FeatureFailed));
    assert_eq!(
        receipt(&f, ModId::M22).error.as_deref(),
        Some("feature_failed")
    );
}

#[test]
fn inventory_adds_only_missing_counts_and_preserves_replacement_groups() {
    let rt = Arc::new(Game::default());
    let mut f = setup(rt.clone());
    f.action(&Action::M23 {}).unwrap();
    let r = receipt(&f, ModId::M23);
    assert_eq!((r.hits, r.value, r.error), (2, Some(2.into()), None));
    assert!(r.message.unwrap().contains("新增 1"));
    assert_eq!(rt.0.lock().unwrap().item_counts, [7, 7, 0, 0]);
    f.action(&Action::M23 {}).unwrap();
    assert_eq!(rt.0.lock().unwrap().adds, [(51, 5), (52, 7)]);
    assert!(receipt(&f, ModId::M23).message.unwrap().contains("新增 0"));
}

#[test]
fn inventory_requires_readback_and_reports_partial_failure() {
    let rt = Arc::new(Game::default());
    let mut f = setup(rt.clone());
    rt.0.lock().unwrap().fail_add = true;
    assert_eq!(f.action(&Action::M23 {}), Err(Error::StateConflict));
    let r = receipt(&f, ModId::M23);
    assert_eq!(r.hits, 1);
    assert_eq!(r.error.as_deref(), Some("state_conflict"));
    assert!(r.message.unwrap().contains("52"));
}

#[test]
fn conflicting_group_and_missing_catalog_do_not_modify_inventory() {
    let rt = Arc::new(Game::default());
    let mut f = setup(rt.clone());
    rt.0.lock().unwrap().item_counts[3] = 1;
    assert_eq!(f.action(&Action::M23 {}), Err(Error::StateConflict));
    assert!(receipt(&f, ModId::M23).message.unwrap().contains("互斥"));
    rt.0.lock().unwrap().no_catalog = true;
    assert_eq!(f.action(&Action::M23 {}), Err(Error::FeatureFailed));
    assert!(receipt(&f, ModId::M23)
        .message
        .unwrap()
        .contains("物品定义"));
    assert!(rt.0.lock().unwrap().adds.is_empty());
}

#[test]
fn missing_bindings_preserve_specific_codes_in_receipts() {
    struct Missing;
    impl Runtime for Missing {
        fn wait_ready(&self, _: Duration) -> Result<()> {
            Ok(())
        }
        fn class(&self, ns: &str, name: &str) -> Result<Class> {
            match (ns, name) {
                ("RPGSystem", "RpgPlayerManager" | "RpgArtifactEffectManager") => Ok(Class(nz(1))),
                _ => Err(Error::ClassNotFound),
            }
        }
        fn method(&self, _: Class, _: &str, _: &[Type], _: Type) -> Result<Method> {
            Err(Error::MethodNotFound)
        }
        fn field(&self, _: Class, _: &str) -> Result<Field> {
            Err(Error::FieldNotFound)
        }
    }
    let mut f = setup(Arc::new(Missing));
    assert_eq!(f.action(&Action::M23 {}), Err(Error::ClassNotFound));
    assert_eq!(
        receipt(&f, ModId::M23).error.as_deref(),
        Some("class_not_found")
    );
    let mut opts = Options::default();
    opts.mods.rpg_attack_bonus = enabled(10);
    assert_eq!(f.configure(&opts), Err(Error::MethodNotFound));
    assert_eq!(
        receipt(&f, ModId::M21).error.as_deref(),
        Some("method_not_found")
    );
    opts = Options::default();
    opts.mods.rpg_move_speed = enabled(10);
    assert_eq!(f.configure(&opts), Err(Error::FieldNotFound));
    assert_eq!(
        receipt(&f, ModId::M24).error.as_deref(),
        Some("field_not_found")
    );
}
