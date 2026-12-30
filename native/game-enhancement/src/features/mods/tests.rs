use super::*;
use crate::runtime::{Collection, Field};
use neo_game_enhancement::AllyOrTeam;
use std::{sync::atomic::AtomicI32, time::Duration};

#[cfg(all(windows, target_arch = "x86_64", target_env = "msvc"))]
mod win64;

const IDS: [ModId; 10] = [
    ModId::M02,
    ModId::M04,
    ModId::M05,
    ModId::M06,
    ModId::M07,
    ModId::M08,
    ModId::M09,
    ModId::M10,
    ModId::M11,
    ModId::M12,
];

fn features(rt: Arc<dyn Runtime>) -> Features {
    let mut f = Features::initialize(rt, Duration::from_secs(1)).unwrap();
    super::super::register(&mut f).unwrap();
    f
}

fn receipt(f: &Features, id: ModId) -> Receipt {
    f.feedback().receipts[&FeatureId::Mod(id)].clone()
}

fn enabled(value: i32) -> NumberOption {
    NumberOption {
        enabled: true,
        value,
    }
}

struct Missing;
impl Runtime for Missing {
    fn wait_ready(&self, _: Duration) -> Result<()> {
        Ok(())
    }
    fn class(&self, _: &str, _: &str) -> Result<Class> {
        Err(Error::ClassNotFound)
    }
}

