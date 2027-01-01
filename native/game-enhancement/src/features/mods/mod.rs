//! Native time and combat modifications. See README.md for build D signatures.
mod actions;
mod health;
mod power;
mod speed;
#[cfg(test)]
mod tests;

use super::{Feature, FeatureContext, Features, Output};
use crate::{
    hooks::{Call, Phase, Subscription, Target},
    runtime::{
        CallMode, Class, Error, Method, Object, Receiver, Result, Runtime, Slot, Type, Value,
    },
};
use neo_game_enhancement::{Action, DamageLayer, FeatureId, ModId, NumberOption, Options, Receipt};
use std::{
    num::NonZeroUsize,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
};

pub(super) fn register(features: &mut Features) -> Result<()> {
    features.register(speed::Speed::default())?;
    health::register(features)?;
    for effect in [
        power::Effect::Sanity,
        power::Effect::Clash,
        power::Effect::Coin,
    ] {
        features.register(effect.module())?;
    }
    features.register(actions::Command::Heal)?;
    features.register(actions::Command::SetSanity)
}

#[derive(Default)]
struct Hooks(Vec<Subscription>);

impl Hooks {
    /// # Safety
    /// Each caller must bind the exact physical signature and preserve the
    /// original method's invariants. The dispatcher catches callback panics.
    unsafe fn add(
        &mut self,
        ctx: &mut FeatureContext<'_>,
        target: Target,
        callback: impl Fn(&mut Call<'_>) + Send + Sync + 'static,
    ) -> Result<()> {
        // SAFETY: forwarded under the contract above.
        self.0.push(unsafe { ctx.install(target, callback)? });
        Ok(())
    }

    fn remove(&mut self, ctx: &mut FeatureContext<'_>) -> Result<()> {
        self.0.retain(|&handle| ctx.uninstall(handle).is_err());
        if self.0.is_empty() {
            Ok(())
        } else {
            Err(Error::RestoreIncomplete)
        }
    }
}

#[derive(Default)]
struct Stats {
    hits: AtomicU64,
    error: Mutex<Option<Error>>,
}

impl Stats {
    fn hit(&self) {
        self.hits.fetch_add(1, Ordering::Relaxed);
    }

    fn fail(&self, e: Error) {
        if let Ok(mut error) = self.error.try_lock() {
            *error = Some(e);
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

fn setting(option: NumberOption, min: i32, max: i32) -> Result<Option<i32>> {
    if !option.enabled {
        Ok(None)
    } else if (min..=max).contains(&option.value) {
        Ok(Some(option.value))
    } else {
        Err(Error::InvalidArgument)
    }
}

fn object(raw: u64) -> Result<Object> {
    NonZeroUsize::new(raw as usize)
        .map(Object)
        .ok_or(Error::InstanceType)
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

fn invoke(rt: &dyn Runtime, method: Method, on: Receiver, args: &[Value]) -> Result<Value> {
    rt.call(method, on, args, CallMode::Invoke)
}

fn number(rt: &dyn Runtime, getter: Method, unit: Object) -> Result<i32> {
    integer(invoke(rt, getter, Receiver::Instance(unit), &[])?)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Side {
    Ally,
    Enemy,
    Other,
}

#[derive(Clone, Copy)]
struct Units {
    class: Class,
    faction: Class,
    get_faction: Method,
}

impl Units {
    fn bind(rt: &dyn Runtime) -> Result<Self> {
        let class = rt.class("", "BattleUnitModel")?;
        let faction = rt.class("", "UNIT_FACTION")?;
        let base = rt.class("", "UnitModel")?;
        let get_faction = rt.method(base, "get_Faction", &[], Type::ValueType(faction))?;
        Ok(Self {
            class,
            faction,
            get_faction,
        })
    }

    fn side(self, rt: &dyn Runtime, unit: Object) -> Result<Side> {
        if !rt.is_instance(unit, self.class)? {
            return Err(Error::InstanceType);
        }
        let value = invoke(rt, self.get_faction, Receiver::Instance(unit), &[])?;
        let code = match value {
            Value::ValueType(class, bytes) if class == self.faction => {
                i32::from_le_bytes(bytes.try_into().map_err(|_| Error::FieldType)?)
            }
            Value::I32(n) => n,
            _ => return Err(Error::FieldType),
        };
        Ok(match code {
            0 => Side::Ally,
            1 => Side::Enemy,
            _ => Side::Other,
        })
    }

    fn hp(self, rt: &dyn Runtime) -> Result<Method> {
        rt.method(self.class, "get_Hp", &[], Type::I32)
    }

    fn change_hp(self, rt: &dyn Runtime) -> Result<Method> {
        rt.method_by_arity(self.class, "ChangeHp", 10, Some(Type::I32))
    }

    fn mp(self, rt: &dyn Runtime) -> Result<Method> {
        rt.method(self.class, "get_Mp", &[], Type::I32)
    }

    fn change_mp(self, rt: &dyn Runtime) -> Result<Method> {
        rt.method(self.class, "ChangeMp", &[Type::I32], Type::I32)
    }
}
