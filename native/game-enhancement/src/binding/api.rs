//! Typed `il2cpp_*` C API table bound from the audited export mapping.
//!
//! Only names present in `il2cpp-api-names.txt` are used. Required entries
//! must resolve to validated executable addresses; optional entries gate
//! capabilities and stay `None` when absent so callers fail closed.
use std::collections::BTreeMap;
use std::ffi::{c_char, c_void};

pub type DomainGetFn = unsafe extern "system" fn() -> *mut c_void;
pub type DomainGetAssembliesFn =
    unsafe extern "system" fn(domain: *const c_void, size: *mut usize) -> *const *mut c_void;
pub type AssemblyGetImageFn = unsafe extern "system" fn(assembly: *const c_void) -> *mut c_void;
pub type ImageGetNameFn = unsafe extern "system" fn(image: *const c_void) -> *const c_char;
pub type ImageGetClassCountFn = unsafe extern "system" fn(image: *const c_void) -> usize;
pub type ImageGetClassFn =
    unsafe extern "system" fn(image: *const c_void, index: usize) -> *const c_void;
pub type ClassFromNameFn = unsafe extern "system" fn(
    image: *const c_void,
    namespaze: *const c_char,
    name: *const c_char,
) -> *mut c_void;
pub type ClassGetNameFn = unsafe extern "system" fn(klass: *mut c_void) -> *const c_char;
pub type ClassGetNamespaceFn = unsafe extern "system" fn(klass: *mut c_void) -> *const c_char;
pub type ClassGetParentFn = unsafe extern "system" fn(klass: *mut c_void) -> *mut c_void;
pub type ClassGetFieldsFn =
    unsafe extern "system" fn(klass: *mut c_void, iter: *mut *mut c_void) -> *mut c_void;
pub type FieldGetNameFn = unsafe extern "system" fn(field: *mut c_void) -> *const c_char;
pub type FieldGetTypeFn = unsafe extern "system" fn(field: *mut c_void) -> *const c_void;
pub type FieldGetFlagsFn = unsafe extern "system" fn(field: *mut c_void) -> i32;
pub type FieldGetOffsetFn = unsafe extern "system" fn(field: *mut c_void) -> usize;
pub type FieldGetValueFn =
    unsafe extern "system" fn(obj: *mut c_void, field: *mut c_void, value: *mut c_void);
pub type FieldSetValueFn =
    unsafe extern "system" fn(obj: *mut c_void, field: *mut c_void, value: *mut c_void);
pub type FieldStaticValueFn =
    unsafe extern "system" fn(field: *mut c_void, value: *mut c_void);
pub type ClassGetFieldFromNameFn =
    unsafe extern "system" fn(klass: *mut c_void, name: *const c_char) -> *mut c_void;
pub type ClassGetMethodsFn =
    unsafe extern "system" fn(klass: *mut c_void, iter: *mut *mut c_void) -> *const c_void;
pub type MethodGetNameFn = unsafe extern "system" fn(method: *const c_void) -> *const c_char;
pub type MethodGetParamCountFn = unsafe extern "system" fn(method: *const c_void) -> u32;
pub type MethodGetParamFn =
    unsafe extern "system" fn(method: *const c_void, index: u32) -> *const c_void;
pub type MethodGetReturnTypeFn =
    unsafe extern "system" fn(method: *const c_void) -> *const c_void;
pub type MethodGetFlagsFn =
    unsafe extern "system" fn(method: *const c_void, iflags: *mut u32) -> u32;
pub type MethodGetClassFn = unsafe extern "system" fn(method: *const c_void) -> *mut c_void;
pub type TypeGetTypeFn = unsafe extern "system" fn(ty: *const c_void) -> i32;
pub type TypeIsByrefFn = unsafe extern "system" fn(ty: *const c_void) -> u8;
pub type ClassFromTypeFn = unsafe extern "system" fn(ty: *const c_void) -> *mut c_void;
pub type ObjectGetClassFn = unsafe extern "system" fn(obj: *mut c_void) -> *mut c_void;
pub type ClassIsAssignableFn =
    unsafe extern "system" fn(klass: *mut c_void, oklass: *mut c_void) -> u8;
