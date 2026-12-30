use super::*;
use std::time::Duration;

fn features(rt: Arc<dyn Runtime>) -> Features {
    let mut f = Features::initialize(rt, Duration::from_secs(1)).unwrap();
    super::super::register(&mut f).unwrap();
    f.configure(&Options::default()).unwrap();
    f
}

fn receipt(f: &Features, id: ModId) -> Receipt {
    f.feedback().receipts[&FeatureId::Mod(id)].clone()
}

#[test]
fn unique_lazy_and_fail_closed() {
    for id in [
        ModId::M13,
        ModId::M14,
        ModId::M15,
        ModId::M16,
        ModId::M17,
        ModId::A07,
        ModId::A11,
        ModId::A12,
    ] {
        let mut f = features(Arc::new(super::super::tests::Ready));
        assert_eq!(register(&mut f), Err(Error::DuplicateFeature));
        let mut options = Options::default();
        f.configure(&options).unwrap();
        assert_eq!(receipt(&f, id).error, None);
        let m = &mut options.mods;
        let action = match id {
            ModId::M13 => Some(Action::M13 { value: 0 }),
            ModId::M17 => Some(Action::M17 { value: 99 }),
            ModId::A07 => Some(Action::A07 {}),
            _ => {
                match id {
                    ModId::M14 => m.lethal_damage = true,
                    ModId::M15 => m.kill_on_spawn = true,
                    ModId::M16 => m.preserve_saplings = true,
                    ModId::A11 => m.coin_face = CoinFace::Heads,
                    ModId::A12 => m.max_sanity = true,
                    _ => unreachable!(),
                }
                None
            }
        };
        assert!(f
            .validate(&Options::default(), &options, action.as_slice())
            .is_empty());
        let result = match action {
            Some(action) => f.action(&action),
            None => f.configure(&options),
        };
        assert_eq!(result, Err(Error::RuntimeUnavailable));
        assert_eq!(
            receipt(&f, id).error.as_deref(),
            Some("runtime_unavailable")
        );
        f.stop().unwrap();
        f.stop().unwrap();
    }
}

use std::{collections::BTreeMap, sync::atomic::AtomicI32};

#[cfg(all(windows, target_arch = "x86_64", target_env = "msvc"))]
mod win64;

fn nz(n: usize) -> NonZeroUsize {
    NonZeroUsize::new(n).unwrap()
}
pub(super) fn obj(n: usize) -> Object {
    Object(nz(n))
}
fn reference_value(n: usize) -> Value {
    Value::Object(Some(obj(n)))
}
pub(super) fn instance(field: usize, n: usize) -> Slot {
    slot(Field(nz(field)), obj(n))
}

// Deliberately unrelated to the game's representation. Only op_Implicit
// knows how to convert the test value.
pub(super) fn count(n: i32) -> Value {
    let mut bytes = vec![0x77; 16];
    bytes[5..9].copy_from_slice(&n.to_le_bytes());
    Value::ValueType(Class(nz(3)), bytes)
}

pub(super) struct Game {
    fields: Mutex<BTreeMap<Slot, Value>>,
    members: Mutex<Vec<usize>>,
    dead: Mutex<Vec<usize>>,
    mp: AtomicI32,
    missing: Option<&'static str>,
    wrong_read: AtomicBool,
    resist: Option<usize>,
    pub(super) generic: bool,
}

impl Default for Game {
    fn default() -> Self {
        Self {
            fields: Mutex::new(BTreeMap::from([
                (instance(2, 2), count(6)),
                (instance(3, 3), enum_value(Class(nz(5)), 2)),
                (instance(4, 4), reference_value(11)),
                (instance(5, 5), reference_value(10)),
                (instance(6, 2), reference_value(30)),
                (instance(7, 2), reference_value(31)),
                (instance(8, 23), count(2)),
                (instance(9, 23), count(3)),
                (instance(10, 23), count(0)),
                (instance(6, 24), reference_value(32)),
                (instance(7, 24), reference_value(33)),
            ])),
            members: Mutex::new(vec![0, 10, 11, 11, 12, 13, 14]),
            dead: Mutex::new(vec![12]),
            mp: AtomicI32::new(-20),
            missing: None,
            wrong_read: AtomicBool::new(false),
            resist: None,
            generic: true,
        }
    }
}

