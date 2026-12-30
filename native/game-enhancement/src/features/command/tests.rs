//! In-process fake managed state. No game or attached process is needed.
use super::*;
use neo_game_enhancement::NumberOption;

#[cfg(all(windows, target_arch = "x86_64", target_env = "msvc"))]
mod win64;

fn nz(n: usize) -> NonZeroUsize {
    NonZeroUsize::new(n).unwrap()
}

fn obj(n: usize) -> Object {
    Object(nz(n))
}

fn object(n: usize) -> Value {
    Value::Object(NonZeroUsize::new(n).map(Object))
}

fn setup(game: Arc<Game>) -> Features {
    let mut f = Features::initialize(game, Duration::from_secs(1)).unwrap();
    super::super::register(&mut f).unwrap();
    f.configure(&Options::default()).unwrap();
    f
}

fn receipt(f: &Features, id: ModId) -> Receipt {
    f.feedback().receipts[&FeatureId::Mod(id)].clone()
}

#[derive(Default)]
struct Game(Mutex<Data>);

#[derive(Default)]
struct Data {
    missing: Option<Error>,
    fallback: bool,
    phase: i32,
    round: i32,
    blocked: bool,
    drawing: bool,
    completing: bool,
    selected: bool,
    no_enemies: bool,
    no_slots: bool,
    ignore_target: bool,
    fail_second: bool,
    ignore_submit: bool,
    target: [usize; 2],
    log: Vec<&'static str>,
}

impl Runtime for Game {
    fn wait_ready(&self, _: Duration) -> Result<()> {
        Ok(())
    }

    fn class(&self, ns: &str, name: &str) -> Result<Class> {
        Ok(Class(nz(match (ns, name) {
            ("", "StageController") => 1,
            ("", "STAGE_PHASE") => 2,
            ("BattleUI.Operation", "NewOperationController") => 3,
            ("BattleUI", "BattleUIRoot") => 4,
            ("BattleUI.UIRoot", "BattleBasicUIController") => 5,
            ("", "SinManager") => 6,
            ("BattleUI.Operation", "NewOperationAutoSelectManager") => 7,
            ("", "UserUISkinData")
                if self.0.lock().unwrap().missing != Some(Error::ClassNotFound) =>
            {
                8
            }
            ("", "BattleObjectManager") => 9,
            ("", "UnitModel") => 10,
            ("", "BattleUnitModel") => 11,
            ("", "UNIT_FACTION") => 12,
            ("", "SinActionModel") => 13,
            ("", "SinActionModel_Player") => 14,
            ("", "BattleActionModel") => 15,
            _ => return Err(Error::ClassNotFound),
        })))
    }

    fn field(&self, c: Class, name: &str) -> Result<Field> {
        Ok(Field(nz(match (c.0.get(), name) {
            (id @ (1 | 4 | 6 | 9), "_instance") => id,
            (1, "_stageModel") => 20,
            (3, "_isRunningCompleteEffect") => 21,
            _ => return Err(Error::FieldNotFound),
        })))
    }

