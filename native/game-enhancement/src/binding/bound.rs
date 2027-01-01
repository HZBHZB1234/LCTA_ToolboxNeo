//! Windows implementation of the bound `il2cpp_*` runtime.
#![allow(clippy::missing_safety_doc)]
use super::api::Il2CppApi;
use super::call;
use super::exports;
use super::gate::{MethodGate, SingleGate};
use super::pe::PeImage;
use crate::hooks::{self, Abi, Call as HookCall, HookRegistry, PatchGate, Phase, Target};
use crate::members::{
    self, Catalog, CatalogError, ClassResolution, FieldView, Locator, MethodView, ResolveError,
    TypeKind, TypeSpec, TypeView, MAX_ASSEMBLIES, MAX_FIELDS, MAX_IMAGE_CLASSES, MAX_METHODS,
};
use crate::runtime::{
    Build, CallMode, Class, Collection, Error, Field, Method, Object, Receiver, Result, Runtime,
    ShapeField, ShapeKind, Slot, Type, Value,
};
use neo_game_enhancement::{DisplayId, FeatureId};
use neo_portable_lethe::Readiness;
use std::cell::Cell;
use std::collections::{BTreeMap, HashMap};
use std::ffi::{c_char, c_void, CStr, CString};
use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows_sys::Win32::System::Memory::{
    VirtualQuery, MEMORY_BASIC_INFORMATION, MEM_COMMIT, PAGE_EXECUTE, PAGE_EXECUTE_READ,
    PAGE_EXECUTE_READWRITE, PAGE_EXECUTE_WRITECOPY, PAGE_GUARD,
};

const INIT_OWNER: FeatureId = FeatureId::Display(DisplayId::E01);
const MAX_VALUE_BYTES: usize = 64 * 1024;
const MAX_STRING_CHARS: usize = 4 * 1024 * 1024;
const MAX_STRING_BYTES: usize = 16 * 1024 * 1024;
const MAX_CALL_ARGS: usize = 20;
const MAX_METHOD_PARAMS: usize = 64;
/// Arguments of a value type passed by value under Win64 are limited to
/// integer-only PODs of 1/2/4/8 bytes (same boundary as the hook layer).
const MAX_POD_SIZE: usize = 8;
const MAX_OBJECT_ROOTS: usize = 65_536;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleW(name: *const u16) -> *mut c_void;
    fn GetModuleFileNameW(module: *mut c_void, buffer: *mut u16, size: u32) -> u32;
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn module_handle(name: &str) -> Option<*mut c_void> {
    let name = wide(name);
    // SAFETY: NUL-terminated UTF-16 literal string; no ownership transferred.
    let handle = unsafe { GetModuleHandleW(name.as_ptr()) };
    (!handle.is_null()).then_some(handle)
}

fn module_path(module: *mut c_void) -> Option<PathBuf> {
    let mut buffer = vec![0u16; 32_768];
    // SAFETY: valid module handle and writable buffer of the stated length.
    let len = unsafe { GetModuleFileNameW(module, buffer.as_mut_ptr(), buffer.len() as u32) };
    if len == 0 || len as usize >= buffer.len() {
        return None;
    }
    use std::os::windows::ffi::OsStringExt;
    Some(PathBuf::from(std::ffi::OsString::from_wide(
        &buffer[..len as usize],
    )))
}

fn read_image(path: &PathBuf) -> std::result::Result<Vec<u8>, Error> {
    let metadata = std::fs::metadata(path).map_err(|_| Error::RuntimeUnavailable)?;
    if metadata.len() as usize > exports::MAX_FILE_BYTES {
        return Err(Error::RuntimeUnavailable);
    }
    let bytes = std::fs::read(path).map_err(|_| Error::RuntimeUnavailable)?;
    if bytes.len() > exports::MAX_FILE_BYTES {
        return Err(Error::RuntimeUnavailable);
    }
    Ok(bytes)
}

fn is_executable_address(address: usize, expected_base: Option<usize>) -> bool {
    if address == 0 {
        return false;
    }
    let mut info = MEMORY_BASIC_INFORMATION::default();
    // SAFETY: VirtualQuery only reads process memory metadata for the address.
    let queried = unsafe {
        VirtualQuery(
            address as *const c_void,
            &mut info,
            std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
        )
    };
    if queried == 0 || info.State != MEM_COMMIT || info.Protect & PAGE_GUARD != 0 {
        return false;
    }
    let executable = info.Protect
        & (PAGE_EXECUTE | PAGE_EXECUTE_READ | PAGE_EXECUTE_READWRITE | PAGE_EXECUTE_WRITECOPY)
        != 0;
    if !executable {
        return false;
    }
    match expected_base {
        Some(base) => info.AllocationBase as usize == base,
        None => true,
    }
}

pub(super) fn parse_hex32(hex: &str) -> Option<[u8; 32]> {
    if hex.len() != 64 {
        return None;
    }
    let bytes = hex.as_bytes();
    let mut out = [0u8; 32];
    for (i, chunk) in bytes.chunks_exact(2).enumerate() {
        let hi = (chunk[0] as char).to_digit(16)?;
        let lo = (chunk[1] as char).to_digit(16)?;
        out[i] = ((hi << 4) | lo) as u8;
    }
    Some(out)
}

pub(super) fn normalize_assembly(name: &str) -> String {
    let lower = name.trim().to_ascii_lowercase();
    lower.strip_suffix(".dll").unwrap_or(&lower).to_string()
}

fn cstr_to_string(ptr: *const c_char) -> Option<String> {
    if ptr.is_null() {
        None
    } else {
        // SAFETY: il2cpp metadata strings are NUL-terminated for process life.
        Some(
            unsafe { CStr::from_ptr(ptr) }
                .to_string_lossy()
                .into_owned(),
        )
    }
}

fn find_field_in_chain(api: &Il2CppApi, klass: usize, name: &str) -> Result<*mut c_void> {
    let name = CString::new(name).map_err(|_| Error::FieldNotFound)?;
    let mut current = klass;
    while current != 0 {
        // SAFETY: metadata class pointer; name lives for this call.
        let field = unsafe {
            (api.class_get_field_from_name)(current as *mut c_void, name.as_ptr())
        };
        if !field.is_null() {
            return Ok(field);
        }
        // SAFETY: metadata class pointer.
        current = unsafe { (api.class_get_parent)(current as *mut c_void) } as usize;
    }
    Err(Error::FieldNotFound)
}

fn value_size(api: &Il2CppApi, klass: usize) -> Option<usize> {
    let mut align = 0u32;
    // SAFETY: klass came from metadata; align is writable.
    let size = unsafe { (api.class_value_size)(klass as *mut c_void, &mut align) };
    (size > 0).then_some(size as usize)
}

fn class_is_assignable(api: &Il2CppApi, base: usize, derived: usize) -> bool {
    // SAFETY: both pointers came from il2cpp metadata.
    (unsafe { (api.class_is_assignable_from)(base as *mut c_void, derived as *mut c_void) }) != 0
}

fn class_is_valuetype(api: &Il2CppApi, klass: usize) -> bool {
    // SAFETY: klass came from metadata.
    (unsafe { (api.class_is_valuetype)(klass as *const c_void) }) != 0
}

pub(super) fn raw_object_handle(ptr: usize) -> Result<Object> {
    NonZeroUsize::new(ptr)
        .map(Object)
        .ok_or(Error::InstanceType)
}

fn object_class(api: &Il2CppApi, object: usize) -> Option<usize> {
    if object == 0 {
        return None;
    }
    // SAFETY: object is a live managed object pointer.
    let klass = unsafe { (api.object_get_class)(object as *mut c_void) } as usize;
    (klass != 0).then_some(klass)
}

// ---------------------------------------------------------------------------
// Readiness gate and init observation
// ---------------------------------------------------------------------------

enum InitSource {
    PortableLetheReady,
    Observer(Arc<InitState>),
}

impl InitSource {
    fn for_process(api: &Il2CppApi, readiness: Readiness) -> Result<Self> {
        match readiness {
            // Init has already returned. There will be no second init to observe.
            Readiness::Ready => Ok(Self::PortableLetheReady),
            Readiness::Independent => install_init_hooks(api).map(Self::Observer),
            Readiness::Missing | Readiness::Pending => Err(Error::InitTimeout),
        }
    }

    fn observed(&self) -> bool {
        match self {
            Self::PortableLetheReady => true,
            Self::Observer(state) => state.observed.load(Ordering::Acquire),
        }
    }

    fn restore(&self) -> Result<()> {
        match self {
            Self::PortableLetheReady => Ok(()),
            Self::Observer(state) => state.restore(),
        }
    }
}

struct InitState {
    observed: AtomicBool,
    hooks: Mutex<HookRegistry>,
    restored: AtomicBool,
}

impl InitState {
    fn restore(&self) -> Result<()> {
        if self.restored.load(Ordering::Acquire) {
            return Ok(());
        }
        let mut hooks = self
            .hooks
            .lock()
            .map_err(|_| Error::RestoreIncomplete)?;
        let result = hooks.restore(INIT_OWNER);
        if result.is_ok() {
            self.restored.store(true, Ordering::Release);
        }
        result
    }
}

fn install_init_hooks(api: &Il2CppApi) -> Result<Arc<InitState>> {
    let mut targets: Vec<usize> = Vec::new();
    if let Some(init) = api.init {
        targets.push(init as usize);
    }
    if let Some(init) = api.init_utf16 {
        let address = init as usize;
        if !targets.contains(&address) {
            targets.push(address);
        }
    }
    if targets.is_empty() {
        return Err(Error::RuntimeUnavailable);
    }
    let state = Arc::new(InitState {
        observed: AtomicBool::new(false),
        hooks: Mutex::new(HookRegistry::default()),
        restored: AtomicBool::new(false),
    });
    let mut hooks = state.hooks.lock().map_err(|_| Error::RuntimeUnavailable)?;
    for address in targets {
        let some = NonZeroUsize::new(address).ok_or(Error::RuntimeUnavailable)?;
        let gate = Arc::new(SingleGate::new());
        // SAFETY: address is a validated export of GameAssembly with C
        // signature `void il2cpp_init(const char*)` / utf16 variant. Only the
        // entry bytes are patched; no il2cpp API is called before init
        // returns.
        let target = unsafe { Target::new(some, &[Abi::Pointer], None, gate) }
            .map_err(|e| match e {
                Error::HookConflict => Error::HookConflict,
                _ => Error::RuntimeUnavailable,
            })?;
        let observed = state.clone();
        let callback = move |call: &mut HookCall<'_>| {
            if call.phase() == Phase::After {
                observed.observed.store(true, Ordering::Release);
            }
        };
        // SAFETY: callback only stores an atomic flag and never re-enters the
        // target or calls foreign code.
        if let Err(error) = unsafe { hooks.install(INIT_OWNER, target, callback) } {
            let _ = hooks.restore(INIT_OWNER);
            return Err(match error {
                Error::HookConflict => Error::HookConflict,
                _ => Error::RuntimeUnavailable,
            });
        }
    }
    drop(hooks);
    Ok(state)
}

#[derive(Clone)]
struct ReadyInfo {
    domain: usize,
    images: Vec<usize>,
    fallback_images: Vec<usize>,
}

enum Stage {
    Waiting,
    Ready(ReadyInfo),
    Failed,
}

// ---------------------------------------------------------------------------
// Handles and internal records
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct ClassRecord {
    klass: usize,
    image: Option<usize>,
    namespace: String,
    name: String,
}

