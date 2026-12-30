//! `il2cpp_*` C API export-name resolution for the obfuscated build.
//!
//! The canonical baseline is the ordered list of standard names. On the
//! current build every name is renamed in GameAssembly and UnityPlayer keeps
//! an ordered sequence of RIP-relative `lea` references to those export name
//! strings. Pairing is only accepted when both file hashes, the canonical
//! baseline digest, the structural counts and the complete ordered pairing
//! digest match an audited build record. Anything else is rejected: no
//! unverified export is ever handed to the caller.
use super::pe::PeImage;
use super::sha256;
use iced_x86::{Decoder, DecoderOptions, Mnemonic, OpKind, Register};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;

pub const PARSER_VERSION: u32 = 1;
pub const GAME_ASSEMBLY: &str = "GameAssembly.dll";
pub const UNITY_PLAYER: &str = "UnityPlayer.dll";
pub const MAX_FILE_BYTES: usize = 512 * 1024 * 1024;
pub const CANONICAL_BASELINE: &str =
    include_str!("../../../../crates/game-enhancement/data/il2cpp-api-names.txt");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Strategy {
    /// Every canonical name is directly exported by GameAssembly.
    Standard,
    /// Renamed exports recovered from the ordered LEA table in UnityPlayer.
    OrderedLea,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuditedBuild {
    pub ga_sha256: &'static str,
    pub up_sha256: &'static str,
    pub canonical_sha256: &'static str,
    pub parser_version: u32,
    pub strategy: Strategy,
    pub pairing_digest: &'static str,
    pub export_count: u32,
    pub unique_rva_count: u32,
    pub string_count: u32,
    pub unique_string_count: u32,
    pub reference_count: u32,
    pub unique_reference_count: u32,
}

/// The audited builds known to this repository. The 2026-12-24 image is the
/// only build recorded; unknown hashes fail closed as `BuildUnknown`.
pub fn audited_builds() -> &'static [AuditedBuild] {
    &[AuditedBuild {
        ga_sha256: "b3ceb74b9b349d691272f5b8456aac02eaea2859c9dd50c7720bac4905ea59a1",
        up_sha256: "ea4e1333e9e6bcdad9f3f1d0d1ef23ab23f395daaedde17b0f9b9442f4616080",
        canonical_sha256: "12cda5aa53e00eef162e24ff9fb78f472cf16c1a29b0015d4e7ee027ed17d8c5",
        parser_version: PARSER_VERSION,
        strategy: Strategy::OrderedLea,
        pairing_digest: "dced45fba7f3c175435e99cc1e921cb780567a41a18679d9ea58bac1a8f32801",
        export_count: 251,
        unique_rva_count: 224,
        string_count: 234,
        unique_string_count: 234,
        reference_count: 234,
        unique_reference_count: 234,
    }]
}

/// Parses the embedded canonical baseline. Empty and comment lines are
/// ignored; every other line must be a valid `il2cpp_*` identifier.
pub fn parse_canonical(text: &str) -> Result<Vec<String>, ResolveError> {
    let mut names = Vec::new();
    let mut seen = HashSet::new();
    for (index, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if !line.starts_with("il2cpp_")
            || line.len() > 256
            || !line.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        {
            return Err(ResolveError::InvalidCanonical(format!(
                "line {}: invalid name",
                index + 1
            )));
        }
        if !seen.insert(line.to_owned()) {
            return Err(ResolveError::InvalidCanonical(format!(
                "line {}: duplicate {line}",
                index + 1
            )));
        }
        names.push(line.to_owned());
    }
    if names.is_empty() {
        return Err(ResolveError::InvalidCanonical("empty baseline".into()));
    }
    Ok(names)
}

pub fn canonical_names() -> Result<Vec<String>, ResolveError> {
    parse_canonical(CANONICAL_BASELINE)
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    sha256::hex_digest(bytes)
}

pub fn canonical_digest(canonical: &[String]) -> String {
    sha256_hex(canonical.join("\n").as_bytes())
}

