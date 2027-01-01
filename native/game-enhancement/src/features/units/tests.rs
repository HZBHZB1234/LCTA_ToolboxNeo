use super::*;
use crate::runtime::Field;
use neo_game_enhancement::AllyTarget;
use std::{
    num::NonZeroUsize,
    sync::{Arc, Mutex},
    time::Duration,
};

const ALLY: AllyTarget = AllyTarget { ally: 0 };
const ALL: Action = Action::A17 {
    target: AllyOrTeam::Team,
};

fn nz(n: usize) -> NonZeroUsize {
    NonZeroUsize::new(n).unwrap()
}
fn obj(n: usize) -> Object {
    Object(nz(n))
}
fn reference(n: usize) -> Value {
    Value::Object(NonZeroUsize::new(n).map(Object))
}
fn string(v: &Value) -> &str {
    let Value::String(Some(s)) = v else {
        panic!("expected string")
    };
    s
}
fn index(v: &Value) -> usize {
    required(v.clone()).unwrap().0.get()
}
fn int(v: &Value) -> i32 {
    integer(v.clone()).unwrap()
}

// The first two allies have distinct caps. IDs are deliberately unrelated to
// side indices. The remaining slots cover a gap, dead, retired, duplicate,
// invalid instance and a unit from the wrong side.
struct State {
    generic: bool,
    scene: bool,
    allies: Vec<usize>,
    hp: [i32; 32],
    mp: [i32; 32],
    shield: i32,
    speed: i32,
    overridden: bool,
    broken: bool,
    forced: bool,
    no_mp: bool,
    sections: bool,
    ignored: Option<usize>,
    writes: Vec<(usize, String)>,
    buffs: Vec<usize>,
    immune: bool,
    args: Vec<Value>,
    inputs: Vec<[i32; 3]>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            generic: true,
            scene: true,
            allies: vec![10, 11, 0, 12, 13, 10, 14, 20],
            hp: [25; 32],
            mp: [-5; 32],
            shield: 40,
            speed: 5123,
            overridden: false,
            broken: true,
            forced: false,
            no_mp: false,
            sections: false,
            ignored: None,
            writes: vec![],
            buffs: vec![101, 102, 103],
            immune: false,
            args: vec![],
            inputs: vec![],
        }
    }
}

#[derive(Default)]
struct Game {
    names: Mutex<Vec<String>>,
    state: Mutex<State>,
}

impl Game {
    fn token(&self, name: &str) -> NonZeroUsize {
        let mut names = self.names.lock().unwrap();
        if let Some(i) = names.iter().position(|s| s == name) {
            return nz(i + 1);
        }
        names.push(name.into());
        nz(names.len())
    }
    fn name(&self, token: NonZeroUsize) -> String {
        self.names.lock().unwrap()[token.get() - 1].clone()
    }
    fn en(&self, name: &str, i: i32) -> Value {
        enum_value(Class(self.token(name)), i)
    }
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }
}

