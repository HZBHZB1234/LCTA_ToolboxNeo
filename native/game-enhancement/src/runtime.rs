//! The binding owns handles, thread affinity, class checks and managed lifetimes.
//! A handle is an opaque session token, never an address to dereference in a feature.

use crate::hooks::Target;
use std::{fmt, num::NonZeroUsize, time::Duration};

macro_rules! errors {
    ($($name:ident => $code:literal),+ $(,)?) => {
        #[derive(Debug, Copy, Clone, Eq, PartialEq)]
        pub enum Error { $($name,)+ }

        impl Error {
            pub fn code(self) -> &'static str {
                match self { $(Self::$name => $code,)+ }
            }
        }
    };
}

errors! {
    ClassNotFound => "class_not_found",
    MethodNotFound => "method_not_found",
    FieldNotFound => "field_not_found",
    ClassAmbiguous => "class_ambiguous",
    MethodAmbiguous => "method_ambiguous",
    FieldAmbiguous => "field_ambiguous",
    StructuralUnavailable => "structural_unavailable",
    StructuralLimit => "structural_limit",
    AbiUnsupported => "abi_unsupported",
    FieldType => "field_type",
    InstanceType => "instance_type",
    RuntimeUnavailable => "runtime_unavailable",
    InitTimeout => "init_timeout",
    InvalidArgument => "invalid_argument",
    Unsupported => "unsupported",
    InvokeFailed => "invoke_failed",
    StateLimit => "state_limit",
    StateConflict => "state_conflict",
    HookConflict => "hook_conflict",
    HookFailed => "hook_failed",
    RestoreIncomplete => "restore_incomplete",
    DuplicateFeature => "duplicate_feature",
    FeatureFailed => "feature_failed",
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}
impl std::error::Error for Error {}
pub type Result<T> = std::result::Result<T, Error>;

macro_rules! handles {
    ($($name:ident),+) => {$(
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(pub NonZeroUsize);
    )+};
}
handles!(Class, Method, Field, Object);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Build {
    pub ga_sha256: [u8; 32],
    pub capabilities: Capabilities,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Capabilities {
    pub structural: bool,
    pub invoke: bool,
    pub direct: bool,
    pub hooks: bool,
    pub fields: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Type {
    Void,
    I8,
    I16,
    I32,
    I64,
    F32,
    Bool,
    Pointer,
    String,
    Object(Class),
    ValueType(Class),
    Bytes(usize),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Void,
    I8(i8),
    I16(i16),
    I32(i32),
    I64(i64),
    F32(f32),
    Bool(bool),
    Pointer(usize),
    String(Option<String>),
    Object(Option<Object>),
    ValueType(Class, Vec<u8>),
    Bytes(Vec<u8>),
}

impl Value {
    /// Compare the stored representation, including signed zero and NaN payloads.
    pub fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::F32(a), Self::F32(b)) => a.to_bits() == b.to_bits(),
            _ => self == other,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Receiver {
    Static,
    Instance(Object),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Slot {
    pub field: Field,
    pub on: Receiver,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Collection {
    Array(Object),
    List(Object),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallMode {
    Invoke,
    Direct,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShapeKind {
    I32,
    I64,
    F32,
    Bool,
    String,
    Object,
    ValueType,
}

/// Shape used by the cross-build locator. It deliberately carries no
/// obfuscated names: only field names/kinds and constructor parameter kinds
/// known by the game-facing feature schema.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShapeField<'a> {
    pub name: &'a str,
    pub kind: ShapeKind,
}

/// Only wait_ready may touch startup state before initialization. Implementations
/// must reject all other operations until ready. Defaults fail closed for the stub.
#[allow(unused_variables)]
pub trait Runtime: Send + Sync {
    fn wait_ready(&self, timeout: Duration) -> Result<()>;
    fn build(&self) -> Result<Build> {
        Err(Error::RuntimeUnavailable)
    }
    fn class(&self, namespace: &str, name: &str) -> Result<Class> {
        Err(Error::RuntimeUnavailable)
    }
    /// Locate a class by structural invariants when its canonical name is
    /// obfuscated in the current build. Implementations must only return a
    /// unique match and fail closed on ambiguity.
    fn locate_class(
        &self,
        namespace: &str,
        name: &str,
        fields: &[ShapeField<'_>],
        ctor: &[ShapeKind],
    ) -> Result<Class> {
        Err(Error::Unsupported)
    }
    /// Resolve the declared element class of an object/list/array field.
    fn field_target_class(&self, class: Class, name: &str) -> Result<Class> {
        Err(Error::Unsupported)
    }
    /// Declared base class of `class`, if any.
    fn base_class(&self, class: Class) -> Result<Option<Class>> {
        Err(Error::Unsupported)
    }
    /// Find a unique class with a single-argument constructor accepting
    /// `parameter`. Used for framework command wrappers whose class name is
    /// obfuscated but whose constructor signature is stable.
    fn locate_class_with_ctor_param(&self, parameter: Class) -> Result<Class> {
        Err(Error::Unsupported)
    }
    fn method(
        &self,
        class: Class,
        name: &str,
        parameters: &[Type],
        returns: Type,
    ) -> Result<Method> {
        Err(Error::RuntimeUnavailable)
    }
    /// Resolve a method by class and name with an exact physical argument count.
    /// For signatures whose full parameter type list is not enumerated (for
    /// example packet constructors). Implementations must require a unique
    /// match (otherwise `MethodAmbiguous`) and check the return type when given.
    fn method_by_arity(
        &self,
        _class: Class,
        _name: &str,
        _arguments: usize,
        _returns: Option<Type>,
    ) -> Result<Method> {
        Err(Error::Unsupported)
    }
    fn field(&self, class: Class, name: &str) -> Result<Field> {
        Err(Error::RuntimeUnavailable)
    }
    fn target(&self, method: Method) -> Result<Target> {
        Err(Error::RuntimeUnavailable)
    }
    fn read(&self, slot: Slot) -> Result<Value> {
        Err(Error::RuntimeUnavailable)
    }
    fn write(&self, slot: Slot, value: &Value) -> Result<()> {
        Err(Error::RuntimeUnavailable)
    }
    /// Serialize comparison and write on the owning thread. False or Err must
    /// leave the field untouched. Do not implement as two unsynchronized calls.
    fn compare_exchange(&self, slot: Slot, expected: &Value, next: &Value) -> Result<bool> {
        Err(Error::RuntimeUnavailable)
    }
    fn is_instance(&self, object: Object, class: Class) -> Result<bool> {
        Err(Error::RuntimeUnavailable)
    }
    fn read_string(&self, object: Object) -> Result<String> {
        Err(Error::RuntimeUnavailable)
    }
    fn new_string(&self, text: &str) -> Result<Object> {
        Err(Error::RuntimeUnavailable)
    }
    fn new_object(&self, class: Class) -> Result<Object> {
        Err(Error::RuntimeUnavailable)
    }
    fn len(&self, collection: Collection) -> Result<usize> {
        Err(Error::RuntimeUnavailable)
    }
    fn element(&self, collection: Collection, index: usize) -> Result<Value> {
        Err(Error::RuntimeUnavailable)
    }
    fn call(&self, method: Method, on: Receiver, args: &[Value], mode: CallMode) -> Result<Value> {
        Err(Error::RuntimeUnavailable)
    }
}