impl Runtime for Game {
    fn wait_ready(&self, _: Duration) -> Result<()> {
        Ok(())
    }
    fn class(&self, ns: &str, name: &str) -> Result<Class> {
        let n = match name {
            "StageController" => 1,
            "DanteAbilityManager" => 2,
            "ObscuredInt" => {
                assert_eq!(ns, "CodeStage.AntiCheat.ObscuredTypes");
                3
            }
            "CoinModel" => 4,
            "COIN_RESULT" => 5,
            "BattleUnitModel" => 6,
            "UnitModel" => 7,
            "UNIT_FACTION" => 8,
            "BattleObjectManager" => 9,
            "BattleActionModel" => 10,
            "DAMAGE_SOURCE_TYPE" => 11,
            "BATTLE_EVENT_TIMING" => 12,
            "UnityUtils" => 13,
            "ChangeStatIncludeMp" => 14,
            "ChangeStatPart" => 15,
            "ChangeStatPlayer" => 16,
            "ActionForBattleUnitModel" => 17,
            "BUFF_UNIQUE_KEYWORD" => 18,
            "BattleUnitModel_Enemy" => 19,
            "BattleUnitModel_Abnormality" => 20,
            "DanteAbilityModel" => 21,
            "SEPIRA" => 22,
            "Type" => 23,
            "RuntimeType" => 24,
            "BindingFlags" => 25,
            "FieldInfo" => 26,
            "Object" => 27,
            "MethodInfo" => 28,
            "MethodBase" => 29,
            "RuntimeFieldInfo" => 30,
            _ => return Err(Error::ClassNotFound),
        };
        Ok(Class(nz(n)))
    }
    fn field(&self, _: Class, name: &str) -> Result<Field> {
        if self.missing == Some(name) {
            return Err(Error::FieldNotFound);
        }
        let n = match name {
            "_instance" => 1,
            "_sRemainedCount" => 2,
            "_result" => 3,
            "_targetModel" => 4,
            "_model" => 5,
            "_sUsedList" if !self.generic => return Err(Error::AbiUnsupported),
            "_sUsedList" => 6,
            "_bUsedList" => 7,
            "_bRemainCount" => 8,
            "_sUsedCount" => 9,
            "_bUsedCount" => 10,
            "currentCryptoKey" | "hiddenValue" | "fakeValue" | "fakeValueActive" | "inited" => 11,
            _ => return Err(Error::FieldNotFound),
        };
        Ok(Field(nz(n)))
    }
    fn method(&self, class: Class, name: &str, args: &[Type], returns: Type) -> Result<Method> {
        let n = match (class.0.get(), name) {
            (1, "get_DanteAbilityManager") => 1,
            (3, "op_Implicit") if args == [Type::I32] && returns == Type::ValueType(class) => 2,
            (3, "op_Implicit") if args == [Type::ValueType(class)] && returns == Type::I32 => 3,
            (4, "Roll")
                if args == [Type::F32, Type::Object(Class(nz(10)))] && returns == Type::Bool =>
            {
                4
            }
            (6, "get_Hp") => 5,
            (7, "get_Faction") => 6,
            (6, "IsDead") => 7,
            (6, "IsRetreated") => 8,
            (6, "IsAliveOnBattleField") => 9,
            (6, "InstantDeath") if args.len() == 4 => 10,
            (13, "IsBattleScene") => 11,
            (6, "get_InstanceID") => 12,
            (9, "GetModel") => 13,
            (n @ 14..=16, "ChangeHp") if args.len() == 9 && returns == Type::I32 => n,
            (6, "HasMp") => 17,
            (6, "GetMaxMp") => 18,
            (6, "get_Mp") => 19,
            (6, "ChangeMp") => 20,
            (1, "FixedUpdate") => 21,
            (6, "OnAddUnit") => 22,
            (19, "OnAddUnit") => 23,
            (20, "OnAddUnit") => 24,
            (2, "GetRemainedCount") => 25,
            (2, "CanUseAbility") => 26,
            (21, "CanUseAbility") => 27,
            (2, "ActivateDanteAbility") => 28,
            (9, "get_NextBattleUnitInstanceID") => 31,
            (23, "GetType") => 32,
            (24, "GetField") => 33,
            (23, "GetMethod") => 34,
            (30, "GetValue") => 35,
            (26, "SetValue") => 36,
            _ => return Err(Error::MethodNotFound),
        };
        Ok(Method(nz(n)))
    }
    fn method_by_arity(&self, _: Class, name: &str, n: usize, _: Option<Type>) -> Result<Method> {
        match (name, n) {
            ("GetAliveList", 2) if !self.generic => Err(Error::AbiUnsupported),
            ("GetAliveList", 2) => Ok(Method(nz(29))),
            ("GetDanteAbilities", 0) => Ok(Method(nz(30))),
            ("Invoke", 2) => Ok(Method(nz(37))),
            _ => Err(Error::MethodNotFound),
        }
    }
    fn is_instance(&self, o: Object, _: Class) -> Result<bool> {
        Ok(o != obj(14))
    }
    fn read(&self, slot: Slot) -> Result<Value> {
        if slot.on == Receiver::Static {
            return Ok(reference_value(1));
        }
        let value = self
            .fields
            .lock()
            .unwrap()
            .get(&slot)
            .cloned()
            .ok_or(Error::FieldNotFound)?;
        if value == count(99) && self.wrong_read.swap(false, Ordering::Relaxed) {
            return Ok(count(98));
        }
        Ok(value)
    }
    fn compare_exchange(&self, slot: Slot, expected: &Value, next: &Value) -> Result<bool> {
        let mut fields = self.fields.lock().unwrap();
        if fields.get(&slot) != Some(expected) {
            return Ok(false);
        }
        fields.insert(slot, next.clone());
        Ok(true)
    }
    fn new_object(&self, class: Class) -> Result<Object> {
        assert_eq!(class, Class(nz(2)));
        Ok(obj(24))
    }
    fn len(&self, list: Collection) -> Result<usize> {
        if list == Collection::List(obj(22)) {
            return Ok(1);
        }
        if list == Collection::List(obj(20)) {
            return Ok(self.members.lock().unwrap().len());
        }
        Ok(0)
    }
    fn element(&self, list: Collection, i: usize) -> Result<Value> {
        if list == Collection::List(obj(22)) {
            return Ok(reference_value(23));
        }
        let n = self.members.lock().unwrap()[i];
        Ok(Value::Object(NonZeroUsize::new(n).map(Object)))
    }
    fn call(&self, m: Method, on: Receiver, args: &[Value], mode: CallMode) -> Result<Value> {
        assert_eq!(mode, CallMode::Invoke);
        let id = match on {
            Receiver::Static => 0,
            Receiver::Instance(o) => o.0.get(),
        };
        Ok(match m.0.get() {
            1 => reference_value(2),
            2 => count(integer(args[0].clone())?),
            3 => {
                let Value::ValueType(_, bytes) = &args[0] else {
                    return Err(Error::FieldType);
                };
                Value::I32(i32::from_le_bytes(bytes[5..9].try_into().unwrap()))
            }
            5 => Value::I32(40),
            6 => enum_value(Class(nz(8)), i32::from(id != 10)),
            7 => Value::Bool(self.dead.lock().unwrap().contains(&id)),
            8 => Value::Bool(false),
            9 | 11 | 17 => Value::Bool(true),
            10 => {
                assert_eq!(
                    args,
                    [
                        enum_value(Class(nz(11)), 9),
                        enum_value(Class(nz(12)), 39),
                        Value::Object(None),
                        Value::Object(None)
                    ]
                );
                self.members.lock().unwrap().clear();
                if self.resist != Some(id) {
                    self.dead.lock().unwrap().push(id);
                }
                Value::Void
            }
            12 => Value::I32(id as i32),
            13 => {
                let id = integer(args[0].clone())? as usize;
                if id < 10 {
                    Value::Object(None)
                } else {
                    reference_value(id)
                }
            }
            18 => Value::I32(37),
            19 => Value::I32(self.mp.load(Ordering::Relaxed)),
            20 => {
                assert_eq!(id, 10);
                self.mp.store(integer(args[0].clone())?, Ordering::Relaxed);
                Value::I32(0)
            }
            29 => reference_value(20),
            30 => reference_value(22),
            31 => Value::I32(15),
            32 => reference_value(40),
            33 | 34 => {
                assert_eq!(id, 40);
                assert_eq!(args[1], enum_value(Class(nz(25)), 36));
                let Value::String(Some(name)) = &args[0] else {
                    return Err(Error::FieldType);
                };
                match name.as_str() {
                    "_sUsedList" => reference_value(6),
                    "_bUsedList" => reference_value(7),
                    "GetDanteAbilities" => reference_value(41),
                    _ => Value::Object(None),
                }
            }
            35 | 36 => {
                let manager = reference(args[0].clone())?.unwrap();
                let key = slot(Field(nz(id)), manager);
                if args.len() == 1 {
                    self.read(key)?
                } else {
                    self.fields.lock().unwrap().insert(key, args[1].clone());
                    Value::Void
                }
            }
            37 => {
                assert_eq!(id, 41);
                assert_eq!(args, [reference_value(2), Value::Object(None)]);
                reference_value(22)
            }
            _ => return Err(Error::InvokeFailed),
        })
    }
    #[cfg(all(windows, target_arch = "x86_64", target_env = "msvc"))]
    fn target(&self, m: Method) -> Result<hooks::Target> {
        win64::target(m)
    }
}