impl Runtime for Game {
    fn wait_ready(&self, _: Duration) -> Result<()> {
        Ok(())
    }
    fn class(&self, ns: &str, name: &str) -> Result<Class> {
        let expected = match name {
            "UnityUtils" => "Utils",
            "BindingFlags" | "FieldInfo" | "RuntimeFieldInfo" | "MethodBase" | "MethodInfo" => {
                "System.Reflection"
            }
            "Type" | "RuntimeType" | "Object" | "Convert" | "Enum" | "Array" => "System",
            _ => "",
        };
        assert_eq!(ns, expected);
        Ok(Class(self.token(name)))
    }
    fn field(&self, class: Class, name: &str) -> Result<Field> {
        if name == "_grantedBuffList" && !self.state().generic {
            return Err(Error::AbiUnsupported);
        }
        match (self.name(class.0).as_str(), name) {
            ("BattleObjectManager", "_instance")
            | ("BattleUnitModel", "_buffDetail")
            | ("BuffDetail", "_grantedBuffList") => Ok(Field(self.token(name))),
            _ => Err(Error::FieldNotFound),
        }
    }
    fn method(&self, class: Class, name: &str, args: &[Type], ret: Type) -> Result<Method> {
        let en = |s| Type::ValueType(Class(self.token(s)));
        let object = |s| Type::Object(Class(self.token(s)));
        let timing = en("BATTLE_EVENT_TIMING");
        match name {
            "AddShield" => assert_eq!(
                args,
                [
                    Type::I32,
                    Type::Bool,
                    en("ABILITY_SOURCE_TYPE"),
                    timing,
                    en("SHIELD_MANAGABLE_TYPE"),
                    object("AbilityBase")
                ]
            ),
            "InstantDeath" => assert_eq!(
                args,
                [
                    en("DAMAGE_SOURCE_TYPE"),
                    timing,
                    object("BattleUnitModel"),
                    object("BattleActionModel")
                ]
            ),
            "SetSpeed" => assert_eq!(args, [Type::I32, Type::Bool, Type::Bool]),
            "ChangeIntegerPartOfSpeed" => assert_eq!(args, [Type::I32, Type::Bool]),
            "RecoverBreakStateOnly" | "ClearBuff" => assert_eq!(args, [timing]),
            "Destroy" => assert_eq!(args, [object("BattleUnitModel"), timing]),
            "ChangeMp" => assert_eq!(args, [Type::I32]),
            "Parse" => assert_eq!(args, [object("Type"), Type::String]),
            "IsDefined" => assert_eq!(args, [object("Type"), object("Object")]),
            "ChangeType" => assert_eq!(args, [object("Object"), object("Type")]),
            "SetValue" => assert_eq!(args, [object("Object"), Type::I32]),
            "CreateInstance" => assert_eq!(args, [object("Type"), Type::I32]),
            "GetMethod" | "GetType" => assert_eq!(args, [Type::String]),
            "GetField" => assert_eq!(args, [Type::String, en("BindingFlags")]),
            "GetValue" | "ToBoolean" | "ToInt32" => assert_eq!(args, [object("Object")]),
            _ => assert!(args.is_empty()),
        }
        if matches!(
            name,
            "AddShield" | "InstantDeath" | "SetSpeed" | "RecoverAllBreakSections"
        ) {
            assert_eq!(self.name(class.0), "BattleUnitModel");
            assert_eq!(ret, Type::Void);
        }
        Ok(Method(self.token(name)))
    }
    fn method_by_arity(
        &self,
        class: Class,
        name: &str,
        arity: usize,
        ret: Option<Type>,
    ) -> Result<Method> {
        if matches!(
            name,
            "GetAliveList" | "GetBreakSections" | "GetOriginBreakSections"
        ) && !self.state().generic
        {
            return Err(Error::AbiUnsupported);
        }
        match (self.name(class.0).as_str(), name, arity, ret) {
            ("BattleObjectManager", "GetAliveList", 2, None)
            | ("BattleUnitModel", "ChangeHp", 10, Some(Type::I32))
            | ("BattleUnitModel", "GetOriginBreakSections" | "GetBreakSections", 0, None)
            | ("MethodBase", "Invoke", 2, Some(Type::Object(_))) => Ok(Method(self.token(name))),
            _ => Err(Error::MethodNotFound),
        }
    }
    fn read(&self, slot: Slot) -> Result<Value> {
        Ok(match (self.name(slot.field.0).as_str(), slot.on) {
            ("_instance", Receiver::Static) => reference(1),
            ("_buffDetail", Receiver::Instance(unit)) => reference(200 + unit.0.get()),
            ("_grantedBuffList", Receiver::Instance(detail)) => reference(300 + detail.0.get()),
            _ => return Err(Error::FieldNotFound),
        })
    }
    fn is_instance(&self, o: Object, class: Class) -> Result<bool> {
        Ok(matches!((self.name(class.0).as_str(), o.0.get()),
            ("BattleObjectManager", 1) | ("BattleUnitModel", 10..=13 | 20..=21)
            | ("BreakSection", 50) | ("BuffDetail", 210..=221) | ("BuffModel", 101..=103)))
    }
    fn len(&self, collection: Collection) -> Result<usize> {
        let Collection::List(list) = collection else {
            return Err(Error::FieldType);
        };
        Ok(match list.0.get() {
            2 => self.state().allies.len(),
            3 => 2,
            4 | 5 => 1,
            510..=521 => self.state().buffs.len(),
            _ => return Err(Error::InstanceType),
        })
    }
    fn element(&self, collection: Collection, i: usize) -> Result<Value> {
        let state = self.state();
        Ok(match collection {
            Collection::List(list) => reference(match list.0.get() {
                2 => state.allies[i],
                3 => [20, 21][i],
                5 => 50,
                510..=521 => state.buffs[i],
                _ => return Err(Error::InstanceType),
            }),
            Collection::Array(a) if a == obj(70) => state.args[i].clone(),
            _ => return Err(Error::InstanceType),
        })
    }
    fn new_string(&self, s: &str) -> Result<Object> {
        Ok(obj(match s {
            "Agility" => 61,
            "Combustion" => 62,
            "True" => 64,
            _ => s.parse::<usize>().map_or(63, |n| n + 1000),
        }))
    }