impl ClassRecord {
    fn label(&self) -> String {
        if self.namespace.is_empty() {
            self.name.clone()
        } else if self.name.is_empty() {
            self.namespace.clone()
        } else {
            format!("{}.{}", self.namespace, self.name)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum TypeKey {
    Void,
    I8,
    I16,
    I32,
    I64,
    F32,
    Bool,
    Pointer,
    String,
    Object(usize),
    ValueType(usize),
    Bytes(usize),
}

fn type_key(ty: &Type) -> TypeKey {
    match ty {
        Type::Void => TypeKey::Void,
        Type::I8 => TypeKey::I8,
        Type::I16 => TypeKey::I16,
        Type::I32 => TypeKey::I32,
        Type::I64 => TypeKey::I64,
        Type::F32 => TypeKey::F32,
        Type::Bool => TypeKey::Bool,
        Type::Pointer => TypeKey::Pointer,
        Type::String => TypeKey::String,
        Type::Object(class) => TypeKey::Object(class.0.get()),
        Type::ValueType(class) => TypeKey::ValueType(class.0.get()),
        Type::Bytes(size) => TypeKey::Bytes(*size),
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct MethodKey {
    class: usize,
    name: String,
    params: Vec<TypeKey>,
    returns: TypeKey,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RawKind {
    Bool,
    I8,
    I16,
    I32,
    I64,
    F32,
    Pointer,
    String,
    Object { class_ptr: usize },
    ValueType { class_ptr: usize, size: usize },
}

impl RawKind {
    fn size(self) -> usize {
        match self {
            Self::Bool | Self::I8 => 1,
            Self::I16 => 2,
            Self::I32 | Self::F32 => 4,
            Self::I64 | Self::Pointer | Self::String | Self::Object { .. } => 8,
            Self::ValueType { size, .. } => size,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct FieldKind {
    raw: RawKind,
    value_class: Option<Class>,
}

#[derive(Clone)]
struct FieldRecord {
    info: usize,
    class_handle: usize,
    class_ptr: usize,
    name: String,
    is_static: bool,
    is_literal: bool,
    kind: FieldKind,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum ArgType {
    Void,
    I8,
    I16,
    I32,
    I64,
    F32,
    Bool,
    Pointer,
    String,
    Object {
        class_handle: usize,
        class_ptr: usize,
    },
    ValueType {
        class: Class,
        class_ptr: usize,
        size: usize,
    },
    Bytes {
        size: usize,
    },
}

impl ArgType {
    fn is_void(self) -> bool {
        matches!(self, Self::Void)
    }
    fn size(self) -> Option<usize> {
        match self {
            Self::Void => None,
            Self::I8 | Self::Bool => Some(1),
            Self::I16 => Some(2),
            Self::I32 | Self::F32 => Some(4),
            Self::I64 | Self::Pointer | Self::String | Self::Object { .. } => Some(8),
            Self::ValueType { size, .. } | Self::Bytes { size } => Some(size),
        }
    }
}

#[derive(Clone)]
struct MethodRecord {
    info: usize,
    entry: usize,
    class_handle: usize,
    declaring_class: usize,
    is_static: bool,
    params: Vec<ArgType>,
    ret: ArgType,
    gate: Arc<MethodGate>,
}

pub(super) struct State {
    domain: usize,
    next_id: usize,
    classes: HashMap<usize, ClassRecord>,
    class_by_ptr: HashMap<usize, usize>,
    class_cache: HashMap<(String, String), usize>,
    methods: HashMap<usize, MethodRecord>,
    method_cache: HashMap<MethodKey, usize>,
    method_arity_cache: HashMap<(usize, String, usize, Option<TypeKey>), usize>,
    fields: HashMap<usize, FieldRecord>,
    field_cache: HashMap<(usize, String), usize>,
    roots: HashMap<usize, u32>,
}

impl State {
    pub(super) fn new() -> Self {
        Self {
            domain: 0,
            next_id: 1,
            classes: HashMap::new(),
            class_by_ptr: HashMap::new(),
            class_cache: HashMap::new(),
            methods: HashMap::new(),
            method_cache: HashMap::new(),
            method_arity_cache: HashMap::new(),
            fields: HashMap::new(),
            field_cache: HashMap::new(),
            roots: HashMap::new(),
        }
    }

    pub(super) fn alloc_id(&mut self) -> Result<usize> {
        let id = self.next_id;
        self.next_id = id.checked_add(1).ok_or(Error::StateLimit)?;
        NonZeroUsize::new(id).map(|n| n.get()).ok_or(Error::StateLimit)
    }

    /// Drops every handle/cache because the domain changed. IDs keep
    /// increasing so stale handles never alias new objects.
    pub(super) fn is_cleared(&self) -> bool {
        self.classes.is_empty()
            && self.methods.is_empty()
            && self.fields.is_empty()
            && self.roots.is_empty()
            && self.class_by_ptr.is_empty()
            && self.class_cache.is_empty()
            && self.method_cache.is_empty()
            && self.method_arity_cache.is_empty()
            && self.field_cache.is_empty()
    }

    pub(super) fn reset_domain(&mut self, domain: usize) {
        self.domain = domain;
        self.classes.clear();
        self.class_by_ptr.clear();
        self.class_cache.clear();
        self.methods.clear();
        self.method_cache.clear();
        self.method_arity_cache.clear();
        self.fields.clear();
        self.field_cache.clear();
        self.roots.clear();
    }
}

pub struct Bound {
    api: Il2CppApi,
    ga_sha256: [u8; 32],
    ga_base: usize,
    init: InitSource,
    readiness: Mutex<Stage>,
    wait_lock: Mutex<()>,
    locator: Locator,
    state: Mutex<State>,
    field_lock: Mutex<()>,
    last_diagnostic: Mutex<String>,
}

thread_local! {
    static ATTACHED_DOMAIN: Cell<usize> = const { Cell::new(0) };
}

impl Bound {
    fn set_diagnostic(&self, message: String) {
        super::record_diagnostic(message.clone());
        if let Ok(mut slot) = self.last_diagnostic.lock() {
            *slot = message;
        }
    }

    fn ready_info(&self) -> Result<ReadyInfo> {
        let stage = self
            .readiness
            .lock()
            .map_err(|_| Error::RuntimeUnavailable)?;
        match &*stage {
            Stage::Ready(info) => Ok(info.clone()),
            _ => Err(Error::RuntimeUnavailable),
        }
    }

    fn attach_thread(&self, domain: usize) -> bool {
        // SAFETY: called only after readiness was observed and validated.
        let current = unsafe { (self.api.thread_current)() };
        if !current.is_null() {
            return true;
        }
        if ATTACHED_DOMAIN.with(|cell| cell.get() == domain) {
            return true;
        }
        // SAFETY: domain came from il2cpp_domain_get after init returned.
        let thread = unsafe { (self.api.thread_attach)(domain as *mut c_void) };
        if thread.is_null() {
            false
        } else {
            ATTACHED_DOMAIN.with(|cell| cell.set(domain));
            true
        }
    }

    fn enter(&self) -> Result<ReadyInfo> {
        let info = self.ready_info()?;
        {
            let mut state = self
                .state
                .lock()
                .map_err(|_| Error::RuntimeUnavailable)?;
            if state.domain != info.domain {
                if state.domain == 0 {
                    state.domain = info.domain;
                } else {
                    state.reset_domain(info.domain);
                }
            }
        }
        if !self.attach_thread(info.domain) {
            return Err(Error::RuntimeUnavailable);
        }
        Ok(info)
    }

    fn probe_domain(&self) -> Option<(usize, usize, usize, Vec<usize>)> {
        // SAFETY: only called after the ready event or observed init return.
        let domain = unsafe { (self.api.domain_get)() };
        if domain.is_null() {
            return None;
        }
        let mut count = 0usize;
        // SAFETY: valid domain, writable count; returned array is live metadata.
        let assemblies =
            unsafe { (self.api.domain_get_assemblies)(domain as *const c_void, &mut count) };
        if assemblies.is_null() || count == 0 || count > MAX_ASSEMBLIES {
            return None;
        }
        // SAFETY: il2cpp returned `count` assembly pointers.
        let list = unsafe { std::slice::from_raw_parts(assemblies, count) };
        let mut target = None;
        let mut all = Vec::with_capacity(count);
        for &assembly in list {
            // SAFETY: assembly pointer from the domain list.
            let image = unsafe { (self.api.assembly_get_image)(assembly as *const c_void) };
            if image.is_null() {
                continue;
            }
            all.push(image as usize);
            // SAFETY: image pointer from metadata.
            let name_ptr = unsafe { (self.api.image_get_name)(image as *const c_void) };
            let Some(name) = cstr_to_string(name_ptr) else {
                continue;
            };
            if normalize_assembly(&name) == "assembly-csharp" && target.is_none() {
                target = Some(image as usize);
            }
        }
        target.map(|image| (count, image, domain as usize, all))
    }

    fn wait_ready_impl(&self, timeout: Duration) -> Result<()> {
        if self.ready_info().is_ok() {
            return Ok(());
        }
        if timeout.is_zero() {
            return Err(Error::InitTimeout);
        }
        let _serial = self
            .wait_lock
            .lock()
            .map_err(|_| Error::RuntimeUnavailable)?;
        if self.ready_info().is_ok() {
            return Ok(());
        }
        let start = Instant::now();
        let deadline = start
            .checked_add(timeout)
            .unwrap_or_else(|| start + Duration::from_secs(24 * 3600));
        loop {
            if self.init.observed() {
                break;
            }
            let now = Instant::now();
            if now >= deadline {
                return Err(Error::InitTimeout);
            }
            let remaining = deadline.saturating_duration_since(now);
            std::thread::sleep(remaining.min(Duration::from_millis(4)));
        }
        let mut previous: Option<(usize, usize)> = None;
        let mut stable = 0u32;
        loop {
            if Instant::now() >= deadline {
                return Err(Error::InitTimeout);
            }
            if let Some((count, image, domain, all_images)) = self.probe_domain() {
                let sample = (count, image);
                if previous == Some(sample) {
                    stable += 1;
                } else {
                    previous = Some(sample);
                    stable = 1;
                }
                if stable >= 2 && self.attach_thread(domain) {
                    let fallback_images = all_images
                        .into_iter()
                        .filter(|&candidate| candidate != image)
                        .collect();
                    let info = ReadyInfo {
                        domain,
                        images: vec![image],
                        fallback_images,
                    };
                    let mut stage = self
                        .readiness
                        .lock()
                        .map_err(|_| Error::RuntimeUnavailable)?;
                    *stage = Stage::Ready(info);
                    drop(stage);
                    if let Err(error) = self.init.restore() {
                        self.set_diagnostic(format!("init hook restore failed: {error}"));
                    }
                    return Ok(());
                }
            } else {
                previous = None;
                stable = 0;
            }
            let now = Instant::now();
            if now >= deadline {
                return Err(Error::InitTimeout);
            }
            let remaining = deadline.saturating_duration_since(now);
            std::thread::sleep(remaining.min(Duration::from_millis(4)));
        }
    }

    fn catalog<'a>(&'a self, info: &'a ReadyInfo) -> CatalogView<'a> {
        CatalogView {
            bound: self,
            images: &info.images,
            fallback_images: &info.fallback_images,
        }
    }

    // ---- handles ---------------------------------------------------------

    fn object_ptr(&self, object: Object) -> Result<usize> {
        // Object handles are the raw managed object address by contract so
        // hook callbacks can wrap raw parameter pointers and write them back.
        let ptr = object.0.get();
        if ptr == 0 {
            return Err(Error::InstanceType);
        }
        Ok(ptr)
    }

    fn class_record(&self, class: Class) -> Result<ClassRecord> {
        let state = self
            .state
            .lock()
            .map_err(|_| Error::RuntimeUnavailable)?;
        state
            .classes
            .get(&class.0.get())
            .cloned()
            .ok_or(Error::ClassNotFound)
    }

    fn method_record(&self, method: Method) -> Result<MethodRecord> {
        let state = self
            .state
            .lock()
            .map_err(|_| Error::RuntimeUnavailable)?;
        state
            .methods
            .get(&method.0.get())
            .cloned()
            .ok_or(Error::MethodNotFound)
    }

    fn field_record(&self, field: Field) -> Result<FieldRecord> {
        let state = self
            .state
            .lock()
            .map_err(|_| Error::RuntimeUnavailable)?;
        state
            .fields
            .get(&field.0.get())
            .cloned()
            .ok_or(Error::FieldNotFound)
    }

    fn intern_object(&self, ptr: usize) -> Result<Object> {
        let handle = raw_object_handle(ptr)?;
        // Root objects handed to callers so GC cannot collect a raw-address
        // handle while the binding session lives. Deduplicated by address.
        let Some(new_handle) = self.api.gchandle_new else {
            return Ok(handle);
        };
        {
            let state = self
                .state
                .lock()
                .map_err(|_| Error::RuntimeUnavailable)?;
            if state.roots.contains_key(&ptr) || state.roots.len() >= MAX_OBJECT_ROOTS {
                return Ok(handle);
            }
        }
        // SAFETY: ptr is a live managed object; pinned=false is enough.
        let gc = unsafe { new_handle(ptr as *mut c_void, 0) };
        if gc == 0 {
            return Ok(handle);
        }
        let mut state = self
            .state
            .lock()
            .map_err(|_| Error::RuntimeUnavailable)?;
        if state.roots.contains_key(&ptr) || state.roots.len() >= MAX_OBJECT_ROOTS {
            drop(state);
            if let Some(free) = self.api.gchandle_free {
                // SAFETY: gc is our own handle.
                unsafe { free(gc) };
            }
            return Ok(handle);
        }
        state.roots.insert(ptr, gc);
        Ok(handle)
    }

    fn intern_class_ptr(
        &self,
        klass: usize,
        namespace: Option<String>,
        name: Option<String>,
    ) -> Result<Class> {
        if klass == 0 {
            return Err(Error::ClassNotFound);
        }
        {
            let state = self
                .state
                .lock()
                .map_err(|_| Error::RuntimeUnavailable)?;
            if let Some(&id) = state.class_by_ptr.get(&klass) {
                return Ok(Class(NonZeroUsize::new(id).ok_or(Error::ClassNotFound)?));
            }
        }
        let namespace = namespace.unwrap_or_else(|| {
            // SAFETY: klass is a metadata pointer.
            let ptr = unsafe { (self.api.class_get_namespace)(klass as *mut c_void) };
            cstr_to_string(ptr).unwrap_or_default()
        });
        let name = name.unwrap_or_else(|| {
            // SAFETY: klass is a metadata pointer.
            let ptr = unsafe { (self.api.class_get_name)(klass as *mut c_void) };
            cstr_to_string(ptr).unwrap_or_default()
        });
        let mut state = self
            .state
            .lock()
            .map_err(|_| Error::RuntimeUnavailable)?;
        if let Some(&id) = state.class_by_ptr.get(&klass) {
            return Ok(Class(NonZeroUsize::new(id).ok_or(Error::ClassNotFound)?));
        }
        let id = state.alloc_id()?;
        let record = ClassRecord {
            klass,
            image: None,
            namespace,
            name,
        };
        state.class_by_ptr.insert(klass, id);
        state.classes.insert(id, record);
        Ok(Class(NonZeroUsize::new(id).ok_or(Error::ClassNotFound)?))
    }

    fn arg_type_from_view(&self, view: &TypeView) -> Result<ArgType> {
        Ok(match view.kind {
            TypeKind::Void => ArgType::Void,
            TypeKind::Boolean => ArgType::Bool,
            TypeKind::I1 | TypeKind::U1 => ArgType::I8,
            TypeKind::I2 | TypeKind::U2 | TypeKind::Char => ArgType::I16,
            TypeKind::I4 | TypeKind::U4 => ArgType::I32,
            TypeKind::I8 | TypeKind::U8 => ArgType::I64,
            TypeKind::R4 => ArgType::F32,
            TypeKind::String => ArgType::String,
            TypeKind::Pointer => ArgType::Pointer,
            TypeKind::ValueType => {
                let class_ptr = view.class.ok_or(Error::AbiUnsupported)?;
                let size = view
                    .value_size
                    .or_else(|| value_size(&self.api, class_ptr))
                    .ok_or(Error::AbiUnsupported)?;
                if size == 0 || size > MAX_VALUE_BYTES {
                    return Err(Error::AbiUnsupported);
                }
                let class = self.intern_class_ptr(class_ptr, None, None)?;
                ArgType::ValueType {
                    class,
                    class_ptr,
                    size,
                }
            }
            TypeKind::Class | TypeKind::Object | TypeKind::Array | TypeKind::SzArray => {
                let class_ptr = view.class.ok_or(Error::AbiUnsupported)?;
                let class = self.intern_class_ptr(class_ptr, None, None)?;
                ArgType::Object {
                    class_handle: class.0.get(),
                    class_ptr,
                }
            }
            _ => return Err(Error::AbiUnsupported),
        })
    }

    fn method_arg_types_from_info(&self, info: usize) -> Result<(Vec<ArgType>, ArgType)> {
        // SAFETY: method metadata pointer resolved by the locator.
        let count = unsafe { (self.api.method_get_param_count)(info as *const c_void) } as usize;
        if count > MAX_METHOD_PARAMS {
            return Err(Error::AbiUnsupported);
        }
        let mut params = Vec::with_capacity(count);
        for index in 0..count {
            // SAFETY: method metadata pointer, valid index.
            let ty = unsafe { (self.api.method_get_param)(info as *const c_void, index as u32) };
            let view = type_view(&self.api, ty);
            params.push(self.arg_type_from_view(&view)?);
        }
        // SAFETY: method metadata pointer.
        let ret = unsafe { (self.api.method_get_return_type)(info as *const c_void) };
        let returns = self.arg_type_from_view(&type_view(&self.api, ret))?;
        Ok((params, returns))
    }

    fn build_method_record(
        &self,
        class: Class,
        class_record: &ClassRecord,
        info_ptr: usize,
        params: Vec<ArgType>,
        ret: ArgType,
    ) -> Result<MethodRecord> {
        // SAFETY: MethodInfo starts with its native methodPointer.
        let entry = unsafe { *(info_ptr as *const usize) };
        if entry == 0 || !is_executable_address(entry, Some(self.ga_base)) {
            let error = ResolveError::MethodPointerInvalid {
                class: class_record.label(),
                name: String::new(),
                reason: if entry == 0 { "null" } else { "not_executable" },
            };
            self.set_diagnostic(error.to_string());
            return Err(Error::MethodNotFound);
        }
        let mut iflags = 0u32;
        // SAFETY: method metadata pointer.
        let flags = unsafe {
            (self.api.method_get_flags)(info_ptr as *const c_void, &mut iflags)
        };
        let is_static = flags & 0x10 != 0;
        // SAFETY: method metadata pointer.
        let declaring = unsafe { (self.api.method_get_class)(info_ptr as *const c_void) } as usize;
        let declaring_class = if declaring == 0 {
            class_record.klass
        } else {
            declaring
        };
        Ok(MethodRecord {
            info: info_ptr,
            entry,
            class_handle: class.0.get(),
            declaring_class,
            is_static,
            params,
            ret,
            gate: Arc::new(MethodGate::new()),
        })
    }

    fn resolve_type_specs(
        &self,
        state: &State,
        parameters: &[Type],
        returns: &Type,
    ) -> Result<(Vec<TypeSpec>, Vec<ArgType>, TypeSpec, ArgType)> {
        let mut specs = Vec::with_capacity(parameters.len());
        let mut args = Vec::with_capacity(parameters.len());
        for ty in parameters {
            let (spec, arg) = arg_spec(state, &self.api, ty)?;
            if arg.is_void() {
                return Err(Error::AbiUnsupported);
            }
            specs.push(spec);
            args.push(arg);
        }
        let (ret_spec, ret_arg) = arg_spec(state, &self.api, returns)?;
        Ok((specs, args, ret_spec, ret_arg))
    }
}

fn arg_spec(state: &State, api: &Il2CppApi, ty: &Type) -> Result<(TypeSpec, ArgType)> {
    Ok(match ty {
        Type::Void => (TypeSpec::Void, ArgType::Void),
        Type::I8 => (TypeSpec::I8, ArgType::I8),
        Type::I16 => (TypeSpec::I16, ArgType::I16),
        Type::I32 => (TypeSpec::I32, ArgType::I32),
        Type::I64 => (TypeSpec::I64, ArgType::I64),
        Type::F32 => (TypeSpec::F32, ArgType::F32),
        Type::Bool => (TypeSpec::Bool, ArgType::Bool),
        Type::Pointer => (TypeSpec::Pointer, ArgType::Pointer),
        Type::String => (TypeSpec::String, ArgType::String),
        Type::Object(class) => {
            let rec = state
                .classes
                .get(&class.0.get())
                .ok_or(Error::ClassNotFound)?;
            (
                TypeSpec::Object(rec.klass),
                ArgType::Object {
                    class_handle: class.0.get(),
                    class_ptr: rec.klass,
                },
            )
        }
        Type::ValueType(class) => {
            let rec = state
                .classes
                .get(&class.0.get())
                .ok_or(Error::ClassNotFound)?;
            let size = value_size(api, rec.klass).ok_or(Error::AbiUnsupported)?;
            if size == 0 || size > MAX_VALUE_BYTES {
                return Err(Error::AbiUnsupported);
            }
            (
                TypeSpec::ValueType(rec.klass),
                ArgType::ValueType {
                    class: *class,
                    class_ptr: rec.klass,
                    size,
                },
            )
        }
        Type::Bytes(size) => {
            if *size == 0 || *size > MAX_VALUE_BYTES {
                return Err(Error::AbiUnsupported);
            }
            (
                TypeSpec::Bytes(*size),
                ArgType::Bytes { size: *size },
            )
        }
    })
}

fn raw_kind_from_type(api: &Il2CppApi, ty: *const c_void) -> Result<RawKind> {
    if ty.is_null() {
        return Err(Error::AbiUnsupported);
    }
    // SAFETY: ty is an il2cpp metadata type pointer.
    let code = unsafe { (api.type_get_type)(ty) };
    let kind = TypeKind::from_il2cpp(code);
    let class_of = || -> Result<usize> {
        // SAFETY: ty is a metadata type pointer.
        let class = unsafe { (api.class_from_il2cpp_type)(ty) };
        if class.is_null() {
            Err(Error::AbiUnsupported)
        } else {
            Ok(class as usize)
        }
    };
    Ok(match kind {
        TypeKind::Boolean => RawKind::Bool,
        TypeKind::I1 | TypeKind::U1 => RawKind::I8,
        TypeKind::I2 | TypeKind::U2 | TypeKind::Char => RawKind::I16,
        TypeKind::I4 | TypeKind::U4 => RawKind::I32,
        TypeKind::I8 | TypeKind::U8 => RawKind::I64,
        TypeKind::R4 => RawKind::F32,
        TypeKind::R8 => return Err(Error::AbiUnsupported),
        TypeKind::String => RawKind::String,
        TypeKind::Pointer | TypeKind::Other(27) => RawKind::Pointer,
        TypeKind::ValueType => {
            let class_ptr = class_of()?;
            let size = value_size(api, class_ptr).ok_or(Error::AbiUnsupported)?;
            if size == 0 || size > MAX_VALUE_BYTES {
                return Err(Error::AbiUnsupported);
            }
            RawKind::ValueType { class_ptr, size }
        }
        TypeKind::Class | TypeKind::Object | TypeKind::Array | TypeKind::SzArray => {
            RawKind::Object {
                class_ptr: class_of()?,
            }
        }
        _ => return Err(Error::AbiUnsupported),
    })
}

// ---------------------------------------------------------------------------
// Catalog over the bound API
// ---------------------------------------------------------------------------

struct CatalogView<'a> {
    bound: &'a Bound,
    images: &'a [usize],
    fallback_images: &'a [usize],
}

fn type_view(api: &Il2CppApi, ty: *const c_void) -> TypeView {
    if ty.is_null() {
        return TypeView {
            kind: TypeKind::Other(255),
            class: None,
            value_size: None,
        };
    }
    // SAFETY: metadata type pointer from il2cpp.
    let mut kind = TypeKind::from_il2cpp(unsafe { (api.type_get_type)(ty) });
    if let Some(is_byref) = api.type_is_byref {
        // SAFETY: metadata type pointer.
        if unsafe { is_byref(ty) } != 0 {
            kind = TypeKind::ByRef;
        }
    }
    let mut class = None;
    if matches!(
        kind,
        TypeKind::ValueType | TypeKind::Class | TypeKind::Object | TypeKind::Array | TypeKind::SzArray
    ) {
        // SAFETY: metadata type pointer.
        let ptr = unsafe { (api.class_from_il2cpp_type)(ty) };
        if !ptr.is_null() {
            class = Some(ptr as usize);
        }
    }
    let size = if kind == TypeKind::ValueType {
        class.and_then(|klass| value_size(api, klass))
    } else {
        None
    };
    TypeView {
        kind,
        class,
        value_size: size,
    }
}

impl Catalog for CatalogView<'_> {
    fn images(&self) -> std::result::Result<Vec<usize>, CatalogError> {
        Ok(self.images.to_vec())
    }

    fn fallback_images(&self) -> std::result::Result<Vec<usize>, CatalogError> {
        Ok(self.fallback_images.to_vec())
    }

    fn class_from_name(
        &self,
        image: usize,
        namespace: &str,
        name: &str,
    ) -> std::result::Result<Option<usize>, CatalogError> {
        let namespace = CString::new(namespace).map_err(|_| CatalogError::Unavailable("name"))?;
        let name = CString::new(name).map_err(|_| CatalogError::Unavailable("name"))?;
        // SAFETY: image from metadata; C strings live for the call.
        let class = unsafe {
            (self.bound.api.class_from_name)(
                image as *const c_void,
                namespace.as_ptr(),
                name.as_ptr(),
            )
        };
        Ok((!class.is_null()).then_some(class as usize))
    }

    fn class_namespace(&self, klass: usize) -> std::result::Result<String, CatalogError> {
        // SAFETY: metadata class pointer.
        let ptr = unsafe { (self.bound.api.class_get_namespace)(klass as *mut c_void) };
        Ok(cstr_to_string(ptr).unwrap_or_default())
    }

    fn class_name(&self, klass: usize) -> std::result::Result<String, CatalogError> {
        // SAFETY: metadata class pointer.
        let ptr = unsafe { (self.bound.api.class_get_name)(klass as *mut c_void) };
        Ok(cstr_to_string(ptr).unwrap_or_default())
    }

    fn image_class_count(&self, image: usize) -> std::result::Result<usize, CatalogError> {
        let function = self
            .bound
            .api
            .image_get_class_count
            .ok_or(CatalogError::Unavailable("image_get_class_count"))?;
        // SAFETY: image from metadata.
        Ok(unsafe { function(image as *const c_void) })
    }

    fn image_class_at(
        &self,
        image: usize,
        index: usize,
    ) -> std::result::Result<Option<usize>, CatalogError> {
        let function = self
            .bound
            .api
            .image_get_class
            .ok_or(CatalogError::Unavailable("image_get_class"))?;
        // SAFETY: image from metadata; index checked by caller loop.
        let class = unsafe { function(image as *const c_void, index) };
        Ok((!class.is_null()).then_some(class as usize))
    }

    fn class_fields(&self, klass: usize) -> std::result::Result<Vec<FieldView>, CatalogError> {
        let api = &self.bound.api;
        let mut iter: *mut c_void = std::ptr::null_mut();
        let mut fields = Vec::new();
        loop {
            // SAFETY: metadata class; iter starts null and is owned by il2cpp.
            let field = unsafe { (api.class_get_fields)(klass as *mut c_void, &mut iter) };
            if field.is_null() {
                break;
            }
            if fields.len() >= MAX_FIELDS {
                return Err(CatalogError::Limit {
                    limit: MAX_FIELDS,
                    actual: MAX_FIELDS + 1,
                });
            }
            // SAFETY: field pointer from metadata.
            let name = cstr_to_string(unsafe { (api.field_get_name)(field) });
            // SAFETY: field pointer from metadata.
            let ty = unsafe { (api.field_get_type)(field) };
            let kind = if ty.is_null() {
                TypeKind::Other(255)
            } else {
                // SAFETY: type pointer from metadata.
                TypeKind::from_il2cpp(unsafe { (api.type_get_type)(ty) })
            };
            fields.push(FieldView {
                info: field as usize,
                name,
                kind,
            });
        }
        Ok(fields)
    }

    fn class_methods(&self, klass: usize) -> std::result::Result<Vec<MethodView>, CatalogError> {
        let api = &self.bound.api;
        let mut iter: *mut c_void = std::ptr::null_mut();
        let mut methods = Vec::new();
        loop {
            // SAFETY: metadata class; iter starts null and is owned by il2cpp.
            let method = unsafe { (api.class_get_methods)(klass as *mut c_void, &mut iter) };
            if method.is_null() {
                break;
            }
            if methods.len() >= MAX_METHODS {
                return Err(CatalogError::Limit {
                    limit: MAX_METHODS,
                    actual: MAX_METHODS + 1,
                });
            }
            // SAFETY: method pointer from metadata.
            let name = cstr_to_string(unsafe { (api.method_get_name)(method) });
            // SAFETY: method pointer from metadata.
            let count = unsafe { (api.method_get_param_count)(method) } as usize;
            if count > MAX_METHOD_PARAMS {
                return Err(CatalogError::Limit {
                    limit: MAX_METHOD_PARAMS,
                    actual: count,
                });
            }
            let mut params = Vec::with_capacity(count);
            for index in 0..count {
                // SAFETY: method pointer from metadata; index < count.
                let ty = unsafe { (api.method_get_param)(method, index as u32) };
                params.push(type_view(api, ty));
            }
            // SAFETY: method pointer from metadata.
            let ret = unsafe { (api.method_get_return_type)(method) };
            methods.push(MethodView {
                info: method as usize,
                name,
                params,
                returns: type_view(api, ret),
            });
        }
        Ok(methods)
    }

    fn field_from_name(
        &self,
        klass: usize,
        name: &str,
    ) -> std::result::Result<Option<usize>, CatalogError> {
        let name = CString::new(name).map_err(|_| CatalogError::Unavailable("name"))?;
        // SAFETY: metadata class; C string lives for the call.
        let field = unsafe {
            (self.bound.api.class_get_field_from_name)(klass as *mut c_void, name.as_ptr())
        };
        Ok((!field.is_null()).then_some(field as usize))
    }

    fn class_is_assignable_from(&self, base: usize, derived: usize) -> bool {
        class_is_assignable(&self.bound.api, base, derived)
    }
}

// ---------------------------------------------------------------------------
// Field / call marshal helpers
// ---------------------------------------------------------------------------

#[derive(Debug)]
enum WriteArg {
    Direct(usize),
    Buffer(Vec<u64>, usize),
}

struct PreparedWrite<'a> {
    bound: &'a Bound,
    arg: WriteArg,
    pins: Vec<u32>,
}

impl Drop for PreparedWrite<'_> {
    fn drop(&mut self) {
        if let Some(free) = self.bound.api.gchandle_free {
            for handle in self.pins.drain(..) {
                if handle != 0 {
                    // SAFETY: handles were created by gchandle_new in this scope.
                    unsafe { free(handle) };
                }
            }
        }
    }
}

struct Pins<'a> {
    bound: &'a Bound,
    handles: Vec<u32>,
}

impl<'a> Pins<'a> {
    fn new(bound: &'a Bound) -> Self {
        Self {
            bound,
            handles: Vec::new(),
        }
    }
    fn pin(&mut self, ptr: usize) -> Result<()> {
        let new_handle = self.bound.api.gchandle_new.ok_or(Error::Unsupported)?;
        // SAFETY: ptr is a live managed object.
        let handle = unsafe { new_handle(ptr as *mut c_void, 0) };
        if handle == 0 {
            return Err(Error::InvokeFailed);
        }
        self.handles.push(handle);
        Ok(())
    }
}

impl Drop for Pins<'_> {
    fn drop(&mut self) {
        if let Some(free) = self.bound.api.gchandle_free {
            for handle in self.handles.drain(..) {
                if handle != 0 {
                    // SAFETY: handles created by us in this scope.
                    unsafe { free(handle) };
                }
            }
        }
    }
}

fn add_buffer_word(words: &mut Vec<u64>, bytes: &[u8]) {
    let needed = bytes.len().div_ceil(8).max(1);
    words.resize(needed, 0);
    // SAFETY: words owns at least needed*8 bytes; copy only bytes.len().
    unsafe {
        std::ptr::copy_nonoverlapping(
            bytes.as_ptr(),
            words.as_mut_ptr() as *mut u8,
            bytes.len(),
        );
    }
}

impl Bound {
    fn decode_value(&self, kind: FieldKind, bytes: &[u8]) -> Result<Value> {
        Ok(match kind.raw {
            RawKind::Bool => Value::Bool(bytes.first().copied().unwrap_or(0) != 0),
            RawKind::I8 => Value::I8(bytes.first().copied().unwrap_or(0) as i8),
            RawKind::I16 => Value::I16(i16::from_le_bytes(
                bytes.try_into().map_err(|_| Error::FieldType)?,
            )),
            RawKind::I32 => Value::I32(i32::from_le_bytes(
                bytes.try_into().map_err(|_| Error::FieldType)?,
            )),
            RawKind::I64 => Value::I64(i64::from_le_bytes(
                bytes.try_into().map_err(|_| Error::FieldType)?,
            )),
            RawKind::F32 => Value::F32(f32::from_bits(u32::from_le_bytes(
                bytes.try_into().map_err(|_| Error::FieldType)?,
            ))),
            RawKind::Pointer => Value::Pointer(u64::from_le_bytes(
                bytes.try_into().map_err(|_| Error::FieldType)?,
            ) as usize),
            RawKind::String => {
                let ptr =
                    u64::from_le_bytes(bytes.try_into().map_err(|_| Error::FieldType)?) as usize;
                Value::String(self.managed_string(ptr)?)
            }
            RawKind::Object { class_ptr } => {
                let ptr =
                    u64::from_le_bytes(bytes.try_into().map_err(|_| Error::FieldType)?) as usize;
                if ptr == 0 {
                    Value::Object(None)
                } else {
                    let actual = object_class(&self.api, ptr).ok_or(Error::InstanceType)?;
                    if !class_is_assignable(&self.api, class_ptr, actual) {
                        return Err(Error::FieldType);
                    }
                    Value::Object(Some(self.intern_object(ptr)?))
                }
            }
            RawKind::ValueType { size, .. } => {
                if bytes.len() != size {
                    return Err(Error::FieldType);
                }
                let class = kind.value_class.ok_or(Error::AbiUnsupported)?;
                Value::ValueType(class, bytes.to_vec())
            }
        })
    }

    fn managed_string(&self, ptr: usize) -> Result<Option<String>> {
        if ptr == 0 {
            return Ok(None);
        }
        let length_fn = self.api.string_length.ok_or(Error::Unsupported)?;
        let chars_fn = self.api.string_chars.ok_or(Error::Unsupported)?;
        // SAFETY: ptr is a managed string pointer.
        let len = unsafe { length_fn(ptr as *mut c_void) };
        if len < 0 || len as usize > MAX_STRING_CHARS {
            return Err(Error::InvokeFailed);
        }
        if len == 0 {
            return Ok(Some(String::new()));
        }
        // SAFETY: ptr is a managed string pointer.
        let chars = unsafe { chars_fn(ptr as *mut c_void) };
        if chars.is_null() {
            return Err(Error::InvokeFailed);
        }
        // SAFETY: il2cpp returns `len` UTF-16 code units owned by the string.
        let slice = unsafe { std::slice::from_raw_parts(chars, len as usize) };
        Ok(Some(String::from_utf16_lossy(slice)))
    }

    fn create_string(&self, text: &str) -> Result<usize> {
        if text.len() > MAX_STRING_BYTES || text.as_bytes().contains(&0) {
            return Err(Error::InvalidArgument);
        }
        let c = CString::new(text).map_err(|_| Error::InvalidArgument)?;
        let new_fn = self.api.string_new.ok_or(Error::Unsupported)?;
        // SAFETY: c is NUL-terminated UTF-8 for the call.
        let ptr = unsafe { new_fn(c.as_ptr()) } as usize;
        if ptr == 0 {
            return Err(Error::InvokeFailed);
        }
        Ok(ptr)
    }

    fn prepare_write<'a>(&'a self, kind: FieldKind, value: &Value) -> Result<PreparedWrite<'a>> {
        let mut pins = Vec::new();
        let arg = match kind.raw {
            RawKind::Bool => match value {
                Value::Bool(v) => WriteArg::Buffer(vec![u64::from(*v as u8)], 1),
                Value::Bytes(b) if b.len() == 1 => {
                    let mut words = vec![0u64];
                    words[0] = u64::from(b[0]);
                    WriteArg::Buffer(words, 1)
                }
                _ => return Err(Error::FieldType),
            },
            RawKind::I8 => match value {
                Value::I8(v) => WriteArg::Buffer(vec![u64::from(*v as u8)], 1),
                Value::Bytes(b) if b.len() == 1 => WriteArg::Buffer(vec![u64::from(b[0])], 1),
                _ => return Err(Error::FieldType),
            },
            RawKind::I16 => match value {
                Value::I16(v) => WriteArg::Buffer(vec![u64::from(*v as u16)], 2),
                Value::Bytes(b) if b.len() == 2 => {
                    WriteArg::Buffer(vec![u64::from(u16::from_le_bytes([b[0], b[1]]))], 2)
                }
                _ => return Err(Error::FieldType),
            },
            RawKind::I32 => match value {
                Value::I32(v) => WriteArg::Buffer(vec![u64::from(*v as u32)], 4),
                Value::Bytes(b) if b.len() == 4 => WriteArg::Buffer(
                    vec![u64::from(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))],
                    4,
                ),
                _ => return Err(Error::FieldType),
            },
            RawKind::I64 => match value {
                Value::I64(v) => WriteArg::Buffer(vec![*v as u64], 8),
                Value::Bytes(b) if b.len() == 8 => {
                    WriteArg::Buffer(vec![u64::from_le_bytes(b.as_slice().try_into().unwrap())], 8)
                }
                _ => return Err(Error::FieldType),
            },
            RawKind::F32 => match value {
                Value::F32(v) => WriteArg::Buffer(vec![u64::from(v.to_bits())], 4),
                Value::Bytes(b) if b.len() == 4 => WriteArg::Buffer(
                    vec![u64::from(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))],
                    4,
                ),
                _ => return Err(Error::FieldType),
            },
            RawKind::Pointer => match value {
                Value::Pointer(v) => WriteArg::Direct(*v),
                _ => return Err(Error::FieldType),
            },
            RawKind::String => match value {
                Value::String(None) => WriteArg::Direct(0),
                Value::String(Some(text)) => {
                    let ptr = self.create_string(text)?;
                    pins.push(self.pin_value(ptr)?);
                    WriteArg::Direct(ptr)
                }
                _ => return Err(Error::FieldType),
            },
            RawKind::Object { class_ptr } => match value {
                Value::Object(None) => WriteArg::Direct(0),
                Value::Object(Some(object)) => {
                    let ptr = self.object_ptr(*object)?;
                    let actual = object_class(&self.api, ptr).ok_or(Error::InstanceType)?;
                    if !class_is_assignable(&self.api, class_ptr, actual) {
                        return Err(Error::FieldType);
                    }
                    WriteArg::Direct(ptr)
                }
                _ => return Err(Error::FieldType),
            },
            RawKind::ValueType { class_ptr, size } => match value {
                Value::ValueType(class, bytes) => {
                    let record = self.class_record(*class)?;
                    if record.klass != class_ptr || bytes.len() != size {
                        return Err(Error::FieldType);
                    }
                    let mut words = Vec::new();
                    add_buffer_word(&mut words, bytes);
                    WriteArg::Buffer(words, size)
                }
                Value::Bytes(bytes) if bytes.len() == size => {
                    let mut words = Vec::new();
                    add_buffer_word(&mut words, bytes);
                    WriteArg::Buffer(words, size)
                }
                _ => return Err(Error::FieldType),
            },
        };
        Ok(PreparedWrite {
            bound: self,
            arg,
            pins,
        })
    }

