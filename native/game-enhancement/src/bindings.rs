//! Binding of the real `il2cpp_*` C API from the resolved export names.
//!
//! Both the canonical name -> actual export name mapping and every resolved
//! address are validated before any function pointer is stored. A failure
//! reports the specific canonical name and reason instead of panicking.
#![cfg(windows)]
use neo_game_enhancement::resolve::{canonical_names, Strategy};
use std::collections::BTreeMap;
use std::ffi::{c_char, c_void};

pub type DomainGetFn = unsafe extern "system" fn() -> *mut c_void;
pub type DomainGetAssembliesFn =
    unsafe extern "system" fn(domain: *mut c_void, count: *mut usize) -> *const *mut c_void;
pub type AssemblyGetImageFn = unsafe extern "system" fn(assembly: *const c_void) -> *mut c_void;
pub type ClassFromNameFn = unsafe extern "system" fn(
    image: *mut c_void,
    namespace: *const c_char,
    name: *const c_char,
) -> *mut c_void;
pub type ClassGetMethodFromNameFn = unsafe extern "system" fn(
    klass: *mut c_void,
    name: *const c_char,
    args_count: i32,
) -> *mut c_void;
pub type MethodGetParamCountFn = unsafe extern "system" fn(method: *const c_void) -> u32;
pub type MethodGetParamFn =
    unsafe extern "system" fn(method: *const c_void, index: u32) -> *const c_void;
pub type MethodGetReturnTypeFn = unsafe extern "system" fn(method: *const c_void) -> *const c_void;
pub type MethodGetNameFn = unsafe extern "system" fn(method: *const c_void) -> *const c_char;
pub type TypeGetTypeFn = unsafe extern "system" fn(ty: *const c_void) -> i32;
pub type ClassGetFieldFromNameFn =
    unsafe extern "system" fn(klass: *mut c_void, name: *const c_char) -> *mut c_void;
pub type FieldGetOffsetFn = unsafe extern "system" fn(field: *mut c_void) -> usize;
pub type FieldGetTypeFn = unsafe extern "system" fn(field: *mut c_void) -> *const c_void;
pub type ClassGetNameFn = unsafe extern "system" fn(klass: *mut c_void) -> *const c_char;
pub type ClassGetNamespaceFn = unsafe extern "system" fn(klass: *mut c_void) -> *const c_char;
pub type ClassGetParentFn = unsafe extern "system" fn(klass: *mut c_void) -> *mut c_void;
pub type ClassGetMethodsFn =
    unsafe extern "system" fn(klass: *mut c_void, iter: *mut *mut c_void) -> *mut c_void;
pub type ClassGetFieldsFn =
    unsafe extern "system" fn(klass: *mut c_void, iter: *mut *mut c_void) -> *mut c_void;
