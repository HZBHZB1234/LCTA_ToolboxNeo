//! Game member location for the runtime binding.
//!
//! Resolution order is exact canonical name -> build-bound alias (optional
//! fast path, only when the GameAssembly SHA-256 matches the alias table) ->
//! build-independent structural locator. Structural class matches are unique
//! over invariant fields and constructor parameter kinds; structural method
//! matches are unique by signature inside the already located class. Fields
//! never resolve structurally (fail-closed). All failures keep the candidate
//! information in the internal error value so callers can put it in logs or
//! diagnostics; the [`Runtime`] boundary maps them to stable error codes.
//!
//! This module no longer recurses through `Runtime`; the binding supplies a
//! [`Catalog`] view over the verified `il2cpp_*` API. A compatibility
//! [`resolve`] helper remains for callers that only hold `&dyn Runtime`.
use crate::runtime::{Class, Error, Result as RuntimeResult, Runtime, Type};
use serde_json::{Map, Value};
use std::collections::HashSet;
use std::fmt;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

pub const MAX_ASSEMBLIES: usize = 4096;
pub const MAX_FIELDS: usize = 4096;
pub const MAX_METHODS: usize = 4096;
pub const MAX_IMAGE_CLASSES: usize = 131_072;
pub const TARGET_ASSEMBLY: &str = "Assembly-CSharp";
pub const ALIAS_SCHEMA: u32 = 1;
pub const STRUCTURAL_SCHEMA: u32 = 1;
pub const OBFUSCATED_11: &str = "obfuscated11";
pub const ANY_NAME_PATTERN: &str = "any";

const ALIAS_JSON: &str = include_str!("../../../crates/game-enhancement/data/aliases.json");
const STRUCTURAL_JSON: &str = include_str!("../../../crates/game-enhancement/data/structural.json");

/// Compatibility helper: the new binding implements `class` directly through
/// the locator, so this simply forwards to the [`Runtime`] boundary.
pub fn resolve(runtime: &dyn Runtime, namespace: &str, name: &str) -> RuntimeResult<Class> {
    runtime.class(namespace, name)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MappingError(pub String);
impl fmt::Display for MappingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for MappingError {}

fn as_object<'a>(value: &'a Value, what: &str) -> Result<&'a Map<String, Value>, MappingError> {
    value
        .as_object()
        .ok_or_else(|| MappingError(format!("{what} must be a JSON object")))
}

fn reject_unknown(map: &Map<String, Value>, allowed: &[&str], what: &str) -> Result<(), MappingError> {
    for key in map.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(MappingError(format!("{what} has unknown field: {key}")));
        }
    }
    Ok(())
}

fn required_string(map: &Map<String, Value>, key: &str, what: &str) -> Result<String, MappingError> {
    map.get(key)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| MappingError(format!("{what} missing string field: {key}")))
}

fn optional_string(map: &Map<String, Value>, key: &str, what: &str) -> Result<Option<String>, MappingError> {
    match map.get(key) {
        None => Ok(None),
        Some(value) => value
            .as_str()
            .map(|s| Some(s.to_owned()))
            .ok_or_else(|| MappingError(format!("{what} field {key} must be a string"))),
    }
}

fn required_u64(map: &Map<String, Value>, key: &str, what: &str) -> Result<u64, MappingError> {
    map.get(key)
        .and_then(Value::as_u64)
        .ok_or_else(|| MappingError(format!("{what} missing unsigned field: {key}")))
}

fn optional_string_array(map: &Map<String, Value>, key: &str, what: &str) -> Result<Vec<String>, MappingError> {
    match map.get(key) {
        None => Ok(Vec::new()),
        Some(value) => value
            .as_array()
            .ok_or_else(|| MappingError(format!("{what} field {key} must be an array")))?
            .iter()
            .map(|item| {
                item.as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| MappingError(format!("{what} field {key} contains a non-string")))
            })
            .collect(),
    }
}

fn normalized_assembly(name: &str) -> String {
    let lower = name.trim().to_ascii_lowercase();
    lower.strip_suffix(".dll").unwrap_or(&lower).to_string()
}

fn valid_hex_sha(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

fn valid_type_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 512
        && value.bytes().all(|b| {
            b.is_ascii_alphanumeric()
                || matches!(b, b'_' | b'.' | b'`' | b'<' | b'>' | b'[' | b']' | b',' | b'+' | b'|')
        })
}

fn valid_namespace(value: &str) -> bool {
    value.is_empty()
        || (value.len() <= 512
            && value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.'))
}

fn valid_identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.')
}

fn valid_assembly(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClassAlias {
    pub assembly: String,
    pub namespace: String,
    pub name: String,
    pub native_namespace: String,
    pub native_name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AliasTable {
    pub schema: u32,
    pub ga_sha256: String,
    pub entry_count: usize,
    pub description: String,
    pub notes: Vec<String>,
    pub entries: Vec<ClassAlias>,
}

impl AliasTable {
    pub fn parse(text: &str) -> Result<Self, MappingError> {
        let value: Value = serde_json::from_str(text)
            .map_err(|e| MappingError(format!("alias table json: {e}")))?;
        let map = as_object(&value, "alias table")?;
        reject_unknown(
            map,
            &["schema", "gaSha256", "entryCount", "description", "notes", "entries"],
            "alias table",
        )?;
        let schema = u32::try_from(required_u64(map, "schema", "alias table")?)
            .map_err(|_| MappingError("alias table schema out of range".into()))?;
        let ga_sha256 = required_string(map, "gaSha256", "alias table")?;
        let entry_count = required_u64(map, "entryCount", "alias table")? as usize;
        let description = required_string(map, "description", "alias table")?;
        let notes = optional_string_array(map, "notes", "alias table")?;
        let raw_entries = map
            .get("entries")
            .and_then(Value::as_array)
            .ok_or_else(|| MappingError("alias table missing entries array".into()))?;
        let mut entries = Vec::with_capacity(raw_entries.len());
        for raw in raw_entries {
            let entry = as_object(raw, "alias entry")?;
            reject_unknown(
                entry,
                &["assembly", "namespace", "name", "nativeNamespace", "nativeName"],
                "alias entry",
            )?;
            entries.push(ClassAlias {
                assembly: required_string(entry, "assembly", "alias entry")?,
                namespace: required_string(entry, "namespace", "alias entry")?,
                name: required_string(entry, "name", "alias entry")?,
                native_namespace: required_string(entry, "nativeNamespace", "alias entry")?,
                native_name: required_string(entry, "nativeName", "alias entry")?,
            });
        }
        let table = Self {
            schema,
            ga_sha256,
            entry_count,
            description,
            notes,
            entries,
        };
        table.validate()?;
        Ok(table)
    }

    pub fn validate(&self) -> Result<(), MappingError> {
        if self.schema != ALIAS_SCHEMA {
            return Err(MappingError(format!(
                "alias table schema {} != {ALIAS_SCHEMA}",
                self.schema
            )));
        }
        if !valid_hex_sha(&self.ga_sha256) {
            return Err(MappingError("alias table gaSha256 is not 64 hex".into()));
        }
        if self.description.trim().is_empty() {
            return Err(MappingError("alias table description is empty".into()));
        }
        if self.entry_count != self.entries.len() {
            return Err(MappingError(format!(
                "alias table entryCount {} != {}",
                self.entry_count,
                self.entries.len()
            )));
        }
        let mut seen = HashSet::new();
        for entry in &self.entries {
            if !valid_assembly(&entry.assembly)
                || !valid_namespace(&entry.namespace)
                || !valid_type_name(&entry.name)
            {
                return Err(MappingError(format!(
                    "alias table invalid canonical key: {}!{}.{}",
                    entry.assembly, entry.namespace, entry.name
                )));
            }
            if !valid_namespace(&entry.native_namespace) || !valid_type_name(&entry.native_name) {
                return Err(MappingError(format!(
                    "alias table invalid native target for {}!{}.{}",
                    entry.assembly, entry.namespace, entry.name
                )));
            }
            let key = (
                normalized_assembly(&entry.assembly),
                entry.namespace.clone(),
                entry.name.clone(),
            );
            if !seen.insert(key) {
                return Err(MappingError(format!(
                    "alias table duplicate key: {}!{}.{}",
                    entry.assembly, entry.namespace, entry.name
                )));
            }
        }
        Ok(())
    }

    pub fn lookup(&self, assembly: &str, namespace: &str, name: &str) -> Option<&ClassAlias> {
        let assembly = normalized_assembly(assembly);
        self.entries.iter().find(|entry| {
            normalized_assembly(&entry.assembly) == assembly
                && entry.namespace == namespace
                && entry.name == name
        })
    }

    /// Aliases are only usable on the exact build whose GameAssembly digest
    /// matched when the table was authored.
    pub fn matches_build(&self, ga_sha256: &str) -> bool {
        self.ga_sha256.eq_ignore_ascii_case(ga_sha256)
    }
}

fn alias_cache() -> &'static Result<AliasTable, MappingError> {
    static CACHE: OnceLock<Result<AliasTable, MappingError>> = OnceLock::new();
    CACHE.get_or_init(|| AliasTable::parse(ALIAS_JSON))
}

pub fn embedded_alias_table() -> Option<&'static AliasTable> {
    alias_cache().as_ref().ok()
}