    fn method(&self, c: Class, name: &str, params: &[Type], ret: Type) -> Result<Method> {
        use Type::{Bool, Void, I32};
        let class = |id| Class(nz(id));
        let object = |id| Type::Object(class(id));
        let (id, expected) = match (c.0.get(), name, params) {
            (1, "get_Phase", []) => (1, Type::ValueType(class(2))),
            (1, "IsAllowedPlayerAction", [Bool]) => (2, Bool),
            (1, "GetCurrentWaveIndex", []) => (3, I32),
            (1, "GetCurrentRound", []) => (4, I32),
            (1, "CompleteCommand", []) => (5, Void),
            (3, "get_IsDrawing", []) => (6, Bool),
            (3, "IsSelectedEmpty", []) => (7, Bool),
            (4, "get_BattleBasicUIController", []) => (8, object(5)),
            (5, "get_NewOperationController", []) => (9, object(3)),
            (6, "AutoSelectByWinRate", []) if !self.0.lock().unwrap().fallback => (10, Void),
            (3, "get_AutoSelectManager", []) => (11, object(7)),
            (7, "SetWinRateToggle", [Bool]) => (12, Void),
            (6, "OnRoundStart_Before", []) => (13, Void),
            (3, "LateUpdate", []) => (14, Void),
            (8, "HasUISkin", [I32]) if self.0.lock().unwrap().missing.is_none() => (15, Bool),
            (10, "get_Faction", []) => (16, Type::ValueType(class(12))),
            (11, "IsAliveOnBattleField", []) => (17, Bool),
            (11, "IsDead", []) => (18, Bool),
            (11, "IsRetreated", []) => (19, Bool),
            (11, "get_Hp", []) => (20, I32),
            (13, "get_UnitModel", []) => (21, object(11)),
            (11, "GetFirstTargetSinAction", []) => (22, object(13)),
            (13, "get_CurrentBattleAction", []) => (23, object(15)),
            (15, "get_Model", []) => (24, object(11)),
            (15, "GetMainTargetSinAction", []) => (25, object(13)),
            (15, "RemoveTargetData", [Bool]) => (29, Void),
            (15, "ChangeMainTargetSinAction", args) if args == [object(13), object(15), Bool] => {
                (26, Void)
            }
            _ => return Err(Error::MethodNotFound),
        };
        assert_eq!(ret, expected);
        Ok(Method(nz(id)))
    }

    fn method_by_arity(&self, c: Class, name: &str, n: usize, _: Option<Type>) -> Result<Method> {
        Ok(Method(nz(match (c.0.get(), name, n) {
            (9, "GetAliveList", 2) => 27,
            (11, "GetSinActionList", 0) => 28,
            _ => return Err(Error::MethodNotFound),
        })))
    }

    fn read(&self, slot: Slot) -> Result<Value> {
        match (slot.field.0.get(), slot.on) {
            (id @ (1 | 4 | 6 | 9), Receiver::Static) => Ok(object(id)),
            (20, Receiver::Instance(o)) if o == obj(1) => Ok(object(50)),
            (21, Receiver::Instance(o)) if o == obj(3) => {
                Ok(Value::Bool(self.0.lock().unwrap().completing))
            }
            _ => Err(Error::FieldNotFound),
        }
    }

    fn is_instance(&self, o: Object, c: Class) -> Result<bool> {
        let id = o.0.get();
        Ok(match c.0.get() {
            11 => (20..=23).contains(&id),
            13 => (30..=34).contains(&id),
            14 => matches!(id, 31 | 32 | 34),
            15 => matches!(id, 41 | 42),
            class => class == id,
        })
    }

    fn len(&self, collection: Collection) -> Result<usize> {
        let Collection::List(list) = collection else {
            return Err(Error::FieldType);
        };
        let data = self.0.lock().unwrap();
        Ok(match list.0.get() {
            60 if data.no_enemies => 0,
            60 => 4,
            61 => 2,
            62 if data.no_slots => 0,
            62 => 5,
            _ => return Err(Error::InstanceType),
        })
    }

    fn element(&self, collection: Collection, i: usize) -> Result<Value> {
        let Collection::List(list) = collection else {
            return Err(Error::FieldType);
        };
        Ok(object(match list.0.get() {
            60 => [0, 20, 21, 22][i],      // null, dead, first live, later live
            61 => [21, 23][i],             // hostile interloper
            62 => [30, 31, 31, 32, 34][i], // enemy, player, duplicate, player, wrong owner
            _ => return Err(Error::InstanceType),
        }))
    }