    fn call(&self, method: Method, on: Receiver, args: &[Value], mode: CallMode) -> Result<Value> {
        assert_eq!(mode, CallMode::Invoke);
        let name = self.name(method.0);
        let id = match on {
            Receiver::Static => 0,
            Receiver::Instance(o) => o.0.get(),
        };
        let mut s = self.state();
        let ignore = s.ignored == Some(id);
        let timing = self.en("BATTLE_EVENT_TIMING", 39);
        if matches!(
            name.as_str(),
            "ChangeHp"
                | "ChangeMp"
                | "AddShield"
                | "SetSpeed"
                | "ChangeIntegerPartOfSpeed"
                | "RecoverBreakStateOnly"
                | "RecoverAllBreakSections"
                | "InstantDeath"
                | "Destroy"
                | "ClearBuff"
                | "Invoke"
        ) {
            s.writes.push((id, name.clone()));
        }
        Ok(match name.as_str() {
            "IsBattleScene" => Value::Bool(s.scene),
            "GetAliveList" => {
                assert_eq!(id, 1);
                assert_eq!(args[0], Value::Bool(true));
                if args[1] == self.en("UNIT_FACTION", 0) {
                    reference(2)
                } else {
                    assert_eq!(args[1], self.en("UNIT_FACTION", 1));
                    reference(3)
                }
            }
            "get_Faction" => self.en("UNIT_FACTION", i32::from(id >= 20)),
            "IsDead" => Value::Bool(id == 12 || s.hp[id] == 0),
            "IsAliveOnBattleField" => Value::Bool(true),
            "IsRetreated" => Value::Bool(id == 13),
            "get_Hp" => Value::I32(s.hp[id]),
            "get_MaxHp" => Value::I32(100 + id as i32),
            "HasMp" => Value::Bool(!s.no_mp),
            "get_Mp" => Value::I32(s.mp[id]),
            "GetMaxMp" => Value::I32(50 - id as i32),
            "ChangeHp" => {
                assert_eq!(
                    args,
                    [
                        Value::I32(100 + id as i32),
                        self.en("DAMAGE_SOURCE_TYPE", 10),
                        timing,
                        reference(0),
                        reference(0),
                        reference(0),
                        self.en("BUFF_UNIQUE_KEYWORD", 2268),
                        Value::Bool(false),
                        Value::Bool(false),
                        Value::Bool(false)
                    ]
                );
                if !ignore {
                    s.hp[id] = int(&args[0]);
                }
                Value::I32(0)
            }
            "ChangeMp" => {
                if !ignore {
                    s.mp[id] = int(&args[0]);
                }
                Value::I32(0)
            }
            "GetShield" => Value::I32(s.shield),
            "AddShield" => {
                assert_eq!(
                    args[1..],
                    [
                        Value::Bool(true),
                        self.en("ABILITY_SOURCE_TYPE", 0),
                        timing,
                        self.en("SHIELD_MANAGABLE_TYPE", 0),
                        reference(0)
                    ]
                );
                if !ignore {
                    s.shield += int(&args[0]);
                }
                Value::Void
            }
            "GetOriginSpeedForCompare" => Value::I32(s.speed),
            "GetIntegerOfOverwritedSpeed" => {
                Value::I32(if s.overridden { s.speed / 1000 } else { -1 })
            }
            "IsSpeedFixed" => Value::Bool(true),
            "SetSpeed" | "ChangeIntegerPartOfSpeed" => {
                assert_eq!(args[1], Value::Bool(false));
                if s.overridden {
                    assert_eq!(args.len(), 2);
                } else {
                    assert_eq!(args[2], Value::Bool(true));
                }
                if !ignore {
                    s.speed = int(&args[0]);
                }
                Value::Void
            }
            "IsBreak" | "IsNextTurnBreak" => Value::Bool(s.broken),
            "IsForcelyBreak" => Value::Bool(s.forced),
            "GetOriginBreakSections" => reference(4),
            "GetBreakSections" => reference(5),
            "get_IsActive" => Value::Bool(s.sections),
            "RecoverBreakStateOnly" => {
                assert_eq!(args, [timing]);
                if !ignore {
                    s.broken = false;
                    s.forced = false;
                }
                Value::Void
            }
            "RecoverAllBreakSections" => {
                if !ignore {
                    s.sections = true;
                }
                Value::Void
            }
            "InstantDeath" => {
                assert_eq!(
                    args,
                    [
                        self.en("DAMAGE_SOURCE_TYPE", 9),
                        timing,
                        reference(0),
                        reference(0)
                    ]
                );
                if !ignore {
                    s.hp[id] = 0;
                }
                Value::Void
            }
            "GetMainKeyword" => self.en("BUFF_UNIQUE_KEYWORD", if id == 101 { 1 } else { 38 }),
            "IsDestroyed" => Value::Bool(!s.buffs.contains(&id)),
            "ClearBuff" => {
                assert_eq!(args, [timing]);
                if !ignore {
                    s.buffs.clear();
                }
                Value::Void
            }
            "Destroy" => {
                assert_eq!(args, [reference(20), timing]);
                if !ignore {
                    s.buffs.retain(|b| *b != id);
                }
                Value::Void
            }
            "CheckBuffsDestroyed" => Value::Void,
            _ => managed_call(&mut s, &name, id, args)?,
        })
    }
}