    fn pin_value(&self, ptr: usize) -> Result<u32> {
        let new_handle = self.api.gchandle_new.ok_or(Error::Unsupported)?;
        // SAFETY: ptr is a live managed object.
        let handle = unsafe { new_handle(ptr as *mut c_void, 0) };
        if handle == 0 {
            Err(Error::InvokeFailed)
        } else {
            Ok(handle)
        }
    }

    fn check_expected(&self, kind: FieldKind, expected: &Value) -> Result<()> {
        match (kind.raw, expected) {
            (RawKind::Bool, Value::Bool(_)) => Ok(()),
            (RawKind::I8, Value::I8(_)) => Ok(()),
            (RawKind::I16, Value::I16(_)) => Ok(()),
            (RawKind::I32, Value::I32(_)) => Ok(()),
            (RawKind::I64, Value::I64(_)) => Ok(()),
            (RawKind::F32, Value::F32(_)) => Ok(()),
            (RawKind::Pointer, Value::Pointer(_)) => Ok(()),
            (RawKind::String, Value::String(_)) => Ok(()),
            (RawKind::Object { .. }, Value::Object(None)) => Ok(()),
            (RawKind::Object { .. }, Value::Object(Some(object))) => {
                let _ = self.object_ptr(*object)?;
                Ok(())
            }
            (RawKind::ValueType { class_ptr, size }, Value::ValueType(class, bytes)) => {
                let record = self.class_record(*class)?;
                if record.klass != class_ptr || bytes.len() != size {
                    return Err(Error::FieldType);
                }
                Ok(())
            }
            (RawKind::ValueType { size, .. }, Value::Bytes(bytes)) if bytes.len() == size => Ok(()),
            _ => Err(Error::FieldType),
        }
    }

