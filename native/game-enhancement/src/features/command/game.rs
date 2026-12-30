//! Build D. Bind once for the tick, resolve live instances on demand.
//! No game object is dereferenced, rooted, or reused as a receiver across ticks.
use super::*;

pub(super) fn reference(v: Value) -> Result<Option<Object>> {
    match v {
        Value::Object(o) => Ok(o),
        _ => Err(Error::FieldType),
    }
}

pub(super) fn checked(rt: &dyn Runtime, v: Value, class: Class) -> Result<Object> {
    let o = reference(v)?.ok_or(Error::FeatureFailed)?;
    if rt.is_instance(o, class)? {
        Ok(o)
    } else {
        Err(Error::InstanceType)
    }
}

pub(super) fn flag(v: Value) -> Result<bool> {
    match v {
        Value::Bool(b) => Ok(b),
        _ => Err(Error::FieldType),
    }
}

pub(super) fn number(v: Value) -> Result<i32> {
    match v {
        Value::I32(n) => Ok(n),
        _ => Err(Error::FieldType),
    }
}

pub(super) fn enum_number(v: Value, class: Class) -> Result<i32> {
    match v {
        Value::ValueType(c, bytes) if c == class => Ok(i32::from_le_bytes(
            bytes.try_into().map_err(|_| Error::FieldType)?,
        )),
        v => number(v),
    }
}

pub(super) fn invoke(rt: &dyn Runtime, m: Method, obj: Object, args: &[Value]) -> Result<Value> {
    rt.call(m, Receiver::Instance(obj), args, CallMode::Invoke)
}

pub(super) fn void(v: Value) -> Result<()> {
    match v {
        Value::Void => Ok(()),
        _ => Err(Error::AbiUnsupported),
    }
}

pub(super) struct Singleton {
    pub class: Class,
    instance: Field,
}

impl Singleton {
    pub fn bind(rt: &dyn Runtime, namespace: &str, name: &str) -> Result<Self> {
        let class = rt.class(namespace, name)?;
        Ok(Self {
            class,
            instance: rt.field(class, "_instance")?,
        })
    }

    pub fn get(&self, rt: &dyn Runtime) -> Result<Object> {
        checked(
            rt,
            rt.read(Slot {
                field: self.instance,
                on: Receiver::Static,
            })?,
            self.class,
        )
    }
}

// Singleton controllers survive scene changes. Include the stage model, wave
// and round in the identity. These tokens are only compared, never dereferenced.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Command {
    pub stage: Object,
    pub model: Object,
    pub wave: i32,
    pub round: i32,
}

pub(super) const UI: &str = "BattleUI.Operation";
const WAIT_COMMAND: i32 = 11; // STAGE_PHASE, D 582374 (10 is still preparation).

pub(super) struct Stage {
    instance: Singleton,
    phase: Method,
    phase_type: Class,
    allowed: Method,
    model: Field,
    wave: Method,
    round: Method,
    pub complete: Method,
}

impl Stage {
    pub fn bind(rt: &dyn Runtime) -> Result<Self> {
        let instance = Singleton::bind(rt, "", "StageController")?;
        let c = instance.class;
        let phase_type = rt.class("", "STAGE_PHASE")?;
        Ok(Self {
            instance,
            phase_type,
            phase: rt.method(c, "get_Phase", &[], Type::ValueType(phase_type))?,
            allowed: rt.method(c, "IsAllowedPlayerAction", &[Type::Bool], Type::Bool)?,
            model: rt.field(c, "_stageModel")?,
            wave: rt.method(c, "GetCurrentWaveIndex", &[], Type::I32)?,
            round: rt.method(c, "GetCurrentRound", &[], Type::I32)?,
            complete: rt.method(c, "CompleteCommand", &[], Type::Void)?,
        })
    }

    fn waiting(&self, rt: &dyn Runtime, stage: Object) -> Result<bool> {
        Ok(enum_number(invoke(rt, self.phase, stage, &[])?, self.phase_type)? == WAIT_COMMAND)
    }