pub type ObjectGetClassFn = unsafe extern "system" fn(object: *mut c_void) -> *mut c_void;
pub type FreeFn = unsafe extern "system" fn(ptr: *mut c_void);
pub type InitFn = unsafe extern "system" fn(domain_name: *const c_char);
pub type InitUtf16Fn = unsafe extern "system" fn(domain_name: *const u16);
pub type ShutdownFn = unsafe extern "system" fn();
pub type ObjectNewFn = unsafe extern "system" fn(klass: *mut c_void) -> *mut c_void;
pub type StringNewFn = unsafe extern "system" fn(text: *const c_char) -> *mut c_void;
pub type StringCharsFn = unsafe extern "system" fn(text: *mut c_void) -> *const u16;
pub type StringLengthFn = unsafe extern "system" fn(text: *mut c_void) -> u32;
pub type ArrayLengthFn = unsafe extern "system" fn(array: *mut c_void) -> u32;
pub type ArrayElementSizeFn = unsafe extern "system" fn(klass: *mut c_void) -> u32;
pub type ArrayNewFn = unsafe extern "system" fn(klass: *mut c_void, length: usize) -> *mut c_void;
pub type ArrayClassGetFn = unsafe extern "system" fn(klass: *mut c_void, rank: u32) -> *mut c_void;
pub type ThreadAttachFn = unsafe extern "system" fn(domain: *mut c_void) -> *mut c_void;
pub type StaticReadFn = unsafe extern "system" fn(*mut c_void, *mut c_void);
pub type UnaryFn = unsafe extern "system" fn(*mut c_void) -> *mut c_void;
pub type ThreadDetachFn = unsafe extern "system" fn(*mut c_void);
pub type ByRefFn = unsafe extern "system" fn(*const c_void) -> bool;
pub type ThreadCurrentFn = unsafe extern "system" fn() -> *mut c_void;
pub type RuntimeInvokeFn = unsafe extern "system" fn(
    method: *mut c_void,
    object: *mut c_void,
    params: *mut *mut c_void,
    exception: *mut *mut c_void,
) -> *mut c_void;
pub type ResolveIcallFn = unsafe extern "system" fn(name: *const c_char) -> *mut c_void;
pub type ImageGetNameFn = unsafe extern "system" fn(image: *mut c_void) -> *const c_char;
pub type ImageGetClassCountFn = unsafe extern "system" fn(image: *mut c_void) -> u32;
pub type ImageGetClassFn = unsafe extern "system" fn(image: *mut c_void, index: u32) -> *mut c_void;
pub type MethodGetFlagsFn =
    unsafe extern "system" fn(method: *const c_void, flags: *mut u32) -> u32;
pub type FieldGetNameFn = unsafe extern "system" fn(field: *mut c_void) -> *const c_char;
pub type ClassInstanceSizeFn = unsafe extern "system" fn(klass: *mut c_void) -> u32;
pub type ClassIsValuetypeFn = unsafe extern "system" fn(klass: *mut c_void) -> u32;

