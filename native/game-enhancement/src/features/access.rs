use super::*;
use crate::bindings::{Il2CppApi, ThreadDetachFn};
use crate::members::{ResolvedClass, ResolvedMethod};
use crate::state::{FieldKey, StateStore, Value};
use std::ffi::c_void;

/// Exact machine/IL2CPP signature of the current `GetComponentInParent`
/// non-generic overload (the one-argument `Type` overload no longer exists).
pub(crate) const PARENT_ARGS: &[K] = &[K::Class, K::Boolean];

pub struct Attached(*mut c_void, ThreadDetachFn);
impl Drop for Attached {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { (self.1)(self.0) }
        }
    }
}

#[derive(Clone)]
pub struct Access {
    pub members: Arc<MemberResolver>,
    pub api: Arc<Il2CppApi>,
    pub domain: usize,
}
impl Access {
    pub fn attach(members: Arc<MemberResolver>) -> Result<(Self, Attached)> {
        let api = members.api().clone();
        api.image_get_name.ok_or("image_name_api")?;
        let current = api.thread_current.ok_or("thread_api")?;
        let detach = api.thread_detach.ok_or("thread_api")?;
        let domain = unsafe { (api.domain_get)() };
        if domain.is_null() {
            return Err("domain_changed");
        }
        let mut guard = Attached(std::ptr::null_mut(), detach);
        if unsafe { current() }.is_null() {
            guard.0 = unsafe { (api.thread_attach.ok_or("thread_api")?)(domain) };
            if guard.0.is_null() {
                return Err("thread_attach");
            }
        }
        Ok((
            Self {
                members,
                api,
                domain: domain as usize,
            },
            guard,
        ))
    }
    pub fn current(&self) -> bool {
        unsafe {
            (self.api.domain_get)() as usize == self.domain
                && self.api.thread_current.is_some_and(|f| !f().is_null())
        }
    }
    pub fn class(&self, path: &str) -> Result<ResolvedClass> {
        let (ns, name) = path.rsplit_once('.').unwrap_or(("", path));
        let assembly = match ns {
            "UnityEngine" => "UnityEngine.CoreModule",
            "System" => "mscorlib",
            "TMPro" => "Unity.TextMeshPro",
            _ => "Assembly-CSharp",
        };
        self.members.class(assembly, ns, name).map_err(|e| e.code())
    }
    pub fn method(
        &self,
        path: &str,
        name: &str,
        args: &[K],
        ret: K,
        is_static: bool,
    ) -> Result<ResolvedMethod> {
        let m = self
            .members
            .method(&self.class(path)?, name, args, Some(ret))
            .map_err(|e| e.code())?;
        let mut flags = 0;
        let method = m.info as *const _;
        let attrs =
            unsafe { (self.api.method_get_flags.ok_or("method_flags")?)(method, &mut flags) };
        if ((attrs & 0x10) != 0) != is_static {
            return Err("static_mismatch");
        }
        let by_ref = self.api.type_is_byref.ok_or("byref_api")?;
        for i in 0..m.param_count {
            if unsafe { by_ref((self.api.method_get_param)(method, i)) } {
                return Err("byref_argument");
            }
        }
        Ok(m)
    }
    /// Resolve a method for detour installation. Unlike `method`, by-ref and
    /// pointer parameters are allowed (the detour forwards raw machine
    /// arguments); static/instance and exact parameter kinds are still
    /// verified. Callers must reject float/double/struct signatures before
    /// subscribing (see `features::mods::abi_ok`).
    pub fn hook_method(
        &self,
        path: &str,
        name: &str,
        args: &[K],
        ret: K,
        is_static: bool,
    ) -> Result<ResolvedMethod> {
        let class = self.class(path)?;
        let m = self
            .members
            .method(&class, name, args, Some(ret))
            .map_err(|e| e.code())?;
        let mut flags = 0;
        let method = m.info as *const _;
        let attrs =
            unsafe { (self.api.method_get_flags.ok_or("method_flags")?)(method, &mut flags) };
        if ((attrs & 0x10) != 0) != is_static {
            return Err("static_mismatch");
        }
        Ok(m)
    }

    /// Reads a static reference field (e.g. `RpgSystemManager._current`).
    pub fn static_reference(&self, path: &str, name: &str) -> Result<usize> {
        let class = self.class(path)?;
        let field = self
            .members
            .field(&class, name, Some(K::Class))
            .map_err(|e| e.code())?;
        let read = self.api.field_static_get_value.ok_or("static_api")?;
        let mut obj = 0usize;
        unsafe { read(field.info as *mut _, (&mut obj as *mut usize).cast()) };
        Ok(obj)
    }