pub type ClassValueSizeFn = unsafe extern "system" fn(klass: *mut c_void, align: *mut u32) -> i32;
pub type ClassInstanceSizeFn = unsafe extern "system" fn(klass: *mut c_void) -> i32;
pub type ClassIsValuetypeFn = unsafe extern "system" fn(klass: *const c_void) -> u8;
pub type ClassIsBlittableFn = unsafe extern "system" fn(klass: *const c_void) -> u8;
pub type ClassGetRankFn = unsafe extern "system" fn(klass: *const c_void) -> i32;
pub type ClassGetElementClassFn = unsafe extern "system" fn(klass: *mut c_void) -> *mut c_void;
pub type ClassGetTypeFn = unsafe extern "system" fn(klass: *mut c_void) -> *const c_void;
pub type ArrayLengthFn = unsafe extern "system" fn(array: *mut c_void) -> u32;
pub type ArrayHeaderSizeFn = unsafe extern "system" fn() -> u32;
pub type ArrayElementSizeFn = unsafe extern "system" fn(array_class: *const c_void) -> i32;
pub type ObjectNewFn = unsafe extern "system" fn(klass: *const c_void) -> *mut c_void;
pub type ObjectUnboxFn = unsafe extern "system" fn(obj: *mut c_void) -> *mut c_void;
pub type RuntimeObjectInitFn = unsafe extern "system" fn(obj: *mut c_void);
pub type RuntimeObjectInitExcFn =
    unsafe extern "system" fn(obj: *mut c_void, exc: *mut *mut c_void);
pub type StringNewFn = unsafe extern "system" fn(text: *const c_char) -> *mut c_void;
pub type StringLengthFn = unsafe extern "system" fn(text: *mut c_void) -> i32;
pub type StringCharsFn = unsafe extern "system" fn(text: *mut c_void) -> *const u16;
pub type RuntimeInvokeFn = unsafe extern "system" fn(
    method: *const c_void,
    obj: *mut c_void,
    params: *mut *mut c_void,
    exc: *mut *mut c_void,
) -> *mut c_void;
pub type GcHandleNewFn = unsafe extern "system" fn(obj: *mut c_void, pinned: u8) -> u32;
pub type GcHandleFreeFn = unsafe extern "system" fn(handle: u32);
pub type GcHandleGetTargetFn = unsafe extern "system" fn(handle: u32) -> *mut c_void;
pub type ThreadCurrentFn = unsafe extern "system" fn() -> *mut c_void;
pub type ThreadAttachFn = unsafe extern "system" fn(domain: *mut c_void) -> *mut c_void;
pub type InitFn = unsafe extern "system" fn(name: *const c_char);
pub type InitUtf16Fn = unsafe extern "system" fn(name: *const u16);
pub type ShutdownFn = unsafe extern "system" fn();
pub type FreeFn = unsafe extern "system" fn(ptr: *mut c_void);

/// Names that must bind for the runtime to be usable at all.
pub const REQUIRED: &[&str] = &[
    "il2cpp_domain_get",
    "il2cpp_domain_get_assemblies",
    "il2cpp_assembly_get_image",
    "il2cpp_image_get_name",
    "il2cpp_class_from_name",
    "il2cpp_class_get_fields",
    "il2cpp_field_get_name",
    "il2cpp_field_get_type",
    "il2cpp_class_get_field_from_name",
    "il2cpp_class_get_name",
    "il2cpp_class_get_namespace",
    "il2cpp_class_get_parent",
    "il2cpp_class_get_methods",
    "il2cpp_method_get_name",
    "il2cpp_method_get_param_count",
    "il2cpp_method_get_param",
    "il2cpp_method_get_return_type",
    "il2cpp_method_get_flags",
    "il2cpp_method_get_class",
    "il2cpp_type_get_type",
    "il2cpp_class_from_il2cpp_type",
    "il2cpp_object_get_class",
    "il2cpp_class_is_assignable_from",
    "il2cpp_class_value_size",
    "il2cpp_class_is_valuetype",
    "il2cpp_class_is_blittable",
    "il2cpp_thread_current",
    "il2cpp_thread_attach",
    "il2cpp_field_get_flags",
];

