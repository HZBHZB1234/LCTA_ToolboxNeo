//! Game member resolution through the verified `il2cpp_*` C API.
//!
//! Exact lookup is always attempted first: assembly/image, namespace, class
//! name, method name, parameter count and parameter type kinds (plus return
//! kind when requested). After an exact class/method lookup fails, the
//! resolver tries obfuscation adaptation:
//! * build-bound class aliases (`data/aliases.json`) are an optional fast path
//!   and are used only when the current GameAssembly SHA-256 matches;
//! * structural locators (`data/structural.json`) are build-independent: a
//!   renamed class is found by unique invariant anchors (field names/kinds plus
//!   constructor signature), and a renamed method by a unique signature inside
//!   the already resolved class. Ambiguous or missing candidates fail closed.
//! Results are cached per domain generation; a domain change clears every
//! cached class/method/field handle.
#![cfg(windows)]
use crate::bindings::Il2CppApi;
use neo_game_enhancement::mapping::{
    embedded_alias_table, embedded_structural_hints, AliasStatus, AliasTable, AnchorKind,
    ClassAlias, ClassHint, StructuralHints, OBFUSCATED_11,
};
use std::collections::HashMap;
use std::ffi::{c_void, CStr, CString};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

pub const MAX_ASSEMBLIES: usize = 4096;
pub const MAX_METHODS: usize = 4096;
pub const MAX_FIELDS: usize = 4096;
/// Structural class scans walk every type of the target image once (then the
/// result is cached). Refuse pathological images instead of stalling.
pub const MAX_IMAGE_CLASSES: usize = 131_072;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TypeKind {
    Void,
    Boolean,
    Char,
    I1,
    U1,
    I2,
    U2,
    I4,
    U4,
    I8,
    U8,
    R4,
    R8,
    String,
    Pointer,
    ByRef,
    ValueType,
    Class,
    Array,
    SzArray,
    Object,
    Other(u8),
}

impl TypeKind {
    pub fn from_il2cpp(code: i32) -> Self {
        match code {
            1 => TypeKind::Void,
            2 => TypeKind::Boolean,
            3 => TypeKind::Char,
            4 => TypeKind::I1,
            5 => TypeKind::U1,
            6 => TypeKind::I2,
            7 => TypeKind::U2,
            8 => TypeKind::I4,
            9 => TypeKind::U4,
            10 => TypeKind::I8,
            11 => TypeKind::U8,
            12 => TypeKind::R4,
            13 => TypeKind::R8,
            14 => TypeKind::String,
            15 => TypeKind::Pointer,
            16 => TypeKind::ByRef,
            17 => TypeKind::ValueType,
            18 => TypeKind::Class,
            20 => TypeKind::Array,
            28 => TypeKind::Object,
            29 => TypeKind::SzArray,
            other => TypeKind::Other(other.clamp(0, 255) as u8),
        }
    }
    pub fn matches(self, code: i32) -> bool {
        self == Self::from_il2cpp(code)
    }
    pub fn size(self) -> Option<usize> {
        match self {
            TypeKind::Boolean | TypeKind::I1 | TypeKind::U1 => Some(1),
            TypeKind::I2 | TypeKind::U2 | TypeKind::Char => Some(2),
            TypeKind::I4 | TypeKind::U4 | TypeKind::R4 => Some(4),
            TypeKind::I8 | TypeKind::U8 | TypeKind::R8 => Some(8),
            TypeKind::Pointer
            | TypeKind::String
            | TypeKind::Class
            | TypeKind::Array
            | TypeKind::SzArray
            | TypeKind::Object => Some(std::mem::size_of::<usize>()),
            _ => None,
        }
    }
}

impl From<AnchorKind> for TypeKind {
    fn from(kind: AnchorKind) -> Self {
        match kind {
            AnchorKind::Void => TypeKind::Void,
            AnchorKind::Boolean => TypeKind::Boolean,
            AnchorKind::Char => TypeKind::Char,
            AnchorKind::I1 => TypeKind::I1,
            AnchorKind::U1 => TypeKind::U1,
            AnchorKind::I2 => TypeKind::I2,
            AnchorKind::U2 => TypeKind::U2,
            AnchorKind::I4 => TypeKind::I4,
            AnchorKind::U4 => TypeKind::U4,
            AnchorKind::I8 => TypeKind::I8,
            AnchorKind::U8 => TypeKind::U8,
            AnchorKind::R4 => TypeKind::R4,
            AnchorKind::R8 => TypeKind::R8,
            AnchorKind::String => TypeKind::String,
            AnchorKind::Pointer => TypeKind::Pointer,
            AnchorKind::ByRef => TypeKind::ByRef,
            AnchorKind::ValueType => TypeKind::ValueType,
            AnchorKind::Class => TypeKind::Class,
            AnchorKind::Array => TypeKind::Array,
            AnchorKind::SzArray => TypeKind::SzArray,
            AnchorKind::Object => TypeKind::Object,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MemberError {
    DomainUnavailable,
    DomainChanged,
    ClassNotFound {
        assembly: String,
        namespace: String,
        name: String,
        candidates: usize,
    },
    ClassAmbiguous {
        assembly: String,
        namespace: String,
        name: String,
        candidates: Vec<String>,
    },
    ClassStructuralUnavailable {
        assembly: String,
        namespace: String,
        name: String,
        reason: &'static str,
    },
    ClassStructuralLimit {
        assembly: String,
        namespace: String,
        name: String,
        classes: usize,
    },
    MethodNotFound {
        class: String,
        name: String,
        params: usize,
    },
    MethodAmbiguous {
        class: String,
        name: String,
        matches: usize,
        candidates: Vec<String>,
    },
    MethodPointerInvalid {
        class: String,
        name: String,
        reason: &'static str,
    },
    FieldNotFound {
        class: String,
        name: String,
    },
    FieldTypeMismatch {
        name: String,
        expected: TypeKind,
        actual: TypeKind,
    },
    FieldOffsetInvalid {
        name: String,
        offset: usize,
    },
    InvalidObject,
    LimitExceeded,
}

impl MemberError {
    pub fn code(&self) -> &'static str {
        match self {
            MemberError::DomainUnavailable => "domain_unavailable",
            MemberError::DomainChanged => "domain_changed",
            MemberError::ClassNotFound { .. } => "class_not_found",
            MemberError::ClassAmbiguous { .. } => "class_ambiguous",
            MemberError::ClassStructuralUnavailable { .. } => "structural_unavailable",
            MemberError::ClassStructuralLimit { .. } => "structural_limit",
            MemberError::MethodNotFound { .. } => "method_not_found",
            MemberError::MethodAmbiguous { .. } => "method_ambiguous",
            MemberError::MethodPointerInvalid { .. } => "method_pointer_invalid",
            MemberError::FieldNotFound { .. } => "field_not_found",
            MemberError::FieldTypeMismatch { .. } => "field_type_mismatch",
            MemberError::FieldOffsetInvalid { .. } => "field_offset_invalid",
            MemberError::InvalidObject => "invalid_object",
            MemberError::LimitExceeded => "limit_exceeded",
        }
    }
}

impl std::fmt::Display for MemberError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MemberError::ClassNotFound {
                assembly,
                namespace,
                name,
                candidates,
            } => {
                write!(
                    f,
                    "class not found: {assembly}!{namespace}.{name} (candidates={candidates})"
                )
            }
            MemberError::ClassAmbiguous {
                assembly,
                namespace,
                name,
                candidates,
            } => {
                write!(
                    f,
                    "class ambiguous: {assembly}!{namespace}.{name} (candidates={}: {})",
                    candidates.len(),
                    candidates.join(", ")
                )
            }
            MemberError::ClassStructuralUnavailable {
                assembly,
                namespace,
                name,
                reason,
            } => {
                write!(
                    f,
                    "structural locator unavailable: {assembly}!{namespace}.{name} ({reason})"
                )
            }
            MemberError::ClassStructuralLimit {
                assembly,
                namespace,
                name,
                classes,
            } => {
                write!(
                    f,
                    "structural locator limit exceeded: {assembly}!{namespace}.{name} ({classes} classes)"
                )
            }
            MemberError::MethodNotFound {
                class,
                name,
                params,
            } => {
                write!(f, "method not found: {class}.{name}/{params}")
            }
            MemberError::MethodAmbiguous {
                class,
                name,
                matches,
                candidates,
            } => {
                write!(
                    f,
                    "method ambiguous: {class}.{name} ({matches} matches: {})",
                    candidates.join(", ")
                )
            }
            other => write!(f, "{}", other.code()),
        }
    }
}

impl std::error::Error for MemberError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClassSource {
    /// Canonical namespace/name matched directly.
    Exact,
    /// Build-bound alias table supplied the native namespace/name.
    Alias,
    /// Unique structural anchor match inside the target assembly image.
    Structural,
}

#[derive(Clone, Debug)]
pub struct ResolvedClass {
    pub class: usize,
    pub image: usize,
    pub assembly: String,
    pub namespace: String,
    pub name: String,
    pub source: ClassSource,
}