    fn validate_field_receiver(
        &self,
        record: &FieldRecord,
        on: Receiver,
    ) -> Result<Option<usize>> {
        match (record.is_static, on) {
            (true, Receiver::Static) => Ok(None),
            (false, Receiver::Instance(object)) => {
                let ptr = self.object_ptr(object)?;
                let actual = object_class(&self.api, ptr).ok_or(Error::InstanceType)?;
                if !class_is_assignable(&self.api, record.class_ptr, actual) {
                    return Err(Error::InstanceType);
                }
                Ok(Some(ptr))
            }
            _ => Err(Error::InvalidArgument),
        }
    }

    fn field_read_locked(
        &self,
        record: &FieldRecord,
        object: Option<usize>,
    ) -> Result<Value> {
        let size = record.kind.raw.size();
        if size == 0 || size > MAX_VALUE_BYTES {
            return Err(Error::AbiUnsupported);
        }
        let mut words = vec![0u64; size.div_ceil(8).max(1)];
        let buffer = words.as_mut_ptr() as *mut c_void;
        let get = self.api.field_get_value.ok_or(Error::Unsupported)?;
        let get_static = self
            .api
            .field_static_get_value
            .ok_or(Error::Unsupported)?;
        // SAFETY: field metadata pointer, object pointer validated, buffer
        // has at least `size` writable bytes.
        unsafe {
            if record.is_static {
                get_static(record.info as *mut c_void, buffer);
            } else {
                let object = object.ok_or(Error::InvalidArgument)?;
                get(object as *mut c_void, record.info as *mut c_void, buffer);
            }
        }
        // SAFETY: words owns size bytes; field read wrote exactly that layout.
        let bytes = unsafe { std::slice::from_raw_parts(buffer as *const u8, size) };
        self.decode_value(record.kind, bytes)
    }

