//! Synchronous unit actions. No hooks, subscriptions or handles survive a call.
mod combat;
mod managed;
mod status;
#[cfg(test)]
mod tests;

use super::{Feature, FeatureContext, Features};
use crate::runtime::{
    CallMode, Class, Collection, Error, Method, Object, Receiver, Result, Runtime, Slot, Type,
    Value,
};
use neo_game_enhancement::{Action, AllyOrTeam, FeatureId, ModId, Options, Receipt, UnitTarget};

const IDS: [ModId; 7] = [
    ModId::A17,
    ModId::A18,
    ModId::A19,
    ModId::A20,
    ModId::A21,
    ModId::A24,
    ModId::A25,
];
const MAX_UNITS: usize = 128;
const NO_TIMING: i32 = 39;
const NO_KEYWORD: i32 = 2268;

/// Current selectable roster sizes for the shared target snapshot. Outside a
/// battle scene both sides are empty; transient metadata failures preserve the
/// caller's previous snapshot instead of clearing it.
pub(crate) fn target_counts(rt: &dyn Runtime) -> Result<(u32, u32)> {
    fn count(rt: &dyn Runtime, side: Side) -> Result<u32> {
        match Roster::current(rt, side) {
            Ok(roster) => Ok(roster.len.min(MAX_UNITS) as u32),
            Err(Error::FeatureFailed) => Ok(0),
            Err(error) => Err(error),
        }
    }
    Ok((count(rt, Side::Ally)?, count(rt, Side::Enemy)?))
}

pub(crate) fn register(features: &mut Features) -> Result<()> {
    for id in IDS {
        features.register(Command(id))?;
    }
    Ok(())
}

struct Command(ModId);

impl Feature for Command {
    fn id(&self) -> FeatureId {
        FeatureId::Mod(self.0)
    }

    fn configure(&mut self, _: &mut FeatureContext<'_>, _: &Options) -> Result<()> {
        Ok(())
    }

    fn action(&mut self, ctx: &mut FeatureContext<'_>, action: &Action) -> Result<()> {
        if action.receipt_id() != self.0 {
            return Err(Error::Unsupported);
        }
        let receipt = &mut *ctx.out.receipt;
        *receipt = Receipt::default();
        execute(ctx.runtime.as_ref(), action, receipt).inspect_err(|e| {
            receipt
                .message
                .get_or_insert_with(|| format!("单位操作调用或回读失败（{e}）"));
        })
    }
    // No persistent resources. The default stop leaves one-shot effects intact.
}

fn reject<T>(receipt: &mut Receipt, error: Error, reason: impl Into<String>) -> Result<T> {
    receipt.message = Some(reason.into());
    Err(error)
}

fn success(receipt: &mut Receipt, value: i32, message: String) {
    receipt.hits = 1;
    receipt.value = Some(value.into());
    receipt.message = Some(message);
}

#[derive(Clone, Copy)]
enum Scope {
    Single(UnitTarget),
    Team,
}

fn validate(action: &Action, receipt: &mut Receipt) -> Result<Scope> {
    use Action::*;
    let target = match action {
        A17 {
            target: AllyOrTeam::Team,
        } => return Ok(Scope::Team),
        A17 {
            target: AllyOrTeam::Ally(i),
        } => UnitTarget::Ally(*i),
        A18 { value, .. } if !(1..=9999).contains(value) => {
            return reject(
                receipt,
                Error::InvalidArgument,
                "护盾增量须在 1 至 9999 之间",
            )
        }
        A19 { value, .. } if !(-10..=10).contains(value) => {
            return reject(
                receipt,
                Error::InvalidArgument,
                "速度增量须在 -10 至 10 之间",
            )
        }
        A18 { target, .. } | A19 { target, .. } | A20 { target } => UnitTarget::Ally(target.ally),
        A21 { target } => *target,
        A24 {
            target,
            name,
            stacks,
            turns,
            rounds,
        } => {
            status::validate_name(name, receipt)?;
            if !(0..=999).contains(stacks)
                || !(0..=999).contains(turns)
                || !(0..=99).contains(rounds)
            {
                return reject(
                    receipt,
                    Error::InvalidArgument,
                    "状态层数和回合数须在 0 至 999 之间，生效轮须在 0 至 99 之间",
                );
            }
            UnitTarget::Ally(target.ally)
        }
        A25 { target, name } => {
            if !name.is_empty() {
                status::validate_name(name, receipt)?;
            }
            *target
        }
        _ => return Err(Error::Unsupported),
    };
    Ok(Scope::Single(target))
}