// Simulate reflection independently of game objects. 1000 + n is a boxed int.
fn managed_call(s: &mut State, name: &str, id: usize, args: &[Value]) -> Result<Value> {
    Ok(match name {
        "GetType" => reference(match string(&args[0]) {
            "BUFF_UNIQUE_KEYWORD, Assembly-CSharp" => 80,
            "ABILITY_SOURCE_TYPE, Assembly-CSharp" => 81,
            "BATTLE_EVENT_TIMING, Assembly-CSharp" => 82,
            "BattleUnitModel, Assembly-CSharp" => 83,
            "System.Int32" => 84,
            "System.Object" => 85,
            "BattleObjectManager, Assembly-CSharp" => 86,
            "UNIT_FACTION, Assembly-CSharp" => 87,
            "System.Boolean" => 88,
            "BuffDetail, Assembly-CSharp" => 89,
            _ => return Err(Error::ClassNotFound),
        }),
        "IsDefined" => {
            assert_eq!(index(&args[0]), 80);
            Value::Bool(matches!(index(&args[1]), 61 | 62))
        }
        "Parse" => reference(match (index(&args[0]), string(&args[1])) {
            (80, "Agility") => 1001,
            (80, "Combustion") => 1038,
            (81, "NONE") => 1000,
            (82, "NONE") => 1039,
            (87, "PLAYER") => 65,
            (87, "ENEMY") => 66,
            _ => return Err(Error::InvalidArgument),
        }),
        "GetField" => {
            assert_eq!(id, 89);
            assert_eq!(string(&args[0]), "_grantedBuffList");
            reference(77)
        }
        "GetValue" => {
            assert_eq!(id, 77);
            reference(index(&args[0]) + 300)
        }
        "GetMethod" => reference(match (id, string(&args[0])) {
            (83, "TryAddBuff_NonGiver") => 71,
            (86, "GetAliveList") => 74,
            (83, "GetOriginBreakSections") => 75,
            (83, "GetBreakSections") => 76,
            _ => return Err(Error::MethodNotFound),
        }),
        "CreateInstance" => {
            assert_eq!(args[0], reference(85));
            s.args = vec![reference(0); int(&args[1]) as usize];
            reference(70)
        }
        "ChangeType" if args[1] == reference(88) => {
            assert_eq!(args[0], reference(64));
            reference(67)
        }
        "ChangeType" => {
            assert_eq!(args[1], reference(84));
            args[0].clone()
        }
        "SetValue" => {
            assert_eq!(id, 70);
            s.args[int(&args[1]) as usize] = args[0].clone();
            Value::Void
        }
        "Invoke" if id == 74 => {
            assert_eq!(args, [reference(1), reference(70)]);
            assert_eq!(s.args.len(), 2);
            assert_eq!(s.args[0], reference(67));
            reference(match index(&s.args[1]) {
                65 => 2,
                66 => 3,
                _ => return Err(Error::FieldType),
            })
        }
        "Invoke" if id == 75 || id == 76 => {
            assert_eq!(args, [reference(10), reference(0)]);
            reference(id - 71)
        }
        "Invoke" => {
            assert_eq!(id, 71);
            assert_eq!(args, [reference(10), reference(70)]);
            assert_eq!(s.args[0], reference(1001));
            assert_eq!(
                s.args[4..7],
                [reference(1000), reference(1039), reference(0)]
            );
            let amounts = [1, 2, 3].map(|i| index(&s.args[i]) as i32 - 1000);
            s.inputs.push(amounts);
            if s.immune {
                reference(72)
            } else {
                s.args[7] = reference(1001);
                s.args[8] = reference(1000 + amounts[0].min(99) as usize);
                s.args[9] = reference(1000 + amounts[1] as usize);
                reference(73)
            }
        }
        "ToInt32" => Value::I32(index(&args[0]) as i32 - 1000),
        "ToBoolean" => Value::Bool(index(&args[0]) == 73),
        _ => return Err(Error::MethodNotFound),
    })
}