    fn field_write_locked(
        &self,
        record: &FieldRecord,
        object: Option<usize>,
        prepared: &PreparedWrite<'_>,
    ) -> Result<()> {
        let set = self.api.field_set_value.ok_or(Error::Unsupported)?;
        let set_static = self
            .api
            .field_static_set_value
            .ok_or(Error::Unsupported)?;
        let value_ptr = match prepared.arg {
            WriteArg::Direct(ptr) => ptr as *mut c_void,
            WriteArg::Buffer(ref words, _) => words.as_ptr() as *mut c_void,
        };
        // SAFETY: record points to metadata, receiver was validated and the
        // prepared argument has the exact C layout expected by SetValueRaw.
        unsafe {
            if record.is_static {
                set_static(record.info as *mut c_void, value_ptr);
            } else {
                let object = object.ok_or(Error::InvalidArgument)?;
                set(object as *mut c_void, record.info as *mut c_void, value_ptr);
            }
        }
        Ok(())
    }

    fn class_has_default_ctor(&self, klass: usize) -> bool {
        let mut iter: *mut c_void = std::ptr::null_mut();
        loop {
            // SAFETY: class metadata; iter owned by il2cpp.
            let method = unsafe {
                (self.api.class_get_methods)(klass as *mut c_void, &mut iter)
            };
            if method.is_null() {
                return false;
            }
            // SAFETY: method metadata.
            let name = cstr_to_string(unsafe { (self.api.method_get_name)(method) });
            if name.as_deref() == Some(".ctor")
                // SAFETY: method metadata.
                && (unsafe { (self.api.method_get_param_count)(method) }) == 0
            {
                return true;
            }
        }
    }

    fn pod_class_ok(&self, class_ptr: usize, size: usize, depth: usize) -> bool {
        if !matches!(size, 1 | 2 | 4 | 8) || depth > 4 {
            return false;
        }
        // SAFETY: class_ptr from metadata.
        if (unsafe { (self.api.class_is_blittable)(class_ptr as *const c_void) }) == 0 {
            return false;
        }
        let mut iter: *mut c_void = std::ptr::null_mut();
        loop {
            // SAFETY: class_ptr metadata; iter owned by il2cpp.
            let field = unsafe {
                (self.api.class_get_fields)(class_ptr as *mut c_void, &mut iter)
            };
            if field.is_null() {
                break;
            }
            // SAFETY: field metadata.
            let ty = unsafe { (self.api.field_get_type)(field) };
            if ty.is_null() {
                return false;
            }
            // SAFETY: type metadata.
            let code = unsafe { (self.api.type_get_type)(ty) };
            match TypeKind::from_il2cpp(code) {
                TypeKind::Boolean
                | TypeKind::I1
                | TypeKind::U1
                | TypeKind::I2
                | TypeKind::U2
                | TypeKind::Char
                | TypeKind::I4
                | TypeKind::U4
                | TypeKind::I8
                | TypeKind::U8
                | TypeKind::Pointer => {}
                TypeKind::ValueType => {
                    // SAFETY: type metadata.
                    let nested = unsafe { (self.api.class_from_il2cpp_type)(ty) } as usize;
                    if nested == 0 {
                        return false;
                    }
                    let Some(nested_size) = value_size(&self.api, nested) else {
                        return false;
                    };
                    if !self.pod_class_ok(nested, nested_size, depth + 1) {
                        return false;
                    }
                }
                _ => return false,
            }
        }
        true
    }

    fn abi_for(&self, ty: ArgType, is_return: bool) -> Result<Option<Abi>> {
        Ok(Some(match ty {
            ArgType::Void => {
                if is_return {
                    return Ok(None);
                }
                return Err(Error::AbiUnsupported);
            }
            ArgType::I8 => Abi::I8,
            ArgType::I16 => Abi::I16,
            ArgType::I32 => Abi::I32,
            ArgType::I64 => Abi::I64,
            ArgType::F32 => Abi::F32,
            ArgType::Bool => Abi::I8,
            ArgType::Pointer | ArgType::String | ArgType::Object { .. } => Abi::Pointer,
            ArgType::ValueType { class_ptr, size, .. } => {
                if !self.pod_class_ok(class_ptr, size, 0) {
                    return Err(Error::AbiUnsupported);
                }
                pod_abi(size).ok_or(Error::AbiUnsupported)?
            }
            ArgType::Bytes { size } => pod_abi(size).ok_or(Error::AbiUnsupported)?,
        }))
    }

    fn encode_arg_into_buffer(
        &self,
        ty: ArgType,
        value: &Value,
        pins: &mut Pins<'_>,
    ) -> Result<Vec<u64>> {
        let mut words = Vec::new();
        match ty {
            ArgType::Void => return Err(Error::AbiUnsupported),
            ArgType::I8 => match value {
                Value::I8(v) => words.push(u64::from(*v as u8)),
                _ => return Err(Error::FieldType),
            },
            ArgType::I16 => match value {
                Value::I16(v) => words.push(u64::from(*v as u16)),
                _ => return Err(Error::FieldType),
            },
            ArgType::I32 => match value {
                Value::I32(v) => words.push(u64::from(*v as u32)),
                _ => return Err(Error::FieldType),
            },
            ArgType::I64 => match value {
                Value::I64(v) => words.push(*v as u64),
                _ => return Err(Error::FieldType),
            },
            ArgType::F32 => match value {
                Value::F32(v) => words.push(u64::from(v.to_bits())),
                _ => return Err(Error::FieldType),
            },
            ArgType::Bool => match value {
                Value::Bool(v) => words.push(u64::from(*v as u8)),
                _ => return Err(Error::FieldType),
            },
            ArgType::Pointer => match value {
                Value::Pointer(v) => words.push(*v as u64),
                _ => return Err(Error::FieldType),
            },
            ArgType::String => match value {
                Value::String(None) => words.push(0),
                Value::String(Some(text)) => {
                    let ptr = self.create_string(text)?;
                    pins.pin(ptr)?;
                    words.push(ptr as u64);
                }
                _ => return Err(Error::FieldType),
            },
            ArgType::Object {
                class_handle: _,
                class_ptr,
            } => match value {
                Value::Object(None) => words.push(0),
                Value::Object(Some(object)) => {
                    let ptr = self.object_ptr(*object)?;
                    let actual = object_class(&self.api, ptr).ok_or(Error::InstanceType)?;
                    if !class_is_assignable(&self.api, class_ptr, actual) {
                        return Err(Error::FieldType);
                    }
                    words.push(ptr as u64);
                }
                _ => return Err(Error::FieldType),
            },
            ArgType::ValueType {
                class: expected,
                class_ptr,
                size,
            } => match value {
                Value::ValueType(class, bytes) => {
                    let record = self.class_record(*class)?;
                    if record.klass != class_ptr || *class != expected || bytes.len() != size {
                        return Err(Error::FieldType);
                    }
                    add_buffer_word(&mut words, bytes);
                }
                _ => return Err(Error::FieldType),
            },
            ArgType::Bytes { size } => match value {
                Value::Bytes(bytes) if bytes.len() == size => add_buffer_word(&mut words, bytes),
                _ => return Err(Error::FieldType),
            },
        }
        Ok(words)
    }

    fn encode_arg_into_slot(
        &self,
        ty: ArgType,
        value: &Value,
        pins: &mut Pins<'_>,
    ) -> Result<u64> {
        if let Some(raw) = encode_scalar_slot(ty, value)? {
            return Ok(raw);
        }
        match ty {
            ArgType::String => match value {
                Value::String(None) => Ok(0),
                Value::String(Some(text)) => {
                    let ptr = self.create_string(text)?;
                    pins.pin(ptr)?;
                    Ok(ptr as u64)
                }
                _ => Err(Error::FieldType),
            },
            ArgType::Object { class_ptr, .. } => match value {
                Value::Object(None) => Ok(0),
                Value::Object(Some(object)) => {
                    let ptr = self.object_ptr(*object)?;
                    let actual = object_class(&self.api, ptr).ok_or(Error::InstanceType)?;
                    if !class_is_assignable(&self.api, class_ptr, actual) {
                        return Err(Error::FieldType);
                    }
                    Ok(ptr as u64)
                }
                _ => Err(Error::FieldType),
            },
            ArgType::ValueType {
                class: expected,
                class_ptr,
                size,
            } => match value {
                Value::ValueType(class, bytes) => {
                    let record = self.class_record(*class)?;
                    if record.klass != class_ptr || *class != expected || bytes.len() != size {
                        return Err(Error::FieldType);
                    }
                    if !self.pod_class_ok(class_ptr, size, 0) {
                        return Err(Error::AbiUnsupported);
                    }
                    call::pack_bytes(bytes).ok_or(Error::AbiUnsupported)
                }
                _ => Err(Error::FieldType),
            },
            ArgType::Bytes { size } => match value {
                Value::Bytes(bytes) if bytes.len() == size => {
                    call::pack_bytes(bytes).ok_or(Error::AbiUnsupported)
                }
                _ => Err(Error::FieldType),
            },
            ArgType::Void => Err(Error::AbiUnsupported),
            _ => Err(Error::FieldType),
        }
    }