#[derive(Clone, Copy, Debug)]
pub struct ResolvedMethod {
    pub info: usize,
    pub pointer: usize,
    pub param_count: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct ResolvedField {
    pub info: usize,
    pub offset: usize,
    pub kind: TypeKind,
}

#[derive(Default)]
struct MemberCache {
    domain: usize,
    classes: HashMap<(String, String, String), ResolvedClass>,
    methods: HashMap<(usize, String, Vec<TypeKind>, Option<TypeKind>), ResolvedMethod>,
    fields: HashMap<(usize, String, Option<TypeKind>), ResolvedField>,
}

pub struct MemberResolver {
    api: Arc<Il2CppApi>,
    cache: Mutex<MemberCache>,
    aliases: Option<AliasTable>,
    structural: StructuralHints,
    ga_sha256: Option<String>,
    alias_hits: AtomicUsize,
    structural_hits: AtomicUsize,
}

impl MemberResolver {
    pub fn new(api: Arc<Il2CppApi>) -> Self {
        Self::with_build(api, None)
    }

    /// Production constructor: binds the optional alias table to the current
    /// audited build identity (GameAssembly SHA-256). Without a matching
    /// digest the alias fast path is disabled; structural locators still work.
    pub fn with_build(api: Arc<Il2CppApi>, ga_sha256: Option<String>) -> Self {
        Self::with_mapping(
            api,
            ga_sha256,
            embedded_alias_table().cloned(),
            embedded_structural_hints().cloned().unwrap_or_default(),
        )
    }

    /// Test/embedding constructor with explicit alias and structural tables.
    pub fn with_mapping(
        api: Arc<Il2CppApi>,
        ga_sha256: Option<String>,
        aliases: Option<AliasTable>,
        structural: StructuralHints,
    ) -> Self {
        Self {
            api,
            cache: Mutex::new(MemberCache::default()),
            aliases,
            structural,
            ga_sha256,
            alias_hits: AtomicUsize::new(0),
            structural_hits: AtomicUsize::new(0),
        }
    }

    pub fn api(&self) -> &Arc<Il2CppApi> {
        &self.api
    }

    /// Sanitized alias-table status for snapshots/logs (no full hash or alias
    /// contents). `used` counts alias resolutions in this resolver instance.
    pub fn alias_status(&self) -> AliasStatus {
        match &self.aliases {
            Some(table) => {
                let mut status = table.status(self.ga_sha256.as_deref());
                status.used = self.alias_hits.load(Ordering::Relaxed);
                status
            }
            None => AliasStatus::disabled(),
        }
    }

    /// One-line, desensitized mapping diagnostic (alias table + structural
    /// locator counters). Never includes game payloads or full digests.
    pub fn mapping_diagnostic(&self) -> String {
        let status = self.alias_status();
        format!(
            "aliases schema={} entries={} build={} build_matches={} enabled={} used={}; structural hints={} hits={}",
            status.schema,
            status.entries,
            if status.build_prefix.is_empty() { "-" } else { &status.build_prefix },
            status.build_matches,
            status.enabled,
            status.used,
            self.structural.hints.len(),
            self.structural_hits.load(Ordering::Relaxed)
        )
    }

    /// Invalidates every cached handle (used on stop / domain change).
    pub fn invalidate(&self) {
        if let Ok(mut cache) = self.cache.lock() {
            *cache = MemberCache::default();
        }
    }

    fn current_domain(&self) -> Result<usize, MemberError> {
        let domain = unsafe { (self.api.domain_get)() } as usize;
        if domain == 0 {
            return Err(MemberError::DomainUnavailable);
        }
        Ok(domain)
    }

    fn sync_domain(&self, cache: &mut MemberCache, domain: usize) {
        if cache.domain != domain {
            *cache = MemberCache {
                domain,
                ..Default::default()
            };
        }
    }

    fn assembly_images(
        &self,
        domain: usize,
        target_assembly: &str,
    ) -> Result<Vec<usize>, MemberError> {
        let mut count = 0usize;
        let assemblies =
            unsafe { (self.api.domain_get_assemblies)(domain as *mut _, &mut count as *mut usize) };
        if assemblies.is_null() || count == 0 {
            return Err(MemberError::DomainUnavailable);
        }
        if count > MAX_ASSEMBLIES {
            return Err(MemberError::LimitExceeded);
        }
        let list = unsafe { std::slice::from_raw_parts(assemblies, count) };
        let mut images = Vec::new();
        for assembly_ptr in list {
            let image =
                unsafe { (self.api.assembly_get_image)(*assembly_ptr as *const _) } as usize;
            if image == 0 {
                continue;
            }
            if let Some(image_name) = self.api.image_get_name {
                let image_name_ptr = unsafe { image_name(image as *mut _) };
                if image_name_ptr.is_null() {
                    continue;
                }
                let image_name = unsafe { CStr::from_ptr(image_name_ptr) }
                    .to_string_lossy()
                    .into_owned();
                if normalize_assembly(&image_name) != normalize_assembly(target_assembly) {
                    continue;
                }
            }
            images.push(image);
        }
        Ok(images)
    }

    fn active_alias(&self, assembly: &str, namespace: &str, name: &str) -> Option<&ClassAlias> {
        let table = self.aliases.as_ref()?;
        if !table.matches_build(self.ga_sha256.as_deref()) {
            return None;
        }
        table.lookup(assembly, namespace, name)
    }

    fn class_label(&self, klass: usize) -> String {
        let ns = unsafe { (self.api.class_get_namespace)(klass as *mut _) };
        let name = unsafe { (self.api.class_get_name)(klass as *mut _) };
        let ns = if ns.is_null() {
            String::new()
        } else {
            unsafe { CStr::from_ptr(ns) }
                .to_string_lossy()
                .into_owned()
        };
        let name = if name.is_null() {
            String::new()
        } else {
            unsafe { CStr::from_ptr(name) }
                .to_string_lossy()
                .into_owned()
        };
        if name.is_empty() {
            format!("#{klass:x}")
        } else if ns.is_empty() {
            name
        } else {
            format!("{ns}.{name}")
        }
    }

    fn class_matches_hint(&self, klass: usize, hint: &ClassHint) -> bool {
        let ns = unsafe { (self.api.class_get_namespace)(klass as *mut _) };
        let ns = if ns.is_null() {
            String::new()
        } else {
            unsafe { CStr::from_ptr(ns) }
                .to_string_lossy()
                .into_owned()
        };
        if ns != hint.candidate_namespace {
            return false;
        }
        if hint.candidate_name_pattern == OBFUSCATED_11 {
            let name = unsafe { (self.api.class_get_name)(klass as *mut _) };
            if name.is_null() {
                return false;
            }
            let bytes = unsafe { CStr::from_ptr(name) }.to_bytes();
            if bytes.len() != 11 || !bytes.iter().all(|b| (b'A'..=b'P').contains(b)) {
                return false;
            }
        }
        if !self.fields_match_hint(klass, hint) {
            return false;
        }
        if !hint.constructor.is_empty() && !self.ctor_matches_hint(klass, &hint.constructor) {
            return false;
        }
        true
    }

    fn fields_match_hint(&self, klass: usize, hint: &ClassHint) -> bool {
        let (Some(class_get_fields), Some(field_get_name)) =
            (self.api.class_get_fields, self.api.field_get_name)
        else {
            return false;
        };
        let mut matched = vec![false; hint.required_fields.len()];
        let mut remaining = hint.required_fields.len();
        let mut iter: *mut c_void = std::ptr::null_mut();
        let mut scanned = 0usize;
        loop {
            let field =
                unsafe { class_get_fields(klass as *mut _, &mut iter) } as usize;
            if field == 0 {
                break;
            }
            scanned += 1;
            if scanned > MAX_FIELDS {
                return false;
            }
            let name_ptr = unsafe { field_get_name(field as *mut _) };
            if name_ptr.is_null() {
                continue;
            }
            let field_name = unsafe { CStr::from_ptr(name_ptr) }.to_bytes();
            for (index, anchor) in hint.required_fields.iter().enumerate() {
                if matched[index] || field_name != anchor.name.as_bytes() {
                    continue;
                }
                if let Some(expected) = anchor.kind {
                    let field_type = unsafe { (self.api.field_get_type)(field as *mut _) };
                    if field_type.is_null() {
                        continue;
                    }
                    let actual =
                        TypeKind::from_il2cpp(unsafe { (self.api.type_get_type)(field_type) });
                    if actual != TypeKind::from(expected) {
                        continue;
                    }
                }
                matched[index] = true;
                remaining -= 1;
                break;
            }
            if remaining == 0 {
                return true;
            }
        }
        remaining == 0
    }