    pub fn is(&self, obj: usize, path: &str) -> Result<bool> {
        if obj == 0 {
            return Ok(false);
        }
        let mut class = self.members.object_class(obj).map_err(|e| e.code())?;
        let expected = self.class(path)?.class;
        for _ in 0..32 {
            if class == expected {
                return Ok(true);
            }
            class = unsafe { (self.api.class_get_parent)(class as *mut _) } as usize;
            if class == 0 {
                return Ok(false);
            }
        }
        Err("class_depth")
    }
    pub fn location(
        &self,
        obj: usize,
        path: &str,
        name: &str,
        kind: K,
    ) -> Result<(FieldKey, usize)> {
        if !self.is(obj, path)? {
            return Err("instance_type");
        }
        let class = self.class(path)?;
        let field = self
            .members
            .field(&class, name, Some(kind))
            .map_err(|e| e.code())?;
        let bound =
            unsafe { (self.api.class_instance_size.ok_or("size_api")?)(class.class as *mut _) }
                as usize;
        if field.offset < 16 {
            return Err("field_offset");
        }
        Ok((FieldKey::new(obj, field.offset), bound))
    }
    pub fn read(&self, obj: usize, path: &str, name: &str, kind: K) -> Result<Value> {
        let (key, bound) = self.location(obj, path, name, kind)?;
        // Only this specific instantiated generic field is a known reference.
        // Other generic types may be value types.
        let storage = match (path, name, kind) {
            ("TextDataSet", "_egoGiftData", K::Other(21)) => K::Class,
            _ => kind,
        };
        StateStore::new(1)
            .read(key, storage, bound)
            .map_err(|_| "field_bounds")
    }
    pub fn reference(&self, obj: usize, path: &str, name: &str, kind: K) -> Result<usize> {
        match self.read(obj, path, name, kind)? {
            Value::Ptr(p) => Ok(p),
            _ => Err("field_type"),
        }
    }
    pub fn int(&self, obj: usize, path: &str, name: &str) -> Result<i32> {
        match self.read(obj, path, name, K::I4)? {
            Value::I32(n) => Ok(n),
            _ => Err("field_type"),
        }
    }
    pub fn flag(&self, obj: usize, path: &str, name: &str) -> Result<bool> {
        match self.read(obj, path, name, K::Boolean)? {
            Value::Bool(n) => Ok(n),
            _ => Err("field_type"),
        }
    }
    /// Only invoke the fixed presentation getters below, using runtime_invoke's
    /// managed exception output. Object references are local to this call stack.
    pub fn invoke(
        &self,
        obj: usize,
        path: &str,
        name: &str,
        types: &[K],
        args: &mut [usize],
        ret: K,
    ) -> Result<usize> {
        if types.len() != args.len() || obj != 0 && !self.is(obj, path)? {
            return Err("instance_type");
        }
        let method = self.method(path, name, types, ret, obj == 0)?;
        let mut exc = std::ptr::null_mut();
        let value = unsafe {
            (self.api.runtime_invoke.ok_or("invoke_api")?)(
                method.info as *mut _,
                obj as *mut _,
                args.as_mut_ptr().cast(),
                &mut exc,
            )
        };
        if !exc.is_null() {
            return Err("managed_exception");
        }
        Ok(value as usize)
    }
    /// Invoke a managed method whose signature contains `out`/`byref`
    /// parameters. Callers must pass valid stack pointers for every byref
    /// argument (used by controlled modification actions such as buff adding).
    pub fn invoke_byref(
        &self,
        obj: usize,
        path: &str,
        name: &str,
        types: &[K],
        args: &mut [usize],
        ret: K,
    ) -> Result<usize> {
        if types.len() != args.len() || obj != 0 && !self.is(obj, path)? {
            return Err("instance_type");
        }
        let class = self.class(path)?;
        let m = self
            .members
            .method(&class, name, types, Some(ret))
            .map_err(|e| e.code())?;
        let mut flags = 0;
        let attrs = unsafe {
            (self.api.method_get_flags.ok_or("method_flags")?)(m.info as *const _, &mut flags)
        };
        if ((attrs & 0x10) != 0) != (obj == 0) {
            return Err("static_mismatch");
        }
        let mut exc = std::ptr::null_mut();
        let value = unsafe {
            (self.api.runtime_invoke.ok_or("invoke_api")?)(
                m.info as *mut _,
                obj as *mut _,
                args.as_mut_ptr().cast(),
                &mut exc,
            )
        };
        if !exc.is_null() {
            return Err("managed_exception");
        }
        Ok(value as usize)
    }
    pub fn get(&self, obj: usize, path: &str, name: &str, ret: K) -> Result<usize> {
        if obj == 0 {
            return Err("null_object");
        }
        self.invoke(obj, path, name, &[], &mut [], ret)
    }
    pub fn unbox(&self, obj: usize) -> Result<*const u8> {
        if obj == 0 {
            return Err("null_value");
        }
        let ptr = unsafe { (self.api.object_unbox.ok_or("unbox_api")?)(obj as *mut _) };
        if ptr.is_null() {
            return Err("unbox_failed");
        }
        Ok(ptr.cast())
    }
    pub fn number(&self, obj: usize, path: &str, name: &str, ret: K) -> Result<i32> {
        let result = self.get(obj, path, name, ret)?;
        Ok(unsafe { std::ptr::read_unaligned(self.unbox(result)?.cast::<i32>()) })
    }
    /// Reads a managed `System.String` as UTF-16 lossy text, capped at
    /// `limit` characters and a hard 4 MiB length bound (battle logs exceed
    /// the 16 KiB default used by display paths).
    pub fn string(&self, obj: usize, limit: usize) -> Result<String> {
        if obj == 0 {
            return Ok(String::new());
        }
        const MAX_STRING_CHARS: usize = 4 * 1024 * 1024;
        let n = unsafe { (self.api.string_length.ok_or("string_api")?)(obj as *mut _) } as usize;
        let chars = unsafe { (self.api.string_chars.ok_or("string_api")?)(obj as *mut _) };
        if chars.is_null() || n > MAX_STRING_CHARS {
            return Err("string_bounds");
        }
        Ok(String::from_utf16_lossy(unsafe {
            std::slice::from_raw_parts(chars, n.min(limit))
        }))
    }
}