    fn call(&self, m: Method, on: Receiver, args: &[Value], mode: CallMode) -> Result<Value> {
        assert_eq!(mode, CallMode::Invoke);
        let Receiver::Instance(this) = on else {
            return Err(Error::InstanceType);
        };
        let mut d = self.0.lock().unwrap();
        let id = this.0.get();
        Ok(match (m.0.get(), id) {
            (1, 1) => Value::ValueType(Class(nz(2)), d.phase.to_le_bytes().to_vec()),
            (2, 1) => {
                assert_eq!(args, [Value::Bool(false)]);
                Value::Bool(!d.blocked)
            }
            (3, 1) => Value::I32(0),
            (4, 1) => Value::I32(d.round),
            (5, 1) => {
                d.log.push("submit");
                if !d.ignore_submit {
                    d.phase = 12;
                }
                Value::Void
            }
            (6, 3) => Value::Bool(d.drawing),
            (7, 3) => Value::Bool(!d.selected),
            (8, 4) => object(5),
            (9, 5) => object(3),
            (10, 6) | (12, 7) => {
                if id == 7 {
                    assert_eq!(args, [Value::Bool(true)]);
                }
                d.log.push("win");
                d.selected = true;
                Value::Void
            }
            (11, 3) => object(7),
            (16, 20..=23) => Value::I32(i32::from(id != 23)),
            (17, _) => Value::Bool(true),
            (18, _) => Value::Bool(id == 20),
            (19, _) => Value::Bool(false),
            (20, _) => Value::I32(5),
            (21, 30 | 34) => object(21),
            (21, 31 | 32) => object(23),
            (22, 21) => object(30),
            (23, 31 | 32) => object(id + 10),
            (24, 41 | 42) => object(23),
            (25, 41 | 42) => object(d.target[id - 41]),
            (26, 41 | 42) => {
                let [Value::Object(Some(target)), Value::Object(None), Value::Bool(true)] = args
                else {
                    panic!()
                };
                if d.fail_second && id == 42 {
                    return Err(Error::InvokeFailed);
                }
                d.log.push(if *target == obj(30) {
                    "target"
                } else {
                    "restore"
                });
                if !d.ignore_target {
                    d.target[id - 41] = target.0.get();
                }
                Value::Void
            }
            (29, 41 | 42) => {
                assert_eq!(args, [Value::Bool(false)]);
                d.target[id - 41] = 0;
                d.log.push("clear");
                Value::Void
            }
            (27, 9) => {
                let [Value::Bool(true), Value::ValueType(c, bytes)] = args else {
                    panic!()
                };
                assert_eq!(c.0.get(), 12);
                object(if bytes == &1i32.to_le_bytes() { 60 } else { 61 })
            }
            (28, 23) => object(62),
            _ => return Err(Error::InvokeFailed),
        })
    }

    #[cfg(all(windows, target_arch = "x86_64", target_env = "msvc"))]
    fn target(&self, m: Method) -> Result<hooks::Target> {
        win64::target(m)
    }
}

#[test]
fn production_registration_and_skin_resolution_failures() {
    let game = Arc::<Game>::default();
    let mut f = setup(game.clone());
    assert_eq!(register(&mut f), Err(Error::DuplicateFeature));
    let mut options = Options::default();
    options.mods.auto_battle = true;
    options.mods.unlock_skins = true;
    options.mods.auto_target = true;
    options.mods.auto_submit.enabled = true;
    assert!(f
        .validate(&Options::default(), &options, &[Action::A31 {}])
        .is_empty());
    options = Options::default();
    options.mods.unlock_skins = true;
    for error in [Error::ClassNotFound, Error::MethodNotFound] {
        game.0.lock().unwrap().missing = Some(error);
        assert_eq!(f.configure(&options), Err(error));
        let skin = receipt(&f, ModId::M25);
        assert_eq!(skin.error.as_deref(), Some(error.code()));
        assert_eq!(skin.value, Some(false.into()));
        assert_eq!(skin.hits, 0);
        f.rollback(&Options::default()).unwrap();
        assert_eq!(receipt(&f, ModId::M25).error.as_deref(), Some(error.code()));
        assert!(receipt(&f, ModId::M25).message.unwrap().contains("不可用"));
    }
    for value in [-1, 5001] {
        options.mods.unlock_skins = false;
        options.mods.auto_submit = NumberOption {
            enabled: true,
            value,
        };
        assert_eq!(f.configure(&options), Err(Error::InvalidArgument));
        assert_eq!(
            receipt(&f, ModId::A29).error.as_deref(),
            Some("invalid_argument")
        );
    }
}