/// Digest of the full ordered pairing `canonical[i] -> actual[i]`.
pub fn pairing_digest(canonical: &[String], ordered: &[String]) -> String {
    let mut h = sha256::Sha256::new();
    for (canonical, actual) in canonical.iter().zip(ordered.iter()) {
        h.update(canonical.as_bytes());
        h.update(b"=");
        h.update(actual.as_bytes());
        h.update(b"\n");
    }
    sha256::hex(&h.finish())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResolveError {
    Io(String),
    LimitExceeded(String),
    InvalidCanonical(String),
    InvalidImage(String),
    NoExports,
    ForwardedCanonical(String),
    MixedStandard { direct: u32, total: u32 },
    DuplicateReference { name: String },
    MissingReference { references: u32, expected: u32 },
    MultipleCandidates { references: u32, expected: u32 },
    ReferenceOutOfBounds { references: u32, expected: u32 },
    UnknownReference { name: String },
    BuildUnknown,
    ExportCountMismatch { expected: u32, actual: u32 },
    UniqueRvaMismatch { expected: u32, actual: u32 },
    StringCountMismatch { expected: u32, actual: u32 },
    UniqueStringCountMismatch { expected: u32, actual: u32 },
    ReferenceCountMismatch { expected: u32, actual: u32 },
    UniqueReferenceCountMismatch { expected: u32, actual: u32 },
    PairingDigestMismatch { expected: String, actual: String },
}

impl ResolveError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Io(_) => "io",
            Self::LimitExceeded(_) => "limit_exceeded",
            Self::InvalidCanonical(_) => "canonical_invalid",
            Self::InvalidImage(_) => "image",
            Self::NoExports => "no_exports",
            Self::ForwardedCanonical(_) => "forwarded_canonical",
            Self::MixedStandard { .. } => "mixed_standard",
            Self::DuplicateReference { .. } => "duplicate_reference",
            Self::MissingReference { .. } => "missing_reference",
            Self::MultipleCandidates { .. } => "multiple_candidates",
            Self::ReferenceOutOfBounds { .. } => "reference_out_of_bounds",
            Self::UnknownReference { .. } => "unknown_reference",
            Self::BuildUnknown => "build_unknown",
            Self::ExportCountMismatch { .. } => "export_count_mismatch",
            Self::UniqueRvaMismatch { .. } => "unique_rva_mismatch",
            Self::StringCountMismatch { .. } => "string_count_mismatch",
            Self::UniqueStringCountMismatch { .. } => "unique_string_count_mismatch",
            Self::ReferenceCountMismatch { .. } => "reference_count_mismatch",
            Self::UniqueReferenceCountMismatch { .. } => "unique_reference_count_mismatch",
            Self::PairingDigestMismatch { .. } => "pairing_digest_mismatch",
        }
    }
}