/// Optional names grouped by the capability they enable (documentation and
/// tests check that every one exists in the canonical baseline).
pub const OPTIONAL: &[&str] = &[
    "il2cpp_init",
    "il2cpp_init_utf16",
    "il2cpp_shutdown",
    "il2cpp_image_get_class_count",
    "il2cpp_image_get_class",
    "il2cpp_class_get_type",
    "il2cpp_class_get_rank",
    "il2cpp_class_get_element_class",
    "il2cpp_class_instance_size",
    "il2cpp_class_from_type",
    "il2cpp_field_get_offset",
    "il2cpp_field_get_value",
    "il2cpp_field_set_value",
    "il2cpp_field_static_get_value",
    "il2cpp_field_static_set_value",
    "il2cpp_gc_wbarrier_set_field",
    "il2cpp_object_new",
    "il2cpp_object_unbox",
    "il2cpp_runtime_object_init",
    "il2cpp_runtime_object_init_exception",
    "il2cpp_string_new",
    "il2cpp_string_length",
    "il2cpp_string_chars",
    "il2cpp_runtime_invoke",
    "il2cpp_gchandle_new",
    "il2cpp_gchandle_free",
    "il2cpp_gchandle_get_target",
    "il2cpp_array_length",
    "il2cpp_array_object_header_size",
    "il2cpp_array_element_size",
    "il2cpp_type_is_byref",
    "il2cpp_free",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ApiError {
    Missing(String),
    ZeroAddress(String),
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Missing(name) => write!(f, "required export missing: {name}"),
            Self::ZeroAddress(name) => write!(f, "export has null address: {name}"),
        }
    }
}
impl std::error::Error for ApiError {}

fn lookup(map: &BTreeMap<String, usize>, name: &str) -> Result<Option<usize>, ApiError> {
    match map.get(name) {
        Some(&0) => Err(ApiError::ZeroAddress(name.to_owned())),
        Some(&addr) => Ok(Some(addr)),
        None => Ok(None),
    }
}

fn required<T: Copy>(map: &BTreeMap<String, usize>, name: &str) -> Result<T, ApiError> {
    let addr = lookup(map, name)?.ok_or_else(|| ApiError::Missing(name.to_owned()))?;
    // SAFETY: callers only pass addresses produced by the audited export
    // resolver; the canonical name fixes the physical C signature.
    Ok(unsafe { std::mem::transmute_copy(&addr) })
}

fn optional<T: Copy>(map: &BTreeMap<String, usize>, name: &str) -> Result<Option<T>, ApiError> {
    match lookup(map, name)? {
        Some(addr) => Ok(Some(unsafe { std::mem::transmute_copy(&addr) })),
        None => Ok(None),
    }
}

#[derive(Clone, Copy)]
pub struct Il2CppApi {
    pub domain_get: DomainGetFn,
    pub domain_get_assemblies: DomainGetAssembliesFn,
    pub assembly_get_image: AssemblyGetImageFn,
    pub image_get_name: ImageGetNameFn,
    pub class_from_name: ClassFromNameFn,
    pub class_get_fields: ClassGetFieldsFn,
    pub field_get_name: FieldGetNameFn,
    pub field_get_type: FieldGetTypeFn,
    pub field_get_flags: FieldGetFlagsFn,
    pub class_get_field_from_name: ClassGetFieldFromNameFn,
    pub class_get_name: ClassGetNameFn,
    pub class_get_namespace: ClassGetNamespaceFn,
    pub class_get_parent: ClassGetParentFn,
    pub class_get_methods: ClassGetMethodsFn,
    pub method_get_name: MethodGetNameFn,
    pub method_get_param_count: MethodGetParamCountFn,
    pub method_get_param: MethodGetParamFn,
    pub method_get_return_type: MethodGetReturnTypeFn,
    pub method_get_flags: MethodGetFlagsFn,
    pub method_get_class: MethodGetClassFn,
    pub type_get_type: TypeGetTypeFn,
    pub type_is_byref: Option<TypeIsByrefFn>,
    pub class_from_il2cpp_type: ClassFromTypeFn,
    pub object_get_class: ObjectGetClassFn,
    pub class_is_assignable_from: ClassIsAssignableFn,
    pub class_value_size: ClassValueSizeFn,
    pub class_is_valuetype: ClassIsValuetypeFn,
    pub class_is_blittable: ClassIsBlittableFn,
    pub thread_current: ThreadCurrentFn,
    pub thread_attach: ThreadAttachFn,