pub const REQUIRED_EXPORTS: &[&str] = &[
    "il2cpp_domain_get",
    "il2cpp_domain_get_assemblies",
    "il2cpp_assembly_get_image",
    "il2cpp_class_from_name",
    "il2cpp_class_get_method_from_name",
    "il2cpp_method_get_param_count",
    "il2cpp_method_get_param",
    "il2cpp_method_get_return_type",
    "il2cpp_method_get_name",
    "il2cpp_type_get_type",
    "il2cpp_class_get_field_from_name",
    "il2cpp_field_get_offset",
    "il2cpp_field_get_type",
    "il2cpp_class_get_name",
    "il2cpp_class_get_namespace",
    "il2cpp_class_get_parent",
    "il2cpp_class_get_methods",
    "il2cpp_object_get_class",
    "il2cpp_free",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportError {
    Missing,
    Forwarded,
    NotExecutable,
    Invalid(&'static str),
}

pub trait ExportResolver {
    fn resolve(&self, actual_name: &str) -> Result<usize, ExportError>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BindError {
    MappingMissing {
        canonical: String,
    },
    MappingInvalid {
        canonical: String,
        actual: String,
        reason: ExportError,
    },
    NoInitExport,
}

impl BindError {
    pub fn code(&self) -> &'static str {
        match self {
            BindError::MappingMissing { .. } => "mapping_missing",
            BindError::MappingInvalid { reason, .. } => match reason {
                ExportError::Missing => "export_missing",
                ExportError::Forwarded => "export_forwarded",
                ExportError::NotExecutable => "export_not_executable",
                ExportError::Invalid(_) => "export_invalid",
            },
            BindError::NoInitExport => "init_export_missing",
        }
    }
    pub fn name(&self) -> &str {
        match self {
            BindError::MappingMissing { canonical } => canonical,
            BindError::MappingInvalid { canonical, .. } => canonical,
            BindError::NoInitExport => "il2cpp_init",
        }
    }
}

impl std::fmt::Display for BindError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BindError::MappingMissing { canonical } => {
                write!(f, "mapping missing for {canonical}")
            }
            BindError::MappingInvalid {
                canonical,
                actual,
                reason,
            } => write!(f, "invalid export {canonical}->{actual}: {reason:?}"),
            BindError::NoInitExport => write!(f, "neither il2cpp_init nor il2cpp_init_utf16 bound"),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Il2CppApi {
    pub domain_get: DomainGetFn,
    pub domain_get_assemblies: DomainGetAssembliesFn,
    pub assembly_get_image: AssemblyGetImageFn,
    pub class_from_name: ClassFromNameFn,
    pub class_get_method_from_name: ClassGetMethodFromNameFn,
    pub method_get_param_count: MethodGetParamCountFn,
    pub method_get_param: MethodGetParamFn,
    pub method_get_return_type: MethodGetReturnTypeFn,
    pub method_get_name: MethodGetNameFn,
    pub type_get_type: TypeGetTypeFn,
    pub class_get_field_from_name: ClassGetFieldFromNameFn,
    pub field_get_offset: FieldGetOffsetFn,
    pub field_get_type: FieldGetTypeFn,
    pub class_get_name: ClassGetNameFn,
    pub class_get_namespace: ClassGetNamespaceFn,
    pub class_get_parent: ClassGetParentFn,
    pub class_get_methods: ClassGetMethodsFn,
    pub object_get_class: ObjectGetClassFn,
    pub free: FreeFn,
    pub init: Option<InitFn>,
    pub init_utf16: Option<InitUtf16Fn>,
    pub shutdown: Option<ShutdownFn>,
    pub object_new: Option<ObjectNewFn>,
    pub string_new: Option<StringNewFn>,
    pub string_chars: Option<StringCharsFn>,
    pub string_length: Option<StringLengthFn>,
    pub array_length: Option<ArrayLengthFn>,
    pub array_element_size: Option<ArrayElementSizeFn>,
    pub array_new: Option<ArrayNewFn>,
    pub array_class_get: Option<ArrayClassGetFn>,
    pub thread_attach: Option<ThreadAttachFn>,
    pub field_static_get_value: Option<StaticReadFn>,
    pub class_from_system_type: Option<UnaryFn>,
    pub thread_detach: Option<ThreadDetachFn>,
    pub class_get_type: Option<UnaryFn>,
    pub type_get_object: Option<UnaryFn>,
    pub object_unbox: Option<UnaryFn>,
    pub type_is_byref: Option<ByRefFn>,
    pub thread_current: Option<ThreadCurrentFn>,
    pub runtime_invoke: Option<RuntimeInvokeFn>,
    pub resolve_icall: Option<ResolveIcallFn>,
    pub class_get_fields: Option<ClassGetFieldsFn>,
    pub field_get_name: Option<FieldGetNameFn>,
    pub method_get_flags: Option<MethodGetFlagsFn>,
    pub image_get_name: Option<ImageGetNameFn>,
    pub image_get_class_count: Option<ImageGetClassCountFn>,
    pub image_get_class: Option<ImageGetClassFn>,
    pub class_instance_size: Option<ClassInstanceSizeFn>,
    pub class_is_valuetype: Option<ClassIsValuetypeFn>,
}

impl Il2CppApi {
    pub fn has_callable_init(&self) -> bool {
        self.init.is_some() || self.init_utf16.is_some()
    }

    pub fn bind(
        mapping: &BTreeMap<String, String>,
        resolver: &dyn ExportResolver,
    ) -> Result<Self, BindError> {
        let mut api = Self::bind_required(mapping, resolver)?;
        api.init = bind_optional::<InitFn>(mapping, resolver, "il2cpp_init")?;
        api.init_utf16 = bind_optional::<InitUtf16Fn>(mapping, resolver, "il2cpp_init_utf16")?;
        api.shutdown = bind_optional::<ShutdownFn>(mapping, resolver, "il2cpp_shutdown")?;
        api.object_new = bind_optional::<ObjectNewFn>(mapping, resolver, "il2cpp_object_new")?;
        api.string_new = bind_optional::<StringNewFn>(mapping, resolver, "il2cpp_string_new")?;
        api.string_chars =
            bind_optional::<StringCharsFn>(mapping, resolver, "il2cpp_string_chars")?;
        api.string_length =
            bind_optional::<StringLengthFn>(mapping, resolver, "il2cpp_string_length")?;
        api.array_length =
            bind_optional::<ArrayLengthFn>(mapping, resolver, "il2cpp_array_length")?;
        api.array_element_size =
            bind_optional::<ArrayElementSizeFn>(mapping, resolver, "il2cpp_array_element_size")?;
        api.array_new = bind_optional::<ArrayNewFn>(mapping, resolver, "il2cpp_array_new")?;
        api.array_class_get =
            bind_optional::<ArrayClassGetFn>(mapping, resolver, "il2cpp_array_class_get")?;
        api.thread_attach =
            bind_optional::<ThreadAttachFn>(mapping, resolver, "il2cpp_thread_attach")?;
        api.field_static_get_value =
            bind_optional(mapping, resolver, "il2cpp_field_static_get_value")?;
        api.class_from_system_type =
            bind_optional(mapping, resolver, "il2cpp_class_from_system_type")?;
        api.thread_detach = bind_optional(mapping, resolver, "il2cpp_thread_detach")?;
        api.class_get_type = bind_optional(mapping, resolver, "il2cpp_class_get_type")?;
        api.type_get_object = bind_optional(mapping, resolver, "il2cpp_type_get_object")?;
        api.object_unbox = bind_optional(mapping, resolver, "il2cpp_object_unbox")?;
        api.type_is_byref = bind_optional(mapping, resolver, "il2cpp_type_is_byref")?;
        api.thread_current =
            bind_optional::<ThreadCurrentFn>(mapping, resolver, "il2cpp_thread_current")?;
        api.runtime_invoke =
            bind_optional::<RuntimeInvokeFn>(mapping, resolver, "il2cpp_runtime_invoke")?;
        api.resolve_icall =
            bind_optional::<ResolveIcallFn>(mapping, resolver, "il2cpp_resolve_icall")?;
        api.class_get_fields =
            bind_optional::<ClassGetFieldsFn>(mapping, resolver, "il2cpp_class_get_fields")?;
        api.field_get_name =
            bind_optional::<FieldGetNameFn>(mapping, resolver, "il2cpp_field_get_name")?;
        api.method_get_flags =
            bind_optional::<MethodGetFlagsFn>(mapping, resolver, "il2cpp_method_get_flags")?;
        api.image_get_name =
            bind_optional::<ImageGetNameFn>(mapping, resolver, "il2cpp_image_get_name")?;
        api.image_get_class_count = bind_optional::<ImageGetClassCountFn>(
            mapping,
            resolver,
            "il2cpp_image_get_class_count",
        )?;
        api.image_get_class =
            bind_optional::<ImageGetClassFn>(mapping, resolver, "il2cpp_image_get_class")?;
        api.class_instance_size =
            bind_optional::<ClassInstanceSizeFn>(mapping, resolver, "il2cpp_class_instance_size")?;
        api.class_is_valuetype =
            bind_optional::<ClassIsValuetypeFn>(mapping, resolver, "il2cpp_class_is_valuetype")?;
        Ok(api)
    }

    fn bind_required(
        mapping: &BTreeMap<String, String>,
        resolver: &dyn ExportResolver,
    ) -> Result<Self, BindError> {
        // Fill the non-optional fields through a temporary option-based
        // binder, then unwrap after every required export succeeded.
        let domain_get = req::<DomainGetFn>(mapping, resolver, "il2cpp_domain_get")?;
        let domain_get_assemblies =
            req::<DomainGetAssembliesFn>(mapping, resolver, "il2cpp_domain_get_assemblies")?;
        let assembly_get_image =
            req::<AssemblyGetImageFn>(mapping, resolver, "il2cpp_assembly_get_image")?;
        let class_from_name = req::<ClassFromNameFn>(mapping, resolver, "il2cpp_class_from_name")?;
        let class_get_method_from_name = req::<ClassGetMethodFromNameFn>(
            mapping,
            resolver,
            "il2cpp_class_get_method_from_name",
        )?;
        let method_get_param_count =
            req::<MethodGetParamCountFn>(mapping, resolver, "il2cpp_method_get_param_count")?;
        let method_get_param =
            req::<MethodGetParamFn>(mapping, resolver, "il2cpp_method_get_param")?;
        let method_get_return_type =
            req::<MethodGetReturnTypeFn>(mapping, resolver, "il2cpp_method_get_return_type")?;
        let method_get_name = req::<MethodGetNameFn>(mapping, resolver, "il2cpp_method_get_name")?;
        let type_get_type = req::<TypeGetTypeFn>(mapping, resolver, "il2cpp_type_get_type")?;
        let class_get_field_from_name =
            req::<ClassGetFieldFromNameFn>(mapping, resolver, "il2cpp_class_get_field_from_name")?;
        let field_get_offset =
            req::<FieldGetOffsetFn>(mapping, resolver, "il2cpp_field_get_offset")?;
        let field_get_type = req::<FieldGetTypeFn>(mapping, resolver, "il2cpp_field_get_type")?;
        let class_get_name = req::<ClassGetNameFn>(mapping, resolver, "il2cpp_class_get_name")?;
        let class_get_namespace =
            req::<ClassGetNamespaceFn>(mapping, resolver, "il2cpp_class_get_namespace")?;
        let class_get_parent =
            req::<ClassGetParentFn>(mapping, resolver, "il2cpp_class_get_parent")?;
        let class_get_methods =
            req::<ClassGetMethodsFn>(mapping, resolver, "il2cpp_class_get_methods")?;
        let object_get_class =
            req::<ObjectGetClassFn>(mapping, resolver, "il2cpp_object_get_class")?;
        let free = req::<FreeFn>(mapping, resolver, "il2cpp_free")?;
        Ok(Self {
            domain_get,
            domain_get_assemblies,
            assembly_get_image,
            class_from_name,
            class_get_method_from_name,
            method_get_param_count,
            method_get_param,
            method_get_return_type,
            method_get_name,
            type_get_type,
            class_get_field_from_name,
            field_get_offset,
            field_get_type,
            class_get_name,
            class_get_namespace,
            class_get_parent,
            class_get_methods,
            object_get_class,
            free,
            init: None,
            init_utf16: None,
            shutdown: None,
            object_new: None,
            string_new: None,
            string_chars: None,
            string_length: None,
            array_length: None,
            array_element_size: None,
            array_new: None,
            array_class_get: None,
            thread_attach: None,
            field_static_get_value: None,
            class_from_system_type: None,
            thread_detach: None,
            class_get_type: None,
            type_get_object: None,
            object_unbox: None,
            type_is_byref: None,
            thread_current: None,
            runtime_invoke: None,
            resolve_icall: None,
            class_get_fields: None,
            field_get_name: None,
            method_get_flags: None,
            image_get_name: None,
            image_get_class_count: None,
            image_get_class: None,
            class_instance_size: None,
            class_is_valuetype: None,
        })
    }

    /// A build mapping must describe the known standard interface baseline
    /// and at least one init entry point.
    pub fn validate_mapping(mapping: &BTreeMap<String, String>) -> Result<(), String> {
        let canonical = canonical_names();
        if mapping.len() > canonical.len() {
            return Err("mapping larger than canonical baseline".into());
        }
        for key in mapping.keys() {
            if !canonical.iter().any(|name| name == key) {
                return Err(format!("unknown canonical export name: {key}"));
            }
        }
        if !mapping.contains_key("il2cpp_init") && !mapping.contains_key("il2cpp_init_utf16") {
            return Err("mapping lacks an init export".into());
        }
        Ok(())
    }
}

fn bind_address<T: Copy>(
    mapping: &BTreeMap<String, String>,
    resolver: &dyn ExportResolver,
    canonical: &str,
) -> Result<Option<T>, BindError> {
    let Some(actual) = mapping.get(canonical) else {
        return Ok(None);
    };
    let addr = resolver
        .resolve(actual)
        .map_err(|reason| BindError::MappingInvalid {
            canonical: canonical.to_string(),
            actual: actual.clone(),
            reason,
        })?;
    if addr == 0 {
        return Err(BindError::MappingInvalid {
            canonical: canonical.to_string(),
            actual: actual.clone(),
            reason: ExportError::Invalid("null address"),
        });
    }
    let ptr: T = unsafe { std::mem::transmute_copy(&addr) };
    Ok(Some(ptr))
}

fn req<T: Copy>(
    mapping: &BTreeMap<String, String>,
    resolver: &dyn ExportResolver,
    canonical: &str,
) -> Result<T, BindError> {
    match mapping.get(canonical) {
        None => Err(BindError::MappingMissing {
            canonical: canonical.to_string(),
        }),
        Some(_) => {
            bind_address(mapping, resolver, canonical)?.ok_or_else(|| BindError::MappingMissing {
                canonical: canonical.to_string(),
            })
        }
    }
}

fn bind_optional<T: Copy>(
    mapping: &BTreeMap<String, String>,
    resolver: &dyn ExportResolver,
    canonical: &str,
) -> Result<Option<T>, BindError> {
    match bind_address::<T>(mapping, resolver, canonical) {
        // Optional capabilities simply stay unavailable when the module does
        // not export them. Invalid/forwarded targets are still reported.
        Err(BindError::MappingInvalid {
            reason: ExportError::Missing,
            ..
        }) => Ok(None),
        other => other,
    }
}

/// Production resolver backed by a loaded `GameAssembly.dll` module. It
/// re-parses the in-memory export table and checks the RVA/executability.
pub struct WinModuleResolver {
    module: windows_sys::Win32::Foundation::HMODULE,
}

impl WinModuleResolver {
    pub fn new(module: windows_sys::Win32::Foundation::HMODULE) -> Result<Self, ExportError> {
        if module.is_null() {
            return Err(ExportError::Invalid("null module"));
        }
        Ok(Self { module })
    }
}

impl ExportResolver for WinModuleResolver {
    fn resolve(&self, actual_name: &str) -> Result<usize, ExportError> {
        let name = std::ffi::CString::new(actual_name)
            .map_err(|_| ExportError::Invalid("name contains nul"))?;
        let proc = unsafe {
            windows_sys::Win32::System::LibraryLoader::GetProcAddress(
                self.module,
                name.as_ptr() as *const u8,
            )
        };
        let Some(proc) = proc else {
            return Err(ExportError::Missing);
        };
        let addr = proc as usize;
        crate::win::validate_loaded_export(self.module, actual_name, addr).map_err(|reason| {
            match reason {
                "forwarded_export" => ExportError::Forwarded,
                "export_not_executable" | "address_outside_image" => ExportError::NotExecutable,
                other => ExportError::Invalid(other),
            }
        })?;
        if !crate::win::is_executable_address(addr) {
            return Err(ExportError::NotExecutable);
        }
        Ok(addr)
    }
}

/// Records strategy/mapping sanity so callers cannot bind an unknown build.
pub fn strategy_is_callable(strategy: Strategy) -> bool {
    matches!(strategy, Strategy::Standard | Strategy::OrderedLea)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::collections::HashMap;

    pub struct FakeResolver {
        pub map: HashMap<String, Result<usize, ExportError>>,
    }
    impl ExportResolver for FakeResolver {
        fn resolve(&self, actual_name: &str) -> Result<usize, ExportError> {
            self.map
                .get(actual_name)
                .copied()
                .unwrap_or(Err(ExportError::Missing))
        }
    }

    pub unsafe extern "system" fn fake_domain_get() -> *mut c_void {
        0x1000 as *mut c_void
    }
    pub unsafe extern "system" fn fake_domain_get_assemblies(
        _domain: *mut c_void,
        count: *mut usize,
    ) -> *const *mut c_void {
        if !count.is_null() {
            *count = 0;
        }
        std::ptr::null()
    }
    pub unsafe extern "system" fn fake_assembly_get_image(_a: *const c_void) -> *mut c_void {
        std::ptr::null_mut()
    }
    pub unsafe extern "system" fn fake_class_from_name(
        _image: *mut c_void,
        _ns: *const c_char,
        _name: *const c_char,
    ) -> *mut c_void {
        std::ptr::null_mut()
    }
    pub unsafe extern "system" fn fake_class_get_method_from_name(
        _klass: *mut c_void,
        _name: *const c_char,
        _argc: i32,
    ) -> *mut c_void {
        std::ptr::null_mut()
    }
    pub unsafe extern "system" fn fake_method_get_param_count(_m: *const c_void) -> u32 {
        0
    }
    pub unsafe extern "system" fn fake_method_get_param(
        _m: *const c_void,
        _i: u32,
    ) -> *const c_void {
        std::ptr::null()
    }
    pub unsafe extern "system" fn fake_method_get_return_type(_m: *const c_void) -> *const c_void {
        std::ptr::null()
    }
    pub unsafe extern "system" fn fake_method_get_name(_m: *const c_void) -> *const c_char {
        b"".as_ptr() as *const c_char
    }
    pub unsafe extern "system" fn fake_type_get_type(_ty: *const c_void) -> i32 {
        0
    }
    pub unsafe extern "system" fn fake_class_get_field_from_name(
        _k: *mut c_void,
        _n: *const c_char,
    ) -> *mut c_void {
        std::ptr::null_mut()
    }
    pub unsafe extern "system" fn fake_field_get_offset(_f: *mut c_void) -> usize {
        0
    }
    pub unsafe extern "system" fn fake_field_get_type(_f: *mut c_void) -> *const c_void {
        std::ptr::null()
    }
    pub unsafe extern "system" fn fake_class_get_name(_k: *mut c_void) -> *const c_char {
        b"".as_ptr() as *const c_char
    }
    pub unsafe extern "system" fn fake_class_get_namespace(_k: *mut c_void) -> *const c_char {
        b"".as_ptr() as *const c_char
    }
    pub unsafe extern "system" fn fake_class_get_parent(_k: *mut c_void) -> *mut c_void {
        std::ptr::null_mut()
    }
    pub unsafe extern "system" fn fake_class_get_methods(
        _k: *mut c_void,
        _i: *mut *mut c_void,
    ) -> *mut c_void {
        std::ptr::null_mut()
    }
    pub unsafe extern "system" fn fake_object_get_class(_o: *mut c_void) -> *mut c_void {
        std::ptr::null_mut()
    }
    pub unsafe extern "system" fn fake_free(_p: *mut c_void) {}
    pub unsafe extern "system" fn fake_init(_name: *const c_char) {}
    pub unsafe extern "system" fn fake_shutdown() {}

    pub fn fake_fn_resolver() -> FakeResolver {
        let mut map = HashMap::new();
        let names = [
            ("il2cpp_domain_get", fake_domain_get as usize),
            (
                "il2cpp_domain_get_assemblies",
                fake_domain_get_assemblies as usize,
            ),
            (
                "il2cpp_assembly_get_image",
                fake_assembly_get_image as usize,
            ),
            ("il2cpp_class_from_name", fake_class_from_name as usize),
            (
                "il2cpp_class_get_method_from_name",
                fake_class_get_method_from_name as usize,
            ),
            (
                "il2cpp_method_get_param_count",
                fake_method_get_param_count as usize,
            ),
            ("il2cpp_method_get_param", fake_method_get_param as usize),
            (
                "il2cpp_method_get_return_type",
                fake_method_get_return_type as usize,
            ),
            ("il2cpp_method_get_name", fake_method_get_name as usize),
            ("il2cpp_type_get_type", fake_type_get_type as usize),
            (
                "il2cpp_class_get_field_from_name",
                fake_class_get_field_from_name as usize,
            ),
            ("il2cpp_field_get_offset", fake_field_get_offset as usize),
            ("il2cpp_field_get_type", fake_field_get_type as usize),
            ("il2cpp_class_get_name", fake_class_get_name as usize),
            (
                "il2cpp_class_get_namespace",
                fake_class_get_namespace as usize,
            ),
            ("il2cpp_class_get_parent", fake_class_get_parent as usize),
            ("il2cpp_class_get_methods", fake_class_get_methods as usize),
            ("il2cpp_object_get_class", fake_object_get_class as usize),
            ("il2cpp_free", fake_free as usize),
            ("il2cpp_init", fake_init as usize),
            ("il2cpp_shutdown", fake_shutdown as usize),
        ];
        for (name, addr) in names {
            map.insert(name.to_string(), Ok(addr));
        }
        FakeResolver { map }
    }

    pub fn fake_mapping() -> BTreeMap<String, String> {
        let canonical = canonical_names();
        let mut mapping = BTreeMap::new();
        for name in canonical {
            mapping.insert(name.clone(), name);
        }
        mapping
    }

    #[test]
    fn binds_required_and_reports_missing() {
        let mapping = fake_mapping();
        let resolver = fake_fn_resolver();
        let api = Il2CppApi::bind(&mapping, &resolver).unwrap();
        assert!(api.init.is_some());
        assert!(api.init_utf16.is_none());
        assert!(api.has_callable_init());
        // Missing canonical key.
        let mut mapping = mapping.clone();
        mapping.remove("il2cpp_domain_get");
        let err = Il2CppApi::bind(&mapping, &resolver).unwrap_err();
        assert_eq!(err.code(), "mapping_missing");
        assert_eq!(err.name(), "il2cpp_domain_get");
        // Resolver says the export is missing.
        let mut resolver = fake_fn_resolver();
        resolver
            .map
            .insert("il2cpp_class_from_name".into(), Err(ExportError::Missing));
        let err = Il2CppApi::bind(&fake_mapping(), &resolver).unwrap_err();
        assert!(matches!(
            err,
            BindError::MappingInvalid {
                reason: ExportError::Missing,
                ..
            }
        ));
        // Forwarded / non-executable are distinct reasons.
        for (reason, code) in [
            (ExportError::Forwarded, "export_forwarded"),
            (ExportError::NotExecutable, "export_not_executable"),
            (ExportError::Invalid("x"), "export_invalid"),
        ] {
            let mut resolver = fake_fn_resolver();
            resolver
                .map
                .insert("il2cpp_field_get_offset".into(), Err(reason));
            let err = Il2CppApi::bind(&fake_mapping(), &resolver).unwrap_err();
            assert_eq!(err.code(), code);
            assert_eq!(err.name(), "il2cpp_field_get_offset");
        }
        // Null address is rejected as invalid, not stored.
        let mut resolver = fake_fn_resolver();
        resolver.map.insert("il2cpp_free".into(), Ok(0));
        assert!(Il2CppApi::bind(&fake_mapping(), &resolver).is_err());
    }

    #[test]
    fn mapping_validation_rejects_unknown_names() {
        assert!(Il2CppApi::validate_mapping(&fake_mapping()).is_ok());
        let mut mapping = fake_mapping();
        mapping.insert("il2cpp_not_real".into(), "abc".into());
        assert!(Il2CppApi::validate_mapping(&mapping).is_err());
        let mut mapping = fake_mapping();
        mapping.remove("il2cpp_init");
        mapping.remove("il2cpp_init_utf16");
        assert!(Il2CppApi::validate_mapping(&mapping).is_err());
    }
}