fn fixture() -> (Arc<Game>, Features) {
    let rt = Arc::new(Game::default());
    let mut f = Features::initialize(rt.clone(), Duration::from_secs(1)).unwrap();
    super::super::register(&mut f).unwrap();
    f.configure(&Options::default()).unwrap();
    (rt, f)
}

fn run(f: &mut Features, action: Action, expected: Result<()>) -> Receipt {
    assert_eq!(f.action(&action), expected, "{action:?}");
    let receipt = f.feedback().receipts[&FeatureId::Mod(action.receipt_id())].clone();
    assert_eq!(receipt.error.as_deref(), expected.err().map(Error::code));
    assert!(receipt.message.as_ref().is_some_and(|s| !s.is_empty()));
    receipt
}

fn add(name: &str, [stacks, turns, rounds]: [i32; 3]) -> Action {
    Action::A24 {
        target: ALLY,
        name: name.into(),
        stacks,
        turns,
        rounds,
    }
}

fn remove(name: &str) -> Action {
    Action::A25 {
        target: UnitTarget::Enemy(0),
        name: name.into(),
    }
}

fn commands(i: u32) -> [Action; 7] {
    let target = AllyTarget { ally: i };
    [
        Action::A17 {
            target: AllyOrTeam::Ally(i),
        },
        Action::A18 { target, value: 1 },
        Action::A19 { target, value: 1 },
        Action::A20 { target },
        Action::A21 {
            target: UnitTarget::Ally(i),
        },
        Action::A24 {
            target,
            name: "Agility".into(),
            stacks: 3,
            turns: 2,
            rounds: 1,
        },
        Action::A25 {
            target: UnitTarget::Ally(i),
            name: "".into(),
        },
    ]
}