    pub fn current(&self, rt: &dyn Runtime) -> Result<Option<Command>> {
        let stage = self.instance.get(rt)?;
        if !self.waiting(rt, stage)?
            || !flag(invoke(rt, self.allowed, stage, &[Value::Bool(false)])?)?
        {
            return Ok(None);
        }
        let model = reference(rt.read(Slot {
            field: self.model,
            on: Receiver::Instance(stage),
        })?)?
        .ok_or(Error::FeatureFailed)?;
        Ok(Some(Command {
            stage,
            model,
            wave: number(invoke(rt, self.wave, stage, &[])?)?,
            round: number(invoke(rt, self.round, stage, &[])?)?,
        }))
    }

    pub fn submit(&self, rt: &dyn Runtime, key: Command) -> Result<()> {
        if self.current(rt)? != Some(key) {
            return Err(Error::StateConflict);
        }
        void(invoke(rt, self.complete, key.stage, &[])?)?;
        // StageController.cs:5167 moves synchronously to END_COMMAND.
        if self.waiting(rt, key.stage)? {
            return Err(Error::FeatureFailed);
        }
        Ok(())
    }
}

pub(super) struct Operation {
    pub class: Class,
    drawing: Method,
    completing: Field,
    empty: Method,
}

impl Operation {
    pub fn bind(rt: &dyn Runtime) -> Result<Self> {
        let class = rt.class(UI, "NewOperationController")?;
        Ok(Self {
            class,
            drawing: rt.method(class, "get_IsDrawing", &[], Type::Bool)?,
            completing: rt.field(class, "_isRunningCompleteEffect")?,
            empty: rt.method(class, "IsSelectedEmpty", &[], Type::Bool)?,
        })
    }

    // Manual A31 can be the only enabled command. Do not require a previous hook hit.
    pub fn current(&self, rt: &dyn Runtime) -> Result<Object> {
        let root = Singleton::bind(rt, "BattleUI", "BattleUIRoot")?;
        let basic = rt.class("BattleUI.UIRoot", "BattleBasicUIController")?;
        let get = rt.method(
            root.class,
            "get_BattleBasicUIController",
            &[],
            Type::Object(basic),
        )?;
        let controller = checked(rt, invoke(rt, get, root.get(rt)?, &[])?, basic)?;
        let get = rt.method(
            basic,
            "get_NewOperationController",
            &[],
            Type::Object(self.class),
        )?;
        checked(rt, invoke(rt, get, controller, &[])?, self.class)
    }

    pub fn busy(&self, rt: &dyn Runtime, ui: Object) -> Result<bool> {
        if !rt.is_instance(ui, self.class)? {
            return Err(Error::InstanceType);
        }
        Ok(flag(rt.read(Slot {
            field: self.completing,
            on: Receiver::Instance(ui),
        })?)?
            || flag(invoke(rt, self.drawing, ui, &[])?)?)
    }

    pub fn empty(&self, rt: &dyn Runtime, ui: Object) -> Result<bool> {
        flag(invoke(rt, self.empty, ui, &[])?)
    }
}

// Both entry points call SelectByWinRate in tree C. Never run both or leave
// IsAutoSelecting latched: SelectWithIdxs manages that flag itself.
pub(super) enum WinRate {
    Select(Singleton, Method),
    Toggle {
        get: Method,
        manager: Class,
        set: Method,
    },
}

impl WinRate {
    pub fn bind(rt: &dyn Runtime, sin: Class) -> Result<Self> {
        match rt.method(sin, "AutoSelectByWinRate", &[], Type::Void) {
            Ok(select) => Ok(Self::Select(Singleton::bind(rt, "", "SinManager")?, select)),
            Err(Error::MethodNotFound) => {
                let manager = rt.class(UI, "NewOperationAutoSelectManager")?;
                let operation = rt.class(UI, "NewOperationController")?;
                Ok(Self::Toggle {
                    get: rt.method(
                        operation,
                        "get_AutoSelectManager",
                        &[],
                        Type::Object(manager),
                    )?,
                    manager,
                    set: rt.method(manager, "SetWinRateToggle", &[Type::Bool], Type::Void)?,
                })
            }
            Err(e) => Err(e),
        }
    }

    pub fn select(&self, rt: &dyn Runtime, ui: Object) -> Result<()> {
        match self {
            Self::Select(sin, select) => void(invoke(rt, *select, sin.get(rt)?, &[])?),
            Self::Toggle { get, manager, set } => {
                let mgr = checked(rt, invoke(rt, *get, ui, &[])?, *manager)?;
                void(invoke(rt, *set, mgr, &[Value::Bool(true)])?)
            }
        }
    }
}
