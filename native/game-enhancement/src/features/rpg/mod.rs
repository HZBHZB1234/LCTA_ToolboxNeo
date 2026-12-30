//! RPGSystem only. See README.md for signatures, sources and lifecycle.
mod attack;
mod health;
mod inventory;
mod managed;
mod speed;
#[cfg(test)]
mod tests;

use super::{Feature, FeatureContext, Features, Output};
use crate::{
    hooks::{self, Phase},
    runtime::{
        CallMode, Class, Collection, Error, Field, Method, Object, Receiver, Result, Runtime, Slot,
        Type, Value,
    },
};
use neo_game_enhancement::{Action, FeatureId, ModId, NumberOption, Options, Receipt};
use std::{collections::BTreeSet, sync::Arc};

pub(super) fn register(features: &mut Features) -> Result<()> {
    for id in [ModId::M19, ModId::M20, ModId::M23] {
        features.register(Command(id))?;
    }
    features.register(attack::Bonus::default())?;
    features.register(attack::Override::default())?;
    features.register(speed::Speed::default())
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
            return Err(Error::InvalidArgument);
        }
        let rt = ctx.runtime.as_ref();
        let receipt = &mut *ctx.out.receipt;
        *receipt = Receipt::default();
        match *action {
            Action::M19 {} => health::apply(rt, None, receipt),
            Action::M20 { value } => health::apply(rt, Some(value), receipt),
            Action::M23 {} => inventory::fill(rt, receipt),
            _ => Err(Error::Unsupported),
        }
        .inspect_err(|e| {
            receipt.message.get_or_insert_with(|| match e {
                Error::FeatureFailed => "RPG 尚未就绪或没有可操作的目标".into(),
                _ => format!("RPG 解析、调用或回读失败（{e}）"),
            });
        })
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

fn class(rt: &dyn Runtime, name: &str) -> Result<Class> {
    rt.class("RPGSystem", name)
}

fn reference(value: Value) -> Result<Option<Object>> {
    match value {
        Value::Object(obj) => Ok(obj),
        _ => Err(Error::FieldType),
    }
}

fn required(value: Value) -> Result<Object> {
    reference(value)?.ok_or(Error::FeatureFailed)
}

fn checked(rt: &dyn Runtime, obj: Object, class: Class) -> Result<Object> {
    if rt.is_instance(obj, class)? {
        Ok(obj)
    } else {
        Err(Error::InstanceType)
    }
}

fn integer(value: Value) -> Result<i32> {
    match value {
        Value::I32(n) => Ok(n),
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

fn slot(field: Field, obj: Object) -> Slot {
    Slot {
        field,
        on: Receiver::Instance(obj),
    }
}

fn invoke(rt: &dyn Runtime, method: Method, obj: Object, args: &[Value]) -> Result<Value> {
    rt.call(method, Receiver::Instance(obj), args, CallMode::Invoke)
}

fn length(rt: &dyn Runtime, collection: Collection, limit: usize) -> Result<usize> {
    match rt.len(collection)? {
        n if n <= limit => Ok(n),
        _ => Err(Error::StateLimit),
    }
}

// Never create a manager. A null current system or an empty manager list
// is normal between floors, distinct from a failed lookup or invalid handle.
fn manager(rt: &dyn Runtime, wanted: Class) -> Result<Option<Object>> {
    let system = class(rt, "RpgSystemManager")?;
    let Some(current) = reference(rt.read(Slot {
        field: rt.field(system, "_current")?,
        on: Receiver::Static,
    })?)?
    else {
        return Ok(None);
    };
    checked(rt, current, system)?;
    let managers = managed::ListField::bind(rt, system, "RpgSystemManager", "_rpgManagers")?;
    let Some(list) = managers.read(rt, current)? else {
        return Ok(None);
    };
    for i in 0..length(rt, list, 256)? {
        if let Some(obj) = reference(rt.element(list, i)?)? {
            if rt.is_instance(obj, wanted)? {
                return Ok(Some(obj));
            }
        }
    }
    Ok(None)
}