    pub init: Option<InitFn>,
    pub init_utf16: Option<InitUtf16Fn>,
    pub shutdown: Option<ShutdownFn>,
    pub image_get_class_count: Option<ImageGetClassCountFn>,
    pub image_get_class: Option<ImageGetClassFn>,
    pub class_get_type: Option<ClassGetTypeFn>,
    pub class_get_rank: Option<ClassGetRankFn>,
    pub class_get_element_class: Option<ClassGetElementClassFn>,
    pub class_instance_size: Option<ClassInstanceSizeFn>,
    pub class_from_type: Option<ClassFromTypeFn>,
    pub field_get_offset: Option<FieldGetOffsetFn>,
    pub field_get_value: Option<FieldGetValueFn>,
    pub field_set_value: Option<FieldSetValueFn>,
    pub field_static_get_value: Option<FieldStaticValueFn>,
    pub field_static_set_value: Option<FieldStaticValueFn>,
    pub gc_wbarrier_set_field: Option<FieldSetValueFn>,
    pub object_new: Option<ObjectNewFn>,
    pub object_unbox: Option<ObjectUnboxFn>,
    pub runtime_object_init: Option<RuntimeObjectInitFn>,
    pub runtime_object_init_exception: Option<RuntimeObjectInitExcFn>,
    pub string_new: Option<StringNewFn>,
    pub string_length: Option<StringLengthFn>,
    pub string_chars: Option<StringCharsFn>,
    pub runtime_invoke: Option<RuntimeInvokeFn>,
    pub gchandle_new: Option<GcHandleNewFn>,
    pub gchandle_free: Option<GcHandleFreeFn>,
    pub gchandle_get_target: Option<GcHandleGetTargetFn>,
    pub array_length: Option<ArrayLengthFn>,
    pub array_object_header_size: Option<ArrayHeaderSizeFn>,
    pub array_element_size: Option<ArrayElementSizeFn>,
    pub free: Option<FreeFn>,
}

impl Il2CppApi {
    pub fn bind(map: &BTreeMap<String, usize>) -> Result<Self, ApiError> {
        Ok(Self {
            domain_get: required(map, "il2cpp_domain_get")?,
            domain_get_assemblies: required(map, "il2cpp_domain_get_assemblies")?,
            assembly_get_image: required(map, "il2cpp_assembly_get_image")?,
            image_get_name: required(map, "il2cpp_image_get_name")?,
            class_from_name: required(map, "il2cpp_class_from_name")?,
            class_get_fields: required(map, "il2cpp_class_get_fields")?,
            field_get_name: required(map, "il2cpp_field_get_name")?,
            field_get_type: required(map, "il2cpp_field_get_type")?,
            field_get_flags: required(map, "il2cpp_field_get_flags")?,
            class_get_field_from_name: required(map, "il2cpp_class_get_field_from_name")?,
            class_get_name: required(map, "il2cpp_class_get_name")?,
            class_get_namespace: required(map, "il2cpp_class_get_namespace")?,
            class_get_parent: required(map, "il2cpp_class_get_parent")?,
            class_get_methods: required(map, "il2cpp_class_get_methods")?,
            method_get_name: required(map, "il2cpp_method_get_name")?,
            method_get_param_count: required(map, "il2cpp_method_get_param_count")?,
            method_get_param: required(map, "il2cpp_method_get_param")?,
            method_get_return_type: required(map, "il2cpp_method_get_return_type")?,
            method_get_flags: required(map, "il2cpp_method_get_flags")?,
            method_get_class: required(map, "il2cpp_method_get_class")?,
            type_get_type: required(map, "il2cpp_type_get_type")?,
            type_is_byref: optional(map, "il2cpp_type_is_byref")?,
            class_from_il2cpp_type: required(map, "il2cpp_class_from_il2cpp_type")?,
            object_get_class: required(map, "il2cpp_object_get_class")?,
            class_is_assignable_from: required(map, "il2cpp_class_is_assignable_from")?,
            class_value_size: required(map, "il2cpp_class_value_size")?,
            class_is_valuetype: required(map, "il2cpp_class_is_valuetype")?,
            class_is_blittable: required(map, "il2cpp_class_is_blittable")?,
            thread_current: required(map, "il2cpp_thread_current")?,
            thread_attach: required(map, "il2cpp_thread_attach")?,
            init: optional(map, "il2cpp_init")?,
            init_utf16: optional(map, "il2cpp_init_utf16")?,
            shutdown: optional(map, "il2cpp_shutdown")?,
            image_get_class_count: optional(map, "il2cpp_image_get_class_count")?,
            image_get_class: optional(map, "il2cpp_image_get_class")?,
            class_get_type: optional(map, "il2cpp_class_get_type")?,
            class_get_rank: optional(map, "il2cpp_class_get_rank")?,
            class_get_element_class: optional(map, "il2cpp_class_get_element_class")?,
            class_instance_size: optional(map, "il2cpp_class_instance_size")?,
            class_from_type: optional(map, "il2cpp_class_from_type")?,
            field_get_offset: optional(map, "il2cpp_field_get_offset")?,
            field_get_value: optional(map, "il2cpp_field_get_value")?,
            field_set_value: optional(map, "il2cpp_field_set_value")?,
            field_static_get_value: optional(map, "il2cpp_field_static_get_value")?,
            field_static_set_value: optional(map, "il2cpp_field_static_set_value")?,
            gc_wbarrier_set_field: optional(map, "il2cpp_gc_wbarrier_set_field")?,
            object_new: optional(map, "il2cpp_object_new")?,
            object_unbox: optional(map, "il2cpp_object_unbox")?,
            runtime_object_init: optional(map, "il2cpp_runtime_object_init")?,
            runtime_object_init_exception: optional(map, "il2cpp_runtime_object_init_exception")?,
            string_new: optional(map, "il2cpp_string_new")?,
            string_length: optional(map, "il2cpp_string_length")?,
            string_chars: optional(map, "il2cpp_string_chars")?,
            runtime_invoke: optional(map, "il2cpp_runtime_invoke")?,
            gchandle_new: optional(map, "il2cpp_gchandle_new")?,
            gchandle_free: optional(map, "il2cpp_gchandle_free")?,
            gchandle_get_target: optional(map, "il2cpp_gchandle_get_target")?,
            array_length: optional(map, "il2cpp_array_length")?,
            array_object_header_size: optional(map, "il2cpp_array_object_header_size")?,
            array_element_size: optional(map, "il2cpp_array_element_size")?,
            free: optional(map, "il2cpp_free")?,
        })
    }

