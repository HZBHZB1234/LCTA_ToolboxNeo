//! Managed calls for out parameters and bindings that reject GENERICINST.
//! Only resolve fixed game method names, never a caller-supplied method.
use super::*;
use crate::runtime::Field;

// Runtime has no by-ref argument type. Use managed reflection with a private
// object[] so the three out slots belong to the runtime, even on exceptions.
pub(super) struct Managed<'a> {
    pub(super) rt: &'a dyn Runtime,
    pub(super) ty: Class,
    pub(super) object: Type,
    get_type: Method,
}

pub(super) fn boxed(obj: Object) -> Value {
    Value::Object(Some(obj))
}

impl<'a> Managed<'a> {
    pub(super) fn bind(rt: &'a dyn Runtime) -> Result<Self> {
        let ty = rt.class("System", "Type")?;
        let object = Type::Object(rt.class("System", "Object")?);
        Ok(Self {
            rt,
            ty,
            object,
            get_type: rt.method(ty, "GetType", &[Type::String], Type::Object(ty))?,
        })
    }

    pub(super) fn call(&self, method: Method, args: &[Value]) -> Result<Value> {
        self.rt
            .call(method, Receiver::Static, args, CallMode::Invoke)
    }

    pub(super) fn resolve(&self, name: &str) -> Result<Object> {
        match self.call(self.get_type, &[Value::String(Some(name.into()))])? {
            Value::Object(None) => Err(Error::ClassNotFound),
            v => required(v),
        }
    }

    pub(super) fn parse(&self, ty: Object, name: &str) -> Result<Object> {
        let parse = self.rt.method(
            self.rt.class("System", "Enum")?,
            "Parse",
            &[Type::Object(self.ty), Type::String],
            self.object,
        )?;
        required(self.call(parse, &[boxed(ty), Value::String(Some(name.into()))])?)
    }

    pub(super) fn number(&self, object: Object) -> Result<i32> {
        let convert = self.rt.method(
            self.rt.class("System", "Convert")?,
            "ToInt32",
            &[self.object],
            Type::I32,
        )?;
        integer(self.call(convert, &[boxed(object)])?)
    }

    pub(super) fn scalar(&self, ty: Object, text: &str) -> Result<Object> {
        let change = self.rt.method(
            self.rt.class("System", "Convert")?,
            "ChangeType",
            &[self.object, Type::Object(self.ty)],
            self.object,
        )?;
        required(self.call(change, &[boxed(self.rt.new_string(text)?), boxed(ty)])?)
    }

    pub(super) fn arguments<const N: usize>(&self, values: [Option<Object>; N]) -> Result<Object> {
        let rt = self.rt;
        let array = rt.class("System", "Array")?;
        let create = rt.method(
            array,
            "CreateInstance",
            &[Type::Object(self.ty), Type::I32],
            Type::Object(array),
        )?;
        let set = rt.method(array, "SetValue", &[self.object, Type::I32], Type::Void)?;
        let args = required(self.call(
            create,
            &[boxed(self.resolve("System.Object")?), Value::I32(N as i32)],
        )?)?;
        for (i, obj) in values.into_iter().enumerate() {
            if let Some(obj) = obj {
                void(invoke(rt, set, args, &[boxed(obj), Value::I32(i as i32)])?)?;
            }
        }
        Ok(args)
    }

    pub(super) fn method(&self, class: &str, name: &str) -> Result<Reflected> {
        let rt = self.rt;
        let find = rt.method(
            self.ty,
            "GetMethod",
            &[Type::String],
            Type::Object(rt.class("System.Reflection", "MethodInfo")?),
        )?;
        let invoke = rt.method_by_arity(
            rt.class("System.Reflection", "MethodBase")?,
            "Invoke",
            2,
            Some(self.object),
        )?;
        let ty = self.resolve(class)?;
        let info = match super::invoke(rt, find, ty, &[Value::String(Some(name.into()))])? {
            Value::Object(None) => return Err(Error::MethodNotFound),
            v => required(v)?,
        };
        Ok(Reflected { info, invoke })
    }
}

pub(super) struct Reflected {
    info: Object,
    invoke: Method,
}