#[derive(Clone, Copy)]
#[repr(i32)]
enum Side {
    Ally = 0,
    Enemy = 1,
}

fn execute(rt: &dyn Runtime, action: &Action, receipt: &mut Receipt) -> Result<()> {
    let (side, index) = match validate(action, receipt)? {
        Scope::Team => (Side::Ally, None),
        Scope::Single(UnitTarget::Ally(i)) => (Side::Ally, Some(i as usize)),
        Scope::Single(UnitTarget::Enemy(i)) => (Side::Enemy, Some(i as usize)),
    };
    let label = match side {
        Side::Ally => "我方",
        Side::Enemy => "敌方",
    };
    if index.is_some_and(|i| i >= MAX_UNITS) {
        return reject(
            receipt,
            Error::InvalidArgument,
            format!("{label}单位索引越界"),
        );
    }
    let roster = Roster::current(rt, side).inspect_err(|e| {
        receipt.message = Some(if *e == Error::FeatureFailed {
            "当前不在战斗场景或在场单位列表尚未就绪".into()
        } else {
            format!("读取{label}单位列表失败（{e}）")
        });
    })?;
    let Some(i) = index else {
        return combat::restore_team(&roster, receipt);
    };
    if i >= roster.len {
        return reject(
            receipt,
            Error::InvalidArgument,
            format!("{label}索引 {i} 越界，列表长度为 {}", roster.len),
        );
    }
    let unit = match roster.member(roster.at(i)?)? {
        Member::Live(unit) => unit,
        Member::Dead => {
            return reject(
                receipt,
                Error::FeatureFailed,
                format!("{label}索引 {i} 已死亡，已跳过"),
            )
        }
        Member::Invalid => {
            return reject(
                receipt,
                Error::FeatureFailed,
                format!("{label}索引 {i} 已退场、阵营不符或对象失效"),
            )
        }
    };
    let result = match action {
        Action::A17 { .. } => combat::restore_one(unit, receipt),
        Action::A18 { value, .. } => combat::shield(unit, *value, receipt),
        Action::A19 { value, .. } => combat::speed(unit, *value, receipt),
        Action::A20 { .. } => combat::recover(unit, receipt),
        Action::A21 { .. } => combat::kill(unit, receipt),
        Action::A24 {
            name,
            stacks,
            turns,
            rounds,
            ..
        } => status::add(unit, name, *stacks, *turns, *rounds, receipt),
        Action::A25 { name, .. } => status::remove(unit, name, receipt),
        _ => Err(Error::Unsupported),
    };
    if let Some(msg) = &mut receipt.message {
        *msg = format!("{label}索引 {i}，{msg}");
    } else if let Err(e) = result {
        receipt.message = Some(format!("{label}索引 {i}，调用或回读失败（{e}）"));
    }
    result
}

fn integer(value: Value) -> Result<i32> {
    match value {
        Value::I32(i) => Ok(i),
        _ => Err(Error::FieldType),
    }
}

fn flag(value: Value) -> Result<bool> {
    match value {
        Value::Bool(b) => Ok(b),
        _ => Err(Error::FieldType),
    }
}

fn void(value: Value) -> Result<()> {
    if value == Value::Void {
        Ok(())
    } else {
        Err(Error::FieldType)
    }
}

fn required(value: Value) -> Result<Object> {
    match value {
        Value::Object(Some(object)) => Ok(object),
        Value::Object(None) => Err(Error::FeatureFailed),
        _ => Err(Error::FieldType),
    }
}

fn enum_value(class: Class, n: i32) -> Value {
    Value::ValueType(class, n.to_le_bytes().to_vec())
}