    pub fn has_callable_init(&self) -> bool {
        self.init.is_some() || self.init_utf16.is_some()
    }

    pub fn structural_available(&self) -> bool {
        self.image_get_class_count.is_some()
            && self.image_get_class.is_some()
            && self.class_get_type.is_some()
            && self.class_get_element_class.is_some()
    }

    pub fn fields_available(&self) -> bool {
        self.field_get_value.is_some()
            && self.field_set_value.is_some()
            && self.field_static_get_value.is_some()
            && self.field_static_set_value.is_some()
            && self.gchandle_new.is_some()
            && self.gchandle_free.is_some()
            && self.string_new.is_some()
            && self.string_length.is_some()
            && self.string_chars.is_some()
    }

    pub fn invoke_available(&self) -> bool {
        self.runtime_invoke.is_some() && self.object_unbox.is_some() && self.fields_available()
    }

    pub fn collections_available(&self) -> bool {
        self.array_length.is_some()
            && self.array_object_header_size.is_some()
            && self.class_get_type.is_some()
            && self.class_get_element_class.is_some()
            && self.fields_available()
    }

    pub fn capabilities(&self) -> crate::runtime::Capabilities {
        crate::runtime::Capabilities {
            structural: self.structural_available(),
            invoke: self.invoke_available(),
            direct: true,
            hooks: true,
            fields: self.fields_available(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_declared_name_is_in_the_canonical_baseline() {
        let baseline = crate::binding::exports::canonical_names().unwrap();
        for name in REQUIRED.iter().chain(OPTIONAL) {
            assert!(
                baseline.iter().any(|n| n == name),
                "{name} is not in il2cpp-api-names.txt"
            );
        }
    }
}

#[cfg(test)]
pub(super) fn test_api() -> Il2CppApi {
    let mut map = BTreeMap::new();
    for name in REQUIRED.iter().chain(OPTIONAL.iter()) {
        map.insert((*name).to_string(), 1usize);
    }
    Il2CppApi::bind(&map).expect("dummy test api table")
}