    fn ctor_matches_hint(&self, klass: usize, expected: &[AnchorKind]) -> bool {
        let mut iter: *mut c_void = std::ptr::null_mut();
        let mut scanned = 0usize;
        loop {
            let candidate =
                unsafe { (self.api.class_get_methods)(klass as *mut _, &mut iter) } as usize;
            if candidate == 0 {
                break;
            }
            scanned += 1;
            if scanned > MAX_METHODS {
                return false;
            }
            let name_ptr = unsafe { (self.api.method_get_name)(candidate as *const _) };
            if name_ptr.is_null()
                || unsafe { CStr::from_ptr(name_ptr) }.to_bytes() != b".ctor"
            {
                continue;
            }
            if unsafe { (self.api.method_get_param_count)(candidate as *const _) } as usize
                != expected.len()
            {
                continue;
            }
            let mut ok = true;
            for (index, expected_kind) in expected.iter().enumerate() {
                let param =
                    unsafe { (self.api.method_get_param)(candidate as *const _, index as u32) };
                if param.is_null() {
                    ok = false;
                    break;
                }
                let actual = TypeKind::from_il2cpp(unsafe { (self.api.type_get_type)(param) });
                if actual != TypeKind::from(*expected_kind) {
                    ok = false;
                    break;
                }
            }
            if ok {
                // Constructors return void; reject any other signature.
                let ret = unsafe { (self.api.method_get_return_type)(candidate as *const _) };
                if !ret.is_null()
                    && !TypeKind::Void.matches(unsafe { (self.api.type_get_type)(ret) })
                {
                    continue;
                }
                return true;
            }
        }
        false
    }

    fn structural_class(
        &self,
        images: &[usize],
        hint: &ClassHint,
        assembly: &str,
        namespace: &str,
        name: &str,
        domain: usize,
        key: (String, String, String),
    ) -> Result<ResolvedClass, MemberError> {
        let Some(image_get_class_count) = self.api.image_get_class_count else {
            return Err(MemberError::ClassStructuralUnavailable {
                assembly: assembly.to_string(),
                namespace: namespace.to_string(),
                name: name.to_string(),
                reason: "image_get_class_count",
            });
        };
        let Some(image_get_class) = self.api.image_get_class else {
            return Err(MemberError::ClassStructuralUnavailable {
                assembly: assembly.to_string(),
                namespace: namespace.to_string(),
                name: name.to_string(),
                reason: "image_get_class",
            });
        };
        if self.api.class_get_fields.is_none() || self.api.field_get_name.is_none() {
            return Err(MemberError::ClassStructuralUnavailable {
                assembly: assembly.to_string(),
                namespace: namespace.to_string(),
                name: name.to_string(),
                reason: "class_get_fields",
            });
        }
        let mut found: Vec<(usize, usize)> = Vec::new();
        for image in images {
            let count = unsafe { image_get_class_count(*image as *mut _) } as usize;
            if count > MAX_IMAGE_CLASSES {
                return Err(MemberError::ClassStructuralLimit {
                    assembly: assembly.to_string(),
                    namespace: namespace.to_string(),
                    name: name.to_string(),
                    classes: count,
                });
            }
            for index in 0..count {
                let klass =
                    unsafe { image_get_class(*image as *mut _, index as u32) } as usize;
                if klass == 0 || !self.class_matches_hint(klass, hint) {
                    continue;
                }
                found.push((klass, *image));
                if found.len() >= 2 {
                    let candidates = found
                        .iter()
                        .map(|(candidate, _)| self.class_label(*candidate))
                        .collect();
                    return Err(MemberError::ClassAmbiguous {
                        assembly: assembly.to_string(),
                        namespace: namespace.to_string(),
                        name: name.to_string(),
                        candidates,
                    });
                }
            }
        }
        let Some((klass, image)) = found.into_iter().next() else {
            return Err(MemberError::ClassNotFound {
                assembly: assembly.to_string(),
                namespace: namespace.to_string(),
                name: name.to_string(),
                candidates: 0,
            });
        };
        self.structural_hits.fetch_add(1, Ordering::Relaxed);
        let resolved = ResolvedClass {
            class: klass,
            image,
            assembly: assembly.to_string(),
            namespace: namespace.to_string(),
            name: name.to_string(),
            source: ClassSource::Structural,
        };
        if let Ok(mut cache) = self.cache.lock() {
            self.sync_domain(&mut cache, domain);
            cache.classes.insert(key, resolved.clone());
        }
        Ok(resolved)
    }

    pub fn class(
        &self,
        assembly: &str,
        namespace: &str,
        name: &str,
    ) -> Result<ResolvedClass, MemberError> {
        let domain = self.current_domain()?;
        let key = (
            normalize_assembly(assembly),
            namespace.to_string(),
            name.to_string(),
        );
        {
            let mut cache = self.cache.lock().map_err(|_| MemberError::LimitExceeded)?;
            self.sync_domain(&mut cache, domain);
            if let Some(hit) = cache.classes.get(&key) {
                return Ok(hit.clone());
            }
        }
        let images = self.assembly_images(domain, assembly)?;

        // 1. Exact canonical lookup (unchanged fast path).
        let ns = CString::new(namespace).map_err(|_| MemberError::LimitExceeded)?;
        let class_name = CString::new(name).map_err(|_| MemberError::LimitExceeded)?;
        for image in &images {
            let klass = unsafe {
                (self.api.class_from_name)(*image as *mut _, ns.as_ptr(), class_name.as_ptr())
            } as usize;
            if klass == 0 {
                continue;
            }
            return self.cache_class(
                &key,
                domain,
                ResolvedClass {
                    class: klass,
                    image: *image,
                    assembly: assembly.to_string(),
                    namespace: namespace.to_string(),
                    name: name.to_string(),
                    source: ClassSource::Exact,
                },
            );
        }

        // 2. Optional build-bound alias fast path (only on the audited build).
        if let Some(alias) = self.active_alias(assembly, namespace, name) {
            let alias_ns =
                CString::new(alias.native_namespace.as_str()).map_err(|_| MemberError::LimitExceeded)?;
            let alias_name =
                CString::new(alias.native_name.as_str()).map_err(|_| MemberError::LimitExceeded)?;
            for image in &images {
                let klass = unsafe {
                    (self.api.class_from_name)(
                        *image as *mut _,
                        alias_ns.as_ptr(),
                        alias_name.as_ptr(),
                    )
                } as usize;
                if klass == 0 {
                    continue;
                }
                self.alias_hits.fetch_add(1, Ordering::Relaxed);
                return self.cache_class(
                    &key,
                    domain,
                    ResolvedClass {
                        class: klass,
                        image: *image,
                        assembly: assembly.to_string(),
                        namespace: namespace.to_string(),
                        name: name.to_string(),
                        source: ClassSource::Alias,
                    },
                );
            }
        }

        // 3. Build-independent structural locator (unique match only).
        if let Some(hint) = self.structural.lookup(assembly, namespace, name) {
            return self.structural_class(
                &images,
                hint,
                assembly,
                namespace,
                name,
                domain,
                key,
            );
        }

        Err(MemberError::ClassNotFound {
            assembly: assembly.to_string(),
            namespace: namespace.to_string(),
            name: name.to_string(),
            candidates: 0,
        })
    }

    fn cache_class(
        &self,
        key: &(String, String, String),
        domain: usize,
        resolved: ResolvedClass,
    ) -> Result<ResolvedClass, MemberError> {
        if let Ok(mut cache) = self.cache.lock() {
            self.sync_domain(&mut cache, domain);
            cache.classes.insert(key.clone(), resolved.clone());
        }
        Ok(resolved)
    }