impl Reflected {
    pub(super) fn call(
        &self,
        rt: &dyn Runtime,
        target: Object,
        args: Option<Object>,
    ) -> Result<Object> {
        required(invoke(
            rt,
            self.invoke,
            self.info,
            &[boxed(target), Value::Object(args)],
        )?)
    }
}

// IDs are not faction-list indices. Even on the fallback path ask the game
// for precisely GetAliveList(true, side), preserving assistance and order.
pub(super) fn roster(
    rt: &dyn Runtime,
    manager: Class,
    instance: Object,
    faction: Class,
    side: Side,
) -> Result<Collection> {
    let list = match rt.method_by_arity(manager, "GetAliveList", 2, None) {
        Ok(get) => required(invoke(
            rt,
            get,
            instance,
            &[Value::Bool(true), enum_value(faction, side as i32)],
        )?)?,
        Err(Error::AbiUnsupported) => {
            let m = Managed::bind(rt)?;
            let get = m.method("BattleObjectManager, Assembly-CSharp", "GetAliveList")?;
            let name = match side {
                Side::Ally => "PLAYER",
                Side::Enemy => "ENEMY",
            };
            let args = m.arguments([
                Some(m.scalar(m.resolve("System.Boolean")?, "True")?),
                Some(m.parse(m.resolve("UNIT_FACTION, Assembly-CSharp")?, name)?),
            ])?;
            get.call(rt, instance, Some(args))?
        }
        Err(e) => return Err(e),
    };
    Ok(Collection::List(list))
}

pub(super) enum Sections {
    Direct(Method),
    Managed(Reflected),
}

impl Sections {
    pub(super) fn bind(unit: Unit<'_>, name: &str) -> Result<Self> {
        match unit.rt.method_by_arity(unit.class, name, 0, None) {
            Ok(get) => Ok(Self::Direct(get)),
            Err(Error::AbiUnsupported) => Ok(Self::Managed(
                Managed::bind(unit.rt)?.method("BattleUnitModel, Assembly-CSharp", name)?,
            )),
            Err(e) => Err(e),
        }
    }
    pub(super) fn list(&self, unit: Unit<'_>) -> Result<Collection> {
        Ok(Collection::List(match self {
            Self::Direct(get) => required(unit.call(*get, &[])?)?,
            Self::Managed(get) => get.call(unit.rt, unit.object, None)?,
        }))
    }
}

pub(super) enum Granted {
    Direct(Field),
    Managed { info: Object, get: Method },
}

impl Granted {
    pub(super) fn bind(rt: &dyn Runtime, detail: Class) -> Result<Self> {
        const NAME: &str = "_grantedBuffList";
        match rt.field(detail, NAME) {
            Ok(field) => return Ok(Self::Direct(field)),
            Err(Error::AbiUnsupported) => {}
            Err(e) => return Err(e),
        }
        let m = Managed::bind(rt)?;
        let ty = m.resolve("BuffDetail, Assembly-CSharp")?;
        let reflection = |name| rt.class("System.Reflection", name);
        let flags = reflection("BindingFlags")?;
        let find = rt.method(
            rt.class("System", "RuntimeType")?,
            "GetField",
            &[Type::String, Type::ValueType(flags)],
            Type::Object(reflection("FieldInfo")?),
        )?;
        // Instance | NonPublic, as in control/saplings/lists.
        let info = match invoke(
            rt,
            find,
            ty,
            &[Value::String(Some(NAME.into())), enum_value(flags, 36)],
        )? {
            Value::Object(None) => return Err(Error::FieldNotFound),
            v => required(v)?,
        };
        let get = rt.method(
            reflection("RuntimeFieldInfo")?,
            "GetValue",
            &[m.object],
            m.object,
        )?;
        Ok(Self::Managed { info, get })
    }

    pub(super) fn list(&self, rt: &dyn Runtime, detail: Object) -> Result<Collection> {
        Ok(Collection::List(required(match *self {
            Self::Direct(field) => rt.read(Slot {
                field,
                on: Receiver::Instance(detail),
            })?,
            Self::Managed { info, get } => invoke(rt, get, info, &[boxed(detail)])?,
        })?))
    }
}