    fn check_return_object(&self, ty: ArgType, ptr: usize) -> Result<()> {
        if ptr == 0 {
            return Ok(());
        }
        match ty {
            ArgType::Object { class_ptr, .. } => {
                let actual = object_class(&self.api, ptr).ok_or(Error::InstanceType)?;
                if !class_is_assignable(&self.api, class_ptr, actual) {
                    return Err(Error::FieldType);
                }
                Ok(())
            }
            ArgType::String => {
                let class = object_class(&self.api, ptr).ok_or(Error::InstanceType)?;
                // SAFETY: class metadata.
                let name = cstr_to_string(unsafe {
                    (self.api.class_get_name)(class as *mut c_void)
                })
                .unwrap_or_default();
                if name != "String" {
                    return Err(Error::FieldType);
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn decode_direct_return(&self, ty: ArgType, out: [u64; 2]) -> Result<Value> {
        if let Some(value) = decode_scalar_direct(ty, out) {
            return Ok(value);
        }
        let raw = out[0];
        Ok(match ty {
            ArgType::Void => Value::Void,
            ArgType::String => {
                let ptr = raw as usize;
                if ptr == 0 {
                    Value::String(None)
                } else {
                    self.check_return_object(ty, ptr)?;
                    Value::String(self.managed_string(ptr)?)
                }
            }
            ArgType::Object { .. } => {
                let ptr = raw as usize;
                if ptr == 0 {
                    Value::Object(None)
                } else {
                    self.check_return_object(ty, ptr)?;
                    Value::Object(Some(self.intern_object(ptr)?))
                }
            }
            ArgType::ValueType { class, size, .. } => {
                let bytes = raw.to_le_bytes();
                Value::ValueType(class, bytes[..size].to_vec())
            }
            ArgType::Bytes { size } => {
                let bytes = raw.to_le_bytes();
                Value::Bytes(bytes[..size].to_vec())
            }
            _ => return Err(Error::AbiUnsupported),
        })
    }

    fn decode_invoke_return(&self, ty: ArgType, result: usize) -> Result<Value> {
        if matches!(ty, ArgType::Void) {
            return Ok(Value::Void);
        }
        match ty {
            ArgType::Void => Ok(Value::Void),
            ArgType::String => {
                if result == 0 {
                    Ok(Value::String(None))
                } else {
                    self.check_return_object(ty, result)?;
                    Ok(Value::String(self.managed_string(result)?))
                }
            }
            ArgType::Object { .. } => {
                if result == 0 {
                    Ok(Value::Object(None))
                } else {
                    self.check_return_object(ty, result)?;
                    Ok(Value::Object(Some(self.intern_object(result)?)))
                }
            }
            _ => {
                if result == 0 {
                    return Err(Error::InvokeFailed);
                }
                let unbox = self.api.object_unbox.ok_or(Error::Unsupported)?;
                // SAFETY: result is a boxed value object returned by invoke.
                let data = unsafe { unbox(result as *mut c_void) } as *const u8;
                if data.is_null() {
                    return Err(Error::InvokeFailed);
                }
                let size = ty.size().ok_or(Error::AbiUnsupported)?;
                if size == 0 || size > MAX_VALUE_BYTES {
                    return Err(Error::AbiUnsupported);
                }
                // SAFETY: unboxed value has the declared size.
                let bytes = unsafe { std::slice::from_raw_parts(data, size) };
                Ok(match ty {
                    ArgType::I8 => Value::I8(bytes[0] as i8),
                    ArgType::I16 => Value::I16(i16::from_le_bytes(
                        bytes.try_into().map_err(|_| Error::FieldType)?,
                    )),
                    ArgType::I32 => Value::I32(i32::from_le_bytes(
                        bytes.try_into().map_err(|_| Error::FieldType)?,
                    )),
                    ArgType::I64 => Value::I64(i64::from_le_bytes(
                        bytes.try_into().map_err(|_| Error::FieldType)?,
                    )),
                    ArgType::F32 => Value::F32(f32::from_bits(u32::from_le_bytes(
                        bytes.try_into().map_err(|_| Error::FieldType)?,
                    ))),
                    ArgType::Bool => Value::Bool(bytes[0] != 0),
                    ArgType::Pointer => Value::Pointer(u64::from_le_bytes(
                        bytes.try_into().map_err(|_| Error::FieldType)?,
                    ) as usize),
                    ArgType::ValueType { class, .. } => Value::ValueType(class, bytes.to_vec()),
                    ArgType::Bytes { .. } => Value::Bytes(bytes.to_vec()),
                    _ => return Err(Error::AbiUnsupported),
                })
            }
        }
    }

    fn array_info(&self, object: usize) -> Result<(usize, usize, RawKind, usize, usize)> {
        let class = object_class(&self.api, object).ok_or(Error::InstanceType)?;
        let rank_fn = self.api.class_get_rank.ok_or(Error::Unsupported)?;
        // SAFETY: class metadata.
        let rank = unsafe { rank_fn(class as *const c_void) };
        if rank <= 0 {
            return Err(Error::InstanceType);
        }
        let length_fn = self.api.array_length.ok_or(Error::Unsupported)?;
        // SAFETY: validated array object.
        let length = unsafe { length_fn(object as *mut c_void) } as usize;
        let header_fn = self
            .api
            .array_object_header_size
            .ok_or(Error::Unsupported)?;
        // SAFETY: constant query.
        let header = unsafe { header_fn() } as usize;
        let element_fn = self
            .api
            .class_get_element_class
            .ok_or(Error::Unsupported)?;
        // SAFETY: array class metadata.
        let element_class = unsafe { element_fn(class as *mut c_void) } as usize;
        if element_class == 0 {
            return Err(Error::Unsupported);
        }
        let type_fn = self.api.class_get_type.ok_or(Error::Unsupported)?;
        // SAFETY: element class metadata.
        let element_type = unsafe { type_fn(element_class as *mut c_void) };
        if element_type.is_null() {
            return Err(Error::Unsupported);
        }
        let raw = raw_kind_from_type(&self.api, element_type)?;
        let size = raw.size();
        if size == 0 || size > MAX_VALUE_BYTES {
            return Err(Error::AbiUnsupported);
        }
        Ok((length, header, raw, element_class, size))
    }

    fn array_element_at(&self, object: usize, index: usize) -> Result<Value> {
        let (length, header, raw, element_class, size) = self.array_info(object)?;
        if index >= length {
            return Err(Error::InvalidArgument);
        }
        let offset = header
            .checked_add(index.checked_mul(size).ok_or(Error::InvalidArgument)?)
            .ok_or(Error::InvalidArgument)?;
        let address = object.checked_add(offset).ok_or(Error::InvalidArgument)?;
        // SAFETY: array bounds and element size validated; address is inside
        // the live managed array object.
        let bytes = unsafe { std::slice::from_raw_parts(address as *const u8, size) };
        let kind = match raw {
            RawKind::ValueType { class_ptr, size } => FieldKind {
                raw: RawKind::ValueType { class_ptr, size },
                value_class: Some(self.intern_class_ptr(element_class, None, None)?),
            },
            other => FieldKind {
                raw: other,
                value_class: None,
            },
        };
        self.decode_value(kind, bytes)
    }

    fn list_parts(&self, object: usize) -> Result<(usize, usize)> {
        let class = object_class(&self.api, object).ok_or(Error::InstanceType)?;
        let items_field = {
            let name = CString::new("_items").map_err(|_| Error::Unsupported)?;
            // SAFETY: class metadata; C string lives for call.
            unsafe {
                (self.api.class_get_field_from_name)(class as *mut c_void, name.as_ptr())
            }
        };
        let size_field = {
            let name = CString::new("_size").map_err(|_| Error::Unsupported)?;
            // SAFETY: class metadata; C string lives for call.
            unsafe {
                (self.api.class_get_field_from_name)(class as *mut c_void, name.as_ptr())
            }
        };
        if items_field.is_null() || size_field.is_null() {
            return Err(Error::Unsupported);
        }
        let get = self.api.field_get_value.ok_or(Error::Unsupported)?;
        let mut size_words = [0u64; 1];
        let mut items_words = [0u64; 1];
        // SAFETY: field metadata, validated object, buffers sized for int and pointer.
        unsafe {
            get(
                object as *mut c_void,
                size_field,
                size_words.as_mut_ptr() as *mut c_void,
            );
            get(
                object as *mut c_void,
                items_field,
                items_words.as_mut_ptr() as *mut c_void,
            );
        }
        let size = size_words[0] as u32 as i32;
        if size < 0 {
            return Err(Error::InvokeFailed);
        }
        let items = items_words[0] as usize;
        Ok((size as usize, items))
    }
}

/// Encode an integer/float/bool/pointer argument into one Win64 slot.
/// Returns `Ok(None)` for types that need a different representation
/// (strings, objects, value types or byte blocks).
pub(super) fn encode_scalar_slot(ty: ArgType, value: &Value) -> Result<Option<u64>> {
    Ok(Some(match ty {
        ArgType::I8 => match value {
            Value::I8(v) => (*v as i64) as u64,
            _ => return Err(Error::FieldType),
        },
        ArgType::I16 => match value {
            Value::I16(v) => (*v as i64) as u64,
            _ => return Err(Error::FieldType),
        },
        ArgType::I32 => match value {
            Value::I32(v) => (*v as i64) as u64,
            _ => return Err(Error::FieldType),
        },
        ArgType::I64 => match value {
            Value::I64(v) => *v as u64,
            _ => return Err(Error::FieldType),
        },
        ArgType::F32 => match value {
            Value::F32(v) => u64::from(v.to_bits()),
            _ => return Err(Error::FieldType),
        },
        ArgType::Bool => match value {
            Value::Bool(v) => u64::from(*v as u8),
            _ => return Err(Error::FieldType),
        },
        ArgType::Pointer => match value {
            Value::Pointer(v) => *v as u64,
            _ => return Err(Error::FieldType),
        },
        _ => return Ok(None),
    }))
}

/// Decode a scalar direct-call result from RAX/XMM0. Returns `None` for
/// handles, value types, byte blocks and void.
pub(super) fn decode_scalar_direct(ty: ArgType, out: [u64; 2]) -> Option<Value> {
    let raw = out[0];
    Some(match ty {
        ArgType::I8 => Value::I8((raw & 0xff) as u8 as i8),
        ArgType::I16 => Value::I16((raw & 0xffff) as u16 as i16),
        ArgType::I32 => Value::I32((raw & 0xffff_ffff) as u32 as i32),
        ArgType::I64 => Value::I64(raw as i64),
        ArgType::F32 => Value::F32(f32::from_bits(out[1] as u32)),
        ArgType::Bool => Value::Bool(raw & 0xff != 0),
        ArgType::Pointer => Value::Pointer(raw as usize),
        _ => return None,
    })
}

fn pod_abi(size: usize) -> Option<Abi> {
    match size {
        1 => Some(Abi::Pod1),
        2 => Some(Abi::Pod2),
        4 => Some(Abi::Pod4),
        8 => Some(Abi::Pod8),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Runtime implementation
// ---------------------------------------------------------------------------

impl Runtime for Bound {
    fn wait_ready(&self, timeout: Duration) -> Result<()> {
        self.wait_ready_impl(timeout)
    }

    fn build(&self) -> Result<Build> {
        let _ = self.enter()?;
        Ok(Build {
            ga_sha256: self.ga_sha256,
            capabilities: self.api.capabilities(),
        })
    }

    fn class(&self, namespace: &str, name: &str) -> Result<Class> {
        let info = self.enter()?;
        let key = (namespace.to_string(), name.to_string());
        {
            let state = self
                .state
                .lock()
                .map_err(|_| Error::RuntimeUnavailable)?;
            if let Some(&id) = state.class_cache.get(&key) {
                if state.classes.contains_key(&id) {
                    return Ok(Class(NonZeroUsize::new(id).ok_or(Error::ClassNotFound)?));
                }
            }
        }
        let catalog = self.catalog(&info);
        let resolved: ClassResolution = self
            .locator
            .resolve_class(&catalog, namespace, name)
            .map_err(|error| {
                self.set_diagnostic(error.to_string());
                error.runtime_error()
            })?;
        let record = ClassRecord {
            klass: resolved.klass,
            image: resolved.image,
            namespace: namespace.to_string(),
            name: name.to_string(),
        };
        let mut state = self
            .state
            .lock()
            .map_err(|_| Error::RuntimeUnavailable)?;
        let id = if let Some(&existing) = state.class_by_ptr.get(&resolved.klass) {
            existing
        } else {
            let id = state.alloc_id()?;
            state.class_by_ptr.insert(resolved.klass, id);
            state.classes.insert(id, record);
            id
        };
        state.class_cache.insert(key, id);
        Ok(Class(NonZeroUsize::new(id).ok_or(Error::ClassNotFound)?))
    }

    fn locate_class(
        &self,
        namespace: &str,
        name: &str,
        fields: &[ShapeField<'_>],
        ctor: &[ShapeKind],
    ) -> Result<Class> {
        let info = self.enter()?;
        let key = (namespace.to_string(), name.to_string());
        {
            let state = self
                .state
                .lock()
                .map_err(|_| Error::RuntimeUnavailable)?;
            if let Some(&id) = state.class_cache.get(&key) {
                if state.classes.contains_key(&id) {
                    return Ok(Class(NonZeroUsize::new(id).ok_or(Error::ClassNotFound)?));
                }
            }
        }
        let catalog = self.catalog(&info);
        let resolved = self
            .locator
            .resolve_shape(&catalog, namespace, name, fields, ctor)
            .map_err(|error| {
                self.set_diagnostic(error.to_string());
                error.runtime_error()
            })?;
        let class = self.intern_class_ptr(
            resolved.klass,
            Some(namespace.to_string()),
            Some(name.to_string()),
        )?;
        let mut state = self
            .state
            .lock()
            .map_err(|_| Error::RuntimeUnavailable)?;
        state.class_cache.insert(key, class.0.get());
        Ok(class)
    }

    fn field_target_class(&self, class: Class, name: &str) -> Result<Class> {
        let _info = self.enter()?;
        let record = self.class_record(class)?;
        let field = find_field_in_chain(&self.api, record.klass, name)?;
        // SAFETY: `field` is a metadata pointer returned by il2cpp for this class.
        let ty = unsafe { (self.api.field_get_type)(field) };
        if ty.is_null() {
            return Err(Error::FieldNotFound);
        }
        // SAFETY: metadata type pointer from the field.
        let kind = TypeKind::from_il2cpp(unsafe { (self.api.type_get_type)(ty) });
        // SAFETY: metadata type pointer from the field.
        let mut target = unsafe { (self.api.class_from_il2cpp_type)(ty) } as usize;
        if target == 0 {
            return Err(Error::Unsupported);
        }
        if matches!(kind, TypeKind::Array | TypeKind::SzArray) {
            let element = self
                .api
                .class_get_element_class
                .ok_or(Error::Unsupported)?;
            // SAFETY: array class metadata pointer.
            let elem = unsafe { element(target as *mut c_void) } as usize;
            if elem == 0 {
                return Err(Error::Unsupported);
            }
            target = elem;
        } else {
            // SAFETY: class metadata pointer.
            let class_name =
                cstr_to_string(unsafe { (self.api.class_get_name)(target as *mut c_void) })
                    .unwrap_or_default();
            if class_name.starts_with("List`1") || class_name.starts_with("IList`1") {
                // List<T> stores its elements in `T[] _items`; the array's
                // element class is available through the public il2cpp API on
                // every build, independent of inflated generic method views.
                let items = find_field_in_chain(&self.api, target, "_items")
                    .map_err(|_| Error::Unsupported)?;
                // SAFETY: field metadata pointer returned by il2cpp.
                let items_type = unsafe { (self.api.field_get_type)(items) };
                if items_type.is_null() {
                    return Err(Error::Unsupported);
                }
                // SAFETY: field type pointer.
                let items_class =
                    unsafe { (self.api.class_from_il2cpp_type)(items_type) } as usize;
                if items_class == 0 {
                    return Err(Error::Unsupported);
                }
                let element = self
                    .api
                    .class_get_element_class
                    .ok_or(Error::Unsupported)?;
                // SAFETY: array class metadata pointer.
                let elem = unsafe { element(items_class as *mut c_void) } as usize;
                if elem == 0 {
                    return Err(Error::Unsupported);
                }
                target = elem;
            }
        }
        self.intern_class_ptr(target, None, None)
    }

    fn base_class(&self, class: Class) -> Result<Option<Class>> {
        let _ = self.enter()?;
        let record = self.class_record(class)?;
        // SAFETY: metadata class pointer.
        let parent = unsafe { (self.api.class_get_parent)(record.klass as *mut c_void) };
        if parent.is_null() {
            Ok(None)
        } else {
            Ok(Some(self.intern_class_ptr(parent as usize, None, None)?))
        }
    }

    fn locate_class_with_ctor_param(&self, parameter: Class) -> Result<Class> {
        let info = self.enter()?;
        let parameter = self.class_record(parameter)?.klass;
        let catalog = self.catalog(&info);
        let images = catalog.images().map_err(|_| Error::StructuralUnavailable)?;
        let mut found = Vec::new();
        for image in images {
            let count = catalog
                .image_class_count(image)
                .map_err(|_| Error::StructuralUnavailable)?;
            if count > MAX_IMAGE_CLASSES {
                return Err(Error::StructuralLimit);
            }
            for index in 0..count {
                let Some(klass) = catalog
                    .image_class_at(image, index)
                    .map_err(|_| Error::StructuralUnavailable)?
                else {
                    continue;
                };
                if klass == 0 {
                    continue;
                }
                let methods = catalog
                    .class_methods(klass)
                    .map_err(|_| Error::StructuralUnavailable)?;
                let matched = methods.iter().any(|method| {
                    method.name.as_deref() == Some(".ctor")
                        && method.params.len() == 1
                        && method.params[0].class == Some(parameter)
                        && method.returns.kind == TypeKind::Void
                });
                if matched {
                    found.push(klass);
                    if found.len() > 1 {
                        return Err(Error::ClassAmbiguous);
                    }
                }
            }
        }
        let Some(klass) = found.pop() else {
            return Err(Error::ClassNotFound);
        };
        self.intern_class_ptr(klass, None, None)
    }

    fn method(
        &self,
        class: Class,
        name: &str,
        parameters: &[Type],
        returns: Type,
    ) -> Result<Method> {
        let info = self.enter()?;
        let class_record = self.class_record(class)?;
        let (specs, arg_types, ret_spec, ret_arg) = {
            let state = self
                .state
                .lock()
                .map_err(|_| Error::RuntimeUnavailable)?;
            self.resolve_type_specs(&state, parameters, &returns)?
        };
        let key = MethodKey {
            class: class.0.get(),
            name: name.to_string(),
            params: parameters.iter().map(type_key).collect(),
            returns: type_key(&returns),
        };
        {
            let state = self
                .state
                .lock()
                .map_err(|_| Error::RuntimeUnavailable)?;
            if let Some(&id) = state.method_cache.get(&key) {
                if state.methods.contains_key(&id) {
                    return Ok(Method(NonZeroUsize::new(id).ok_or(Error::MethodNotFound)?));
                }
            }
        }
        let label = class_record.label();
        let catalog = self.catalog(&info);
        let resolved = self
            .locator
            .resolve_method(
                &catalog,
                class_record.klass,
                &label,
                name,
                &specs,
                &ret_spec,
            )
            .map_err(|error| {
                self.set_diagnostic(error.to_string());
                error.runtime_error()
            })?;
        let info_ptr = resolved.info;
        // SAFETY: MethodInfo starts with its native methodPointer.
        let entry = unsafe { *(info_ptr as *const usize) };
        if entry == 0 || !is_executable_address(entry, Some(self.ga_base)) {
            let error = ResolveError::MethodPointerInvalid {
                class: label,
                name: name.to_string(),
                reason: if entry == 0 { "null" } else { "not_executable" },
            };
            self.set_diagnostic(error.to_string());
            return Err(Error::MethodNotFound);
        }
        let mut iflags = 0u32;
        // SAFETY: method metadata pointer.
        let flags = unsafe {
            (self.api.method_get_flags)(info_ptr as *const c_void, &mut iflags)
        };
        let is_static = flags & 0x10 != 0;
        // SAFETY: method metadata pointer.
        let declaring = unsafe { (self.api.method_get_class)(info_ptr as *const c_void) } as usize;
        let declaring_class = if declaring == 0 {
            class_record.klass
        } else {
            declaring
        };
        let record = MethodRecord {
            info: info_ptr,
            entry,
            class_handle: class.0.get(),
            declaring_class,
            is_static,
            params: arg_types,
            ret: ret_arg,
            gate: Arc::new(MethodGate::new()),
        };
        let mut state = self
            .state
            .lock()
            .map_err(|_| Error::RuntimeUnavailable)?;
        if let Some(&existing) = state.method_cache.get(&key) {
            if state.methods.contains_key(&existing) {
                return Ok(Method(
                    NonZeroUsize::new(existing).ok_or(Error::MethodNotFound)?,
                ));
            }
        }
        let id = state.alloc_id()?;
        state.methods.insert(id, record);
        state.method_cache.insert(key, id);
        Ok(Method(NonZeroUsize::new(id).ok_or(Error::MethodNotFound)?))
    }

    fn method_by_arity(
        &self,
        class: Class,
        name: &str,
        arguments: usize,
        returns: Option<Type>,
    ) -> Result<Method> {
        let info = self.enter()?;
        let class_record = self.class_record(class)?;
        let ret_spec = match &returns {
            Some(ty) => {
                let state = self
                    .state
                    .lock()
                    .map_err(|_| Error::RuntimeUnavailable)?;
                Some(arg_spec(&state, &self.api, ty)?.0)
            }
            None => None,
        };
        let ret_key = returns.as_ref().map(type_key);
        let cache_key = (class.0.get(), name.to_string(), arguments, ret_key);
        {
            let state = self
                .state
                .lock()
                .map_err(|_| Error::RuntimeUnavailable)?;
            if let Some(&id) = state.method_arity_cache.get(&cache_key) {
                if state.methods.contains_key(&id) {
                    return Ok(Method(NonZeroUsize::new(id).ok_or(Error::MethodNotFound)?));
                }
            }
        }
        let label = class_record.label();
        let catalog = self.catalog(&info);
        let resolved = self
            .locator
            .resolve_method_by_arity(
                &catalog,
                class_record.klass,
                &label,
                name,
                arguments,
                ret_spec.as_ref(),
            )
            .map_err(|error| {
                self.set_diagnostic(error.to_string());
                error.runtime_error()
            })?;
        let info_ptr = resolved.info;
        let (params, ret) = self.method_arg_types_from_info(info_ptr)?;
        if params.len() != arguments {
            return Err(Error::MethodNotFound);
        }
        let record = self.build_method_record(class, &class_record, info_ptr, params, ret)?;
        let mut state = self
            .state
            .lock()
            .map_err(|_| Error::RuntimeUnavailable)?;
        if let Some(&existing) = state.method_arity_cache.get(&cache_key) {
            if state.methods.contains_key(&existing) {
                return Ok(Method(
                    NonZeroUsize::new(existing).ok_or(Error::MethodNotFound)?,
                ));
            }
        }
        let id = state.alloc_id()?;
        state.methods.insert(id, record);
        state.method_arity_cache.insert(cache_key, id);
        Ok(Method(NonZeroUsize::new(id).ok_or(Error::MethodNotFound)?))
    }

    fn field(&self, class: Class, name: &str) -> Result<Field> {
        let info = self.enter()?;
        let class_record = self.class_record(class)?;
        let key = (class.0.get(), name.to_string());
        {
            let state = self
                .state
                .lock()
                .map_err(|_| Error::RuntimeUnavailable)?;
            if let Some(&id) = state.field_cache.get(&key) {
                if state.fields.contains_key(&id) {
                    return Ok(Field(NonZeroUsize::new(id).ok_or(Error::FieldNotFound)?));
                }
            }
        }
        let label = class_record.label();
        let catalog = self.catalog(&info);
        let field_info = self
            .locator
            .resolve_field(&catalog, class_record.klass, &label, name)
            .map_err(|error| {
                self.set_diagnostic(error.to_string());
                error.runtime_error()
            })?;
        // SAFETY: field metadata pointer.
        let flags = unsafe { (self.api.field_get_flags)(field_info as *mut c_void) };
        let is_static = flags & 0x10 != 0;
        let is_literal = flags & 0x40 != 0;
        // SAFETY: field metadata pointer.
        let ty = unsafe { (self.api.field_get_type)(field_info as *mut c_void) };
        let raw = raw_kind_from_type(&self.api, ty)?;
        let kind = if let RawKind::ValueType { class_ptr, .. } = raw {
            let value_class = self.intern_class_ptr(class_ptr, None, None)?;
            FieldKind {
                raw,
                value_class: Some(value_class),
            }
        } else {
            FieldKind {
                raw,
                value_class: None,
            }
        };
        if let Some(offset_fn) = self.api.field_get_offset {
            // SAFETY: field metadata pointer.
            let offset = unsafe { offset_fn(field_info as *mut c_void) };
            if !is_static && offset > (1 << 20) {
                return Err(Error::AbiUnsupported);
            }
        }
        let record = FieldRecord {
            info: field_info,
            class_handle: class.0.get(),
            class_ptr: class_record.klass,
            name: name.to_string(),
            is_static,
            is_literal,
            kind,
        };
        let mut state = self
            .state
            .lock()
            .map_err(|_| Error::RuntimeUnavailable)?;
        if let Some(&existing) = state.field_cache.get(&key) {
            if state.fields.contains_key(&existing) {
                return Ok(Field(
                    NonZeroUsize::new(existing).ok_or(Error::FieldNotFound)?,
                ));
            }
        }
        let id = state.alloc_id()?;
        state.fields.insert(id, record);
        state.field_cache.insert(key, id);
        Ok(Field(NonZeroUsize::new(id).ok_or(Error::FieldNotFound)?))
    }

    fn target(&self, method: Method) -> Result<Target> {
        let _info = self.enter()?;
        let record = self.method_record(method)?;
        let mut args: Vec<Abi> = Vec::new();
        if !record.is_static {
            args.push(Abi::Pointer);
        }
        for &param in &record.params {
            let abi = self.abi_for(param, false)?.ok_or(Error::AbiUnsupported)?;
            args.push(abi);
        }
        let returns = self.abi_for(record.ret, true)?;
        if args.len() > hooks::MAX_ARGS {
            return Err(Error::AbiUnsupported);
        }
        let address = NonZeroUsize::new(record.entry).ok_or(Error::MethodNotFound)?;
        let gate: Arc<dyn PatchGate> = record.gate.clone();
        // SAFETY: entry was resolved from metadata and verified executable in
        // GameAssembly; the derived physical signature matches the hook ABI
        // restrictions and the gate serializes install/restore with binding
        // direct calls.
        unsafe { Target::new(address, &args, returns, gate) }
    }

    fn read(&self, slot: Slot) -> Result<Value> {
        let _info = self.enter()?;
        let record = self.field_record(slot.field)?;
        let object = self.validate_field_receiver(&record, slot.on)?;
        let _guard = self
            .field_lock
            .lock()
            .map_err(|_| Error::RuntimeUnavailable)?;
        self.field_read_locked(&record, object)
    }

    fn write(&self, slot: Slot, value: &Value) -> Result<()> {
        let _info = self.enter()?;
        let record = self.field_record(slot.field)?;
        if record.is_literal {
            return Err(Error::InvalidArgument);
        }
        let object = self.validate_field_receiver(&record, slot.on)?;
        let prepared = self.prepare_write(record.kind, value)?;
        let _guard = self
            .field_lock
            .lock()
            .map_err(|_| Error::RuntimeUnavailable)?;
        self.field_write_locked(&record, object, &prepared)
    }

    fn compare_exchange(&self, slot: Slot, expected: &Value, next: &Value) -> Result<bool> {
        let _info = self.enter()?;
        let record = self.field_record(slot.field)?;
        if record.is_literal {
            return Err(Error::InvalidArgument);
        }
        let object = self.validate_field_receiver(&record, slot.on)?;
        self.check_expected(record.kind, expected)?;
        let prepared = self.prepare_write(record.kind, next)?;
        let _guard = self
            .field_lock
            .lock()
            .map_err(|_| Error::RuntimeUnavailable)?;
        let current = self.field_read_locked(&record, object)?;
        if !current.same(expected) {
            return Ok(false);
        }
        self.field_write_locked(&record, object, &prepared)?;
        Ok(true)
    }

    fn is_instance(&self, object: Object, class: Class) -> Result<bool> {
        let _info = self.enter()?;
        let ptr = self.object_ptr(object)?;
        let record = self.class_record(class)?;
        let actual = object_class(&self.api, ptr).ok_or(Error::InstanceType)?;
        Ok(class_is_assignable(&self.api, record.klass, actual))
    }

    fn read_string(&self, object: Object) -> Result<String> {
        let _info = self.enter()?;
        let ptr = self.object_ptr(object)?;
        let class = object_class(&self.api, ptr).ok_or(Error::InstanceType)?;
        // SAFETY: class metadata.
        let name = cstr_to_string(unsafe {
            (self.api.class_get_name)(class as *mut c_void)
        })
        .unwrap_or_default();
        if name != "String" {
            return Err(Error::InstanceType);
        }
        self.managed_string(ptr)?
            .ok_or(Error::InstanceType)
    }

    fn new_string(&self, text: &str) -> Result<Object> {
        let _info = self.enter()?;
        let ptr = self.create_string(text)?;
        self.intern_object(ptr)
    }

    fn new_object(&self, class: Class) -> Result<Object> {
        let _info = self.enter()?;
        let record = self.class_record(class)?;
        let new_fn = self.api.object_new.ok_or(Error::Unsupported)?;
        // SAFETY: class metadata pointer.
        let object = unsafe { new_fn(record.klass as *const c_void) } as usize;
        if object == 0 {
            return Err(Error::InvokeFailed);
        }
        // Only run the default constructor when metadata actually has a
        // parameterless `.ctor`; ObjectInit asserts when it is missing.
        if self.class_has_default_ctor(record.klass) {
            if let Some(init) = self.api.runtime_object_init_exception {
                let mut exc: *mut c_void = std::ptr::null_mut();
                // SAFETY: fresh object, writable exception slot.
                unsafe { init(object as *mut c_void, &mut exc) };
                if !exc.is_null() {
                    return Err(Error::InvokeFailed);
                }
            } else if let Some(init) = self.api.runtime_object_init {
                // SAFETY: fresh object with a parameterless constructor.
                unsafe { init(object as *mut c_void) };
            }
        }
        self.intern_object(object)
    }

    fn len(&self, collection: Collection) -> Result<usize> {
        let _info = self.enter()?;
        match collection {
            Collection::Array(object) => {
                let ptr = self.object_ptr(object)?;
                let (length, _, _, _, _) = self.array_info(ptr)?;
                Ok(length)
            }
            Collection::List(object) => {
                let ptr = self.object_ptr(object)?;
                let (size, _) = self.list_parts(ptr)?;
                Ok(size)
            }
        }
    }

    fn element(&self, collection: Collection, index: usize) -> Result<Value> {
        let _info = self.enter()?;
        match collection {
            Collection::Array(object) => {
                let ptr = self.object_ptr(object)?;
                self.array_element_at(ptr, index)
            }
            Collection::List(object) => {
                let ptr = self.object_ptr(object)?;
                let (size, items) = self.list_parts(ptr)?;
                if index >= size {
                    return Err(Error::InvalidArgument);
                }
                if items == 0 {
                    return Err(Error::InvokeFailed);
                }
                let length_fn = self.api.array_length.ok_or(Error::Unsupported)?;
                // SAFETY: items is the live backing array.
                let array_len = unsafe { length_fn(items as *mut c_void) } as usize;
                if index >= array_len {
                    return Err(Error::InvokeFailed);
                }
                self.array_element_at(items, index)
            }
        }
    }

    fn call(&self, method: Method, on: Receiver, args: &[Value], mode: CallMode) -> Result<Value> {
        let _info = self.enter()?;
        let record = self.method_record(method)?;
        if args.len() != record.params.len() {
            return Err(Error::InvalidArgument);
        }
        let receiver = match (record.is_static, on) {
            (true, Receiver::Static) => None,
            (false, Receiver::Instance(object)) => {
                let ptr = self.object_ptr(object)?;
                let actual = object_class(&self.api, ptr).ok_or(Error::InstanceType)?;
                if !class_is_assignable(&self.api, record.declaring_class, actual) {
                    return Err(Error::InstanceType);
                }
                Some(ptr)
            }
            _ => return Err(Error::InvalidArgument),
        };
        match mode {
            CallMode::Invoke => {
                let invoke = self.api.runtime_invoke.ok_or(Error::Unsupported)?;
                if self.api.object_unbox.is_none() {
                    return Err(Error::AbiUnsupported);
                }
                let mut pins = Pins::new(self);
                let mut buffers: Vec<Vec<u64>> = Vec::with_capacity(args.len());
                for (ty, value) in record.params.iter().zip(args) {
                    buffers.push(self.encode_arg_into_buffer(*ty, value, &mut pins)?);
                }
                let mut params: Vec<*mut c_void> = buffers
                    .iter_mut()
                    .map(|words| words.as_mut_ptr() as *mut c_void)
                    .collect();
                let mut exc: *mut c_void = std::ptr::null_mut();
                // SAFETY: method metadata pointer, receiver/args validated and
                // buffers alive for the call.
                let result = unsafe {
                    invoke(
                        record.info as *const c_void,
                        receiver.unwrap_or(0) as *mut c_void,
                        params.as_mut_ptr(),
                        &mut exc,
                    )
                };
                if !exc.is_null() {
                    return Err(Error::InvokeFailed);
                }
                let value = self.decode_invoke_return(record.ret, result as usize)?;
                drop(pins);
                Ok(value)
            }
            CallMode::Direct => {
                if record.params.len() + usize::from(receiver.is_some()) > MAX_CALL_ARGS {
                    return Err(Error::AbiUnsupported);
                }
                let mut slots = [0u64; call::MAX_SLOTS];
                let mut position = 0usize;
                if let Some(ptr) = receiver {
                    slots[position] = ptr as u64;
                    position += 1;
                }
                let mut pins = Pins::new(self);
                for (ty, value) in record.params.iter().zip(args) {
                    if position >= call::MAX_SLOTS {
                        return Err(Error::AbiUnsupported);
                    }
                    slots[position] = self.encode_arg_into_slot(*ty, value, &mut pins)?;
                    position += 1;
                }
                let _shared = record.gate.shared()?;
                // SAFETY: entry and physical signature were verified when the
                // method handle was created.
                let output = unsafe { call::invoke(record.entry, &slots) };
                let value = self.decode_direct_return(record.ret, output)?;
                drop(pins);
                Ok(value)
            }
        }
    }
}

impl Drop for Bound {
    fn drop(&mut self) {
        let _ = self.init.restore();
        let roots: Vec<u32> = match self.state.lock() {
            Ok(mut state) => state.roots.drain().map(|(_, gchandle)| gchandle).collect(),
            Err(_) => Vec::new(),
        };
        if let Some(free) = self.api.gchandle_free {
            for gchandle in roots {
                if gchandle != 0 {
                    // SAFETY: handle created by this binding and not freed yet.
                    unsafe { free(gchandle) };
                }
            }
        }
    }
}

pub(super) fn bind() -> Result<Arc<dyn Runtime>> {
    let ga_module = module_handle(exports::GAME_ASSEMBLY).ok_or(Error::RuntimeUnavailable)?;
    let up_module = module_handle(exports::UNITY_PLAYER).ok_or(Error::RuntimeUnavailable)?;
    let ga_path = module_path(ga_module).ok_or(Error::RuntimeUnavailable)?;
    let up_path = module_path(up_module).ok_or(Error::RuntimeUnavailable)?;
    let ga_bytes = read_image(&ga_path)?;
    let up_bytes = read_image(&up_path)?;
    let canonical = exports::canonical_names().map_err(|_| Error::RuntimeUnavailable)?;
    let resolved = exports::resolve(&ga_bytes, &up_bytes, &canonical).map_err(|error| {
        super::record_diagnostic(error.to_string());
        Error::RuntimeUnavailable
    })?;
    let ga_image = PeImage::parse(&ga_bytes).map_err(|_| Error::RuntimeUnavailable)?;
    let ga_base = ga_module as usize;
    let mut addresses: BTreeMap<String, usize> = BTreeMap::new();
    for (name, function) in &resolved.mapping {
        if !ga_image.is_executable_rva(function.rva) {
            return Err(Error::RuntimeUnavailable);
        }
        let address = ga_base
            .checked_add(function.rva as usize)
            .ok_or(Error::RuntimeUnavailable)?;
        if !is_executable_address(address, Some(ga_base)) {
            return Err(Error::RuntimeUnavailable);
        }
        addresses.insert(name.clone(), address);
    }
    let api = Il2CppApi::bind(&addresses).map_err(|error| {
        super::record_diagnostic(error.to_string());
        Error::RuntimeUnavailable
    })?;
    if !api.has_callable_init() {
        return Err(Error::RuntimeUnavailable);
    }
    let readiness = neo_portable_lethe::current().map_err(|error| {
        super::record_diagnostic(format!("PortableLethe readiness check failed: {error}"));
        Error::RuntimeUnavailable
    })?;
    let init = InitSource::for_process(&api, readiness)?;
    let ga_sha256 =
        parse_hex32(&resolved.identity.ga_sha256).ok_or(Error::RuntimeUnavailable)?;
    let locator = Locator::new(members::embedded_structural_hints().cloned());
    let bound = Bound {
        api,
        ga_sha256,
        ga_base,
        init,
        readiness: Mutex::new(Stage::Waiting),
        wait_lock: Mutex::new(()),
        locator,
        state: Mutex::new(State::new()),
        field_lock: Mutex::new(()),
        last_diagnostic: Mutex::new(String::new()),
    };
    Ok(Arc::new(bound))
}

#[cfg(test)]
pub(super) fn test_unready_bound() -> Bound {
    let api = super::api::test_api();
    let init = Arc::new(InitState {
        observed: AtomicBool::new(false),
        hooks: Mutex::new(HookRegistry::default()),
        restored: AtomicBool::new(false),
    });
    Bound {
        api,
        ga_sha256: [0u8; 32],
        ga_base: 0,
        init: InitSource::Observer(init),
        readiness: Mutex::new(Stage::Waiting),
        wait_lock: Mutex::new(()),
        locator: Locator::new(None),
        state: Mutex::new(State::new()),
        field_lock: Mutex::new(()),
        last_diagnostic: Mutex::new(String::new()),
    }
}

#[cfg(test)]
#[test]
fn portable_lethe_accepts_only_ready_and_still_requires_metadata() {
    let mut bound = test_unready_bound();
    for state in [Readiness::Missing, Readiness::Pending] {
        assert!(matches!(
            InitSource::for_process(&bound.api, state),
            Err(Error::InitTimeout)
        ));
    }
    bound.init = InitSource::for_process(&bound.api, Readiness::Ready).unwrap();
    assert!(bound.init.observed());
    assert!(bound.ready_info().is_err());
    assert!(bound.init.restore().is_ok());
}