#[test]
fn unique_lazy_registration_and_dispatch() {
    let (rt, mut f) = fixture();
    let opts = Options::default();
    f.configure(&opts).unwrap();
    assert!(f.validate(&opts, &opts, &commands(0)).is_empty());
    for (command, id) in commands(0).into_iter().zip(IDS) {
        assert_eq!(command.receipt_id(), id);
        assert_eq!(f.register(Command(id)), Err(Error::DuplicateFeature));
        assert_eq!(
            f.run(FeatureId::Mod(id), |feature, ctx| feature
                .action(ctx, &Action::A07 {})),
            Err(Error::Unsupported)
        );
    }
    f.stop().unwrap();
    f.stop().unwrap();
    assert!(rt.names.lock().unwrap().is_empty());
}

#[test]
fn invalid_indices_slots_and_scenes_never_mutate_or_shift() {
    let (rt, mut f) = fixture();
    for i in [8, u32::MAX] {
        for action in commands(i) {
            let r = run(&mut f, action, Err(Error::InvalidArgument));
            assert_eq!(r.hits, 0);
            assert!(r.message.unwrap().contains("越界"));
        }
    }
    for i in [2, 3, 4, 6, 7] {
        for action in commands(i) {
            assert_eq!(run(&mut f, action, Err(Error::FeatureFailed)).hits, 0);
        }
    }
    for action in [
        Action::A21 {
            target: UnitTarget::Enemy(2),
        },
        Action::A25 {
            target: UnitTarget::Enemy(2),
            name: "".into(),
        },
    ] {
        run(&mut f, action, Err(Error::InvalidArgument));
    }
    rt.state().allies.resize(129, 10);
    run(&mut f, ALL, Err(Error::StateLimit));
    rt.state().scene = false;
    for action in commands(0) {
        let r = run(&mut f, action, Err(Error::FeatureFailed));
        assert!(r.message.unwrap().contains("战斗场景"));
    }
    assert!(rt.state().writes.is_empty());
}

#[test]
fn target_counts_follow_battle_roster() {
    let (rt, mut f) = fixture();
    let (allies, enemies) = super::target_counts(rt.as_ref()).unwrap();
    assert_eq!(allies, 8);
    assert!(enemies > 0);

    f.track_targets();
    let targets = f.feedback().targets;
    assert_eq!((targets.allies, targets.enemies), (allies, enemies));

    rt.state().scene = false;
    let (allies, enemies) = super::target_counts(rt.as_ref()).unwrap();
    assert_eq!((allies, enemies), (0, 0));
    let targets = f.feedback().targets;
    assert_eq!((targets.allies, targets.enemies), (0, 0));
}

#[test]
fn invalid_values_rejected_before_binding() {
    let (rt, mut f) = fixture();
    for value in [0, 10000] {
        run(
            &mut f,
            Action::A18 {
                target: ALLY,
                value,
            },
            Err(Error::InvalidArgument),
        );
    }
    for value in [-11, 11] {
        run(
            &mut f,
            Action::A19 {
                target: ALLY,
                value,
            },
            Err(Error::InvalidArgument),
        );
    }
    for values in [
        [-1, 0, 0],
        [1000, 0, 0],
        [0, -1, 0],
        [0, 1000, 0],
        [0, 0, -1],
        [0, 0, 100],
    ] {
        run(&mut f, add("Agility", values), Err(Error::InvalidArgument));
    }
    for name in [
        "",
        " ",
        "None",
        "0",
        " Agility",
        "A\0B",
        "A,B",
        "迅捷",
        &"A".repeat(129),
    ] {
        run(&mut f, add(name, [1, 1, 1]), Err(Error::InvalidArgument));
        if !name.is_empty() {
            run(&mut f, remove(name), Err(Error::InvalidArgument));
        }
    }
    assert!(rt.names.lock().unwrap().is_empty());
}