#[test]
fn lazy_registration_and_individual_failures() {
    for error in [Error::RuntimeUnavailable, Error::ClassNotFound] {
        for id in IDS {
            let rt: Arc<dyn Runtime> = if error == Error::ClassNotFound {
                Arc::new(Missing)
            } else {
                Arc::new(super::super::tests::Ready)
            };
            let mut f = features(rt);
            assert_eq!(register(&mut f), Err(Error::DuplicateFeature));
            let mut options = Options::default();
            f.configure(&options).unwrap();
            f.configure(&options).unwrap();
            for id in IDS {
                assert_eq!(receipt(&f, id).error, None);
            }
            let m = &mut options.mods;
            let action = match id {
                ModId::M08 => Some(Action::M08 {}),
                ModId::M10 => Some(Action::M10 {
                    target: AllyOrTeam::Team,
                    value: -45,
                }),
                _ => {
                    match id {
                        ModId::M02 => m.speed = enabled(150),
                        ModId::M04 => m.damage_dealt = enabled(100_000),
                        ModId::M05 => m.damage_taken = enabled(0),
                        ModId::M06 => m.damage_layer = DamageLayer::Health,
                        ModId::M07 => m.protect_hp = true,
                        ModId::M09 => m.protect_sp = true,
                        ModId::M11 => m.clash_bonus = enabled(-1000),
                        ModId::M12 => m.coin_bonus = enabled(1000),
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
            if id == ModId::M06 {
                result.unwrap();
                assert_eq!(receipt(&f, id).value, Some(1.into()));
            } else {
                assert_eq!(result, Err(error), "{id:?}");
                assert_eq!(
                    receipt(&f, id).error.as_deref(),
                    Some(error.code()),
                    "{id:?}"
                );
            }
            f.stop().unwrap();
            f.stop().unwrap();
        }
    }
}

#[test]
fn armor_rejected_before_any_binding_and_visible_after_rollback() {
    let mut f = features(Arc::new(Missing));
    let mut options = Options::default();
    options.mods.damage_layer = DamageLayer::Armor;
    options.mods.damage_dealt.enabled = true;
    options.mods.damage_taken.enabled = true;
    options.mods.speed.enabled = true;
    options.mods.protect_hp = true;
    assert_eq!(f.configure(&options), Err(Error::FeatureFailed));
    let error = |f: &Features| receipt(f, ModId::M06).error;
    assert_eq!(error(&f).as_deref(), Some("damage_layer_unsupported"));
    f.rollback(&Options::default()).unwrap();
    assert_eq!(error(&f).as_deref(), Some("damage_layer_unsupported"));
    f.configure(&Options::default()).unwrap();
    assert_eq!(error(&f), None);
}

#[test]
fn arguments_checked_even_without_runtime() {
    let mut f = features(Arc::new(super::super::tests::Ready));
    for (target, value) in [
        (AllyOrTeam::Team, -46),
        (AllyOrTeam::Ally(0), 46),
        (AllyOrTeam::Ally(u32::MAX), 0),
    ] {
        assert_eq!(
            f.action(&Action::M10 { target, value }),
            Err(Error::InvalidArgument)
        );
        assert_eq!(
            receipt(&f, ModId::M10).error.as_deref(),
            Some("invalid_argument")
        );
    }
    for (min, max) in [(1, 100_000), (0, 100_000), (-1000, 1000)] {
        assert_eq!(setting(enabled(min), min, max), Ok(Some(min)));
        assert_eq!(setting(enabled(max), min, max), Ok(Some(max)));
        assert_eq!(
            setting(enabled(min - 1), min, max),
            Err(Error::InvalidArgument)
        );
        assert_eq!(
            setting(enabled(max + 1), min, max),
            Err(Error::InvalidArgument)
        );
        assert_eq!(setting(NumberOption::disabled(max), min, max), Ok(None));
    }
}

fn nz(n: usize) -> NonZeroUsize {
    NonZeroUsize::new(n).unwrap()
}

struct Battle {
    scene: bool,
    time_scale: std::sync::atomic::AtomicU32,
    ignore_writes: bool,
    units: usize,
    hp: [AtomicI32; 2],
    mp: [AtomicI32; 2],
    max_mp: [i32; 2],
    hooks: bool,
}

impl Default for Battle {
    fn default() -> Self {
        Self {
            scene: true,
            time_scale: std::sync::atomic::AtomicU32::new(1f32.to_bits()),
            ignore_writes: false,
            units: 6,
            hooks: false,
            hp: [AtomicI32::new(30), AtomicI32::new(75)],
            mp: [AtomicI32::new(10), AtomicI32::new(-30)],
            max_mp: [45, 45],
        }
    }
}

impl Battle {
    fn ally(&self, n: usize) -> Object {
        Object(nz(self.mp[n].as_ptr() as usize))
    }
}

impl Runtime for Battle {
    fn wait_ready(&self, _: Duration) -> Result<()> {
        Ok(())
    }
    fn class(&self, _: &str, name: &str) -> Result<Class> {
        Ok(Class(nz(match name {
            "BattleUnitModel" => 1,
            "UNIT_FACTION" => 2,
            "UnitModel" => 3,
            "BattleObjectManager" => 4,
            "UnityUtils" => 5,
            "DAMAGE_SOURCE_TYPE" => 6,
            "BATTLE_EVENT_TIMING" => 7,
            "BUFF_UNIQUE_KEYWORD" => 8,
            "BattleActionModel" => 9,
            "CoinModel" => 10,
            "SinActionModel" => 11,
            "COIN_ROLL_TYPE" => 12,
            "Time" => 13,
            "Canvas" => 14,
            _ => return Err(Error::ClassNotFound),
        })))
    }
    fn method(&self, class: Class, name: &str, args: &[Type], ret: Type) -> Result<Method> {
        use Type::*;
        let action = Type::Object(Class(nz(9)));
        let coin = Type::Object(Class(nz(10)));
        Ok(Method(nz(match (class.0.get(), name, args, ret) {
            (5, "IsBattleScene", [], Bool) => 1,
            (3, "get_Faction", [], ValueType(c)) if c == Class(nz(2)) => 2,
            (1, "get_Hp", [], I32) => 3,
            (1, "get_MaxHp", [], I32) => 4,
            (1, "get_Mp", [], I32) => 5,
            (1, "GetMinMp", [], I32) => 6,
            (1, "GetMaxMp", [], I32) => 7,
            (1, "HasMp", [], Bool) => 8,
            (1, "IsAliveOnBattleField", [], Bool) => 9,
            (1, "IsRetreated", [], Bool) => 10,
            (1, "ChangeMp", [I32], I32) => 11,
            (13, "get_timeScale", [], F32) => 21,
            (13, "set_timeScale", [F32], Void) => 22,
            (14, "SendPreWillRenderCanvases", [], Void) => 23,
            (1, "GetParryingResultAdder", a, I32) if a == [action, I32, action, I32, I32] => 17,
            (1, "GetExpectedParryingResultAdder", a, I32) if a == [action, I32, action, I32] => 18,
            (1, "GetCoinScaleAdder", a, I32) if a == [action, action, coin] => 19,
            (1, "GetExpectedCoinScaleAdder", a, I32)
                if a == [
                    action,
                    coin,
                    ValueType(Class(nz(12))),
                    Type::Object(Class(nz(11))),
                ] =>
            {
                20
            }
            _ => return Err(Error::MethodNotFound),
        })))
    }
    fn method_by_arity(
        &self,
        class: Class,
        name: &str,
        n: usize,
        ret: Option<Type>,
    ) -> Result<Method> {
        Ok(Method(nz(match (class.0.get(), name, n, ret) {
            (4, "GetAliveList", 2, None) => 12,
            (1, "ChangeHp", 10, Some(Type::I32)) => 13,
            (1, "Die", 6, Some(Type::Void)) => 14,
            (1, "InstantDeath", 4, Some(Type::Void)) => 15,
            (1, "InstantDeathIgnoreImmortal", 4, Some(Type::Void)) => 16,
            _ => return Err(Error::MethodNotFound),
        })))
    }
    fn field(&self, class: Class, name: &str) -> Result<Field> {
        match (class.0.get(), name) {
            (4, "_instance") | (9, "_model") => Ok(Field(class.0)),
            _ => Err(Error::FieldNotFound),
        }
    }
    fn read(&self, slot: Slot) -> Result<Value> {
        match (slot.field.0.get(), slot.on) {
            (4, Receiver::Static) => Ok(Value::Object(Some(Object(nz(4))))),
            (9, Receiver::Instance(_)) => Ok(Value::Object(Some(self.ally(0)))),
            _ => Err(Error::FieldNotFound),
        }
    }
    fn is_instance(&self, unit: Object, _: Class) -> Result<bool> {
        Ok(unit.0.get() != 3)
    }
    fn len(&self, _: Collection) -> Result<usize> {
        Ok(self.units)
    }
    fn element(&self, _: Collection, index: usize) -> Result<Value> {
        Ok(Value::Object(match index {
            0 | 1 => Some(self.ally(index)),
            2..=4 => Some(Object(nz(index))), // enemy, wrong type, retreated
            _ => None,
        }))
    }
    fn call(&self, method: Method, on: Receiver, args: &[Value], _: CallMode) -> Result<Value> {
        let id = method.0.get();
        if id == 1 {
            return Ok(Value::Bool(self.scene));
        }
        if id == 21 && on == Receiver::Static && args.is_empty() {
            return Ok(Value::F32(f32::from_bits(
                self.time_scale.load(Ordering::Relaxed),
            )));
        }
        if id == 22 && on == Receiver::Static {
            if let [Value::F32(scale)] = args {
                self.time_scale.store(scale.to_bits(), Ordering::Relaxed);
                return Ok(Value::Void);
            }
        }
        let Receiver::Instance(unit) = on else {
            return Err(Error::InstanceType);
        };
        let index = usize::from(unit == self.ally(1));
        let en = |c, n: i32| Value::ValueType(Class(nz(c)), n.to_le_bytes().to_vec());
        let i = |n| Value::I32(n);
        let result = match id {
            2 => en(2, i32::from(unit.0.get() == 2)),
            3 => i(self.hp[index].load(Ordering::Relaxed)),
            4 => i(100),
            5 => i(self.mp[index].load(Ordering::Relaxed)),
            6 => i(-45),
            7 => i(self.max_mp[index]),
            8 | 9 => Value::Bool(true),
            10 => Value::Bool(unit.0.get() == 4),
            11 => {
                assert_eq!(unit, self.ally(index));
                let [Value::I32(value)] = args else {
                    return Err(Error::InvalidArgument);
                };
                if !self.ignore_writes {
                    #[cfg(all(windows, target_arch = "x86_64", target_env = "msvc"))]
                    if self.hooks {
                        return Ok(i(win64::change_mp(self, index, *value)));
                    }
                    self.mp[index].store(*value, Ordering::Relaxed);
                }
                i(0)
            }
            12 => {
                assert_eq!(args, [Value::Bool(true), en(2, 0)]);
                Value::Object(Some(Object(nz(5))))
            }
            13 => {
                assert_eq!(unit, self.ally(index));
                assert_eq!(
                    args,
                    [
                        i(100),
                        en(6, 10),
                        en(7, 39),
                        Value::Object(None),
                        Value::Object(None),
                        Value::Object(None),
                        en(8, 2268),
                        Value::Bool(false),
                        Value::Bool(false),
                        Value::Bool(false),
                    ]
                );
                if !self.ignore_writes {
                    self.hp[index].store(100, Ordering::Relaxed);
                }
                i(0)
            }
            _ => return Err(Error::MethodNotFound),
        };
        Ok(result)
    }

    #[cfg(all(windows, target_arch = "x86_64", target_env = "msvc"))]
    fn target(&self, method: Method) -> Result<Target> {
        assert!(self.hooks);
        win64::target(method)
    }
}

#[test]
fn actions_verify_absolute_values_and_skip_invalid_members() {
    let rt = Arc::new(Battle::default());
    let mut f = features(rt.clone());
    f.action(&Action::M08 {}).unwrap();
    assert_eq!(receipt(&f, ModId::M08).hits, 2);
    assert!(receipt(&f, ModId::M08).message.unwrap().contains("跳过 4"));
    for hp in &rt.hp {
        assert_eq!(hp.load(Ordering::Relaxed), 100);
    }
    let set = |target, value| Action::M10 { target, value };
    f.action(&set(AllyOrTeam::Ally(1), -45)).unwrap();
    assert_eq!(rt.mp[0].load(Ordering::Relaxed), 10);
    assert_eq!(rt.mp[1].load(Ordering::Relaxed), -45);
    assert_eq!(receipt(&f, ModId::M10).hits, 1);
    assert_eq!(receipt(&f, ModId::M10).value, Some((-45).into()));
    for n in 2..=6 {
        assert!(f.action(&set(AllyOrTeam::Ally(n), 20)).is_err());
        assert_eq!(receipt(&f, ModId::M10).hits, 0);
    }
    f.action(&set(AllyOrTeam::Team, 45)).unwrap();
    assert_eq!(receipt(&f, ModId::M10).hits, 2);
    f.stop().unwrap();
    for mp in &rt.mp {
        assert_eq!(mp.load(Ordering::Relaxed), 45);
    }
}

#[test]
fn invalid_second_ally_rejects_team_sp_before_first_write() {
    let rt = Arc::new(Battle {
        max_mp: [45, 35],
        ..Default::default()
    });
    let mut f = features(rt.clone());
    let action = Action::M10 {
        target: AllyOrTeam::Team,
        value: 40,
    };
    assert_eq!(f.action(&action), Err(Error::InvalidArgument));
    assert_eq!(rt.mp[0].load(Ordering::Relaxed), 10);
    assert_eq!(rt.mp[1].load(Ordering::Relaxed), -30);
    assert_eq!(receipt(&f, ModId::M10).hits, 0);
}

#[test]
fn no_scene_no_target_and_failed_readback() {
    for (rt, error) in [
        (
            Battle {
                scene: false,
                ..Default::default()
            },
            Error::FeatureFailed,
        ),
        (
            Battle {
                units: 0,
                ..Default::default()
            },
            Error::FeatureFailed,
        ),
        (
            Battle {
                units: 129,
                ..Default::default()
            },
            Error::StateLimit,
        ),
        (
            Battle {
                ignore_writes: true,
                ..Default::default()
            },
            Error::StateConflict,
        ),
    ] {
        let mut f = features(Arc::new(rt));
        for action in [
            Action::M08 {},
            Action::M10 {
                target: AllyOrTeam::Team,
                value: 0,
            },
        ] {
            assert_eq!(f.action(&action), Err(error));
            let result = receipt(&f, action.receipt_id());
            assert_eq!(result.hits, 0);
            assert_eq!(result.value, None);
            assert!(result.message.is_some());
            assert_eq!(result.error.as_deref(), Some(error.code()));
        }
    }
}