pub fn alias_table_error() -> Option<String> {
    alias_cache().as_ref().err().map(ToString::to_string)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnchorKind {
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
}

impl AnchorKind {
    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "Void" => Self::Void,
            "Boolean" => Self::Boolean,
            "Char" => Self::Char,
            "I1" => Self::I1,
            "U1" => Self::U1,
            "I2" => Self::I2,
            "U2" => Self::U2,
            "I4" => Self::I4,
            "U4" => Self::U4,
            "I8" => Self::I8,
            "U8" => Self::U8,
            "R4" => Self::R4,
            "R8" => Self::R8,
            "String" => Self::String,
            "Pointer" => Self::Pointer,
            "ByRef" => Self::ByRef,
            "ValueType" => Self::ValueType,
            "Class" => Self::Class,
            "Array" => Self::Array,
            "SzArray" => Self::SzArray,
            "Object" => Self::Object,
            _ => return None,
        })
    }
    pub fn type_kind(self) -> TypeKind {
        match self {
            Self::Void => TypeKind::Void,
            Self::Boolean => TypeKind::Boolean,
            Self::Char => TypeKind::Char,
            Self::I1 => TypeKind::I1,
            Self::U1 => TypeKind::U1,
            Self::I2 => TypeKind::I2,
            Self::U2 => TypeKind::U2,
            Self::I4 => TypeKind::I4,
            Self::U4 => TypeKind::U4,
            Self::I8 => TypeKind::I8,
            Self::U8 => TypeKind::U8,
            Self::R4 => TypeKind::R4,
            Self::R8 => TypeKind::R8,
            Self::String => TypeKind::String,
            Self::Pointer => TypeKind::Pointer,
            Self::ByRef => TypeKind::ByRef,
            Self::ValueType => TypeKind::ValueType,
            Self::Class => TypeKind::Class,
            Self::Array => TypeKind::Array,
            Self::SzArray => TypeKind::SzArray,
            Self::Object => TypeKind::Object,
        }
    }
}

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
            1 => Self::Void,
            2 => Self::Boolean,
            3 => Self::Char,
            4 => Self::I1,
            5 => Self::U1,
            6 => Self::I2,
            7 => Self::U2,
            8 => Self::I4,
            9 => Self::U4,
            10 => Self::I8,
            11 => Self::U8,
            12 => Self::R4,
            13 => Self::R8,
            14 => Self::String,
            15 => Self::Pointer,
            16 => Self::ByRef,
            17 => Self::ValueType,
            18 => Self::Class,
            20 => Self::Array,
            28 => Self::Object,
            29 => Self::SzArray,
            other => Self::Other(other.clamp(0, 255) as u8),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldAnchor {
    pub name: String,
    pub kind: Option<AnchorKind>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClassHint {
    pub assembly: String,
    pub namespace: String,
    pub name: String,
    pub candidate_namespace: String,
    pub candidate_name_pattern: String,
    pub required_fields: Vec<FieldAnchor>,
    pub constructor: Vec<AnchorKind>,
}

fn default_name_pattern() -> String {
    ANY_NAME_PATTERN.to_string()
}

impl ClassHint {
    pub fn invariant_count(&self) -> usize {
        self.required_fields.len() + usize::from(!self.constructor.is_empty())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StructuralHints {
    pub schema: u32,
    pub description: String,
    pub notes: Vec<String>,
    pub hints: Vec<ClassHint>,
}

impl StructuralHints {
    pub fn parse(text: &str) -> Result<Self, MappingError> {
        let value: Value = serde_json::from_str(text)
            .map_err(|e| MappingError(format!("structural hints json: {e}")))?;
        let map = as_object(&value, "structural hints")?;
        reject_unknown(
            map,
            &["schema", "description", "notes", "hints"],
            "structural hints",
        )?;
        let schema = u32::try_from(required_u64(map, "schema", "structural hints")?)
            .map_err(|_| MappingError("structural hints schema out of range".into()))?;
        let description = required_string(map, "description", "structural hints")?;
        let notes = optional_string_array(map, "notes", "structural hints")?;
        let raw_hints = map
            .get("hints")
            .and_then(Value::as_array)
            .ok_or_else(|| MappingError("structural hints missing hints array".into()))?;
        let mut hints = Vec::with_capacity(raw_hints.len());
        for raw in raw_hints {
            let hint = as_object(raw, "structural hint")?;
            reject_unknown(
                hint,
                &[
                    "assembly",
                    "namespace",
                    "name",
                    "candidateNamespace",
                    "candidateNamePattern",
                    "requiredFields",
                    "constructor",
                ],
                "structural hint",
            )?;
            let assembly = required_string(hint, "assembly", "structural hint")?;
            let namespace = required_string(hint, "namespace", "structural hint")?;
            let name = required_string(hint, "name", "structural hint")?;
            let candidate_namespace =
                optional_string(hint, "candidateNamespace", "structural hint")?
                    .unwrap_or_default();
            let candidate_name_pattern =
                optional_string(hint, "candidateNamePattern", "structural hint")?
                    .unwrap_or_else(default_name_pattern);
            let raw_fields = hint
                .get("requiredFields")
                .and_then(Value::as_array)
                .ok_or_else(|| MappingError("structural hint missing requiredFields".into()))?;
            let mut required_fields = Vec::with_capacity(raw_fields.len());
            for raw_field in raw_fields {
                let field = as_object(raw_field, "field anchor")?;
                reject_unknown(field, &["name", "kind"], "field anchor")?;
                let field_name = required_string(field, "name", "field anchor")?;
                let kind = match optional_string(field, "kind", "field anchor")? {
                    Some(kind) => Some(AnchorKind::parse(&kind).ok_or_else(|| {
                        MappingError(format!("structural hint unknown field kind: {kind}"))
                    })?),
                    None => None,
                };
                required_fields.push(FieldAnchor {
                    name: field_name,
                    kind,
                });
            }
            let mut constructor = Vec::new();
            if let Some(raw_ctor) = hint.get("constructor") {
                let items = raw_ctor
                    .as_array()
                    .ok_or_else(|| MappingError("structural hint constructor must be an array".into()))?;
                for item in items {
                    let text = item.as_str().ok_or_else(|| {
                        MappingError("structural hint constructor contains a non-string".into())
                    })?;
                    constructor.push(AnchorKind::parse(text).ok_or_else(|| {
                        MappingError(format!("structural hint unknown constructor kind: {text}"))
                    })?);
                }
            }
            hints.push(ClassHint {
                assembly,
                namespace,
                name,
                candidate_namespace,
                candidate_name_pattern,
                required_fields,
                constructor,
            });
        }
        let table = Self {
            schema,
            description,
            notes,
            hints,
        };
        table.validate()?;
        Ok(table)
    }

    pub fn validate(&self) -> Result<(), MappingError> {
        if self.schema != STRUCTURAL_SCHEMA {
            return Err(MappingError(format!(
                "structural hints schema {} != {STRUCTURAL_SCHEMA}",
                self.schema
            )));
        }
        if self.description.trim().is_empty() {
            return Err(MappingError("structural hints description is empty".into()));
        }
        let mut seen = HashSet::new();
        for hint in &self.hints {
            if !valid_assembly(&hint.assembly)
                || !valid_namespace(&hint.namespace)
                || !valid_type_name(&hint.name)
            {
                return Err(MappingError(format!(
                    "structural hint invalid canonical key: {}!{}.{}",
                    hint.assembly, hint.namespace, hint.name
                )));
            }
            if !valid_namespace(&hint.candidate_namespace) {
                return Err(MappingError(format!(
                    "structural hint invalid candidate namespace: {}",
                    hint.candidate_namespace
                )));
            }
            if hint.candidate_name_pattern != OBFUSCATED_11
                && hint.candidate_name_pattern != ANY_NAME_PATTERN
            {
                return Err(MappingError(format!(
                    "structural hint unknown name pattern: {}",
                    hint.candidate_name_pattern
                )));
            }
            if hint.invariant_count() < 2 {
                return Err(MappingError(format!(
                    "structural hint for {}!{}.{} needs at least two invariants",
                    hint.assembly, hint.namespace, hint.name
                )));
            }
            let mut field_names = HashSet::new();
            for field in &hint.required_fields {
                if !valid_identifier(&field.name) {
                    return Err(MappingError(format!(
                        "structural hint invalid field anchor: {}",
                        field.name
                    )));
                }
                if !field_names.insert(field.name.as_str()) {
                    return Err(MappingError(format!(
                        "structural hint duplicate field anchor: {}",
                        field.name
                    )));
                }
            }
            if hint.constructor.iter().any(|kind| *kind == AnchorKind::Void) {
                return Err(MappingError(format!(
                    "structural constructor of {}!{}.{} contains void",
                    hint.assembly, hint.namespace, hint.name
                )));
            }
            let key = (
                normalized_assembly(&hint.assembly),
                hint.namespace.clone(),
                hint.name.clone(),
            );
            if !seen.insert(key) {
                return Err(MappingError(format!(
                    "structural hint duplicate key: {}!{}.{}",
                    hint.assembly, hint.namespace, hint.name
                )));
            }
        }
        Ok(())
    }

    pub fn lookup(&self, assembly: &str, namespace: &str, name: &str) -> Option<&ClassHint> {
        let assembly = normalized_assembly(assembly);
        self.hints.iter().find(|hint| {
            normalized_assembly(&hint.assembly) == assembly
                && hint.namespace == namespace
                && hint.name == name
        })
    }
}

fn structural_cache() -> &'static Result<StructuralHints, MappingError> {
    static CACHE: OnceLock<Result<StructuralHints, MappingError>> = OnceLock::new();
    CACHE.get_or_init(|| StructuralHints::parse(STRUCTURAL_JSON))
}

pub fn embedded_structural_hints() -> Option<&'static StructuralHints> {
    structural_cache().as_ref().ok()
}

pub fn structural_table_error() -> Option<String> {
    structural_cache().as_ref().err().map(ToString::to_string)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CatalogError {
    Unavailable(&'static str),
    Limit { limit: usize, actual: usize },
}

impl fmt::Display for CatalogError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable(what) => write!(f, "api unavailable: {what}"),
            Self::Limit { limit, actual } => {
                write!(f, "catalog limit {limit} exceeded ({actual})")
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypeView {
    pub kind: TypeKind,
    pub class: Option<usize>,
    pub value_size: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldView {
    pub info: usize,
    pub name: Option<String>,
    pub kind: TypeKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MethodView {
    pub info: usize,
    pub name: Option<String>,
    pub params: Vec<TypeView>,
    pub returns: TypeView,
}

/// The binding's view of the runtime metadata used by the locator.
pub trait Catalog {
    /// Images of the target assembly (Assembly-CSharp) in the current domain.
    fn images(&self) -> Result<Vec<usize>, CatalogError>;
    /// Other loaded images (mscorlib, UnityEngine modules, etc.) searched
    /// only for exact canonical names when the target assembly has no match.
    fn fallback_images(&self) -> Result<Vec<usize>, CatalogError> {
        Ok(Vec::new())
    }
    fn class_from_name(
        &self,
        image: usize,
        namespace: &str,
        name: &str,
    ) -> Result<Option<usize>, CatalogError>;
    fn class_namespace(&self, klass: usize) -> Result<String, CatalogError>;
    fn class_name(&self, klass: usize) -> Result<String, CatalogError>;
    fn image_class_count(&self, image: usize) -> Result<usize, CatalogError>;
    fn image_class_at(
        &self,
        image: usize,
        index: usize,
    ) -> Result<Option<usize>, CatalogError>;
    fn class_fields(&self, klass: usize) -> Result<Vec<FieldView>, CatalogError>;
    fn class_methods(&self, klass: usize) -> Result<Vec<MethodView>, CatalogError>;
    fn field_from_name(
        &self,
        klass: usize,
        name: &str,
    ) -> Result<Option<usize>, CatalogError>;
    fn class_is_assignable_from(&self, base: usize, derived: usize) -> bool;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResolveError {
    ClassNotFound {
        namespace: String,
        name: String,
        candidates: usize,
    },
    ClassAmbiguous {
        namespace: String,
        name: String,
        candidates: Vec<String>,
    },
    StructuralUnavailable {
        namespace: String,
        name: String,
        reason: &'static str,
    },
    StructuralLimit {
        namespace: String,
        name: String,
        limit: usize,
        actual: usize,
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
}

impl ResolveError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::ClassNotFound { .. } => "class_not_found",
            Self::ClassAmbiguous { .. } => "class_ambiguous",
            Self::StructuralUnavailable { .. } => "structural_unavailable",
            Self::StructuralLimit { .. } => "structural_limit",
            Self::MethodNotFound { .. } => "method_not_found",
            Self::MethodAmbiguous { .. } => "method_ambiguous",
            Self::MethodPointerInvalid { .. } => "method_pointer_invalid",
            Self::FieldNotFound { .. } => "field_not_found",
        }
    }

    /// Stable [`Error`] code for the `Runtime` boundary.
    pub fn runtime_error(&self) -> Error {
        match self {
            Self::ClassNotFound { .. } => Error::ClassNotFound,
            Self::ClassAmbiguous { .. } => Error::ClassAmbiguous,
            Self::StructuralUnavailable { .. } => Error::StructuralUnavailable,
            Self::StructuralLimit { .. } => Error::StructuralLimit,
            Self::MethodNotFound { .. } | Self::MethodPointerInvalid { .. } => Error::MethodNotFound,
            Self::MethodAmbiguous { .. } => Error::MethodAmbiguous,
            Self::FieldNotFound { .. } => Error::FieldNotFound,
        }
    }
}

impl fmt::Display for ResolveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ClassNotFound {
                namespace,
                name,
                candidates,
            } => write!(
                f,
                "class not found: {namespace}.{name} (candidates={candidates})"
            ),
            Self::ClassAmbiguous {
                namespace,
                name,
                candidates,
            } => write!(
                f,
                "class ambiguous: {namespace}.{name} (candidates={}: {})",
                candidates.len(),
                candidates.join(", ")
            ),
            Self::StructuralUnavailable {
                namespace,
                name,
                reason,
            } => write!(
                f,
                "structural locator unavailable: {namespace}.{name} ({reason})"
            ),
            Self::StructuralLimit {
                namespace,
                name,
                limit,
                actual,
            } => write!(
                f,
                "structural locator limit exceeded: {namespace}.{name} ({actual} > {limit})"
            ),
            Self::MethodNotFound {
                class,
                name,
                params,
            } => write!(f, "method not found: {class}.{name}/{params}"),
            Self::MethodAmbiguous {
                class,
                name,
                matches,
                candidates,
            } => write!(
                f,
                "method ambiguous: {class}.{name} ({matches} matches: {})",
                candidates.join(", ")
            ),
            Self::MethodPointerInvalid {
                class,
                name,
                reason,
            } => write!(f, "method pointer invalid: {class}.{name} ({reason})"),
            Self::FieldNotFound { class, name } => write!(f, "field not found: {class}.{name}"),
        }
    }
}
impl std::error::Error for ResolveError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClassSource {
    Exact,
    Alias,
    Structural,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClassResolution {
    pub klass: usize,
    pub image: Option<usize>,
    pub source: ClassSource,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MethodResolution {
    pub info: usize,
    pub param_count: usize,
}

/// Type descriptor used by the locator; the binding maps `runtime::Type`
/// handles to class pointers before calling into the locator.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TypeSpec {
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

pub struct Locator {
    aliases: Option<AliasTable>,
    structural: Option<StructuralHints>,
    ga_sha256: String,
    alias_hits: AtomicUsize,
    structural_hits: AtomicUsize,
}

impl Locator {
    pub fn new(
        ga_sha256: String,
        aliases: Option<AliasTable>,
        structural: Option<StructuralHints>,
    ) -> Self {
        Self {
            aliases,
            structural,
            ga_sha256,
            alias_hits: AtomicUsize::new(0),
            structural_hits: AtomicUsize::new(0),
        }
    }

    pub fn from_embedded(ga_sha256: String) -> Self {
        Self::new(
            ga_sha256,
            embedded_alias_table().cloned(),
            embedded_structural_hints().cloned(),
        )
    }

    pub fn alias_hits(&self) -> usize {
        self.alias_hits.load(Ordering::Relaxed)
    }
    pub fn structural_hits(&self) -> usize {
        self.structural_hits.load(Ordering::Relaxed)
    }
    pub fn alias_enabled(&self) -> bool {
        self.aliases
            .as_ref()
            .is_some_and(|table| table.matches_build(&self.ga_sha256))
    }
    pub fn structural_hint_count(&self) -> Option<usize> {
        self.structural.as_ref().map(|s| s.hints.len())
    }
    pub fn diagnostic(&self) -> String {
        let alias_entries = self.aliases.as_ref().map_or(0, |t| t.entries.len());
        format!(
            "aliases entries={} enabled={} hits={}; structural hints={} hits={}",
            alias_entries,
            self.alias_enabled(),
            self.alias_hits(),
            self.structural_hint_count().unwrap_or(0),
            self.structural_hits()
        )
    }

    pub fn resolve_class(
        &self,
        catalog: &dyn Catalog,
        namespace: &str,
        name: &str,
    ) -> Result<ClassResolution, ResolveError> {
        let images = catalog.images().map_err(|err| match err {
            CatalogError::Unavailable(reason) => ResolveError::StructuralUnavailable {
                namespace: namespace.to_string(),
                name: name.to_string(),
                reason,
            },
            CatalogError::Limit { limit, actual } => ResolveError::StructuralLimit {
                namespace: namespace.to_string(),
                name: name.to_string(),
                limit,
                actual,
            },
        })?;

        // 1. Exact canonical class name in the target assembly images.
        for &image in &images {
            let klass = catalog
                .class_from_name(image, namespace, name)
                .map_err(|_| ResolveError::StructuralUnavailable {
                    namespace: namespace.to_string(),
                    name: name.to_string(),
                    reason: "class_from_name",
                })?;
            if let Some(klass) = klass.filter(|&k| k != 0) {
                return Ok(ClassResolution {
                    klass,
                    image: Some(image),
                    source: ClassSource::Exact,
                });
            }
        }

        // 1b. Exact canonical name in other loaded assemblies (system and
        // engine types are not renamed and live outside Assembly-CSharp).
        let others = catalog.fallback_images().map_err(|err| match err {
            CatalogError::Unavailable(reason) => ResolveError::StructuralUnavailable {
                namespace: namespace.to_string(),
                name: name.to_string(),
                reason,
            },
            CatalogError::Limit { limit, actual } => ResolveError::StructuralLimit {
                namespace: namespace.to_string(),
                name: name.to_string(),
                limit,
                actual,
            },
        })?;
        let mut fallback = Vec::new();
        for &image in &others {
            if let Some(klass) = catalog
                .class_from_name(image, namespace, name)
                .map_err(|_| ResolveError::StructuralUnavailable {
                    namespace: namespace.to_string(),
                    name: name.to_string(),
                    reason: "class_from_name",
                })?
                .filter(|&k| k != 0)
            {
                fallback.push((klass, image));
                if fallback.len() >= 2 {
                    break;
                }
            }
        }
        if fallback.len() == 1 {
            return Ok(ClassResolution {
                klass: fallback[0].0,
                image: Some(fallback[0].1),
                source: ClassSource::Exact,
            });
        }
        if fallback.len() > 1 {
            let candidates = fallback
                .iter()
                .map(|&(klass, _)| {
                    let ns = catalog.class_namespace(klass).unwrap_or_default();
                    let n = catalog.class_name(klass).unwrap_or_default();
                    label(&ns, &n)
                })
                .collect();
            return Err(ResolveError::ClassAmbiguous {
                namespace: namespace.to_string(),
                name: name.to_string(),
                candidates,
            });
        }

        // 2. Optional build-bound alias fast path.
        if let Some(table) = self.aliases.as_ref() {
            if table.matches_build(&self.ga_sha256) {
                if let Some(alias) = table.lookup(TARGET_ASSEMBLY, namespace, name) {
                    for &image in &images {
                        let klass = catalog
                            .class_from_name(
                                image,
                                &alias.native_namespace,
                                &alias.native_name,
                            )
                            .map_err(|_| ResolveError::StructuralUnavailable {
                                namespace: namespace.to_string(),
                                name: name.to_string(),
                                reason: "class_from_name",
                            })?;
                        if let Some(klass) = klass.filter(|&k| k != 0) {
                            self.alias_hits.fetch_add(1, Ordering::Relaxed);
                            return Ok(ClassResolution {
                                klass,
                                image: Some(image),
                                source: ClassSource::Alias,
                            });
                        }
                    }
                }
            }
        }

        // 3. Build-independent structural locator.
        let Some(hints) = self.structural.as_ref() else {
            return Err(ResolveError::StructuralUnavailable {
                namespace: namespace.to_string(),
                name: name.to_string(),
                reason: "structural_table_invalid",
            });
        };
        let Some(hint) = hints.lookup(TARGET_ASSEMBLY, namespace, name) else {
            return Err(ResolveError::ClassNotFound {
                namespace: namespace.to_string(),
                name: name.to_string(),
                candidates: 0,
            });
        };
        let mut found: Vec<(usize, usize)> = Vec::new();
        for &image in &images {
            let count = catalog.image_class_count(image).map_err(|err| match err {
                CatalogError::Unavailable(reason) => ResolveError::StructuralUnavailable {
                    namespace: namespace.to_string(),
                    name: name.to_string(),
                    reason,
                },
                CatalogError::Limit { limit, actual } => ResolveError::StructuralLimit {
                    namespace: namespace.to_string(),
                    name: name.to_string(),
                    limit,
                    actual,
                },
            })?;
            if count > MAX_IMAGE_CLASSES {
                return Err(ResolveError::StructuralLimit {
                    namespace: namespace.to_string(),
                    name: name.to_string(),
                    limit: MAX_IMAGE_CLASSES,
                    actual: count,
                });
            }
            for index in 0..count {
                let Some(klass) = catalog.image_class_at(image, index).map_err(|err| match err {
                    CatalogError::Unavailable(reason) => ResolveError::StructuralUnavailable {
                        namespace: namespace.to_string(),
                        name: name.to_string(),
                        reason,
                    },
                    CatalogError::Limit { limit, actual } => ResolveError::StructuralLimit {
                        namespace: namespace.to_string(),
                        name: name.to_string(),
                        limit,
                        actual,
                    },
                })?
                else {
                    continue;
                };
                if klass == 0 {
                    continue;
                }
                let candidate_ns =
                    catalog
                        .class_namespace(klass)
                        .map_err(|_| ResolveError::StructuralUnavailable {
                            namespace: namespace.to_string(),
                            name: name.to_string(),
                            reason: "class_get_namespace",
                        })?;
                if candidate_ns != hint.candidate_namespace {
                    continue;
                }
                let candidate_name =
                    catalog
                        .class_name(klass)
                        .map_err(|_| ResolveError::StructuralUnavailable {
                            namespace: namespace.to_string(),
                            name: name.to_string(),
                            reason: "class_get_name",
                        })?;
                if !class_name_matches(hint, &candidate_name) {
                    continue;
                }
                if !class_matches_hint(catalog, klass, hint).map_err(|err| match err {
                    CatalogError::Unavailable(reason) => ResolveError::StructuralUnavailable {
                        namespace: namespace.to_string(),
                        name: name.to_string(),
                        reason,
                    },
                    CatalogError::Limit { limit, actual } => ResolveError::StructuralLimit {
                        namespace: namespace.to_string(),
                        name: name.to_string(),
                        limit,
                        actual,
                    },
                })? {
                    continue;
                }
                found.push((klass, image));
                if found.len() >= 2 {
                    let candidates = found
                        .iter()
                        .map(|&(candidate, _)| {
                            let ns = catalog.class_namespace(candidate).unwrap_or_default();
                            let n = catalog.class_name(candidate).unwrap_or_default();
                            label(&ns, &n)
                        })
                        .collect();
                    return Err(ResolveError::ClassAmbiguous {
                        namespace: namespace.to_string(),
                        name: name.to_string(),
                        candidates,
                    });
                }
            }
        }
        let Some((klass, image)) = found.into_iter().next() else {
            return Err(ResolveError::ClassNotFound {
                namespace: namespace.to_string(),
                name: name.to_string(),
                candidates: 0,
            });
        };
        self.structural_hits.fetch_add(1, Ordering::Relaxed);
        Ok(ClassResolution {
            klass,
            image: Some(image),
            source: ClassSource::Structural,
        })
    }

    pub fn resolve_method(
        &self,
        catalog: &dyn Catalog,
        klass: usize,
        class_label: &str,
        name: &str,
        params: &[TypeSpec],
        returns: &TypeSpec,
    ) -> Result<MethodResolution, ResolveError> {
        let methods = catalog.class_methods(klass).map_err(|err| catalog_error(
            err,
            class_label,
            name,
        ))?;
        let mut named_present = false;
        let mut exact: Vec<usize> = Vec::new();
        let mut exact_names: Vec<String> = Vec::new();
        let mut structural: Vec<usize> = Vec::new();
        let mut structural_names: Vec<String> = Vec::new();
        for method in &methods {
            let Some(method_name) = method.name.as_deref() else {
                continue;
            };
            let name_matches = method_name == name;
            if name_matches {
                named_present = true;
            }
            if method.params.len() != params.len() {
                continue;
            }
            if !method
                .params
                .iter()
                .zip(params)
                .all(|(actual, expected)| type_matches(actual, expected, catalog))
            {
                continue;
            }
            if !type_matches(&method.returns, returns, catalog) {
                continue;
            }
            if name_matches {
                exact.push(method.info);
                exact_names.push(method_name.to_string());
            } else {
                structural.push(method.info);
                structural_names.push(method_name.to_string());
            }
        }
        if !exact.is_empty() {
            if exact.len() == 1 {
                return Ok(MethodResolution {
                    info: exact[0],
                    param_count: params.len(),
                });
            }
            return Err(ResolveError::MethodAmbiguous {
                class: class_label.to_string(),
                name: name.to_string(),
                matches: exact.len(),
                candidates: exact_names,
            });
        }
        if named_present {
            // The canonical method name exists on the class but not with this
            // signature: report a signature mismatch, never bind a renamed
            // sibling that happens to share the signature.
            return Err(ResolveError::MethodNotFound {
                class: class_label.to_string(),
                name: name.to_string(),
                params: params.len(),
            });
        }
        match structural.len() {
            0 => Err(ResolveError::MethodNotFound {
                class: class_label.to_string(),
                name: name.to_string(),
                params: params.len(),
            }),
            1 => {
                self.structural_hits.fetch_add(1, Ordering::Relaxed);
                Ok(MethodResolution {
                    info: structural[0],
                    param_count: params.len(),
                })
            }
            count => Err(ResolveError::MethodAmbiguous {
                class: class_label.to_string(),
                name: name.to_string(),
                matches: count,
                candidates: structural_names,
            }),
        }
    }

    /// Resolve a method by exact name and physical parameter count (the
    /// receiver of an instance method is not counted), optionally checking
    /// the return type. No structural fallback: callers use this when the
    /// parameter types are not individually enumerated.
    pub fn resolve_method_by_arity(
        &self,
        catalog: &dyn Catalog,
        klass: usize,
        class_label: &str,
        name: &str,
        arguments: usize,
        returns: Option<&TypeSpec>,
    ) -> Result<MethodResolution, ResolveError> {
        let methods = catalog
            .class_methods(klass)
            .map_err(|err| catalog_error(err, class_label, name))?;
        let mut matches: Vec<usize> = Vec::new();
        let mut candidates: Vec<String> = Vec::new();
        for method in &methods {
            let Some(method_name) = method.name.as_deref() else {
                continue;
            };
            if method_name != name || method.params.len() != arguments {
                continue;
            }
            if let Some(expected) = returns {
                if !type_matches(&method.returns, expected, catalog) {
                    continue;
                }
            }
            matches.push(method.info);
            candidates.push(format!("{method_name}/{arguments}"));
        }
        match matches.len() {
            0 => Err(ResolveError::MethodNotFound {
                class: class_label.to_string(),
                name: name.to_string(),
                params: arguments,
            }),
            1 => Ok(MethodResolution {
                info: matches[0],
                param_count: arguments,
            }),
            count => Err(ResolveError::MethodAmbiguous {
                class: class_label.to_string(),
                name: name.to_string(),
                matches: count,
                candidates,
            }),
        }
    }

    pub fn resolve_field(
        &self,
        catalog: &dyn Catalog,
        klass: usize,
        class_label: &str,
        name: &str,
    ) -> Result<usize, ResolveError> {
        match catalog.field_from_name(klass, name) {
            Ok(Some(info)) if info != 0 => Ok(info),
            Ok(_) => Err(ResolveError::FieldNotFound {
                class: class_label.to_string(),
                name: name.to_string(),
            }),
            Err(err) => Err(catalog_error(err, class_label, name)),
        }
    }
}

fn label(namespace: &str, name: &str) -> String {
    if namespace.is_empty() {
        name.to_string()
    } else if name.is_empty() {
        namespace.to_string()
    } else {
        format!("{namespace}.{name}")
    }
}

fn catalog_error(err: CatalogError, class: &str, name: &str) -> ResolveError {
    match err {
        CatalogError::Unavailable(reason) => ResolveError::StructuralUnavailable {
            namespace: class.to_string(),
            name: name.to_string(),
            reason,
        },
        CatalogError::Limit { limit, actual } => ResolveError::StructuralLimit {
            namespace: class.to_string(),
            name: name.to_string(),
            limit,
            actual,
        },
    }
}

fn class_name_matches(hint: &ClassHint, candidate: &str) -> bool {
    match hint.candidate_name_pattern.as_str() {
        OBFUSCATED_11 => {
            candidate.len() == 11 && candidate.bytes().all(|b| (b'A'..=b'P').contains(&b))
        }
        ANY_NAME_PATTERN => !candidate.is_empty(),
        _ => false,
    }
}

fn class_matches_hint(
    catalog: &dyn Catalog,
    klass: usize,
    hint: &ClassHint,
) -> Result<bool, CatalogError> {
    let fields = catalog.class_fields(klass)?;
    for anchor in &hint.required_fields {
        let expected = anchor.kind.map(AnchorKind::type_kind);
        let matched = fields.iter().any(|field| {
            field.name.as_deref() == Some(anchor.name.as_str())
                && expected.is_none_or(|kind| field.kind == kind)
        });
        if !matched {
            return Ok(false);
        }
    }
    if !hint.constructor.is_empty() {
        let methods = catalog.class_methods(klass)?;
        let ctor_matched = methods.iter().any(|method| {
            method.name.as_deref() == Some(".ctor")
                && method.params.len() == hint.constructor.len()
                && method
                    .params
                    .iter()
                    .zip(&hint.constructor)
                    .all(|(actual, expected)| actual.kind == expected.type_kind())
                && method.returns.kind == TypeKind::Void
        });
        if !ctor_matched {
            return Ok(false);
        }
    }
    Ok(true)
}

fn type_matches(actual: &TypeView, expected: &TypeSpec, catalog: &dyn Catalog) -> bool {
    match expected {
        TypeSpec::Void => actual.kind == TypeKind::Void,
        TypeSpec::I8 => matches!(actual.kind, TypeKind::I1 | TypeKind::U1),
        TypeSpec::I16 => matches!(actual.kind, TypeKind::I2 | TypeKind::U2 | TypeKind::Char),
        TypeSpec::I32 => matches!(actual.kind, TypeKind::I4 | TypeKind::U4),
        TypeSpec::I64 => matches!(actual.kind, TypeKind::I8 | TypeKind::U8),
        TypeSpec::F32 => actual.kind == TypeKind::R4,
        TypeSpec::Bool => actual.kind == TypeKind::Boolean,
        TypeSpec::Pointer => actual.kind == TypeKind::Pointer,
        TypeSpec::String => actual.kind == TypeKind::String,
        TypeSpec::Object(expected_class) => {
            matches!(
                actual.kind,
                TypeKind::Class | TypeKind::Object | TypeKind::Array | TypeKind::SzArray
            ) && actual.class.is_some_and(|actual_class| {
                actual_class == *expected_class
                    || catalog.class_is_assignable_from(*expected_class, actual_class)
            })
        }
        TypeSpec::ValueType(expected_class) => {
            actual.kind == TypeKind::ValueType && actual.class == Some(*expected_class)
        }
        TypeSpec::Bytes(size) => {
            actual.kind == TypeKind::ValueType && actual.value_size == Some(*size)
        }
    }
}

/// Maps a runtime [`Type`] to a locator spec. Class handles are resolved by
/// the caller into metadata pointers; `None` means a handle was invalid.
pub fn type_spec(
    ty: &Type,
    class_ptr: impl Fn(&Class) -> Option<usize>,
) -> Option<TypeSpec> {
    Some(match ty {
        Type::Void => TypeSpec::Void,
        Type::I8 => TypeSpec::I8,
        Type::I16 => TypeSpec::I16,
        Type::I32 => TypeSpec::I32,
        Type::I64 => TypeSpec::I64,
        Type::F32 => TypeSpec::F32,
        Type::Bool => TypeSpec::Bool,
        Type::Pointer => TypeSpec::Pointer,
        Type::String => TypeSpec::String,
        Type::Object(class) => TypeSpec::Object(class_ptr(class)?),
        Type::ValueType(class) => TypeSpec::ValueType(class_ptr(class)?),
        Type::Bytes(size) => TypeSpec::Bytes(*size),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    struct FakeCatalog {
        images: Vec<usize>,
        classes: HashMap<usize, FakeClass>,
        image_classes: HashMap<usize, Vec<usize>>,
        unavailable: Option<&'static str>,
        limit_classes: Option<usize>,
        fallback_images: Vec<usize>,
    }

    struct FakeClass {
        namespace: String,
        name: String,
        fields: Vec<FieldView>,
        methods: Vec<MethodView>,
        parent: Option<usize>,
    }

    impl FakeCatalog {
        fn new() -> Self {
            Self {
                images: vec![1],
                classes: HashMap::new(),
                image_classes: HashMap::from([(1, Vec::new())]),
                unavailable: None,
                limit_classes: None,
                fallback_images: Vec::new(),
            }
        }
        fn add_class(
            &mut self,
            id: usize,
            namespace: &str,
            name: &str,
            fields: Vec<(&str, TypeKind)>,
            methods: Vec<(&str, Vec<TypeKind>, TypeKind)>,
        ) {
            self.classes.insert(
                id,
                FakeClass {
                    namespace: namespace.to_string(),
                    name: name.to_string(),
                    fields: fields
                        .into_iter()
                        .map(|(n, kind)| FieldView {
                            info: id * 1000 + n.len(),
                            name: Some(n.to_string()),
                            kind,
                        })
                        .collect(),
                    methods: methods
                        .into_iter()
                        .map(|(n, params, ret)| MethodView {
                            info: id * 1000 + n.len(),
                            name: Some(n.to_string()),
                            params: params
                                .into_iter()
                                .map(|kind| TypeView {
                                    kind,
                                    class: None,
                                    value_size: None,
                                })
                                .collect(),
                            returns: TypeView {
                                kind: ret,
                                class: None,
                                value_size: None,
                            },
                        })
                        .collect(),
                    parent: None,
                },
            );
            self.image_classes.entry(1).or_default().push(id);
        }
    }

    impl Catalog for FakeCatalog {
        fn images(&self) -> Result<Vec<usize>, CatalogError> {
            if let Some(what) = self.unavailable {
                return Err(CatalogError::Unavailable(what));
            }
            Ok(self.images.clone())
        }
        fn fallback_images(&self) -> Result<Vec<usize>, CatalogError> {
            Ok(self.fallback_images.clone())
        }
        fn class_from_name(
            &self,
            image: usize,
            namespace: &str,
            name: &str,
        ) -> Result<Option<usize>, CatalogError> {
            let Some(ids) = self.image_classes.get(&image) else {
                return Ok(None);
            };
            Ok(ids.iter().copied().find(|id| {
                self.classes
                    .get(id)
                    .is_some_and(|c| c.namespace == namespace && c.name == name)
            }))
        }
        fn class_namespace(&self, klass: usize) -> Result<String, CatalogError> {
            Ok(self
                .classes
                .get(&klass)
                .map(|c| c.namespace.clone())
                .unwrap_or_default())
        }
        fn class_name(&self, klass: usize) -> Result<String, CatalogError> {
            Ok(self
                .classes
                .get(&klass)
                .map(|c| c.name.clone())
                .unwrap_or_default())
        }
        fn image_class_count(&self, _image: usize) -> Result<usize, CatalogError> {
            if let Some(what) = self.unavailable {
                return Err(CatalogError::Unavailable(what));
            }
            if let Some(count) = self.limit_classes {
                return Ok(count);
            }
            Ok(self.image_classes.get(&1).map_or(0, Vec::len))
        }
        fn image_class_at(
            &self,
            _image: usize,
            index: usize,
        ) -> Result<Option<usize>, CatalogError> {
            Ok(self
                .image_classes
                .get(&1)
                .and_then(|list| list.get(index).copied()))
        }
        fn class_fields(&self, klass: usize) -> Result<Vec<FieldView>, CatalogError> {
            Ok(self
                .classes
                .get(&klass)
                .map(|c| c.fields.clone())
                .unwrap_or_default())
        }
        fn class_methods(&self, klass: usize) -> Result<Vec<MethodView>, CatalogError> {
            Ok(self
                .classes
                .get(&klass)
                .map(|c| c.methods.clone())
                .unwrap_or_default())
        }
        fn field_from_name(
            &self,
            klass: usize,
            name: &str,
        ) -> Result<Option<usize>, CatalogError> {
            let Some(c) = self.classes.get(&klass) else {
                return Ok(None);
            };
            if let Some(f) = c.fields.iter().find(|f| f.name.as_deref() == Some(name)) {
                return Ok(Some(f.info));
            }
            Ok(c.parent
                .and_then(|p| self.field_from_name(p, name).ok().flatten()))
        }
        fn class_is_assignable_from(&self, base: usize, derived: usize) -> bool {
            let mut cursor = Some(derived);
            while let Some(id) = cursor {
                if id == base {
                    return true;
                }
                cursor = self.classes.get(&id).and_then(|c| c.parent);
            }
            false
        }
    }

    fn structural_hint(
        name: &str,
        required: Vec<(&str, AnchorKind)>,
        constructor: Vec<AnchorKind>,
    ) -> ClassHint {
        ClassHint {
            assembly: TARGET_ASSEMBLY.to_string(),
            namespace: "Server".to_string(),
            name: name.to_string(),
            candidate_namespace: String::new(),
            candidate_name_pattern: OBFUSCATED_11.to_string(),
            required_fields: required
                .into_iter()
                .map(|(n, kind)| FieldAnchor {
                    name: n.to_string(),
                    kind: Some(kind),
                })
                .collect(),
            constructor,
        }
    }

    fn locator(
        ga: &str,
        aliases: Option<AliasTable>,
        hints: Vec<ClassHint>,
    ) -> Locator {
        let structural = Some(StructuralHints {
            schema: STRUCTURAL_SCHEMA,
            description: "test".into(),
            notes: Vec::new(),
            hints,
        });
        Locator::new(ga.to_string(), aliases, structural)
    }

    #[test]
    fn embedded_tables_parse_and_validate() {
        let aliases = embedded_alias_table().unwrap();
        assert_eq!(aliases.entries.len(), 29);
        assert_eq!(aliases.ga_sha256.len(), 64);
        let structural = embedded_structural_hints().unwrap();
        assert_eq!(structural.hints.len(), 24);
        assert!(structural
            .hints
            .iter()
            .any(|h| h.name == "ReqPacket_ExitMirrorDungeonMapNode"));
        assert!(structural.hints.iter().any(|h| h.name == "RpgEgoStockRow"));
        assert!(alias_table_error().is_none());
        assert!(structural_table_error().is_none());
    }

    #[test]
    fn malformed_tables_are_rejected() {
        assert!(AliasTable::parse("not json").is_err());
        assert!(AliasTable::parse(
            r#"{"schema":1,"gaSha256":"zz","entryCount":0,"description":"d","entries":[]}"#
        )
        .is_err());
        let base = r#"{"schema":1,"gaSha256":"b3ceb74b9b349d691272f5b8456aac02eaea2859c9dd50c7720bac4905ea59a1","entryCount":1,"description":"d","entries":[{"assembly":"Assembly-CSharp","namespace":"Server","name":"A","nativeNamespace":"","nativeName":"X"}]}"#;
        assert!(AliasTable::parse(base).is_ok());
        // entryCount mismatch
        assert!(AliasTable::parse(&base.replace("\"entryCount\":1", "\"entryCount\":2")).is_err());
        // duplicate canonical key
        let dup = base.replace(
            "\"nativeName\":\"X\"}]}",
            "\"nativeName\":\"Y\"},{\"assembly\":\"Assembly-CSharp\",\"namespace\":\"Server\",\"name\":\"A\",\"nativeNamespace\":\"\",\"nativeName\":\"Z\"}]}",
        ).replace("\"entryCount\":1", "\"entryCount\":2");
        assert!(AliasTable::parse(&dup).is_err());

        assert!(StructuralHints::parse("{}").is_err());
        let hint = r#"{"schema":1,"description":"d","hints":[{"assembly":"Assembly-CSharp","namespace":"Server","name":"A","candidateNamespace":"","candidateNamePattern":"obfuscated11","requiredFields":[{"name":"f","kind":"I4"}],"constructor":[]}]}"#;
        // only one invariant (single field)
        assert!(StructuralHints::parse(hint).is_err());
        let two = hint.replace(
            "\"requiredFields\":[{\"name\":\"f\",\"kind\":\"I4\"}]",
            "\"requiredFields\":[{\"name\":\"f\",\"kind\":\"I4\"},{\"name\":\"g\",\"kind\":\"Class\"}]",
        );
        assert!(StructuralHints::parse(&two).is_ok());
        let duplicate = two.replace(
            "\"name\":\"g\",\"kind\":\"Class\"",
            "\"name\":\"f\",\"kind\":\"Class\"",
        );
        assert!(StructuralHints::parse(&duplicate).is_err());
        let bad_pattern = two.replace("obfuscated11", "random");
        assert!(StructuralHints::parse(&bad_pattern).is_err());
    }

    #[test]
    fn alias_is_gated_by_ga_digest_and_exact_wins() {
        let ga = "b3ceb74b9b349d691272f5b8456aac02eaea2859c9dd50c7720bac4905ea59a1";
        let table = AliasTable::parse(
            r#"{"schema":1,"gaSha256":"b3ceb74b9b349d691272f5b8456aac02eaea2859c9dd50c7720bac4905ea59a1","entryCount":1,"description":"d","entries":[{"assembly":"Assembly-CSharp","namespace":"Server","name":"ReqPacket_X","nativeNamespace":"","nativeName":"ABCDEFGHIJK"}]}"#,
        )
        .unwrap();
        let mut catalog = FakeCatalog::new();
        catalog.add_class(2, "", "ABCDEFGHIJK", vec![], vec![]);
        let exact = locator(ga, Some(table.clone()), vec![]);
        let resolved = exact.resolve_class(&catalog, "Server", "ReqPacket_X").unwrap();
        assert_eq!(resolved.source, ClassSource::Alias);
        assert_eq!(resolved.klass, 2);
        assert_eq!(exact.alias_hits(), 1);

        // Unknown build digest: alias fast path is disabled.
        let other = locator("0".repeat(64).as_str(), Some(table.clone()), vec![]);
        assert!(!other.alias_enabled());
        assert_eq!(
            other.resolve_class(&catalog, "Server", "ReqPacket_X"),
            Err(ResolveError::ClassNotFound {
                namespace: "Server".into(),
                name: "ReqPacket_X".into(),
                candidates: 0,
            })
        );

        // Exact canonical name wins over an alias pointing elsewhere.
        catalog.add_class(3, "Server", "ReqPacket_X", vec![], vec![]);
        let resolved = exact.resolve_class(&catalog, "Server", "ReqPacket_X").unwrap();
        assert_eq!(resolved.source, ClassSource::Exact);
        assert_eq!(resolved.klass, 3);
    }

    #[test]
    fn structural_locator_unique_ambiguous_unavailable_and_limit() {
        let hint = structural_hint(
            "ReqPacket_X",
            vec![("clearTurn", AnchorKind::I4), ("input", AnchorKind::Class)],
            vec![AnchorKind::U4, AnchorKind::I4],
        );
        let mut catalog = FakeCatalog::new();
        catalog.add_class(
            10,
            "",
            "ABCDEFGHIJK",
            vec![("clearTurn", TypeKind::I4), ("input", TypeKind::Class)],
            vec![(".ctor", vec![TypeKind::U4, TypeKind::I4], TypeKind::Void)],
        );
        catalog.add_class(
            11,
            "",
            "PONMLKJIHGA",
            vec![("clearTurn", TypeKind::I4), ("other", TypeKind::Class)],
            vec![(".ctor", vec![TypeKind::U4, TypeKind::I4], TypeKind::Void)],
        );
        let loc = locator("unknown", None, vec![hint.clone()]);
        let resolved = loc.resolve_class(&catalog, "Server", "ReqPacket_X").unwrap();
        assert_eq!(resolved.source, ClassSource::Structural);
        assert_eq!(resolved.klass, 10);
        assert_eq!(loc.structural_hits(), 1);

        // Second matching class: ambiguous, candidates kept in the error.
        let mut ambiguous = FakeCatalog::new();
        ambiguous.add_class(
            10,
            "",
            "ABCDEFGHIJK",
            vec![("clearTurn", TypeKind::I4), ("input", TypeKind::Class)],
            vec![(".ctor", vec![TypeKind::U4, TypeKind::I4], TypeKind::Void)],
        );
        ambiguous.add_class(
            11,
            "",
            "PONMLKJIHGA",
            vec![("clearTurn", TypeKind::I4), ("input", TypeKind::Class)],
            vec![(".ctor", vec![TypeKind::U4, TypeKind::I4], TypeKind::Void)],
        );
        let err = loc
            .resolve_class(&ambiguous, "Server", "ReqPacket_X")
            .unwrap_err();
        assert_eq!(err.code(), "class_ambiguous");
        let text = err.to_string();
        assert!(text.contains("ABCDEFGHIJK") && text.contains("PONMLKJIHGA"), "{text}");
        assert_eq!(err.runtime_error(), Error::ClassAmbiguous);

        // Missing structural capability surfaces structural_unavailable.
        let mut unavailable = FakeCatalog::new();
        unavailable.unavailable = Some("image_get_class");
        assert_eq!(
            loc.resolve_class(&unavailable, "Server", "ReqPacket_X")
                .unwrap_err()
                .runtime_error(),
            Error::StructuralUnavailable
        );

        // Image class limit surfaces structural_limit.
        let mut limited = FakeCatalog::new();
        limited.limit_classes = Some(MAX_IMAGE_CLASSES + 1);
        let err = loc
            .resolve_class(&limited, "Server", "ReqPacket_X")
            .unwrap_err();
        assert_eq!(err.runtime_error(), Error::StructuralLimit);
        assert_eq!(err.code(), "structural_limit");
    }

    #[test]
    fn method_resolution_exact_overload_mismatch_and_structural() {
        let mut catalog = FakeCatalog::new();
        catalog.add_class(
            20,
            "Server",
            "Thing",
            vec![],
            vec![
                ("Foo", vec![TypeKind::I4], TypeKind::Void),
                ("Foo", vec![TypeKind::I4, TypeKind::I4], TypeKind::Void),
                ("Bar", vec![TypeKind::String], TypeKind::Void),
            ],
        );
        let loc = locator("unknown", None, vec![]);
        // exact unary Foo
        let r = loc
            .resolve_method(
                &catalog,
                20,
                "Server.Thing",
                "Foo",
                &[TypeSpec::I32],
                &TypeSpec::Void,
            )
            .unwrap();
        assert_eq!(r.param_count, 1);
        // Signature mismatch with an existing name must not fall through to
        // structural matching of Bar (different name, same signature).
        let err = loc
            .resolve_method(
                &catalog,
                20,
                "Server.Thing",
                "Foo",
                &[TypeSpec::String],
                &TypeSpec::Void,
            )
            .unwrap_err();
        assert_eq!(err.runtime_error(), Error::MethodNotFound);
        // Unknown name with unique signature resolves structurally.
        let r = loc
            .resolve_method(
                &catalog,
                20,
                "Server.Thing",
                "Renamed",
                &[TypeSpec::String],
                &TypeSpec::Void,
            )
            .unwrap();
        assert_eq!(r.param_count, 1);
        assert_eq!(loc.structural_hits(), 1);
        // Ambiguous renamed signature (two methods with one I4 param? Foo(I4)
        // has name Foo, so request unknown name with two I4 params: Foo(I4,I4)
        // is unique; instead add a second method with same signature).
        catalog.add_class(
            21,
            "Server",
            "Dup",
            vec![],
            vec![
                ("A", vec![TypeKind::I4], TypeKind::Void),
                ("B", vec![TypeKind::I4], TypeKind::Void),
            ],
        );
        let err = loc
            .resolve_method(
                &catalog,
                21,
                "Server.Dup",
                "C",
                &[TypeSpec::I32],
                &TypeSpec::Void,
            )
            .unwrap_err();
        assert_eq!(err.runtime_error(), Error::MethodAmbiguous);
        assert!(err.to_string().contains('A') && err.to_string().contains('B'));
    }

    #[test]
    fn fields_fail_closed_and_missing_class_reports_not_found() {
        let mut catalog = FakeCatalog::new();
        catalog.add_class(30, "Server", "Thing", vec![("x", TypeKind::I4)], vec![]);
        let loc = locator("unknown", None, vec![]);
        assert_eq!(
            loc.resolve_field(&catalog, 30, "Server.Thing", "x").unwrap(),
            30 * 1000 + 1
        );
        assert_eq!(
            loc.resolve_field(&catalog, 30, "Server.Thing", "missing")
                .unwrap_err()
                .runtime_error(),
            Error::FieldNotFound
        );
        assert_eq!(
            loc.resolve_class(&catalog, "Server", "Missing")
                .unwrap_err()
                .runtime_error(),
            Error::ClassNotFound
        );
    }

    #[test]
    fn method_by_arity_unique_ambiguous_and_return_filter() {
        let mut catalog = FakeCatalog::new();
        catalog.add_class(
            40,
            "Server",
            "CtorThing",
            vec![],
            vec![
                (".ctor", vec![], TypeKind::Void),
                (".ctor", vec![TypeKind::I4, TypeKind::String], TypeKind::Void),
                (".ctor", vec![TypeKind::I4, TypeKind::I4], TypeKind::Void),
                ("Get", vec![TypeKind::I4], TypeKind::I4),
                ("Get", vec![TypeKind::I4], TypeKind::String),
            ],
        );
        let loc = locator("unknown", None, vec![]);
        let r = loc
            .resolve_method_by_arity(&catalog, 40, "Server.CtorThing", ".ctor", 2, None)
            .unwrap_err();
        assert_eq!(r.runtime_error(), Error::MethodAmbiguous);
        assert_eq!(r.code(), "method_ambiguous");
        assert!(r.to_string().contains("2 matches"));

        let r = loc
            .resolve_method_by_arity(&catalog, 40, "Server.CtorThing", ".ctor", 0, None)
            .unwrap();
        assert_eq!(r.param_count, 0);

        assert_eq!(
            loc.resolve_method_by_arity(&catalog, 40, "Server.CtorThing", ".ctor", 3, None)
                .unwrap_err()
                .runtime_error(),
            Error::MethodNotFound
        );
        // Return filter disambiguates same-arity overloads.
        let r = loc
            .resolve_method_by_arity(
                &catalog,
                40,
                "Server.CtorThing",
                "Get",
                1,
                Some(&TypeSpec::String),
            )
            .unwrap();
        assert_eq!(r.param_count, 1);
        assert_eq!(
            loc.resolve_method_by_arity(
                &catalog,
                40,
                "Server.CtorThing",
                "Get",
                1,
                Some(&TypeSpec::Bool),
            )
            .unwrap_err()
            .runtime_error(),
            Error::MethodNotFound
        );
        // Same name different arity is not a hidden structural match.
        assert_eq!(
            loc.resolve_method_by_arity(&catalog, 40, "Server.CtorThing", "Get", 2, None)
                .unwrap_err()
                .runtime_error(),
            Error::MethodNotFound
        );
    }

    #[test]
    fn exact_name_in_other_assembly_uses_fallback_images() {
        let mut catalog = FakeCatalog::new();
        // class in fallback image id 2 (not part of images=[1])
        catalog.images = vec![1];
        catalog.fallback_images = vec![2];
        catalog.add_class(50, "UnityEngine", "Application", vec![], vec![]);
        // move the class to another assembly image
        catalog.image_classes.insert(1, Vec::new());
        catalog.image_classes.insert(2, vec![50]);
        let loc = locator("unknown", None, vec![]);
        let resolved = loc
            .resolve_class(&catalog, "UnityEngine", "Application")
            .unwrap();
        assert_eq!(resolved.klass, 50);
        assert_eq!(resolved.image, Some(2));
        assert_eq!(resolved.source, ClassSource::Exact);
    }
}