#[test]
fn manual_only_checks_phase_permission_busy_selection_and_once() {
    let game = Arc::<Game>::default();
    let mut f = setup(game.clone());
    let submit = Action::A31 {};
    for phase in [0, 10, 12, 14] {
        game.0.lock().unwrap().phase = phase;
        assert_eq!(f.action(&submit), Err(Error::FeatureFailed));
        assert_eq!(
            receipt(&f, ModId::A31).error.as_deref(),
            Some("feature_failed")
        );
    }
    game.0.lock().unwrap().phase = 11;
    assert_eq!(f.action(&submit), Err(Error::FeatureFailed));
    assert!(receipt(&f, ModId::A31)
        .message
        .unwrap()
        .contains("尚未选择"));
    game.0.lock().unwrap().selected = true;
    game.0.lock().unwrap().blocked = true;
    assert_eq!(f.action(&submit), Err(Error::FeatureFailed));
    game.0.lock().unwrap().blocked = false;
    game.0.lock().unwrap().drawing = true;
    assert_eq!(f.action(&submit), Err(Error::StateConflict));
    game.0.lock().unwrap().drawing = false;
    game.0.lock().unwrap().completing = true;
    assert_eq!(f.action(&submit), Err(Error::StateConflict));
    game.0.lock().unwrap().completing = false;
    f.action(&submit).unwrap();
    assert_eq!(receipt(&f, ModId::A31).hits, 1);
    game.0.lock().unwrap().phase = 11;
    assert_eq!(f.action(&submit), Err(Error::StateConflict));
    assert_eq!(game.0.lock().unwrap().log, ["submit"]);
    game.0.lock().unwrap().round = 2;
    game.0.lock().unwrap().ignore_submit = true;
    assert_eq!(f.action(&submit), Err(Error::FeatureFailed));
    assert_eq!(f.action(&submit), Err(Error::StateConflict));
}

#[test]
fn nested_tick_is_skipped_and_disabled_round_cannot_execute() {
    let game = Game::default();
    let shared = Shared::default();
    let stage = Stage::bind(&game).unwrap();
    let op = Operation::bind(&game).unwrap();
    game.0.lock().unwrap().phase = 11;
    game.0.lock().unwrap().fallback = true;
    shared.callback(|s| {
        s.win = Some(WinRate::bind(&game, Class(nz(6))).unwrap());
        s.round();
        shared.callback(|_| panic!("nested callback entered"));
        s.cancel_win();
        s.tick(&game, &stage, &op, obj(3), Instant::now());
        s.win = Some(WinRate::bind(&game, Class(nz(6))).unwrap());
        s.tick(&game, &stage, &op, obj(3), Instant::now());
        assert!(game.0.lock().unwrap().log.is_empty());
        s.round();
        s.tick(&game, &stage, &op, obj(3), Instant::now());
        game.0.lock().unwrap().phase = 11;
        s.round();
        s.tick(&game, &stage, &op, obj(3), Instant::now());
    });
    assert_eq!(game.0.lock().unwrap().log, ["win", "submit"]);
}

