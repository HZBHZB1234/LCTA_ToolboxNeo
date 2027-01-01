//! Enemy and resource controls. See README.md for build-specific contracts.
mod battle;
mod coin;
mod damage;
mod saplings;
#[cfg(test)]
mod tests;

use super::{Feature, FeatureContext, Features, Output};
use crate::{
    events::{self, Event},
    hooks::{self, Call, Phase},
    runtime::{
        CallMode, Class, Collection, Error, Field, Method, Object, Receiver, Result, Runtime, Slot,
        Type, Value,
    },
    state::StateStore,
};
use neo_game_enhancement::{Action, CoinFace, FeatureId, ModId, Options, Receipt};
use std::{
    num::NonZeroUsize,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
};

pub(super) fn register(features: &mut Features) -> Result<()> {
    damage::register(features)?;
    battle::register(features)?;
    features.register(saplings::Preserve::default())?;
    features.register(saplings::SetCount)?;
    features.register(coin::Coins::default())
}

#[derive(Default)]
struct Stats {
    hits: AtomicU64,
    error: Mutex<Option<Error>>,
}

impl Stats {
    fn record(&self, result: Result<bool>) {
        match result {
            Ok(true) => {
                self.hits.fetch_add(1, Ordering::Relaxed);
            }
            Ok(false) => {}
            Err(e) => {
                if let Ok(mut error) = self.error.try_lock() {
                    *error = Some(e);
                }
            }
        }
    }

    fn clear(&self) {
        if let Ok(mut error) = self.error.lock() {
            *error = None;
        }
    }

    fn report(&self, receipt: &mut Receipt) {
        receipt.hits = self.hits.load(Ordering::Relaxed);
        if receipt.error.is_none() {
            if let Ok(error) = self.error.try_lock() {
                receipt.error = error.map(|e| e.to_string());
            }
        }
    }
}

#[derive(Default)]
struct Hooks {
    handles: Vec<hooks::Subscription>,
    events: Option<events::Subscription>,
}

impl Hooks {
    fn installed(&self) -> bool {
        !self.handles.is_empty()
    }

    /// # Safety
    /// The callback must preserve the supplied method's ABI and semantics.
    unsafe fn add(
        &mut self,
        ctx: &mut FeatureContext<'_>,
        method: Method,
        callback: impl Fn(&mut Call<'_>) + Send + Sync + 'static,
    ) -> Result<()> {
        let target = ctx.runtime.target(method)?;
        // SAFETY: forwarded under the caller's contract. The dispatcher catches panics.
        self.handles.push(unsafe { ctx.install(target, callback)? });
        Ok(())
    }

    fn remove(&mut self, ctx: &mut FeatureContext<'_>) -> Result<()> {
        if let Some(id) = self.events.take() {
            ctx.unsubscribe(id);
        }
        self.handles.retain(|&id| ctx.uninstall(id).is_err());
        if self.installed() {
            Err(Error::RestoreIncomplete)
        } else {
            Ok(())
        }
    }
}

// As in enhance/camera, callbacks never borrow the control thread's context.
// A per-effect ledger is drained after the hook is removed.
fn with_ledger<T>(
    runtime: &Arc<dyn Runtime>,
    id: ModId,
    state: &mut StateStore,
    work: impl FnOnce(&mut FeatureContext<'_>) -> Result<T>,
) -> Result<T> {
    let id = FeatureId::Mod(id);
    work(&mut FeatureContext {
        id,
        runtime,
        state,
        out: super::output(&mut Default::default(), id),
        hooks: &mut Default::default(),
        events: &Default::default(),
    })
}

fn object(raw: u64) -> Result<Object> {
    NonZeroUsize::new(raw as usize)
        .map(Object)
        .ok_or(Error::InstanceType)
}

fn this(call: &Call<'_>) -> Result<Object> {
    object(*call.args().first().ok_or(Error::AbiUnsupported)?)
}

fn slot(field: Field, obj: Object) -> Slot {
    Slot {
        field,
        on: Receiver::Instance(obj),
    }
}

fn reference(value: Value) -> Result<Option<Object>> {
    match value {
        Value::Object(o) => Ok(o),
        _ => Err(Error::FieldType),
    }
}

fn integer(value: Value) -> Result<i32> {
    match value {
        Value::I32(n) => Ok(n),
        _ => Err(Error::FieldType),
    }
}

fn flag(value: Value) -> Result<bool> {
    match value {
        Value::Bool(b) => Ok(b),
        _ => Err(Error::FieldType),
    }
}

fn enum_value(class: Class, value: i32) -> Value {
    Value::ValueType(class, value.to_le_bytes().to_vec())
}

fn enum_number(class: Class, value: Value) -> Result<i32> {
    match value {
        Value::ValueType(c, bytes) if c == class => Ok(i32::from_le_bytes(
            bytes.try_into().map_err(|_| Error::FieldType)?,
        )),
        other => integer(other),
    }
}

fn invoke(rt: &dyn Runtime, method: Method, unit: Object, args: &[Value]) -> Result<Value> {
    rt.call(method, Receiver::Instance(unit), args, CallMode::Invoke)
}

fn number(rt: &dyn Runtime, method: Method, unit: Object) -> Result<i32> {
    integer(invoke(rt, method, unit, &[])?)
}

fn singleton(rt: &dyn Runtime, class: Class, field: Field) -> Result<Object> {
    let instance = reference(rt.read(Slot {
        field,
        on: Receiver::Static,
    })?)?
    .ok_or(Error::FeatureFailed)?;
    if !rt.is_instance(instance, class)? {
        return Err(Error::InstanceType);
    }
    Ok(instance)
}

#[derive(Clone, Copy)]
#[repr(i32)]
enum Side {
    Ally = 0,
    Enemy = 1,
}

#[derive(Clone, Copy)]
struct Units {
    class: Class,
    faction: Class,
    side: Method,
    hp: Method,
}

impl Units {
    fn bind(rt: &dyn Runtime) -> Result<Self> {
        let class = rt.class("", "BattleUnitModel")?;
        let faction = rt.class("", "UNIT_FACTION")?;
        Ok(Self {
            class,
            faction,
            side: rt.method(
                rt.class("", "UnitModel")?,
                "get_Faction",
                &[],
                Type::ValueType(faction),
            )?,
            hp: rt.method(class, "get_Hp", &[], Type::I32)?,
        })
    }

    fn matches(self, rt: &dyn Runtime, unit: Object, side: Side) -> Result<bool> {
        Ok(rt.is_instance(unit, self.class)?
            && enum_number(self.faction, invoke(rt, self.side, unit, &[])?)? == side as i32)
    }
}
