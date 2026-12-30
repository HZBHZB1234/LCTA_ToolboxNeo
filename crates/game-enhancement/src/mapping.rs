//! Obfuscation adaptation data: build-bound class aliases (optional fast
//! path) and build-independent structural locator hints (primary fallback).
//!
//! Neither table translates Il2CppInterop placeholder names. An alias maps a
//! canonical `(assembly, namespace, type)` to the audited native type of one
//! specific GameAssembly build (identified by its SHA-256). Structural hints
//! describe invariants (field names/kinds and a constructor signature) that a
//! renamed class must match uniquely; they are not tied to a build.
//!
//! Both tables are embedded into the runtime and validated on load. Unknown
//! builds never get aliases; an invalid or ambiguous structural match fails
//! closed instead of guessing.
use serde::{Deserialize, Serialize};
use std::fmt;
use std::sync::OnceLock;

pub const ALIAS_SCHEMA: u32 = 1;
pub const STRUCTURAL_SCHEMA: u32 = 1;
pub const OBFUSCATED_11: &str = "obfuscated11";
pub const ANY_NAME_PATTERN: &str = "any";

const ALIAS_JSON: &str = include_str!("../data/aliases.json");
const STRUCTURAL_JSON: &str = include_str!("../data/structural.json");

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MappingError(pub String);

impl fmt::Display for MappingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for MappingError {}

fn normalized_assembly(name: &str) -> String {
    let lower = name.trim().to_ascii_lowercase();
    lower.strip_suffix(".dll").unwrap_or(&lower).to_string()
}

fn valid_hex_sha(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Names must be non-empty, short, printable and free of NUL/whitespace so
/// they can be passed to the C API as C strings without surprises.
fn valid_type_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 512
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'`' | b'<' | b'>' | b'[' | b']' | b',' | b'+'))
}