#[test]
fn disabling_countdown_cancels_pending_win_and_preserves_user_selections() {
    let game = Game::default();
    let stage = Stage::bind(&game).unwrap();
    let op = Operation::bind(&game).unwrap();
    let now = Instant::now();
    let mut s = State::default();
    s.win = Some(WinRate::bind(&game, Class(nz(6))).unwrap());
    game.0.lock().unwrap().phase = 11;
    s.set_delay(Some(Duration::from_millis(300)));
    s.round();
    s.tick(&game, &stage, &op, obj(3), now);
    s.set_delay(None);
    s.tick(&game, &stage, &op, obj(3), now + Duration::from_millis(300));
    assert!(game.0.lock().unwrap().log.is_empty());
    game.0.lock().unwrap().round = 1;
    game.0.lock().unwrap().selected = true;
    s.round();
    s.tick(&game, &stage, &op, obj(3), now);
    assert!(game.0.lock().unwrap().log.is_empty());
    game.0.lock().unwrap().round = 2;
    game.0.lock().unwrap().selected = false;
    s.round();
    s.tick(&game, &stage, &op, obj(3), now);
    assert_eq!(game.0.lock().unwrap().log, ["win", "submit"]);
}

#[test]
fn partial_assignment_and_rejected_submission_restore_prior_main_targets() {
    let game = Game::default();
    let stage = Stage::bind(&game).unwrap();
    let op = Operation::bind(&game).unwrap();
    let mut state = State::default();
    state.targets = Some(Targeting::bind(&game).unwrap());
    state.set_delay(Some(Duration::ZERO));
    for round in 1..=2 {
        *game.0.lock().unwrap() = Data {
            round,
            phase: 11,
            selected: true,
            target: [33, 0],
            fail_second: round == 1,
            ignore_submit: true,
            ..Default::default()
        };
        state.tick(&game, &stage, &op, obj(3), Instant::now());
        state.tick(&game, &stage, &op, obj(3), Instant::now());
        let d = game.0.lock().unwrap();
        assert_eq!(d.target, [33, 0]);
        if round == 1 {
            assert_eq!(d.log, ["target", "restore"]);
        } else {
            assert_eq!(d.log, ["target", "target", "submit", "clear", "restore"]);
        }
    }
}

#[test]
fn auto_combines_in_order_and_does_not_submit_on_target_failure() {
    let game = Game::default();
    let stage = Stage::bind(&game).unwrap();
    let op = Operation::bind(&game).unwrap();
    let now = Instant::now();
    let mut s = State::default();
    s.win = Some(WinRate::bind(&game, Class(nz(6))).unwrap());
    s.targets = Some(Targeting::bind(&game).unwrap());
    let delay = Duration::from_millis(Options::default().mods.auto_submit.value as u64);
    assert_eq!(delay, Duration::from_millis(300));
    s.set_delay(Some(delay));
    for round in 1..=4 {
        *game.0.lock().unwrap() = Data {
            phase: 11,
            round,
            no_enemies: round == 1,
            no_slots: round == 2,
            ignore_target: round == 3,
            ..Default::default()
        };
        s.round();
        s.tick(&game, &stage, &op, obj(3), now);
        s.tick(
            &game,
            &stage,
            &op,
            obj(3),
            now + delay - Duration::from_millis(1),
        );
        assert!(game.0.lock().unwrap().log.is_empty());
        s.tick(&game, &stage, &op, obj(3), now + delay);
        s.tick(&game, &stage, &op, obj(3), now + delay + delay);
        let mut receipt = Receipt::default();
        s.target.report(&mut receipt);
        let d = game.0.lock().unwrap();
        match round {
            1 | 2 => {
                assert_eq!(d.log, ["win"]);
                assert_eq!(receipt.error.as_deref(), Some("feature_failed"));
            }
            3 => {
                assert_eq!(d.log, ["win", "target"]);
                assert_eq!(receipt.error.as_deref(), Some("state_conflict"));
            }
            _ => {
                assert_eq!(d.log, ["win", "target", "target", "submit"]);
                assert_eq!(receipt.value, Some(2.into()));
                assert_eq!(receipt.error, None);
            }
        }
    }
}
