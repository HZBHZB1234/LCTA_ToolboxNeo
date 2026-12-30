//! Keep the pre-activation lists intact. Never edit List<T> internals.
use super::*;
use std::collections::BTreeMap;

const NAMES: [&str; 2] = ["_sUsedList", "_bUsedList"];

pub(super) enum Lists {
    Typed { fields: [Field; 2], get: Method },
    Managed(Managed),
}

fn required(value: Value) -> Result<Object> {
    reference(value)?.ok_or(Error::StructuralUnavailable)
}

impl Lists {
    pub(super) fn bind(rt: &dyn Runtime, manager: Class) -> Result<Self> {
        let typed = || -> Result<Self> {
            Ok(Self::Typed {
                fields: [rt.field(manager, NAMES[0])?, rt.field(manager, NAMES[1])?],
                get: rt.method_by_arity(manager, "GetDanteAbilities", 0, None)?,
            })
        };
        match typed() {
            Err(Error::AbiUnsupported) => Ok(Self::Managed(Managed::bind(rt)?)),
            other => other,
        }
    }

    pub(super) fn models(&self, rt: &dyn Runtime, manager: Object) -> Result<Collection> {
        let value = match self {
            Self::Typed { get, .. } => invoke(rt, *get, manager, &[])?,
            Self::Managed(m) => invoke(
                rt,
                m.invoke,
                m.models,
                &[Value::Object(Some(manager)), Value::Object(None)],
            )?,
        };
        Ok(Collection::List(required(value)?))
    }

    pub(super) fn clear(
        &mut self,
        ctx: &mut FeatureContext<'_>,
        class: Class,
        manager: Object,
    ) -> Result<()> {
        // The manager's parameterless constructor creates two empty List<int>s.
        let rt = ctx.runtime.as_ref();
        let blank = rt.new_object(class)?;
        match self {
            Self::Typed { fields, .. } => {
                for &field in fields.iter() {
                    let new = required(rt.read(slot(field, blank))?)?;
                    if rt.len(Collection::List(new))? != 0 {
                        return Err(Error::StateConflict);
                    }
                    ctx.write(slot(field, manager), Value::Object(Some(new)))?;
                }
            }
            Self::Managed(m) => {
                for field in m.fields {
                    let new = m.read(rt, field, blank)?;
                    if rt.len(Collection::List(new))? != 0 {
                        return Err(Error::StateConflict);
                    }
                    m.replace(rt, field, manager, new)?;
                }
            }
        }
        Ok(())
    }

    pub(super) fn restore(&mut self, rt: &dyn Runtime) -> Result<()> {
        match self {
            Self::Typed { .. } => Ok(()), // the owning context restores these
            Self::Managed(m) => m.restore(rt),
        }
    }
}

// A binding can reject GENERICINST while supporting System.Object. Resolve
// the same two named fields and zero-argument getter via managed metadata.
// There is no Slot in that case. Keep reference ownership like E08 properties.
pub(super) struct Managed {
    fields: [Object; 2],
    models: Object,
    invoke: Method,
    get: Method,
    set: Method,
    changes: BTreeMap<(Object, Object), (Object, Object)>,
}

impl Managed {
    fn bind(rt: &dyn Runtime) -> Result<Self> {
        let ty = rt.class("System", "Type")?;
        let runtime_type = rt.class("System", "RuntimeType")?;
        let reflection = |name| rt.class("System.Reflection", name);
        let flags = reflection("BindingFlags")?;
        let field_info = reflection("FieldInfo")?;
        let object = Type::Object(rt.class("System", "Object")?);
        let resolve = rt.method(ty, "GetType", &[Type::String], Type::Object(ty))?;
        let manager = required(rt.call(
            resolve,
            Receiver::Static,
            &[Value::String(Some(
                "DanteAbilityManager, Assembly-CSharp".into(),
            ))],
            CallMode::Invoke,
        )?)?;
        if !rt.is_instance(manager, runtime_type)? {
            return Err(Error::StructuralUnavailable);
        }
        let signature = [Type::String, Type::ValueType(flags)];
        let field = rt.method(
            runtime_type,
            "GetField",
            &signature,
            Type::Object(field_info),
        )?;
        let method = rt.method(
            ty,
            "GetMethod",
            &signature,
            Type::Object(reflection("MethodInfo")?),
        )?;
        let find = |get, name: &str, error| {
            // Instance | NonPublic
            reference(invoke(
                rt,
                get,
                manager,
                &[Value::String(Some(name.into())), enum_value(flags, 36)],
            )?)?
            .ok_or(error)
        };
        Ok(Self {
            fields: [
                find(field, NAMES[0], Error::FieldNotFound)?,
                find(field, NAMES[1], Error::FieldNotFound)?,
            ],
            models: find(method, "GetDanteAbilities", Error::MethodNotFound)?,
            invoke: rt.method_by_arity(reflection("MethodBase")?, "Invoke", 2, Some(object))?,
            get: rt.method(
                reflection("RuntimeFieldInfo")?,
                "GetValue",
                &[object],
                object,
            )?,
            set: rt.method(field_info, "SetValue", &[object, object], Type::Void)?,
            changes: BTreeMap::new(),
        })
    }

    fn read(&self, rt: &dyn Runtime, field: Object, manager: Object) -> Result<Object> {
        required(invoke(
            rt,
            self.get,
            field,
            &[Value::Object(Some(manager))],
        )?)
    }

    fn write(&self, rt: &dyn Runtime, field: Object, manager: Object, list: Object) -> Result<()> {
        let result = invoke(
            rt,
            self.set,
            field,
            &[Value::Object(Some(manager)), Value::Object(Some(list))],
        )?;
        if result != Value::Void || self.read(rt, field, manager)? != list {
            return Err(Error::StateConflict);
        }
        Ok(())
    }

    fn replace(
        &mut self,
        rt: &dyn Runtime,
        field: Object,
        manager: Object,
        new: Object,
    ) -> Result<()> {
        let current = self.read(rt, field, manager)?;
        let key = (field, manager);
        let (original, last) = self
            .changes
            .get(&key)
            .copied()
            .unwrap_or((current, current));
        if current != last {
            return Err(Error::StateConflict);
        }
        if !self.changes.contains_key(&key) && self.changes.len() >= 128 {
            return Err(Error::StateLimit);
        }
        self.changes.insert(key, (original, new));
        self.write(rt, field, manager, new)
    }

    fn restore(&mut self, rt: &dyn Runtime) -> Result<()> {
        for (key @ (field, manager), (original, last)) in self.changes.clone() {
            let now = self.read(rt, field, manager)?;
            if now != original {
                if now != last {
                    return Err(Error::RestoreIncomplete);
                }
                self.write(rt, field, manager, original)?;
            }
            self.changes.remove(&key);
        }
        Ok(())
    }
}