fn enum_number(class: Class, value: Value) -> Result<i32> {
    match value {
        Value::ValueType(c, bytes) if c == class => Ok(i32::from_le_bytes(
            bytes.try_into().map_err(|_| Error::FieldType)?,
        )),
        other => integer(other),
    }
}

fn invoke(rt: &dyn Runtime, method: Method, object: Object, args: &[Value]) -> Result<Value> {
    rt.call(method, Receiver::Instance(object), args, CallMode::Invoke)
}

#[derive(Clone, Copy)]
struct Unit<'a> {
    rt: &'a dyn Runtime,
    class: Class,
    object: Object,
    hp: i32,
}

impl Unit<'_> {
    fn method(self, name: &str, args: &[Type], returns: Type) -> Result<Method> {
        self.rt.method(self.class, name, args, returns)
    }

    fn call(self, method: Method, args: &[Value]) -> Result<Value> {
        invoke(self.rt, method, self.object, args)
    }

    fn number(self, method: Method) -> Result<i32> {
        integer(self.call(method, &[])?)
    }

    fn check(self, method: Method) -> Result<bool> {
        flag(self.call(method, &[])?)
    }
}

enum Member<'a> {
    Live(Unit<'a>),
    Dead,
    Invalid,
}

struct Roster<'a> {
    rt: &'a dyn Runtime,
    list: Collection,
    len: usize,
    side: Side,
    class: Class,
    faction: Class,
    get_side: Method,
    alive: Method,
    dead: Method,
    retired: Method,
    hp: Method,
}

impl<'a> Roster<'a> {
    fn current(rt: &'a dyn Runtime, side: Side) -> Result<Self> {
        let scene = rt.method(
            rt.class("Utils", "UnityUtils")?,
            "IsBattleScene",
            &[],
            Type::Bool,
        )?;
        if !flag(rt.call(scene, Receiver::Static, &[], CallMode::Invoke)?)? {
            return Err(Error::FeatureFailed);
        }
        let manager = rt.class("", "BattleObjectManager")?;
        let instance = required(rt.read(Slot {
            field: rt.field(manager, "_instance")?,
            on: Receiver::Static,
        })?)?;
        if !rt.is_instance(instance, manager)? {
            return Err(Error::InstanceType);
        }
        let faction = rt.class("", "UNIT_FACTION")?;
        let list = managed::roster(rt, manager, instance, faction, side)?;
        let len = rt.len(list)?;
        if len > MAX_UNITS {
            return Err(Error::StateLimit);
        }
        let class = rt.class("", "BattleUnitModel")?;
        let check = |name| rt.method(class, name, &[], Type::Bool);
        Ok(Self {
            rt,
            list,
            len,
            side,
            class,
            faction,
            get_side: rt.method(
                rt.class("", "UnitModel")?,
                "get_Faction",
                &[],
                Type::ValueType(faction),
            )?,
            alive: check("IsAliveOnBattleField")?,
            dead: check("IsDead")?,
            retired: check("IsRetreated")?,
            hp: rt.method(class, "get_Hp", &[], Type::I32)?,
        })
    }

    fn at(&self, index: usize) -> Result<Option<Object>> {
        match self.rt.element(self.list, index) {
            Ok(Value::Object(o)) => Ok(o),
            Ok(_) => Err(Error::FieldType),
            Err(Error::InstanceType) => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn member(&self, object: Option<Object>) -> Result<Member<'a>> {
        let Some(object) = object else {
            return Ok(Member::Invalid);
        };
        let rt = self.rt;
        let get = |m| invoke(rt, m, object, &[]);
        if !rt.is_instance(object, self.class)?
            || enum_number(self.faction, get(self.get_side)?)? != self.side as i32
        {
            return Ok(Member::Invalid);
        }
        if flag(get(self.dead)?)? {
            return Ok(Member::Dead);
        }
        if !flag(get(self.alive)?)? || flag(get(self.retired)?)? {
            return Ok(Member::Invalid);
        }
        let hp = integer(get(self.hp)?)?;
        if hp <= 0 {
            return Ok(Member::Dead);
        }
        Ok(Member::Live(Unit {
            rt,
            class: self.class,
            object,
            hp,
        }))
    }
}