impl Access {
    pub fn parent(&self, obj: usize, path: &str) -> Result<usize> {
        let klass = self.class(path)?.class;
        let ty = unsafe { (self.api.class_get_type.ok_or("type_api")?)(klass as *mut _) };
        if ty.is_null() {
            return Err("type_api");
        }
        let managed = unsafe { (self.api.type_get_object.ok_or("type_api")?)(ty) };
        if managed.is_null() {
            return Err("type_api");
        }
        // Current metadata exposes only `GetComponentInParent(Type, bool)` on
        // `UnityEngine.Component` (not the one-argument overload). Pass
        // `includeInactive = false`, matching the original active-only search.
        let mut include_inactive = 0u8;
        self.invoke(
            obj,
            "UnityEngine.Component",
            "GetComponentInParent",
            PARENT_ARGS,
            &mut [managed as usize, (&mut include_inactive as *mut u8) as usize],
            K::Class,
        )
    }
    /// Read the existing Singleton<T> without invoking a lazy constructor.
    pub fn existing(&self, path: &str) -> Result<usize> {
        let klass = self.class(path)?;
        let mut parent = unsafe { (self.api.class_get_parent)(klass.class as *mut _) };
        if path == "TextDataSet" {
            let ty = unsafe {
                (self.api.string_new.ok_or("string_api")?)(
                    c"Singleton`1[[TextDataSet, Assembly-CSharp]], Assembly-CSharp".as_ptr(),
                )
            };
            if ty.is_null() {
                return Err("missing_type");
            }
            let system = self.invoke(
                0,
                "System.Type",
                "GetType",
                &[K::String],
                &mut [ty as usize],
                K::Class,
            )?;
            if system == 0 {
                return Err("missing_type");
            }
            parent =
                unsafe { (self.api.class_from_system_type.ok_or("type_api")?)(system as *mut _) };
        }
        if parent.is_null() {
            return Err("singleton_parent");
        }
        unsafe {
            let field = (self.api.class_get_field_from_name)(parent, c"_instance".as_ptr());
            if field.is_null() {
                return Err("singleton_field");
            }
            let ty = (self.api.field_get_type)(field);
            if ty.is_null() || !matches!((self.api.type_get_type)(ty), 18 | 21 | 19) {
                return Err("singleton_type");
            }
            let mut obj = 0usize;
            (self.api.field_static_get_value.ok_or("static_api")?)(
                field,
                (&mut obj as *mut usize).cast(),
            );
            if obj != 0 && !self.is(obj, path)? {
                return Err("singleton_type");
            }
            Ok(obj)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parent_uses_current_two_argument_overload() {
        assert_eq!(PARENT_ARGS, &[K::Class, K::Boolean]);
        // The one-argument Type overload is not present in the 12-24 metadata.
        assert_ne!(PARENT_ARGS.len(), 1);
    }
}