impl fmt::Display for ResolveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "cannot read game image: {e}"),
            Self::LimitExceeded(w) => write!(f, "game image exceeds size limit: {w}"),
            Self::InvalidCanonical(e) => write!(f, "invalid canonical baseline: {e}"),
            Self::InvalidImage(e) => write!(f, "invalid PE image: {e}"),
            Self::NoExports => write!(f, "GameAssembly has no named exports"),
            Self::ForwardedCanonical(n) => write!(f, "canonical export is forwarded: {n}"),
            Self::MixedStandard { direct, total } => {
                write!(f, "mixed standard table: {direct}/{total} direct names")
            }
            Self::DuplicateReference { name } => write!(f, "duplicate LEA reference name: {name}"),
            Self::MissingReference {
                references,
                expected,
            } => write!(f, "LEA reference count {references}/{expected}"),
            Self::MultipleCandidates {
                references,
                expected,
            } => write!(
                f,
                "multiple candidate LEA sequences: {references} references for {expected} names"
            ),
            Self::ReferenceOutOfBounds {
                references,
                expected,
            } => write!(f, "LEA reference out of bounds: {references}>{expected}"),
            Self::UnknownReference { name } => write!(f, "LEA reference is not an export: {name}"),
            Self::BuildUnknown => write!(f, "unknown (unaudited) game build"),
            Self::ExportCountMismatch { expected, actual } => {
                write!(f, "named export count {actual}, expected {expected}")
            }
            Self::UniqueRvaMismatch { expected, actual } => {
                write!(f, "unique export RVA count {actual}, expected {expected}")
            }
            Self::StringCountMismatch { expected, actual } => {
                write!(f, "UnityPlayer export-name string count {actual}, expected {expected}")
            }
            Self::UniqueStringCountMismatch { expected, actual } => {
                write!(
                    f,
                    "UnityPlayer unique export-name string count {actual}, expected {expected}"
                )
            }
            Self::ReferenceCountMismatch { expected, actual } => {
                write!(f, "ordered LEA reference count {actual}, expected {expected}")
            }
            Self::UniqueReferenceCountMismatch { expected, actual } => {
                write!(f, "unique LEA reference count {actual}, expected {expected}")
            }
            Self::PairingDigestMismatch { expected, actual } => {
                write!(f, "ordered pairing digest mismatch: expected {expected}, actual {actual}")
            }
        }
    }
}
impl std::error::Error for ResolveError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedFunction {
    pub actual: String,
    pub rva: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuildIdentity {
    pub ga_sha256: String,
    pub up_sha256: String,
    pub canonical_sha256: String,
    pub canonical_count: u32,
    pub strategy: Strategy,
    pub export_count: u32,
    pub unique_rva_count: u32,
    pub string_count: u32,
    pub unique_string_count: u32,
    pub reference_count: u32,
    pub unique_reference_count: u32,
    pub pairing_digest: String,
}

#[derive(Clone, Debug)]
pub struct ResolvedExports {
    pub identity: BuildIdentity,
    /// Canonical `il2cpp_*` name -> actual GameAssembly export name + RVA.
    pub mapping: BTreeMap<String, ResolvedFunction>,
}

struct ScanResult {
    ordered: Vec<String>,
    string_count: u32,
    unique_string_count: u32,
    unique_count: usize,
    duplicate: Option<String>,
}

fn is_ident_start(b: u8) -> bool {
    b == b'_' || b.is_ascii_alphabetic()
}
fn is_ident_continue(b: u8) -> bool {
    b == b'_' || b.is_ascii_alphanumeric()
}

/// Locate export-name strings in UnityPlayer, then collect ordered
/// RIP-relative `lea` references from executable sections in code order.
fn scan_ordered_lea(ga: &PeImage<'_>, up: &PeImage<'_>) -> ScanResult {
    let names: HashMap<&[u8], &str> = ga
        .exports
        .iter()
        .filter(|e| e.forwarder.is_none())
        .map(|e| (e.name.as_bytes(), e.name.as_str()))
        .collect();
    let data = up.data();
    let mut strings: HashMap<u32, &str> = HashMap::new();
    let mut i = 0usize;
    while i < data.len() {
        if (i == 0 || data[i - 1] == 0) && is_ident_start(data[i]) {
            let mut j = i + 1;
            while j < data.len() && is_ident_continue(data[j]) {
                j += 1;
            }
            if j < data.len() && data[j] == 0 {
                if let Some(name) = names.get(&data[i..j]) {
                    if let Some(rva) = up.offset_to_rva(i) {
                        strings.entry(rva).or_insert(*name);
                    }
                }
                i = j + 1;
                continue;
            }
        }
        i += 1;
    }
    let unique_string_count = {
        let set: HashSet<&str> = strings.values().copied().collect();
        set.len() as u32
    };
    let mut sections: Vec<_> = up.executable_sections().collect();
    sections.sort_by_key(|s| s.virtual_address);
    let mut ordered: Vec<String> = Vec::new();
    for section in sections {
        let bytes = up.section_bytes(section);
        let mut decoder =
            Decoder::with_ip(64, bytes, section.virtual_address as u64, DecoderOptions::NONE);
        while decoder.can_decode() {
            let instruction = decoder.decode();
            if instruction.is_invalid() {
                continue;
            }
            if instruction.mnemonic() == Mnemonic::Lea
                && instruction.op1_kind() == OpKind::Memory
                && instruction.memory_base() == Register::RIP
            {
                let target = instruction.ip_rel_memory_address();
                if target <= u32::MAX as u64 {
                    if let Some(name) = strings.get(&(target as u32)) {
                        ordered.push((*name).to_owned());
                    }
                }
            }
        }
    }
    let mut seen: HashSet<&str> = HashSet::new();
    let mut duplicate = None;
    for name in &ordered {
        if !seen.insert(name.as_str()) {
            duplicate = Some(name.clone());
            break;
        }
    }
    ScanResult {
        unique_count: seen.len(),
        ordered,
        string_count: strings.len() as u32,
        unique_string_count,
        duplicate,
    }
}

fn matches_identity(
    build: &AuditedBuild,
    ga_sha256: &str,
    up_sha256: &str,
    canonical_sha256: &str,
    parser_version: u32,
    strategy: Strategy,
) -> bool {
    build.parser_version == parser_version
        && build.strategy == strategy
        && build.ga_sha256.eq_ignore_ascii_case(ga_sha256)
        && build.up_sha256.eq_ignore_ascii_case(up_sha256)
        && build
            .canonical_sha256
            .eq_ignore_ascii_case(canonical_sha256)
}

/// Resolve canonical names to actual GameAssembly exports from the on-disk
/// image bytes. No code is mapped or executed here.
pub fn resolve(
    ga_bytes: &[u8],
    up_bytes: &[u8],
    canonical: &[String],
    audited: &[AuditedBuild],
) -> Result<ResolvedExports, ResolveError> {
    if canonical.is_empty() {
        return Err(ResolveError::InvalidCanonical("empty baseline".into()));
    }
    let mut unique = HashSet::new();
    for name in canonical {
        if !unique.insert(name.as_str()) {
            return Err(ResolveError::InvalidCanonical(format!("duplicate {name}")));
        }
    }
    let ga_sha256 = sha256_hex(ga_bytes);
    let up_sha256 = sha256_hex(up_bytes);
    let canonical_sha256 = canonical_digest(canonical);
    let ga = PeImage::parse(ga_bytes)
        .map_err(|e| ResolveError::InvalidImage(format!("{GAME_ASSEMBLY}: {e}")))?;
    let up = PeImage::parse(up_bytes)
        .map_err(|e| ResolveError::InvalidImage(format!("{UNITY_PLAYER}: {e}")))?;
    let export_count = ga.exports.len() as u32;
    if export_count == 0 {
        return Err(ResolveError::NoExports);
    }
    let unique_rva_count = ga.unique_function_rvas() as u32;
    let mut identity = BuildIdentity {
        ga_sha256,
        up_sha256,
        canonical_sha256,
        canonical_count: canonical.len() as u32,
        strategy: Strategy::Standard,
        export_count,
        unique_rva_count,
        string_count: 0,
        unique_string_count: 0,
        reference_count: 0,
        unique_reference_count: 0,
        pairing_digest: String::new(),
    };

    let direct = canonical
        .iter()
        .filter(|name| ga.export(name).is_some_and(|e| e.forwarder.is_none()))
        .count();
    if direct == canonical.len() {
        let mut mapping = BTreeMap::new();
        for name in canonical {
            let entry = ga
                .export(name)
                .ok_or_else(|| ResolveError::InvalidImage(format!("missing export {name}")))?;
            if !ga.is_executable_rva(entry.rva) {
                return Err(ResolveError::InvalidImage(format!(
                    "export target is not executable: {name}"
                )));
            }
            mapping.insert(
                name.clone(),
                ResolvedFunction {
                    actual: name.clone(),
                    rva: entry.rva,
                },
            );
        }
        identity.strategy = Strategy::Standard;
        identity.reference_count = canonical.len() as u32;
        identity.unique_reference_count = canonical.len() as u32;
        identity.pairing_digest = pairing_digest(canonical, canonical);
        let build = audited
            .iter()
            .find(|build| {
                matches_identity(
                    build,
                    &identity.ga_sha256,
                    &identity.up_sha256,
                    &identity.canonical_sha256,
                    PARSER_VERSION,
                    Strategy::Standard,
                )
            })
            .ok_or(ResolveError::BuildUnknown)?;
        if build.export_count != identity.export_count {
            return Err(ResolveError::ExportCountMismatch {
                expected: build.export_count,
                actual: identity.export_count,
            });
        }
        if build.unique_rva_count != identity.unique_rva_count {
            return Err(ResolveError::UniqueRvaMismatch {
                expected: build.unique_rva_count,
                actual: identity.unique_rva_count,
            });
        }
        if !build
            .pairing_digest
            .eq_ignore_ascii_case(&identity.pairing_digest)
        {
            return Err(ResolveError::PairingDigestMismatch {
                expected: build.pairing_digest.to_owned(),
                actual: identity.pairing_digest,
            });
        }
        return Ok(ResolvedExports { identity, mapping });
    }
    if direct > 0 {
        return Err(ResolveError::MixedStandard {
            direct: direct as u32,
            total: canonical.len() as u32,
        });
    }
    for name in canonical {
        if ga.export(name).is_some_and(|e| e.forwarder.is_some()) {
            return Err(ResolveError::ForwardedCanonical(name.clone()));
        }
    }

    identity.strategy = Strategy::OrderedLea;
    let scan = scan_ordered_lea(&ga, &up);
    identity.string_count = scan.string_count;
    identity.unique_string_count = scan.unique_string_count;
    identity.reference_count = scan.ordered.len() as u32;
    identity.unique_reference_count = scan.unique_count as u32;
    let expected_len = canonical.len() as u32;
    let refs = scan.ordered.len() as u32;
    let unique_refs = scan.unique_count as u32;
    if refs > expected_len && unique_refs == expected_len {
        return Err(ResolveError::MultipleCandidates {
            references: refs,
            expected: expected_len,
        });
    }
    if refs > expected_len && unique_refs > expected_len {
        return Err(ResolveError::ReferenceOutOfBounds {
            references: refs,
            expected: expected_len,
        });
    }
    if let Some(duplicate) = scan.duplicate.clone() {
        return Err(ResolveError::DuplicateReference { name: duplicate });
    }
    if refs != expected_len || unique_refs != expected_len {
        return Err(ResolveError::MissingReference {
            references: refs,
            expected: expected_len,
        });
    }
    for name in &scan.ordered {
        match ga.export(name) {
            Some(entry) if entry.forwarder.is_none() && ga.is_executable_rva(entry.rva) => {}
            _ => return Err(ResolveError::UnknownReference { name: name.clone() }),
        }
    }
    let mut mapping = BTreeMap::new();
    for (canonical_name, actual_name) in canonical.iter().zip(scan.ordered.iter()) {
        let entry = ga
            .export(actual_name)
            .ok_or_else(|| ResolveError::UnknownReference {
                name: actual_name.clone(),
            })?;
        mapping.insert(
            canonical_name.clone(),
            ResolvedFunction {
                actual: actual_name.clone(),
                rva: entry.rva,
            },
        );
    }
    identity.pairing_digest = pairing_digest(canonical, &scan.ordered);
    let build = audited
        .iter()
        .find(|build| {
            matches_identity(
                build,
                &identity.ga_sha256,
                &identity.up_sha256,
                &identity.canonical_sha256,
                PARSER_VERSION,
                Strategy::OrderedLea,
            )
        })
        .ok_or(ResolveError::BuildUnknown)?;
    if build.export_count != identity.export_count {
        return Err(ResolveError::ExportCountMismatch {
            expected: build.export_count,
            actual: identity.export_count,
        });
    }
    if build.unique_rva_count != identity.unique_rva_count {
        return Err(ResolveError::UniqueRvaMismatch {
            expected: build.unique_rva_count,
            actual: identity.unique_rva_count,
        });
    }
    if build.string_count != identity.string_count {
        return Err(ResolveError::StringCountMismatch {
            expected: build.string_count,
            actual: identity.string_count,
        });
    }
    if build.unique_string_count != identity.unique_string_count {
        return Err(ResolveError::UniqueStringCountMismatch {
            expected: build.unique_string_count,
            actual: identity.unique_string_count,
        });
    }
    if build.reference_count != identity.reference_count {
        return Err(ResolveError::ReferenceCountMismatch {
            expected: build.reference_count,
            actual: identity.reference_count,
        });
    }
    if build.unique_reference_count != identity.unique_reference_count {
        return Err(ResolveError::UniqueReferenceCountMismatch {
            expected: build.unique_reference_count,
            actual: identity.unique_reference_count,
        });
    }
    if !build
        .pairing_digest
        .eq_ignore_ascii_case(&identity.pairing_digest)
    {
        return Err(ResolveError::PairingDigestMismatch {
            expected: build.pairing_digest.to_owned(),
            actual: identity.pairing_digest,
        });
    }
    Ok(ResolvedExports { identity, mapping })
}