#[test]
fn personal_caps_and_partial_team_receipt() {
    let (rt, mut f) = fixture();
    let one = Action::A17 {
        target: AllyOrTeam::Ally(1),
    };
    let r = run(&mut f, one, Ok(()));
    assert_eq!((r.hits, r.value), (1, Some(1.into())));
    assert_eq!(rt.state().hp[10..12], [25, 111]);
    assert_eq!(rt.state().mp[10..12], [-5, 39]);
    rt.state().ignored = Some(10);
    let r = run(&mut f, ALL, Err(Error::StateConflict));
    assert_eq!(r.hits, 1);
    assert!(r.message.unwrap().contains("索引 0"));
    rt.state().ignored = None;
    let r = run(&mut f, ALL, Ok(()));
    assert_eq!((r.hits, r.value), (2, Some(2.into())));
    assert!(r.message.unwrap().contains("跳过 6"));
    assert_eq!(rt.state().hp[10..12], [110, 111]);
    assert_eq!(rt.state().mp[10..12], [40, 39]);
    rt.state().writes.clear();
    run(&mut f, ALL, Ok(()));
    assert!(rt.state().writes.is_empty());
    rt.state().allies = vec![12, 13];
    run(&mut f, ALL, Err(Error::FeatureFailed));
}

#[test]
fn shield_adds_to_existing_total_speed_keeps_order_fraction_and_stagger_is_local() {
    let (rt, mut f) = fixture();
    let shield = |value| Action::A18 {
        target: ALLY,
        value,
    };
    let speed = |value| Action::A19 {
        target: ALLY,
        value,
    };
    assert_eq!(run(&mut f, shield(9999), Ok(())).value, Some(10039.into()));
    rt.state().shield = i32::MAX;
    run(&mut f, shield(1), Err(Error::StateConflict));
    assert_eq!(run(&mut f, speed(10), Ok(())).value, Some(15.into()));
    assert_eq!(rt.state().speed, 15123);
    rt.state().overridden = true;
    run(&mut f, speed(-10), Ok(()));
    run(&mut f, speed(-10), Ok(()));
    assert_eq!(rt.state().speed, 1123);
    run(&mut f, speed(0), Ok(()));
    rt.state().speed = i32::MAX;
    run(&mut f, speed(1), Err(Error::StateConflict));
    let r = run(&mut f, Action::A20 { target: ALLY }, Ok(()));
    assert_eq!(r.hits, 1);
    assert!(!rt.state().broken);
    assert!(rt.state().sections);
    assert_eq!(rt.state().buffs, [101, 102, 103]);
    assert_eq!(rt.state().writes.len(), 6);
}

#[test]
fn no_success_on_ignored_combat_calls() {
    let (rt, mut f) = fixture();
    rt.state().ignored = Some(10);
    for action in commands(0).into_iter().take(5) {
        let r = run(&mut f, action, Err(Error::StateConflict));
        assert_eq!((r.hits, r.value), (0, None));
    }
}

#[test]
fn death_respects_side_and_never_replays_on_dead_targets() {
    let (rt, mut f) = fixture();
    for target in [UnitTarget::Enemy(1), UnitTarget::Ally(1)] {
        let kill = Action::A21 { target };
        let r = run(&mut f, kill.clone(), Ok(()));
        assert_eq!(r.hits, 1);
        let r = run(&mut f, kill, Err(Error::FeatureFailed));
        assert_eq!(r.hits, 0);
        assert!(r.message.unwrap().contains("已死亡"));
    }
    assert_eq!(
        rt.state().writes,
        [(21, "InstantDeath".into()), (11, "InstantDeath".into())]
    );
    assert_eq!(rt.state().hp[20], 25);
}

#[test]
fn keyword_rejection_immunity_and_actual_amounts() {
    let (rt, mut f) = fixture();
    for action in [add("Unknown", [1, 1, 1]), remove("agility")] {
        let r = run(&mut f, action, Err(Error::InvalidArgument));
        assert!(r.message.unwrap().contains("未知"));
    }
    assert!(rt.state().writes.is_empty());
    rt.state().immune = true;
    let r = run(&mut f, add("Agility", [0, 0, 0]), Err(Error::FeatureFailed));
    assert_eq!((r.hits, r.value), (0, Some(false.into())));
    assert!(r.message.unwrap().contains("免疫"));
    rt.state().immune = false;
    let r = run(&mut f, add("Agility", [999, 999, 99]), Ok(()));
    assert_eq!(r.hits, 1);
    assert_eq!(
        r.value.unwrap(),
        serde_json::json!({"keyword":1, "stacks":99, "turns":999, "rounds":99})
    );
    assert_eq!(rt.state().inputs, [[0, 0, 0], [999, 999, 99]]);
}