    pub fn method(
        &self,
        class: &ResolvedClass,
        name: &str,
        param_kinds: &[TypeKind],
        return_kind: Option<TypeKind>,
    ) -> Result<ResolvedMethod, MemberError> {
        let domain = self.current_domain()?;
        let key = (
            class.class,
            name.to_string(),
            param_kinds.to_vec(),
            return_kind,
        );
        {
            let mut cache = self.cache.lock().map_err(|_| MemberError::LimitExceeded)?;
            if cache.domain != 0 && cache.domain != domain {
                *cache = MemberCache {
                    domain,
                    ..Default::default()
                };
                return Err(MemberError::DomainChanged);
            }
            self.sync_domain(&mut cache, domain);
            if let Some(hit) = cache.methods.get(&key) {
                return Ok(*hit);
            }
        }
        let method_name = CString::new(name).map_err(|_| MemberError::LimitExceeded)?;
        let quick = unsafe {
            (self.api.class_get_method_from_name)(
                class.class as *mut _,
                method_name.as_ptr(),
                param_kinds.len() as i32,
            )
        } as usize;
        // Enumerate all methods of the class and verify the exact signature;
        // `class_get_method_from_name` only checks name + argument count.
        // The same pass collects signature-only candidates for a renamed
        // member, but those are only used when no method carries the canonical
        // name at all (a same-name overload with a different signature is a
        // genuine signature mismatch, never an obfuscation hint).
        let mut named_present = quick != 0;
        let mut matches: Vec<usize> = Vec::new();
        let mut structural: Vec<usize> = Vec::new();
        let mut match_names: Vec<String> = Vec::new();
        let mut structural_names: Vec<String> = Vec::new();
        let mut iter: *mut c_void = std::ptr::null_mut();
        let mut scanned = 0usize;
        loop {
            let candidate =
                unsafe { (self.api.class_get_methods)(class.class as *mut _, &mut iter) } as usize;
            if candidate == 0 {
                break;
            }
            scanned += 1;
            if scanned > MAX_METHODS {
                return Err(MemberError::LimitExceeded);
            }
            let candidate_name_ptr = unsafe { (self.api.method_get_name)(candidate as *const _) };
            if candidate_name_ptr.is_null() {
                continue;
            }
            let candidate_name = unsafe { CStr::from_ptr(candidate_name_ptr) }.to_bytes();
            let name_matches = candidate_name == name.as_bytes();
            if name_matches {
                named_present = true;
            }
            if unsafe { (self.api.method_get_param_count)(candidate as *const _) } as usize
                != param_kinds.len()
            {
                continue;
            }
            let mut signature_matches = true;
            for (index, expected) in param_kinds.iter().enumerate() {
                let param_type =
                    unsafe { (self.api.method_get_param)(candidate as *const _, index as u32) };
                if param_type.is_null() {
                    signature_matches = false;
                    break;
                }
                let code = unsafe { (self.api.type_get_type)(param_type) };
                if !expected.matches(code) {
                    signature_matches = false;
                    break;
                }
            }
            if signature_matches {
                if let Some(expected_return) = return_kind {
                    let ret_type =
                        unsafe { (self.api.method_get_return_type)(candidate as *const _) };
                    if ret_type.is_null()
                        || !expected_return.matches(unsafe { (self.api.type_get_type)(ret_type) })
                    {
                        signature_matches = false;
                    }
                }
            }
            if !signature_matches {
                continue;
            }
            if name_matches {
                matches.push(candidate);
                match_names.push(String::from_utf8_lossy(candidate_name).into_owned());
            } else {
                structural.push(candidate);
                structural_names.push(String::from_utf8_lossy(candidate_name).into_owned());
            }
        }
        let not_found = || MemberError::MethodNotFound {
            class: class.name.clone(),
            name: name.to_string(),
            params: param_kinds.len(),
        };
        let (chosen, used_structural) = if !matches.is_empty() {
            if matches.len() == 1 {
                (matches[0], false)
            } else {
                return Err(MemberError::MethodAmbiguous {
                    class: class.name.clone(),
                    name: name.to_string(),
                    matches: matches.len(),
                    candidates: match_names,
                });
            }
        } else if named_present {
            // Canonical name exists but no overload has the requested
            // signature: fail as a signature mismatch instead of binding some
            // unrelated renamed sibling.
            return Err(not_found());
        } else {
            // Structural method lookup needs the full signature (including the
            // return kind) to stay conservative.
            if return_kind.is_none() {
                return Err(not_found());
            }
            match structural.len() {
                0 => return Err(not_found()),
                1 => (structural[0], true),
                count => {
                    return Err(MemberError::MethodAmbiguous {
                        class: class.name.clone(),
                        name: name.to_string(),
                        matches: count,
                        candidates: structural_names,
                    })
                }
            }
        };
        let resolved = Self::method_from_info(class, name, chosen, param_kinds.len())?;
        if used_structural {
            self.structural_hits.fetch_add(1, Ordering::Relaxed);
        }
        if let Ok(mut cache) = self.cache.lock() {
            self.sync_domain(&mut cache, domain);
            cache.methods.insert(key, resolved);
        }
        Ok(resolved)
    }

    fn method_from_info(
        class: &ResolvedClass,
        name: &str,
        info: usize,
        param_count: usize,
    ) -> Result<ResolvedMethod, MemberError> {
        // `MethodInfo` starts with the native methodPointer.
        let pointer = unsafe { *(info as *const usize) };
        if pointer == 0 {
            return Err(MemberError::MethodPointerInvalid {
                class: class.name.clone(),
                name: name.to_string(),
                reason: "null",
            });
        }
        if !crate::win::is_executable_address(pointer) {
            return Err(MemberError::MethodPointerInvalid {
                class: class.name.clone(),
                name: name.to_string(),
                reason: "not_executable",
            });
        }
        Ok(ResolvedMethod {
            info,
            pointer,
            param_count: param_count as u32,
        })
    }

    pub fn field(
        &self,
        class: &ResolvedClass,
        name: &str,
        expected: Option<TypeKind>,
    ) -> Result<ResolvedField, MemberError> {
        let domain = self.current_domain()?;
        let key = (class.class, name.to_string(), expected);
        {
            let mut cache = self.cache.lock().map_err(|_| MemberError::LimitExceeded)?;
            if cache.domain != 0 && cache.domain != domain {
                *cache = MemberCache {
                    domain,
                    ..Default::default()
                };
                return Err(MemberError::DomainChanged);
            }
            self.sync_domain(&mut cache, domain);
            if let Some(hit) = cache.fields.get(&key) {
                return Ok(*hit);
            }
        }
        let field_name = CString::new(name).map_err(|_| MemberError::LimitExceeded)?;
        let info = unsafe {
            (self.api.class_get_field_from_name)(class.class as *mut _, field_name.as_ptr())
        } as usize;
        if info == 0 {
            return Err(MemberError::FieldNotFound {
                class: class.name.clone(),
                name: name.to_string(),
            });
        }
        let offset = unsafe { (self.api.field_get_offset)(info as *mut _) };
        if offset > (1 << 20) {
            return Err(MemberError::FieldOffsetInvalid {
                name: name.to_string(),
                offset,
            });
        }
        let field_type = unsafe { (self.api.field_get_type)(info as *mut _) };
        if field_type.is_null() {
            return Err(MemberError::FieldNotFound {
                class: class.name.clone(),
                name: name.to_string(),
            });
        }
        let kind = TypeKind::from_il2cpp(unsafe { (self.api.type_get_type)(field_type) });
        if let Some(expected) = expected {
            if expected != kind {
                return Err(MemberError::FieldTypeMismatch {
                    name: name.to_string(),
                    expected,
                    actual: kind,
                });
            }
        }
        let resolved = ResolvedField { info, offset, kind };
        if let Ok(mut cache) = self.cache.lock() {
            self.sync_domain(&mut cache, domain);
            cache.fields.insert(key, resolved);
        }
        Ok(resolved)
    }

