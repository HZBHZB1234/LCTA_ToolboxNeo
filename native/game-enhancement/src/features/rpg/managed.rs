//! Fixed managed metadata queries, following units/managed.rs. Never interpret
//! Dictionary entries, List internals, or a shared generic as a concrete ABI.
use super::*;

fn boxed(obj: Object) -> Value {
    Value::Object(Some(obj))
}

fn resolve(rt: &dyn Runtime, ty: Class, name: &str) -> Result<Object> {
    let get = rt.method(ty, "GetType", &[Type::String], Type::Object(ty))?;
    let result = rt.call(
        get,
        Receiver::Static,
        &[Value::String(Some(name.into()))],
        CallMode::Invoke,
    )?;
    reference(result)?.ok_or(Error::ClassNotFound)
}

pub(super) enum ListField {
    Direct(Field),
    Reflected { field: Object, get: Method },
}

impl ListField {
    pub(super) fn bind(
        rt: &dyn Runtime,
        owner: Class,
        owner_name: &str,
        name: &str,
    ) -> Result<Self> {
        match rt.field(owner, name) {
            Ok(field) => return Ok(Self::Direct(field)),
            Err(Error::AbiUnsupported) => {}
            Err(e) => return Err(e),
        }
        // Some bindings cannot expose a GENERICINST field as a Slot.
        let ty = rt.class("System", "Type")?;
        let owner = resolve(rt, ty, &format!("RPGSystem.{owner_name}, Assembly-CSharp"))?;
        let flags = rt.class("System.Reflection", "BindingFlags")?;
        let find = rt.method(
            rt.class("System", "RuntimeType")?,
            "GetField",
            &[Type::String, Type::ValueType(flags)],
            Type::Object(rt.class("System.Reflection", "FieldInfo")?),
        )?;
        // Instance | Public | NonPublic
        let args = [
            Value::String(Some(name.into())),
            Value::ValueType(flags, 52i32.to_le_bytes().to_vec()),
        ];
        let field = reference(invoke(rt, find, owner, &args)?)?.ok_or(Error::FieldNotFound)?;
        let object = Type::Object(rt.class("System", "Object")?);
        let get = rt.method(
            rt.class("System.Reflection", "RuntimeFieldInfo")?,
            "GetValue",
            &[object],
            object,
        )?;
        Ok(Self::Reflected { field, get })
    }

    pub(super) fn read(&self, rt: &dyn Runtime, obj: Object) -> Result<Option<Collection>> {
        let value = match *self {
            Self::Direct(field) => rt.read(slot(field, obj))?,
            Self::Reflected { field, get } => invoke(rt, get, field, &[boxed(obj)])?,
        };
        Ok(reference(value)?.map(Collection::List))
    }
}

// D 942103: RpgStaticDataManager.GetAllAny<TData>() returns TData[].
// Close the parameterless generic with a managed Type[1], then invoke it
// on the existing singleton. No open generic entry is called directly.
pub(super) fn definitions(rt: &dyn Runtime, name: &str, data: Class) -> Result<Vec<Object>> {
    let owner = class(rt, "RpgStaticDataManager")?;
    let instance = required(rt.read(Slot {
        field: rt.field(owner, "_instance")?,
        on: Receiver::Static,
    })?)?;
    checked(rt, instance, owner)?;
    let ty = rt.class("System", "Type")?;
    let array = rt.class("System", "Array")?;
    let info = Type::Object(rt.class("System.Reflection", "MethodInfo")?);
    let find = rt.method(ty, "GetMethod", &[Type::String], info)?;
    let owner_ty = resolve(rt, ty, "RPGSystem.RpgStaticDataManager, Assembly-CSharp")?;
    let open = reference(invoke(
        rt,
        find,
        owner_ty,
        &[Value::String(Some("GetAllAny".into()))],
    )?)?
    .ok_or(Error::MethodNotFound)?;
    let create = rt.method(
        array,
        "CreateInstance",
        &[Type::Object(ty), Type::I32],
        Type::Object(array),
    )?;
    let types = required(rt.call(
        create,
        Receiver::Static,
        &[boxed(resolve(rt, ty, "System.Type")?), Value::I32(1)],
        CallMode::Invoke,
    )?)?;
    let object = Type::Object(rt.class("System", "Object")?);
    let set = rt.method(array, "SetValue", &[object, Type::I32], Type::Void)?;
    let item_ty = resolve(rt, ty, &format!("RPGSystem.{name}, Assembly-CSharp"))?;
    void(invoke(rt, set, types, &[boxed(item_ty), Value::I32(0)])?)?;
    let make = rt.method_by_arity(
        rt.class("System.Reflection", "RuntimeMethodInfo")?,
        "MakeGenericMethod",
        1,
        Some(info),
    )?;
    let closed = required(invoke(rt, make, open, &[boxed(types)])?)?;
    let call = rt.method_by_arity(
        rt.class("System.Reflection", "MethodBase")?,
        "Invoke",
        2,
        Some(object),
    )?;
    let result = required(invoke(
        rt,
        call,
        closed,
        &[boxed(instance), Value::Object(None)],
    )?)?;
    let collection = Collection::Array(result);
    let mut definitions = Vec::new();
    for i in 0..length(rt, collection, 4096)? {
        if let Some(obj) = reference(rt.element(collection, i)?)? {
            definitions.push(checked(rt, obj, data)?);
        }
    }
    if definitions.is_empty() {
        return Err(Error::FeatureFailed);
    }
    Ok(definitions)
}