#[test]
fn fallback_handles_id_gaps_and_partial_failure() {
    let rt = Arc::new(Game {
        generic: false,
        resist: Some(11),
        ..Game::default()
    });
    let mut f = features(rt.clone());
    assert_eq!(f.action(&Action::A07 {}), Err(Error::StateConflict));
    let r = receipt(&f, ModId::A07);
    assert_eq!(r.hits, 1);
    assert!(r.message.unwrap().contains("失败 1"));
    assert_eq!(r.error.as_deref(), Some("state_conflict"));
    assert_eq!(*rt.dead.lock().unwrap(), [12, 13]);
}

#[test]
fn set_count_does_not_overwrite_foreign_balance_on_restore() {
    let rt = Arc::new(Game::default());
    let mut f = features(rt.clone());
    f.action(&Action::M17 { value: 9 }).unwrap();
    let field = instance(2, 2);
    rt.fields.lock().unwrap().insert(field, count(7));
    assert_eq!(f.stop(), Err(Error::RestoreIncomplete));
    assert_eq!(rt.read(field), Ok(count(7)));
    rt.fields.lock().unwrap().insert(field, count(9));
    f.stop().unwrap();
    assert_eq!(rt.read(field), Ok(count(6)));
}

#[test]
fn clear_takes_snapshot_before_any_mutating_call() {
    let rt = Arc::new(Game::default());
    let mut f = features(rt.clone());
    f.action(&Action::A07 {}).unwrap();
    assert_eq!(*rt.dead.lock().unwrap(), [12, 11, 13]);
    assert_eq!(receipt(&f, ModId::A07).hits, 2);
    assert_eq!(f.action(&Action::A07 {}), Err(Error::FeatureFailed));
    assert_eq!(
        receipt(&f, ModId::A07).error.as_deref(),
        Some("feature_failed")
    );
}