    pub fn object_class(&self, object: usize) -> Result<usize, MemberError> {
        if object == 0 {
            return Err(MemberError::InvalidObject);
        }
        let class = unsafe { (self.api.object_get_class)(object as *mut _) } as usize;
        if class == 0 {
            Err(MemberError::InvalidObject)
        } else {
            Ok(class)
        }
    }
}

fn normalize_assembly(name: &str) -> String {
    let lower = name.trim().to_ascii_lowercase();
    lower.strip_suffix(".dll").unwrap_or(&lower).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bindings::tests::*;
    use crate::bindings::Il2CppApi;
    use std::cell::RefCell;
    use std::ffi::{c_char, c_void, CStr, CString};

    const T_I4: usize = 0x40001;
    const T_U4: usize = 0x40002;
    const T_R4: usize = 0x40003;
    const T_BOOL: usize = 0x40004;
    const T_VOID: usize = 0x40005;
    const T_CLASS: usize = 0x40006;
    const T_VT: usize = 0x40007;
    const T_STRING: usize = 0x40008;
    const T_OBJ: usize = 0x40009;
    const IMAGE: usize = 0x50001;

    extern "system" fn fake_method_impl(_a: usize, _b: usize, _c: usize, _d: usize) -> usize {
        1234
    }
    extern "system" fn fake_method_impl2(_a: usize, _b: usize, _c: usize, _d: usize) -> usize {
        5678
    }

    struct FakeMethod {
        name: CString,
        params: Vec<usize>,
        ret: usize,
    }
    #[derive(Default)]
    struct FakeField {
        name: CString,
        ty: usize,
        offset: usize,
    }
    #[derive(Default)]
    struct FakeClass {
        image: usize,
        ns: String,
        name: String,
        methods: Vec<usize>,
        fields: Vec<usize>,
    }
    #[derive(Default)]
    struct World {
        domain: usize,
        assemblies: Vec<usize>,
        images: HashMap<usize, (String, usize)>,
        classes: HashMap<usize, FakeClass>,
        methods: HashMap<usize, FakeMethod>,
        fields: HashMap<usize, FakeField>,
        types: HashMap<usize, i32>,
        // method handles point to these slots so methodPointer reads work
        method_slots: Vec<Box<[usize; 2]>>,
        type_names: HashMap<usize, CString>,
        image_names: HashMap<usize, CString>,
        class_strings: HashMap<usize, (CString, CString)>,
        calls: HashMap<&'static str, usize>,
        next: usize,
    }
    impl World {
        fn bump(&mut self, name: &'static str) {
            *self.calls.entry(name).or_insert(0) += 1;
        }
        fn class_by_name(&self, image: usize, ns: &str, name: &str) -> Option<usize> {
            self.classes
                .iter()
                .find(|(_, c)| c.image == image && c.ns == ns && c.name == name)
                .map(|(h, _)| *h)
        }
        fn add_method(
            &mut self,
            class: usize,
            name: &str,
            params: &[usize],
            ret: usize,
            ptr: usize,
        ) -> usize {
            // `MethodInfo` starts with methodPointer; the handle is the slot
            // address so MemberResolver's first-word read works like IL2CPP.
            let slot = Box::new([ptr, 0usize]);
            let handle = slot.as_ref().as_ptr() as usize;
            self.method_slots.push(slot);
            self.next += 1;
            self.methods.insert(
                handle,
                FakeMethod {
                    name: CString::new(name).unwrap(),
                    params: params.to_vec(),
                    ret,
                },
            );
            self.classes.get_mut(&class).unwrap().methods.push(handle);
            handle
        }
        fn add_field(&mut self, class: usize, name: &str, ty: usize, offset: usize) {
            let handle = 0x30000 + self.fields.len();
            self.fields.insert(
                handle,
                FakeField {
                    name: CString::new(name).unwrap(),
                    ty,
                    offset,
                },
            );
            self.classes.get_mut(&class).unwrap().fields.push(handle);
        }
        fn class_strings(&mut self, handle: usize) -> Option<&(CString, CString)> {
            if !self.class_strings.contains_key(&handle) {
                let class = self.classes.get(&handle)?;
                let value = (
                    CString::new(class.ns.clone()).unwrap(),
                    CString::new(class.name.clone()).unwrap(),
                );
                self.class_strings.insert(handle, value);
            }
            self.class_strings.get(&handle)
        }
        fn class_handles_for_image(&self, image: usize) -> Vec<usize> {
            self.classes
                .iter()
                .filter(|(_, class)| class.image == image)
                .map(|(handle, _)| *handle)
                .collect()
        }
    }

    thread_local! {
        static WORLD: RefCell<World> = RefCell::new(World::default());
    }

    fn setup() -> usize {
        WORLD.with(|w| {
            let mut w = w.borrow_mut();
            *w = World::default();
            w.domain = 0xD0;
            let image = 0x50001usize;
            w.images
                .insert(image, ("Assembly-CSharp.dll".into(), image));
            w.image_names
                .insert(image, CString::new("Assembly-CSharp.dll").unwrap());
            let assembly = 0x60001usize;
            w.assemblies.push(assembly);
            let unit = 0x10001usize;
            w.classes.insert(
                unit,
                FakeClass {
                    image,
                    ns: "Game".into(),
                    name: "Unit".into(),
                    ..Default::default()
                },
            );
            let t_i4 = 0x40001usize;
            let t_u4 = 0x40002usize;
            let t_r4 = 0x40003usize;
            let t_bool = 0x40004usize;
            let t_void = 0x40005usize;
            let t_class = 0x40006usize;
            w.types.insert(t_i4, 8);
            w.types.insert(t_u4, 9);
            w.types.insert(t_r4, 12);
            w.types.insert(t_bool, 2);
            w.types.insert(t_void, 1);
            w.types.insert(t_class, 18);
            w.types.insert(0x40007, 17); // ValueType
            w.types.insert(0x40008, 14); // String
            w.types.insert(0x40009, 28); // Object
            // Attack(I4) -> impl2, Attack(I4,R4) -> impl
            w.add_method(
                unit,
                "Attack",
                &[t_i4],
                t_void,
                fake_method_impl2 as *const () as usize,
            );
            w.add_method(
                unit,
                "Attack",
                &[t_i4, t_r4],
                t_void,
                fake_method_impl as *const () as usize,
            );
            // GetValue() -> I4 -> impl
            w.add_method(
                unit,
                "GetValue",
                &[],
                t_i4,
                fake_method_impl as *const () as usize,
            );
            // BrokenPointer() -> null methodPointer
            w.add_method(unit, "BrokenPointer", &[], t_i4, 0);
            // Ambiguous() with two identical signatures
            w.add_method(
                unit,
                "Ambiguous",
                &[t_i4],
                t_void,
                fake_method_impl as *const () as usize,
            );
            w.add_method(
                unit,
                "Ambiguous",
                &[t_i4],
                t_void,
                fake_method_impl2 as *const () as usize,
            );
            w.add_field(unit, "hp", t_i4, 0x10);
            w.add_field(unit, "speed", t_r4, 0x24);
            w.add_field(unit, "flag", t_bool, 0x20);
            unit
        })
    }

    #[test]
    fn display_module_binds_float_event_and_isolates_unavailable_hud() {
        use crate::{
            events::{EventBus, EventKind},
            features::Modules,
            hooks::HookRegistry,
        };
        use neo_game_enhancement::Options;
        #[inline(never)]
        extern "system" fn label(rate: f32, meta: usize) -> usize {
            std::hint::black_box(rate.to_bits() as usize)
                .wrapping_add(std::hint::black_box(meta * 3))
        }
        unsafe extern "system" fn current() -> *mut c_void {
            1usize as *mut _
        }
        unsafe extern "system" fn detach(_p: *mut c_void) {}
        unsafe extern "system" fn byref(_p: *const c_void) -> bool {
            false
        }
        unsafe extern "system" fn flags(_p: *const c_void, _out: *mut u32) -> u32 {
            0x10
        }
        unsafe extern "system" fn new_text(p: *const c_char) -> *mut c_void {
            if CStr::from_ptr(p).to_bytes() == b"50.0%" {
                42usize as *mut _
            } else {
                std::ptr::null_mut()
            }
        }
        let unit = setup();
        let ptr = label as *const () as usize;
        WORLD.with(|w| {
            let mut w = w.borrow_mut();
            let class = w.classes.get_mut(&unit).unwrap();
            class.name = "UITextMaker".into();
            class.ns = "UI.Utility".into();
            w.types.insert(0x40007, 14);
            w.add_method(unit, "GetSuccessRateToText", &[0x40003], 0x40007, ptr);
        });
        let mut api = *api();
        api.thread_current = Some(current);
        api.thread_detach = Some(detach);
        api.type_is_byref = Some(byref);
        api.method_get_flags = Some(flags);
        api.string_new = Some(new_text);
        let resolver = Arc::new(MemberResolver::new(Arc::new(api)));
        let hooks = HookRegistry::new();
        let bus = Arc::new(EventBus::new());
        let modules = Modules::new(bus.clone(), Default::default());
        let mut opts = Options::default();
        opts.features.hud = 1;
        opts.display.precise = true;
        modules.configure(&hooks, resolver.clone(), opts);
        let call: extern "system" fn(f32, usize) -> usize =
            unsafe { std::mem::transmute(std::hint::black_box(ptr)) };
        assert_eq!(call(0.5, 9), 42);
        assert_eq!(modules.feedback().receipts["E01"].hits, 1);
        assert_eq!(
            modules.feedback().receipts["E07"].error.as_deref(),
            Some("hud_groups_unverified")
        );
        assert_eq!(bus.count(EventKind::DisplayCallback), 1);
        modules.configure(&hooks, resolver.clone(), opts);
        assert_eq!(hooks.subscriber_count(ptr), 1);
        assert!(modules.stop(&hooks, resolver));
        assert_eq!(call(0.5, 9), 0.5f32.to_bits() as usize + 27);
        assert!(hooks.restore_all())
    }

    fn api() -> Arc<Il2CppApi> {
        Arc::new(Il2CppApi {
            domain_get: w_domain_get,
            domain_get_assemblies: w_domain_get_assemblies,
            assembly_get_image: w_assembly_get_image,
            class_from_name: w_class_from_name,
            class_get_method_from_name: w_class_get_method_from_name,
            method_get_param_count: w_method_get_param_count,
            method_get_param: w_method_get_param,
            method_get_return_type: w_method_get_return_type,
            method_get_name: w_method_get_name,
            type_get_type: w_type_get_type,
            class_get_field_from_name: w_class_get_field_from_name,
            field_get_offset: w_field_get_offset,
            field_get_type: w_field_get_type,
            class_get_name: w_class_get_name,
            class_get_namespace: w_class_get_namespace,
            class_get_parent: fake_class_get_parent,
            class_get_methods: w_class_get_methods,
            object_get_class: fake_object_get_class,
            free: fake_free,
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
            class_get_fields: Some(w_class_get_fields),
            field_get_name: Some(w_field_get_name),
            method_get_flags: None,
            image_get_name: Some(w_image_get_name),
            image_get_class_count: Some(w_image_get_class_count),
            image_get_class: Some(w_image_get_class),
            class_instance_size: None,
            class_is_valuetype: None,
        })
    }

    unsafe extern "system" fn w_domain_get() -> *mut c_void {
        WORLD.with(|w| w.borrow().domain as *mut c_void)
    }
    unsafe extern "system" fn w_domain_get_assemblies(
        _domain: *mut c_void,
        count: *mut usize,
    ) -> *const *mut c_void {
        WORLD.with(|w| {
            let mut w = w.borrow_mut();
            w.bump("domain_get_assemblies");
            if w.domain == 0 {
                *count = 0;
                return std::ptr::null();
            }
            *count = w.assemblies.len();
            w.assemblies.as_ptr() as *const *mut c_void
        })
    }
    unsafe extern "system" fn w_assembly_get_image(_assembly: *const c_void) -> *mut c_void {
        WORLD.with(|w| {
            let mut w = w.borrow_mut();
            w.bump("assembly_get_image");
            w.images.keys().next().copied().unwrap_or(0) as *mut c_void
        })
    }
    unsafe extern "system" fn w_image_get_name(image: *mut c_void) -> *const c_char {
        WORLD.with(|w| {
            let w = w.borrow();
            w.image_names
                .get(&(image as usize))
                .map(|s| s.as_ptr())
                .unwrap_or(std::ptr::null())
        })
    }
    unsafe extern "system" fn w_class_from_name(
        image: *mut c_void,
        ns: *const c_char,
        name: *const c_char,
    ) -> *mut c_void {
        let ns = CStr::from_ptr(ns).to_string_lossy().into_owned();
        let name = CStr::from_ptr(name).to_string_lossy().into_owned();
        WORLD.with(|w| {
            let mut w = w.borrow_mut();
            w.bump("class_from_name");
            w.class_by_name(image as usize, &ns, &name).unwrap_or(0) as *mut c_void
        })
    }
    unsafe extern "system" fn w_class_get_method_from_name(
        klass: *mut c_void,
        name: *const c_char,
        argc: i32,
    ) -> *mut c_void {
        let name = CStr::from_ptr(name).to_bytes().to_vec();
        WORLD.with(|w| {
            let mut w = w.borrow_mut();
            w.bump("class_get_method_from_name");
            let Some(class) = w.classes.get(&(klass as usize)) else {
                return std::ptr::null_mut();
            };
            let methods = class.methods.clone();
            let found = methods.iter().copied().find(|m| {
                w.methods.get(m).is_some_and(|meta| {
                    meta.name.as_bytes() == name.as_slice() && meta.params.len() == argc as usize
                })
            });
            found
                .map(|m| m as *mut c_void)
                .unwrap_or(std::ptr::null_mut())
        })
    }
    unsafe extern "system" fn w_class_get_methods(
        klass: *mut c_void,
        iter: *mut *mut c_void,
    ) -> *mut c_void {
        WORLD.with(|w| {
            let mut w = w.borrow_mut();
            w.bump("class_get_methods");
            let Some(class) = w.classes.get(&(klass as usize)) else {
                return std::ptr::null_mut();
            };
            let index = *iter as usize;
            match class.methods.get(index) {
                Some(handle) => {
                    *iter = (index + 1) as *mut c_void;
                    *handle as *mut c_void
                }
                None => std::ptr::null_mut(),
            }
        })
    }
    unsafe extern "system" fn w_method_get_name(method: *const c_void) -> *const c_char {
        WORLD.with(|w| {
            let w = w.borrow();
            // Method names are interned per world and live long enough for
            // immediate comparison; cache them on demand.
            w.methods
                .get(&(method as usize))
                .map(|m| m.name.as_ptr())
                .unwrap_or(std::ptr::null())
        })
    }
    unsafe extern "system" fn w_method_get_param_count(method: *const c_void) -> u32 {
        WORLD.with(|w| {
            let w = w.borrow();
            w.methods
                .get(&(method as usize))
                .map(|m| m.params.len() as u32)
                .unwrap_or(0)
        })
    }
    unsafe extern "system" fn w_method_get_param(
        method: *const c_void,
        index: u32,
    ) -> *const c_void {
        WORLD.with(|w| {
            let w = w.borrow();
            w.methods
                .get(&(method as usize))
                .and_then(|m| m.params.get(index as usize))
                .map(|t| *t as *const c_void)
                .unwrap_or(std::ptr::null())
        })
    }
    unsafe extern "system" fn w_method_get_return_type(method: *const c_void) -> *const c_void {
        WORLD.with(|w| {
            let w = w.borrow();
            w.methods
                .get(&(method as usize))
                .map(|m| m.ret as *const c_void)
                .unwrap_or(std::ptr::null())
        })
    }
    unsafe extern "system" fn w_type_get_type(ty: *const c_void) -> i32 {
        WORLD.with(|w| {
            let w = w.borrow();
            w.types.get(&(ty as usize)).copied().unwrap_or(0)
        })
    }
    unsafe extern "system" fn w_class_get_name(klass: *mut c_void) -> *const c_char {
        WORLD.with(|w| {
            let mut w = w.borrow_mut();
            w.class_strings(klass as usize)
                .map(|(_, name)| name.as_ptr())
                .unwrap_or(std::ptr::null())
        })
    }
    unsafe extern "system" fn w_class_get_namespace(klass: *mut c_void) -> *const c_char {
        WORLD.with(|w| {
            let mut w = w.borrow_mut();
            w.class_strings(klass as usize)
                .map(|(ns, _)| ns.as_ptr())
                .unwrap_or(std::ptr::null())
        })
    }
    unsafe extern "system" fn w_class_get_fields(
        klass: *mut c_void,
        iter: *mut *mut c_void,
    ) -> *mut c_void {
        WORLD.with(|w| {
            let mut w = w.borrow_mut();
            w.bump("class_get_fields");
            let Some(class) = w.classes.get(&(klass as usize)) else {
                return std::ptr::null_mut();
            };
            let index = *iter as usize;
            match class.fields.get(index) {
                Some(handle) => {
                    *iter = (index + 1) as *mut c_void;
                    *handle as *mut c_void
                }
                None => std::ptr::null_mut(),
            }
        })
    }
    unsafe extern "system" fn w_field_get_name(field: *mut c_void) -> *const c_char {
        WORLD.with(|w| {
            let w = w.borrow();
            w.fields
                .get(&(field as usize))
                .map(|f| f.name.as_ptr())
                .unwrap_or(std::ptr::null())
        })
    }
    unsafe extern "system" fn w_image_get_class_count(image: *mut c_void) -> u32 {
        WORLD.with(|w| {
            let w = w.borrow();
            w.class_handles_for_image(image as usize).len() as u32
        })
    }
    unsafe extern "system" fn w_image_get_class(image: *mut c_void, index: u32) -> *mut c_void {
        WORLD.with(|w| {
            let w = w.borrow();
            w.class_handles_for_image(image as usize)
                .get(index as usize)
                .copied()
                .unwrap_or(0) as *mut c_void
        })
    }
    unsafe extern "system" fn w_class_get_field_from_name(
        klass: *mut c_void,
        name: *const c_char,
    ) -> *mut c_void {
        let name = CStr::from_ptr(name).to_string_lossy().into_owned();
        WORLD.with(|w| {
            let w = w.borrow();
            let Some(class) = w.classes.get(&(klass as usize)) else {
                return std::ptr::null_mut();
            };
            let fields = class.fields.clone();
            fields
                .iter()
                .copied()
                .find(|f| {
                    w.fields
                        .get(f)
                        .is_some_and(|field| field.name.to_bytes() == name.as_bytes())
                })
                .map(|f| f as *mut c_void)
                .unwrap_or(std::ptr::null_mut())
        })
    }
    unsafe extern "system" fn w_field_get_offset(field: *mut c_void) -> usize {
        WORLD.with(|w| {
            let w = w.borrow();
            w.fields
                .get(&(field as usize))
                .map(|f| f.offset)
                .unwrap_or(0)
        })
    }
    unsafe extern "system" fn w_field_get_type(field: *mut c_void) -> *const c_void {
        WORLD.with(|w| {
            let w = w.borrow();
            w.fields
                .get(&(field as usize))
                .map(|f| f.ty as *const c_void)
                .unwrap_or(std::ptr::null())
        })
    }

    fn with_api<F: FnOnce(&MemberResolver) -> R, R>(f: F) -> R {
        let resolver = MemberResolver::new(api());
        f(&resolver)
    }

    #[test]
    fn exact_class_method_field_and_caching() {
        setup();
        with_api(|resolver| {
            let unit = resolver.class("Assembly-CSharp", "Game", "Unit").unwrap();
            assert_eq!(unit.class, 0x10001);
            // Cached second lookup must not call class_from_name again.
            let unit2 = resolver
                .class("Assembly-CSharp.dll", "Game", "Unit")
                .unwrap();
            assert_eq!(unit2.class, unit.class);
            WORLD.with(|w| assert_eq!(w.borrow().calls["class_from_name"], 1));

            let attack = resolver
                .method(
                    &unit,
                    "Attack",
                    &[TypeKind::I4, TypeKind::R4],
                    Some(TypeKind::Void),
                )
                .unwrap();
            assert_eq!(attack.pointer, fake_method_impl as *const () as usize);
            let attack_again = resolver
                .method(
                    &unit,
                    "Attack",
                    &[TypeKind::I4, TypeKind::R4],
                    Some(TypeKind::Void),
                )
                .unwrap();
            assert_eq!(attack_again.pointer, attack.pointer);
            let single = resolver
                .method(&unit, "Attack", &[TypeKind::I4], Some(TypeKind::Void))
                .unwrap();
            assert_eq!(single.pointer, fake_method_impl2 as *const () as usize);
            let get = resolver
                .method(&unit, "GetValue", &[], Some(TypeKind::I4))
                .unwrap();
            assert_eq!(get.pointer, fake_method_impl as *const () as usize);
            // Wrong parameter type must not silently select a same-arity overload.
            let err = resolver
                .method(&unit, "Attack", &[TypeKind::U4], None)
                .unwrap_err();
            assert_eq!(err.code(), "method_not_found");
            // Wrong return kind is rejected.
            let err = resolver
                .method(&unit, "GetValue", &[], Some(TypeKind::U4))
                .unwrap_err();
            assert_eq!(err.code(), "method_not_found");
            let err = resolver.method(&unit, "Missing", &[], None).unwrap_err();
            assert_eq!(err.code(), "method_not_found");

            let hp = resolver.field(&unit, "hp", Some(TypeKind::I4)).unwrap();
            assert_eq!(hp.offset, 0x10);
            let speed = resolver.field(&unit, "speed", None).unwrap();
            assert_eq!((speed.offset, speed.kind), (0x24, TypeKind::R4));
            let err = resolver
                .field(&unit, "speed", Some(TypeKind::I4))
                .unwrap_err();
            assert_eq!(err.code(), "field_type_mismatch");
            let err = resolver.field(&unit, "missing", None).unwrap_err();
            assert_eq!(err.code(), "field_not_found");
            let err = resolver
                .class("Assembly-CSharp", "Game", "Missing")
                .unwrap_err();
            assert_eq!(err.code(), "class_not_found");
            let err = resolver.class("OtherAssembly", "Game", "Unit").unwrap_err();
            assert_eq!(err.code(), "class_not_found");
            assert_eq!(
                resolver.object_class(0x1234).unwrap_err().code(),
                "invalid_object"
            );
            assert_eq!(
                resolver.object_class(0).unwrap_err().code(),
                "invalid_object"
            );
        });
    }

    #[test]
    fn rejects_bad_pointer_ambiguous_and_without_domain() {
        setup();
        with_api(|resolver| {
            let unit = resolver.class("Assembly-CSharp", "Game", "Unit").unwrap();
            let err = resolver
                .method(&unit, "BrokenPointer", &[], None)
                .unwrap_err();
            assert_eq!(err.code(), "method_pointer_invalid");
            let err = resolver
                .method(&unit, "Ambiguous", &[TypeKind::I4], None)
                .unwrap_err();
            assert_eq!(err.code(), "method_ambiguous");
            // Cached handles are invalidated when the domain changes.
            WORLD.with(|w| w.borrow_mut().domain = 0xD1);
            let err = resolver.method(&unit, "GetValue", &[], None).unwrap_err();
            assert_eq!(err.code(), "domain_changed");
            // No domain means no API calls are attempted beyond the check.
            WORLD.with(|w| w.borrow_mut().domain = 0);
            let err = resolver
                .class("Assembly-CSharp", "Game", "Unit")
                .unwrap_err();
            assert_eq!(err.code(), "domain_unavailable");
        });
    }

    const GA: &str = "b3ceb74b9b349d691272f5b8456aac02eaea2859c9dd50c7720bac4905ea59a1";

    fn add_class(handle: usize, ns: &str, name: &str) {
        WORLD.with(|w| {
            w.borrow_mut().classes.insert(
                handle,
                FakeClass {
                    image: IMAGE,
                    ns: ns.into(),
                    name: name.into(),
                    ..Default::default()
                },
            );
        });
    }

    fn matching_ctor_params() -> [usize; 17] {
        [
            T_U4, T_CLASS, T_CLASS, T_I4, T_CLASS, T_I4, T_I4, T_CLASS, T_BOOL, T_CLASS,
            T_CLASS, T_CLASS, T_CLASS, T_CLASS, T_CLASS, T_I4, T_CLASS,
        ]
    }

    fn add_structural_candidate(handle: usize, name: &str) {
        add_class(handle, "", name);
        WORLD.with(|w| {
            let mut w = w.borrow_mut();
            w.add_field(handle, "clearTurn", T_I4, 0x78);
            w.add_field(handle, "usedDanteAbilityCount", T_I4, 0x68);
            w.add_field(handle, "inputAnalytics", T_CLASS, 0x88);
            w.add_method(
                handle,
                ".ctor",
                &matching_ctor_params(),
                T_VOID,
                fake_method_impl as *const () as usize,
            );
        });
    }

    #[test]
    fn alias_fast_path_requires_matching_build_and_entry() {
        setup();
        add_class(0x12001, "", "NBDFGIDHPEN");
        WORLD.with(|w| w.borrow_mut().add_field(0x12001, "clearTurn", T_I4, 0x78));
        let aliases = embedded_alias_table().cloned();
        let structural = StructuralHints::default();

        let resolver = MemberResolver::with_mapping(
            api(),
            Some(GA.to_string()),
            aliases.clone(),
            structural.clone(),
        );
        let class = resolver
            .class("Assembly-CSharp", "Server", "ReqPacket_ExitMirrorDungeonMapNode")
            .unwrap();
        assert_eq!(class.class, 0x12001);
        assert_eq!(class.source, ClassSource::Alias);
        let status = resolver.alias_status();
        assert!(
            status.enabled
                && status.build_matches
                && status.entries == aliases.as_ref().unwrap().entries.len()
        );
        assert_eq!(status.used, 1);
        let diagnostic = resolver.mapping_diagnostic();
        assert!(diagnostic.contains("build_matches=true"), "{diagnostic}");
        assert!(!diagnostic.contains(GA));
        assert!(!diagnostic.contains("NBDFGIDHPEN"));
        // Members keep their canonical names after the class alias.
        let field = resolver.field(&class, "clearTurn", Some(TypeKind::I4)).unwrap();
        assert_eq!(field.offset, 0x78);
        // The alias result is cached.
        let again = resolver
            .class("Assembly-CSharp", "Server", "ReqPacket_ExitMirrorDungeonMapNode")
            .unwrap();
        assert_eq!(again.class, 0x12001);
        assert_eq!(resolver.alias_status().used, 1);

        // Unknown/wrong build digest: the table must not be used.
        for ga in [None, Some("f".repeat(64))] {
            let resolver = MemberResolver::with_mapping(
                api(),
                ga,
                aliases.clone(),
                structural.clone(),
            );
            let err = resolver
                .class("Assembly-CSharp", "Server", "ReqPacket_ExitMirrorDungeonMapNode")
                .unwrap_err();
            assert_eq!(err.code(), "class_not_found");
            assert!(!resolver.alias_status().build_matches);
            assert_eq!(resolver.alias_status().used, 0);
        }

        // Correct build but the canonical key has no alias entry.
        let resolver = MemberResolver::with_mapping(
            api(),
            Some(GA.to_string()),
            aliases,
            structural,
        );
        let err = resolver
            .class("Assembly-CSharp", "Server", "NotInAliasTable")
            .unwrap_err();
        assert_eq!(err.code(), "class_not_found");
        assert_eq!(resolver.alias_status().used, 0);
        // No alias table configured at all: status is disabled, not an error.
        let resolver = MemberResolver::with_mapping(api(), Some(GA.to_string()), None, StructuralHints::default());
        assert!(!resolver.alias_status().enabled);
        assert!(resolver.mapping_diagnostic().contains("enabled=false"));
    }

    #[test]
    fn structural_class_locator_is_unique_ambiguous_or_missing() {
        let hints = || embedded_structural_hints().cloned().unwrap();

        // Unique match without any usable alias (GA mismatch disables alias).
        setup();
        add_structural_candidate(0x12001, "NBDFGIDHPEN");
        // A non-obfuscated class with the same anchors must not match.
        add_class(0x12002, "", "NotObfuscated");
        WORLD.with(|w| {
            let mut w = w.borrow_mut();
            w.add_field(0x12002, "clearTurn", T_I4, 0x78);
            w.add_field(0x12002, "usedDanteAbilityCount", T_I4, 0x68);
            w.add_field(0x12002, "inputAnalytics", T_CLASS, 0x88);
            w.add_method(
                0x12002,
                ".ctor",
                &matching_ctor_params(),
                T_VOID,
                fake_method_impl as *const () as usize,
            );
        });
        let resolver = MemberResolver::with_mapping(
            api(),
            Some("f".repeat(64)),
            embedded_alias_table().cloned(),
            hints(),
        );
        let class = resolver
            .class("Assembly-CSharp", "Server", "ReqPacket_ExitMirrorDungeonMapNode")
            .unwrap();
        assert_eq!(class.class, 0x12001);
        assert_eq!(class.source, ClassSource::Structural);
        assert_eq!(resolver.alias_status().used, 0);
        assert!(resolver.mapping_diagnostic().contains("hits=1"));
        let field = resolver
            .field(&class, "inputAnalytics", Some(TypeKind::Class))
            .unwrap();
        assert_eq!(field.offset, 0x88);

        // Two candidates: ambiguous, both names listed.
        setup();
        add_structural_candidate(0x12001, "NBDFGIDHPEN");
        add_structural_candidate(0x12002, "ABCDEFGHIJK");
        let resolver = MemberResolver::with_mapping(
            api(),
            None,
            embedded_alias_table().cloned(),
            hints(),
        );
        let err = resolver
            .class("Assembly-CSharp", "Server", "ReqPacket_ExitMirrorDungeonMapNode")
            .unwrap_err();
        assert_eq!(err.code(), "class_ambiguous");
        let text = err.to_string();
        assert!(text.contains("candidates=2"), "{text}");
        match err {
            MemberError::ClassAmbiguous { candidates, .. } => {
                assert_eq!(candidates.len(), 2);
                assert!(candidates.iter().any(|c| c == "NBDFGIDHPEN"));
                assert!(candidates.iter().any(|c| c == "ABCDEFGHIJK"));
            }
            other => panic!("unexpected error: {other:?}"),
        }

        // Zero candidates: not found with candidate count 0.
        setup();
        let resolver = MemberResolver::with_mapping(
            api(),
            None,
            embedded_alias_table().cloned(),
            hints(),
        );
        let err = resolver
            .class("Assembly-CSharp", "Server", "ReqPacket_ExitMirrorDungeonMapNode")
            .unwrap_err();
        assert_eq!(err.code(), "class_not_found");
        match err {
            MemberError::ClassNotFound { candidates, .. } => assert_eq!(candidates, 0),
            other => panic!("unexpected error: {other:?}"),
        }

        // Required optional API missing: explicit unavailable error, no guess.
        setup();
        add_structural_candidate(0x12001, "NBDFGIDHPEN");
        let mut api = *super::tests::api();
        api.image_get_class_count = None;
        let resolver = MemberResolver::with_mapping(
            Arc::new(api),
            None,
            embedded_alias_table().cloned(),
            hints(),
        );
        let err = resolver
            .class("Assembly-CSharp", "Server", "ReqPacket_ExitMirrorDungeonMapNode")
            .unwrap_err();
        assert_eq!(err.code(), "structural_unavailable");
    }

    #[test]
    fn structural_method_lookup_is_unique_and_fail_closed() {
        setup();
        WORLD.with(|w| {
            let mut w = w.borrow_mut();
            // Obfuscated sibling names with a unique signature R4 -> I4.
            w.add_method(
                0x10001,
                "KLMNOPQRSTU",
                &[T_R4],
                T_I4,
                fake_method_impl2 as *const () as usize,
            );
            // A method keeping its canonical name with a different signature.
            w.add_method(
                0x10001,
                "Target",
                &[T_I4],
                T_VOID,
                fake_method_impl as *const () as usize,
            );
        });
        let resolver = MemberResolver::new(api());
        let unit = resolver.class("Assembly-CSharp", "Game", "Unit").unwrap();
        let renamed = resolver
            .method(&unit, "Renamed", &[TypeKind::R4], Some(TypeKind::I4))
            .unwrap();
        assert_eq!(renamed.pointer, fake_method_impl2 as *const () as usize);
        // Same-name overload with another signature exists: fail closed rather
        // than binding `Attack(I4,R4)` as `Target(I4,R4)`.
        let err = resolver
            .method(
                &unit,
                "Target",
                &[TypeKind::I4, TypeKind::R4],
                Some(TypeKind::Void),
            )
            .unwrap_err();
        assert_eq!(err.code(), "method_not_found");
        // Structural lookup without a return kind is disabled.
        let err = resolver.method(&unit, "Renamed", &[TypeKind::R4], None).unwrap_err();
        assert_eq!(err.code(), "method_not_found");

        // Two obfuscated methods with the same signature: ambiguous.
        WORLD.with(|w| {
            w.borrow_mut().add_method(
                0x10001,
                "ABCDEFGHIJK",
                &[T_R4],
                T_I4,
                fake_method_impl as *const () as usize,
            );
        });
        let err = resolver
            .method(&unit, "Renamed2", &[TypeKind::R4], Some(TypeKind::I4))
            .unwrap_err();
        assert_eq!(err.code(), "method_ambiguous");
        match err {
            MemberError::MethodAmbiguous {
                matches, candidates, ..
            } => {
                assert_eq!(matches, 2);
                assert_eq!(candidates.len(), 2);
                assert!(candidates.iter().any(|c| c == "KLMNOPQRSTU"));
                assert!(candidates.iter().any(|c| c == "ABCDEFGHIJK"));
            }
            other => panic!("unexpected error: {other:?}"),
        }
    }

    #[test]
    fn current_metadata_signatures_are_resolved_and_legacy_ones_are_not() {
        setup();
        // BattleUnitModel: ChangeHp has 10 parameters and SetSpeed has 3.
        add_class(0x13001, "", "BattleUnitModel");
        WORLD.with(|w| {
            let mut w = w.borrow_mut();
            w.add_method(
                0x13001,
                "ChangeHp",
                &[
                    T_I4, T_VT, T_VT, T_CLASS, T_CLASS, T_CLASS, T_VT, T_BOOL, T_BOOL, T_BOOL,
                ],
                T_I4,
                fake_method_impl as *const () as usize,
            );
            w.add_method(
                0x13001,
                "SetSpeed",
                &[T_I4, T_BOOL, T_BOOL],
                T_VOID,
                fake_method_impl2 as *const () as usize,
            );
        });
        // UnityEngine.Component: GetComponentInParent(Type, bool) only.
        add_class(0x13002, "UnityEngine", "Component");
        WORLD.with(|w| {
            w.borrow_mut().add_method(
                0x13002,
                "GetComponentInParent",
                &[T_CLASS, T_BOOL],
                T_CLASS,
                fake_method_impl as *const () as usize,
            );
        });
        // QualitySettings exposes set_vSyncCount but no get_vSyncCount.
        add_class(0x13003, "UnityEngine", "QualitySettings");
        WORLD.with(|w| {
            w.borrow_mut().add_method(
                0x13003,
                "set_vSyncCount",
                &[T_I4],
                T_VOID,
                fake_method_impl2 as *const () as usize,
            );
        });
        let resolver = MemberResolver::new(api());
        let unit = resolver
            .class("Assembly-CSharp", "", "BattleUnitModel")
            .unwrap();
        let change_hp_10 = [
            TypeKind::I4,
            TypeKind::ValueType,
            TypeKind::ValueType,
            TypeKind::Class,
            TypeKind::Class,
            TypeKind::Class,
            TypeKind::ValueType,
            TypeKind::Boolean,
            TypeKind::Boolean,
            TypeKind::Boolean,
        ];
        let change_hp_9 = &change_hp_10[..9];
        assert!(resolver
            .method(&unit, "ChangeHp", &change_hp_10, Some(TypeKind::I4))
            .is_ok());
        assert_eq!(
            resolver
                .method(&unit, "ChangeHp", change_hp_9, Some(TypeKind::I4))
                .unwrap_err()
                .code(),
            "method_not_found"
        );
        assert!(resolver
            .method(
                &unit,
                "SetSpeed",
                &[TypeKind::I4, TypeKind::Boolean, TypeKind::Boolean],
                Some(TypeKind::Void)
            )
            .is_ok());
        assert_eq!(
            resolver
                .method(
                    &unit,
                    "SetSpeed",
                    &[TypeKind::I4, TypeKind::Boolean],
                    Some(TypeKind::Void)
                )
                .unwrap_err()
                .code(),
            "method_not_found"
        );
        let component = resolver
            .class("Assembly-CSharp", "UnityEngine", "Component")
            .unwrap();
        assert!(resolver
            .method(
                &component,
                "GetComponentInParent",
                &[TypeKind::Class, TypeKind::Boolean],
                Some(TypeKind::Class)
            )
            .is_ok());
        assert_eq!(
            resolver
                .method(
                    &component,
                    "GetComponentInParent",
                    &[TypeKind::Class],
                    Some(TypeKind::Class)
                )
                .unwrap_err()
                .code(),
            "method_not_found"
        );
        let quality = resolver
            .class("Assembly-CSharp", "UnityEngine", "QualitySettings")
            .unwrap();
        assert!(resolver
            .method(&quality, "set_vSyncCount", &[TypeKind::I4], Some(TypeKind::Void))
            .is_ok());
        assert_eq!(
            resolver
                .method(&quality, "get_vSyncCount", &[], Some(TypeKind::I4))
                .unwrap_err()
                .code(),
            "method_not_found"
        );
    }
}