fn valid_namespace(value: &str) -> bool {
    value.is_empty()
        || (value.len() <= 512
            && value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.'))
}

fn valid_identifier(value: &str) -> bool {
    !value.is_empty() && value.len() <= 128 && value.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn valid_assembly(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ClassAlias {
    pub assembly: String,
    pub namespace: String,
    pub name: String,
    pub native_namespace: String,
    pub native_name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AliasTable {
    pub schema: u32,
    pub ga_sha256: String,
    pub entry_count: usize,
    pub description: String,
    #[serde(default)]
    pub notes: Vec<String>,
    pub entries: Vec<ClassAlias>,
}

/// Sanitized alias-table state for snapshots/logs: counts, a short build
/// prefix and whether the current build matched. Never includes full hashes
/// or alias contents.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AliasStatus {
    pub schema: u32,
    pub entries: usize,
    pub build_prefix: String,
    pub build_matches: bool,
    pub enabled: bool,
    pub used: usize,
}

impl AliasStatus {
    pub fn disabled() -> Self {
        Self {
            schema: 0,
            entries: 0,
            build_prefix: String::new(),
            build_matches: false,
            enabled: false,
            used: 0,
        }
    }
}

impl AliasTable {
    pub fn parse(text: &str) -> Result<Self, MappingError> {
        let table: Self = serde_json::from_str(text)
            .map_err(|error| MappingError(format!("alias table json: {error}")))?;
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
        let mut seen = std::collections::HashSet::new();
        for entry in &self.entries {
            if !valid_assembly(&entry.assembly) || entry.namespace.len() > 512 || !valid_type_name(&entry.name) {
                return Err(MappingError(format!(
                    "alias table has invalid canonical key: {}!{}.{}",
                    entry.assembly, entry.namespace, entry.name
                )));
            }
            if !valid_namespace(&entry.namespace) {
                return Err(MappingError(format!(
                    "alias table has invalid canonical namespace: {}",
                    entry.namespace
                )));
            }
            if !valid_namespace(&entry.native_namespace) || !valid_type_name(&entry.native_name) {
                return Err(MappingError(format!(
                    "alias table has invalid native target for {}!{}.{}",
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

    /// Aliases are only usable on the audited build they were derived from.
    pub fn matches_build(&self, ga_sha256: Option<&str>) -> bool {
        ga_sha256.is_some_and(|value| value.eq_ignore_ascii_case(&self.ga_sha256))
    }

    pub fn status(&self, ga_sha256: Option<&str>) -> AliasStatus {
        AliasStatus {
            schema: self.schema,
            entries: self.entries.len(),
            build_prefix: self.ga_sha256.chars().take(8).collect(),
            build_matches: self.matches_build(ga_sha256),
            enabled: true,
            used: 0,
        }
    }

    pub fn diagnostic(&self, ga_sha256: Option<&str>) -> String {
        let status = self.status(ga_sha256);
        format!(
            "aliases schema={} entries={} build={} build_matches={} enabled={} used={}",
            status.schema,
            status.entries,
            if status.build_prefix.is_empty() { "-" } else { &status.build_prefix },
            status.build_matches,
            status.enabled,
            status.used
        )
    }
}

fn embedded_alias() -> &'static Result<AliasTable, MappingError> {
    static TABLE: OnceLock<Result<AliasTable, MappingError>> = OnceLock::new();
    TABLE.get_or_init(|| AliasTable::parse(ALIAS_JSON))
}

/// The compiled-in optional fast-path alias table, if it validated.
pub fn embedded_alias_table() -> Option<&'static AliasTable> {
    embedded_alias().as_ref().ok()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FieldAnchor {
    pub name: String,
    #[serde(default)]
    pub kind: Option<AnchorKind>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ClassHint {
    pub assembly: String,
    pub namespace: String,
    pub name: String,
    /// The renamed class lives in this namespace (renamed types have an empty
    /// namespace in the current metadata).
    #[serde(default)]
    pub candidate_namespace: String,
    /// Optional prefilter for the native class name: `obfuscated11` accepts
    /// exactly 11 `[A-P]` letters, `any` disables the filter.
    #[serde(default = "default_name_pattern")]
    pub candidate_name_pattern: String,
    pub required_fields: Vec<FieldAnchor>,
    /// Expected `.ctor` parameter kinds, in declaration order. Empty means the
    /// constructor is not part of the invariant set.
    #[serde(default)]
    pub constructor: Vec<AnchorKind>,
}

fn default_name_pattern() -> String {
    ANY_NAME_PATTERN.to_string()
}

impl ClassHint {
    /// Number of independent invariants; a hint must not rest on a single
    /// weak signal.
    pub fn invariant_count(&self) -> usize {
        self.required_fields.len() + usize::from(!self.constructor.is_empty())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StructuralHints {
    pub schema: u32,
    pub description: String,
    pub hints: Vec<ClassHint>,
}

impl Default for StructuralHints {
    fn default() -> Self {
        Self {
            schema: STRUCTURAL_SCHEMA,
            description: String::new(),
            hints: Vec::new(),
        }
    }
}

impl StructuralHints {
    pub fn parse(text: &str) -> Result<Self, MappingError> {
        let hints: Self = serde_json::from_str(text)
            .map_err(|error| MappingError(format!("structural hints json: {error}")))?;
        hints.validate()?;
        Ok(hints)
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
        let mut seen = std::collections::HashSet::new();
        for hint in &self.hints {
            if !valid_assembly(&hint.assembly)
                || !valid_namespace(&hint.namespace)
                || !valid_type_name(&hint.name)
            {
                return Err(MappingError(format!(
                    "structural hint has invalid canonical key: {}!{}.{}",
                    hint.assembly, hint.namespace, hint.name
                )));
            }
            if !valid_namespace(&hint.candidate_namespace) {
                return Err(MappingError(format!(
                    "structural hint has invalid candidate namespace: {}",
                    hint.candidate_namespace
                )));
            }
            if hint.candidate_name_pattern != OBFUSCATED_11
                && hint.candidate_name_pattern != ANY_NAME_PATTERN
            {
                return Err(MappingError(format!(
                    "structural hint has unknown name pattern: {}",
                    hint.candidate_name_pattern
                )));
            }
            if hint.invariant_count() < 2 {
                return Err(MappingError(format!(
                    "structural hint for {}!{}.{} needs at least two invariants",
                    hint.assembly, hint.namespace, hint.name
                )));
            }
            let mut field_names = std::collections::HashSet::new();
            for field in &hint.required_fields {
                if !valid_identifier(&field.name) {
                    return Err(MappingError(format!(
                        "structural hint has invalid field anchor: {}",
                        field.name
                    )));
                }
                if !field_names.insert(field.name.as_str()) {
                    return Err(MappingError(format!(
                        "structural hint duplicates field anchor: {}",
                        field.name
                    )));
                }
            }
            if hint.constructor.iter().any(|kind| *kind == AnchorKind::Void) {
                return Err(MappingError(format!(
                    "structural constructor of {}!{}.{} cannot contain void",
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

fn embedded_structural() -> &'static Result<StructuralHints, MappingError> {
    static HINTS: OnceLock<Result<StructuralHints, MappingError>> = OnceLock::new();
    HINTS.get_or_init(|| StructuralHints::parse(STRUCTURAL_JSON))
}

/// The compiled-in build-independent structural locator hints, if valid.
pub fn embedded_structural_hints() -> Option<&'static StructuralHints> {
    embedded_structural().as_ref().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const GA: &str = "b3ceb74b9b349d691272f5b8456aac02eaea2859c9dd50c7720bac4905ea59a1";

    #[test]
    fn embedded_tables_validate_and_carry_the_expected_entries() {
        let aliases = embedded_alias_table().expect("embedded aliases must validate");
        assert_eq!(aliases.schema, ALIAS_SCHEMA);
        assert_eq!(aliases.entries.len(), 29);
        assert_eq!(aliases.entry_count, 29);
        assert!(aliases.matches_build(Some(GA)));
        assert!(!aliases.matches_build(Some(&"0".repeat(64))));
        assert!(!aliases.matches_build(None));
        let alias = aliases
            .lookup(
                "Assembly-CSharp.dll",
                "Server",
                "ReqPacket_ExitMirrorDungeonMapNode",
            )
            .unwrap();
        assert_eq!(alias.native_namespace, "");
        assert_eq!(alias.native_name, "NBDFGIDHPEN");
        // The additional settlement/log/RPG classes are renamed in the current
        // metadata and must all be covered by the audited table.
        for (name, native) in [
            ("ReqPacket_SubAccountLog", "GDKGIIBIBOC"),
            ("ReqPacket_ExitStageBattle", "NLEJCGNOPGB"),
            ("ReqPacket_ExitStoryDungeonMapNode", "KHBCCHHNNMF"),
            ("ReqPacket_ExitRailwayDungeonNode", "JIFOEHHOLOJ"),
            ("ReqPacket_UpdateMirrorDungeonMapNode", "LGDDIPMCGEG"),
            ("ReqPacket_UpdateMirrorDungeonUnits", "AHIJKDHLAGN"),
            ("ReqPacket_Chapter10RPGUpdateSaveData", "NBDCLIMLCGN"),
            ("BattlePassParameterFormat", "LHEFMPLKDEE"),
            ("RpgItemRow", "NEIFOELBJLE"),
        ] {
            let alias = aliases
                .lookup("Assembly-CSharp", "Server", name)
                .unwrap_or_else(|| panic!("alias {name} missing"));
            assert_eq!(alias.native_name, native, "{name}");
            assert_eq!(alias.native_namespace, "");
        }
        assert!(aliases
            .lookup("Assembly-CSharp", "Server", "Missing")
            .is_none());

        let hints = embedded_structural_hints().expect("embedded hints must validate");
        let hint = hints
            .lookup(
                "Assembly-CSharp",
                "Server",
                "ReqPacket_ExitMirrorDungeonMapNode",
            )
            .unwrap();
        assert_eq!(hint.candidate_namespace, "");
        assert_eq!(hint.candidate_name_pattern, OBFUSCATED_11);
        let names: Vec<&str> = hint.required_fields.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(
            names,
            vec!["clearTurn", "usedDanteAbilityCount", "inputAnalytics"]
        );
        assert_eq!(
            hint.required_fields[2].kind,
            Some(AnchorKind::Class)
        );
        assert_eq!(hint.required_fields[0].kind, Some(AnchorKind::I4));
        assert_eq!(hint.constructor.len(), 17);
        assert_eq!(hint.constructor[0], AnchorKind::U4);
        assert_eq!(hint.constructor[8], AnchorKind::Boolean);
        assert!(hint.invariant_count() >= 2);
        // Every hooked packet class has a structural fallback hint.
        for name in [
            "ReqPacket_SubAccountLog",
            "ReqPacket_ExitStageBattle",
            "ReqPacket_ExitStoryDungeonMapNode",
            "ReqPacket_ExitRailwayDungeonNode",
            "ReqPacket_UpdateMirrorDungeonMapNode",
            "ReqPacket_UpdateMirrorDungeonUnits",
            "ReqPacket_Chapter10RPGUpdateSaveData",
        ] {
            let hint = hints
                .lookup("Assembly-CSharp", "Server", name)
                .unwrap_or_else(|| panic!("hint {name} missing"));
            assert_eq!(hint.candidate_name_pattern, OBFUSCATED_11);
            assert!(hint.invariant_count() >= 2, "{name}");
        }
    }

    #[test]
    fn alias_status_is_sanitized() {
        let aliases = embedded_alias_table().unwrap();
        let status = aliases.status(Some(GA));
        assert_eq!(status.entries, 29);
        assert_eq!(status.build_prefix, "b3ceb74b");
        assert!(status.build_matches && status.enabled && status.used == 0);
        let text = format!("{:?}", aliases.diagnostic(Some(GA)));
        assert!(!text.contains(GA));
        assert!(!text.contains("NBDFGIDHPEN"));
        let disabled = AliasStatus::disabled();
        assert!(!disabled.enabled && !disabled.build_matches && disabled.entries == 0);
    }

    #[test]
    fn alias_parser_rejects_bad_tables() {
        let good = r#"{
            "schema": 1,
            "gaSha256": "b3ceb74b9b349d691272f5b8456aac02eaea2859c9dd50c7720bac4905ea59a1",
            "entryCount": 1,
            "description": "synthetic",
            "entries": [{
                "assembly": "Assembly-CSharp",
                "namespace": "Server",
                "name": "ReqPacket_ExitMirrorDungeonMapNode",
                "nativeNamespace": "",
                "nativeName": "NBDFGIDHPEN"
            }]
        }"#;
        let table = AliasTable::parse(good).unwrap();
        assert_eq!(table.lookup("assembly-csharp", "Server", "ReqPacket_ExitMirrorDungeonMapNode").unwrap().native_name, "NBDFGIDHPEN");

        let mut row: serde_json::Value = serde_json::from_str(good).unwrap();
        row["schema"] = serde_json::json!(2);
        assert!(AliasTable::parse(&row.to_string()).is_err());

        let mut row: serde_json::Value = serde_json::from_str(good).unwrap();
        row["gaSha256"] = serde_json::json!("not-hex");
        assert!(AliasTable::parse(&row.to_string()).is_err());

        let mut row: serde_json::Value = serde_json::from_str(good).unwrap();
        row["entryCount"] = serde_json::json!(2);
        assert!(AliasTable::parse(&row.to_string()).is_err());

        let mut row: serde_json::Value = serde_json::from_str(good).unwrap();
        let first = row["entries"][0].clone();
        row["entries"].as_array_mut().unwrap().push(first);
        row["entryCount"] = serde_json::json!(2);
        assert!(AliasTable::parse(&row.to_string()).is_err());

        let mut row: serde_json::Value = serde_json::from_str(good).unwrap();
        row["entries"][0]["nativeName"] = serde_json::json!("a b");
        assert!(AliasTable::parse(&row.to_string()).is_err());

        let mut row: serde_json::Value = serde_json::from_str(good).unwrap();
        row["unexpected"] = serde_json::json!(true);
        assert!(AliasTable::parse(&row.to_string()).is_err());

        let mut row: serde_json::Value = serde_json::from_str(good).unwrap();
        row["entries"][0]["name"] = serde_json::json!("");
        assert!(AliasTable::parse(&row.to_string()).is_err());
    }

    #[test]
    fn structural_parser_rejects_weak_or_duplicate_hints() {
        let good = r#"{
            "schema": 1,
            "description": "synthetic",
            "hints": [{
                "assembly": "Assembly-CSharp",
                "namespace": "Server",
                "name": "ReqPacket_ExitMirrorDungeonMapNode",
                "candidateNamespace": "",
                "candidateNamePattern": "obfuscated11",
                "requiredFields": [
                    {"name": "clearTurn", "kind": "I4"},
                    {"name": "usedDanteAbilityCount", "kind": "I4"}
                ],
                "constructor": ["U4", "Class", "Boolean"]
            }]
        }"#;
        let hints = StructuralHints::parse(good).unwrap();
        assert_eq!(hints.hints.len(), 1);
        assert_eq!(hints.lookup("Assembly-CSharp", "Server", "ReqPacket_ExitMirrorDungeonMapNode").unwrap().constructor.len(), 3);

        let mut row: serde_json::Value = serde_json::from_str(good).unwrap();
        row["schema"] = serde_json::json!(9);
        assert!(StructuralHints::parse(&row.to_string()).is_err());

        // One field anchor and no constructor is a single weak invariant.
        let mut row: serde_json::Value = serde_json::from_str(good).unwrap();
        row["hints"][0]["requiredFields"] = serde_json::json!([{"name": "clearTurn"}]);
        row["hints"][0]["constructor"] = serde_json::json!([]);
        assert!(StructuralHints::parse(&row.to_string()).is_err());

        let mut row: serde_json::Value = serde_json::from_str(good).unwrap();
        row["hints"][0]["requiredFields"][1]["name"] = serde_json::json!("clearTurn");
        assert!(StructuralHints::parse(&row.to_string()).is_err());

        let mut row: serde_json::Value = serde_json::from_str(good).unwrap();
        row["hints"][0]["candidateNamePattern"] = serde_json::json!("anything");
        assert!(StructuralHints::parse(&row.to_string()).is_err());

        let mut row: serde_json::Value = serde_json::from_str(good).unwrap();
        row["hints"][0]["requiredFields"][0]["kind"] = serde_json::json!("I4x");
        assert!(StructuralHints::parse(&row.to_string()).is_err());

        let mut row: serde_json::Value = serde_json::from_str(good).unwrap();
        let first = row["hints"][0].clone();
        row["hints"].as_array_mut().unwrap().push(first);
        assert!(StructuralHints::parse(&row.to_string()).is_err());
    }
}