#[test]
fn exact_keyword_and_clear_count_removed_models_including_partial_failure() {
    let (rt, mut f) = fixture();
    rt.state().ignored = Some(103);
    let r = run(&mut f, remove("Combustion"), Err(Error::StateConflict));
    assert_eq!((r.hits, r.value), (1, Some(1.into())));
    assert_eq!(rt.state().buffs, [101, 103]);
    rt.state().ignored = None;
    let r = run(&mut f, remove("Combustion"), Ok(()));
    assert_eq!(r.hits, 1);
    assert_eq!(rt.state().buffs, [101]);
    let r = run(&mut f, remove("Combustion"), Ok(()));
    assert_eq!((r.hits, r.value), (0, Some(0.into())));
    rt.state().buffs.push(102);
    let r = run(&mut f, remove(""), Ok(()));
    assert_eq!((r.hits, r.value), (2, Some(2.into())));
    assert!(r.message.unwrap().contains("清空全部"));
    assert_eq!(rt.state().writes.last(), Some(&(20, "ClearBuff".into())));
    assert_eq!(run(&mut f, remove(""), Ok(())).hits, 0);
    f.stop().unwrap();
    assert!(rt.state().buffs.is_empty());
}

#[test]
fn generic_abi_fallback_keeps_exact_side_indices_and_collections() {
    let (rt, mut f) = fixture();
    rt.state().generic = false;
    run(
        &mut f,
        Action::A17 {
            target: AllyOrTeam::Ally(1),
        },
        Ok(()),
    );
    assert_eq!(rt.state().hp[10..12], [25, 111]);
    run(&mut f, Action::A20 { target: ALLY }, Ok(()));
    run(&mut f, remove("Agility"), Ok(()));
    assert_eq!(rt.state().buffs, [102, 103]);
    run(
        &mut f,
        Action::A21 {
            target: UnitTarget::Enemy(1),
        },
        Ok(()),
    );
    assert_eq!(rt.state().hp[20..22], [25, 0]);
}

#[test]
fn hp_only_units_and_failed_sp_readback() {
    let (rt, mut f) = fixture();
    let action = Action::A17 {
        target: AllyOrTeam::Ally(0),
    };
    rt.state().no_mp = true;
    let r = run(&mut f, action.clone(), Ok(()));
    assert!(r.message.unwrap().contains("无理智"));
    assert_eq!(rt.state().writes, [(10, "ChangeHp".into())]);
    rt.state().no_mp = false;
    rt.state().ignored = Some(10);
    let r = run(&mut f, action, Err(Error::StateConflict));
    assert_eq!(r.hits, 0);
    assert_eq!(rt.state().mp[10], -5);
}

#[test]
fn forced_break_is_reset_even_if_current_and_pending_flags_are_clear() {
    let (rt, mut f) = fixture();
    rt.state().broken = false;
    rt.state().forced = true;
    run(&mut f, Action::A20 { target: ALLY }, Ok(()));
    assert!(!rt.state().forced);
    assert_eq!(
        rt.state().writes,
        [
            (10, "RecoverBreakStateOnly".into()),
            (10, "RecoverAllBreakSections".into())
        ]
    );
}

#[test]
fn missing_runtime_reports_the_routed_id_and_never_replays_on_configure() {
    let mut f =
        Features::initialize(Arc::new(super::super::tests::Ready), Duration::from_secs(1)).unwrap();
    register(&mut f).unwrap();
    f.configure(&Options::default()).unwrap();
    for action in commands(0) {
        let r = run(&mut f, action, Err(Error::RuntimeUnavailable));
        assert_eq!(r.hits, 0);
    }
    f.stop().unwrap();
    f.configure(&Options::default()).unwrap();
    assert!(f.feedback().receipts.values().all(|r| r.error.is_none()));
}