#[test]
fn set_count_round_trip_ledger_preserves_first_value_and_reports_conflicts() {
    let rt = Arc::new(Game::default());
    let mut f = features(rt.clone());
    let field = instance(2, 2);
    for value in [-1, 100] {
        assert_eq!(
            f.action(&Action::M17 { value }),
            Err(Error::InvalidArgument)
        );
    }
    for value in [0, 99] {
        f.action(&Action::M17 { value }).unwrap();
        assert_eq!(rt.read(field), Ok(count(value)));
        assert_eq!(receipt(&f, ModId::M17).value, Some(value.into()));
        f.configure(&Options::default()).unwrap();
    }
    f.stop().unwrap();
    f.stop().unwrap();
    assert_eq!(rt.read(field), Ok(count(6)));
    rt.wrong_read.store(true, Ordering::Relaxed);
    assert_eq!(
        f.action(&Action::M17 { value: 99 }),
        Err(Error::StateConflict)
    );
    assert_eq!(
        receipt(&f, ModId::M17).error.as_deref(),
        Some("state_conflict")
    );
    f.stop().unwrap();
    assert_eq!(rt.read(field), Ok(count(6)));
}

#[test]
fn missing_or_changed_layout_is_not_written_and_missing_coin_field_is_reported() {
    for missing in [Some("inited"), None] {
        let rt = Arc::new(Game {
            missing,
            ..Game::default()
        });
        let field = instance(2, 2);
        if missing.is_none() {
            rt.fields
                .lock()
                .unwrap()
                .insert(field, Value::ValueType(Class(nz(3)), vec![1; 12]));
        }
        let before = rt.read(field);
        let mut f = features(rt.clone());
        let expected = if missing.is_some() {
            Error::FieldNotFound
        } else {
            Error::FieldType
        };
        assert_eq!(f.action(&Action::M17 { value: 5 }), Err(expected));
        assert_eq!(
            receipt(&f, ModId::M17).error.as_deref(),
            Some(expected.code())
        );
        assert_eq!(rt.read(field), before);
    }
    let mut f = features(Arc::new(Game {
        missing: Some("_result"),
        ..Game::default()
    }));
    let mut options = Options::default();
    options.mods.coin_face = CoinFace::Tails;
    assert_eq!(f.configure(&options), Err(Error::FieldNotFound));
    assert_eq!(
        receipt(&f, ModId::A11).error.as_deref(),
        Some("field_not_found")
    );
}
