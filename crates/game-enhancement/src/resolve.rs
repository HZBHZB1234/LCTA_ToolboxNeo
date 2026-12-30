//! Runtime `il2cpp_*` export-name resolution from the on-disk game image.
//!
//! Two strategies are implemented:
//! * `standard`: every canonical name is directly exported by GameAssembly.
//! * `orderedLea`: renamed exports are recovered from the ordered RIP-relative
//!   `lea` references embedded in executable sections of UnityPlayer.
//!
//! A structurally valid mapping is only callable when it matches an audited
//! build record (both file hashes, the canonical baseline and the digest of
//! the whole ordered pairing). Everything else is reported as `unknown` or
//! `rejected` and must not be used to bind/call game functions.
use crate::pe::PeImage;
use iced_x86::{Decoder, DecoderOptions, Mnemonic, OpKind, Register};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fmt, fs,
    io::{ErrorKind, Read},
    path::{Path, PathBuf},
    time::SystemTime,
};

pub const PARSER_VERSION: u32 = 1;
pub const CACHE_SCHEMA: u32 = 2;
pub const IDENTITY_SCHEMA: u32 = 1;
pub const DEFAULT_GAME_DIR: &str =
    r"C:\Program Files (x86)\Steam\steamapps\common\Limbus Company";
pub const GAME_ASSEMBLY: &str = "GameAssembly.dll";
pub const UNITY_PLAYER: &str = "UnityPlayer.dll";
/// Refuse inputs above this size. Real samples are ~183 MiB / ~36 MiB.
pub const MAX_FILE_BYTES: u64 = 512 * 1024 * 1024;
const CANONICAL_TXT: &str = include_str!("../data/il2cpp-api-names.txt");

/// Parses the embedded canonical baseline (234 names, order is the ABI layout).
pub fn canonical_names() -> Vec<String> {
    CANONICAL_TXT
        .lines()
        .map(|l| l.trim())
        .filter(|l| {
            l.starts_with("il2cpp_")
                && l.len() > 7
                && l.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_')
        })
        .map(str::to_owned)
        .collect()
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub fn canonical_digest(canonical: &[String]) -> String {
    sha256_hex(canonical.join("\n").as_bytes())
}

/// Digest of the complete ordered pairing `canonical[i] -> actual[i]`.
pub fn pairing_digest(canonical: &[String], ordered: &[String]) -> String {
    let mut h = Sha256::new();
    for (canonical, actual) in canonical.iter().zip(ordered.iter()) {
        h.update(canonical.as_bytes());
        h.update(b"=");
        h.update(actual.as_bytes());
        h.update(b"\n");
    }
    format!("{:x}", h.finalize())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Strategy {
    Standard,
    OrderedLea,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AuditedBuild {
    pub ga_sha256: String,
    pub up_sha256: String,
    pub canonical_sha256: String,
    pub parser_version: u32,
    pub strategy: Strategy,
    pub pairing_digest: String,
}

/// Records independently reviewed by this repository. The local 2026-12-24
/// build is the only recorded build; any other image is reported unknown.
pub fn audited_builds() -> &'static [AuditedBuild] {
    static BUILDS: std::sync::OnceLock<Vec<AuditedBuild>> = std::sync::OnceLock::new();
    BUILDS.get_or_init(|| {
        vec![AuditedBuild {
            ga_sha256: "b3ceb74b9b349d691272f5b8456aac02eaea2859c9dd50c7720bac4905ea59a1"
                .to_string(),
            up_sha256: "ea4e1333e9e6bcdad9f3f1d0d1ef23ab23f395daaedde17b0f9b9442f4616080"
                .to_string(),
            canonical_sha256:
                "12cda5aa53e00eef162e24ff9fb78f472cf16c1a29b0015d4e7ee027ed17d8c5".to_string(),
            parser_version: PARSER_VERSION,
            strategy: Strategy::OrderedLea,
            pairing_digest:
                "dced45fba7f3c175435e99cc1e921cb780567a41a18679d9ea58bac1a8f32801".to_string(),
        }]
    })
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct ResolveConfig<'a> {
    pub canonical: &'a [String],
    pub audited: &'a [AuditedBuild],
    pub parser_version: u32,
    pub cache_dir: Option<&'a Path>,
    pub refresh: bool,
}

impl<'a> ResolveConfig<'a> {
    pub fn new(canonical: &'a [String], audited: &'a [AuditedBuild]) -> Self {
        Self {
            canonical,
            audited,
            parser_version: PARSER_VERSION,
            cache_dir: None,
            refresh: false,
        }
    }
    pub fn with_cache(mut self, dir: &'a Path) -> Self {
        self.cache_dir = Some(dir);
        self
    }
    pub fn refresh(mut self, refresh: bool) -> Self {
        self.refresh = refresh;
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BuildIdentity {
    pub schema: u32,
    pub parser_version: u32,
    pub ga_sha256: String,
    pub up_sha256: String,
    pub ga_size: u64,
    pub up_size: u64,
    pub canonical_sha256: String,
    pub canonical_count: u32,
    pub strategy: Strategy,
    /// Number of named exports in GameAssembly (including unreferenced ones).
    pub export_count: u32,
    /// Number of export-name strings located in UnityPlayer.
    pub string_count: u32,
    pub unique_string_count: u32,
    /// Number of ordered RIP-relative `lea` references to those strings.
    pub reference_count: u32,
    pub unique_reference_count: u32,
    pub pairing_digest: String,
}

impl Default for BuildIdentity {
    fn default() -> Self {
        Self {
            schema: IDENTITY_SCHEMA,
            parser_version: PARSER_VERSION,
            ga_sha256: String::new(),
            up_sha256: String::new(),
            ga_size: 0,
            up_size: 0,
            canonical_sha256: String::new(),
            canonical_count: 0,
            strategy: Strategy::Unknown,
            export_count: 0,
            string_count: 0,
            unique_string_count: 0,
            reference_count: 0,
            unique_reference_count: 0,
            pairing_digest: String::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Support {
    Supported,
    Unknown,
    Rejected,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "code", content = "detail", rename_all = "snake_case")]
pub enum ResolveError {
    Io(String),
    FileChanged,
    LimitExceeded(String),
    Image(String),
    NoExports,
    CanonicalInvalid(String),
    MissingCanonical(String),
    ForwardedCanonical(String),
    MixedStandard { direct: u32, total: u32 },
    DuplicateReference { name: String },
    MissingReference { references: u32, expected: u32 },
    MultipleCandidates { references: u32, expected: u32 },
    ReferenceOutOfBounds { references: u32, expected: u32 },
    UnknownReference { name: String },
    PairingDigestMismatch { expected: String, actual: String },
    BuildUnknown,
    Cache(String),
}

impl ResolveError {
    /// Stable snake_case code matching the serialized error tag.
    pub fn code_name(&self) -> &'static str {
        match self {
            ResolveError::Io(_) => "io",
            ResolveError::FileChanged => "file_changed",
            ResolveError::LimitExceeded(_) => "limit_exceeded",
            ResolveError::Image(_) => "image",
            ResolveError::NoExports => "no_exports",
            ResolveError::CanonicalInvalid(_) => "canonical_invalid",
            ResolveError::MissingCanonical(_) => "missing_canonical",
            ResolveError::ForwardedCanonical(_) => "forwarded_canonical",
            ResolveError::MixedStandard { .. } => "mixed_standard",
            ResolveError::DuplicateReference { .. } => "duplicate_reference",
            ResolveError::MissingReference { .. } => "missing_reference",
            ResolveError::MultipleCandidates { .. } => "multiple_candidates",
            ResolveError::ReferenceOutOfBounds { .. } => "reference_out_of_bounds",
            ResolveError::UnknownReference { .. } => "unknown_reference",
            ResolveError::PairingDigestMismatch { .. } => "pairing_digest_mismatch",
            ResolveError::BuildUnknown => "build_unknown",
            ResolveError::Cache(_) => "cache",
        }
    }
}

impl fmt::Display for ResolveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ResolveError::Io(e) => write!(f, "读取游戏文件失败: {e}"),
            ResolveError::FileChanged => write!(f, "读取期间游戏文件发生变化"),
            ResolveError::LimitExceeded(w) => write!(f, "文件超出大小上限: {w}"),
            ResolveError::Image(e) => write!(f, "PE 镜像无效: {e}"),
            ResolveError::NoExports => write!(f, "GameAssembly 没有具名导出"),
            ResolveError::CanonicalInvalid(e) => write!(f, "标准接口基准无效: {e}"),
            ResolveError::MissingCanonical(n) => write!(f, "标准接口基准缺少: {n}"),
            ResolveError::ForwardedCanonical(n) => write!(f, "标准接口导出为转发项: {n}"),
            ResolveError::MixedStandard { direct, total } => {
                write!(f, "混合直通项: {direct}/{total} 个标准名直接命中")
            }
            ResolveError::DuplicateReference { name } => write!(f, "引用序列出现重复名: {name}"),
            ResolveError::MissingReference {
                references,
                expected,
            } => write!(f, "引用数不足: {references}/{expected}"),
            ResolveError::MultipleCandidates {
                references,
                expected,
            } => write!(f, "存在多组候选序列: {references}/{expected}"),
            ResolveError::ReferenceOutOfBounds {
                references,
                expected,
            } => write!(f, "引用越界: {references}>{expected}"),
            ResolveError::UnknownReference { name } => write!(f, "引用不在导出表: {name}"),
            ResolveError::PairingDigestMismatch { expected, actual } => write!(
                f,
                "有序配对摘要不符: 期望 {expected}，实际 {actual}"
            ),
            ResolveError::BuildUnknown => write!(f, "未审定的游戏构建，不能调用"),
            ResolveError::Cache(e) => write!(f, "缓存无效: {e}"),
        }
    }
}

impl std::error::Error for ResolveError {}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Resolution {
    pub identity: BuildIdentity,
    pub support: Support,
    pub mapping: BTreeMap<String, String>,
    pub error: Option<ResolveError>,
    pub cached: bool,
    pub cache_file: Option<String>,
    pub callable: bool,
}

impl Resolution {
    fn failed(identity: BuildIdentity, error: ResolveError) -> Self {
        Self {
            identity,
            support: Support::Rejected,
            mapping: BTreeMap::new(),
            error: Some(error),
            cached: false,
            cache_file: None,
            callable: false,
        }
    }
    /// Non-callable candidate mapping (diagnostics only) when structurally
    /// paired but not backed by an audited build record.
    fn unverified(identity: BuildIdentity, mapping: BTreeMap<String, String>, error: ResolveError, support: Support) -> Self {
        Self {
            callable: false,
            identity,
            support,
            mapping,
            error: Some(error),
            cached: false,
            cache_file: None,
        }
    }
    pub fn actual(&self, canonical: &str) -> Option<&str> {
        self.mapping.get(canonical).map(String::as_str)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CacheFile {
    schema: u32,
    parser_version: u32,
    identity: BuildIdentity,
    mapping: BTreeMap<String, String>,
}

fn read_checked(path: &Path) -> Result<Vec<u8>, ResolveError> {
    let before = fs::metadata(path).map_err(|e| ResolveError::Io(e.to_string()))?;
    if before.len() > MAX_FILE_BYTES {
        return Err(ResolveError::LimitExceeded(format!(
            "{}: {} 字节",
            path.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            before.len()
        )));
    }
    let mut file = fs::File::open(path).map_err(|e| ResolveError::Io(e.to_string()))?;
    let mut bytes = Vec::with_capacity(before.len() as usize);
    file.read_to_end(&mut bytes)
        .map_err(|e| ResolveError::Io(e.to_string()))?;
    let after = fs::metadata(path).map_err(|e| ResolveError::Io(e.to_string()))?;
    if bytes.len() as u64 != before.len()
        || after.len() != before.len()
        || modified(&before) != modified(&after)
    {
        return Err(ResolveError::FileChanged);
    }
    Ok(bytes)
}

fn modified(meta: &fs::Metadata) -> Option<SystemTime> {
    meta.modified().ok()
}

/// Resolve both game images in `game_dir` with default baseline/audit records.
pub fn resolve_default(game_dir: &Path, cache_dir: Option<&Path>, refresh: bool) -> Resolution {
    let canonical = canonical_names();
    let cfg = ResolveConfig {
        canonical: &canonical,
        audited: audited_builds(),
        parser_version: PARSER_VERSION,
        cache_dir,
        refresh,
    };
    resolve_game_dir(game_dir, &cfg)
}

pub fn resolve_game_dir(game_dir: &Path, config: &ResolveConfig) -> Resolution {
    let ga_path = game_dir.join(GAME_ASSEMBLY);
    let up_path = game_dir.join(UNITY_PLAYER);
    let mut identity = BuildIdentity {
        parser_version: config.parser_version,
        canonical_count: config.canonical.len() as u32,
        canonical_sha256: canonical_digest(config.canonical),
        ..Default::default()
    };
    let ga = match read_checked(&ga_path) {
        Ok(bytes) => bytes,
        Err(e) => return Resolution::failed(identity, e),
    };
    let up = match read_checked(&up_path) {
        Ok(bytes) => bytes,
        Err(e) => return Resolution::failed(identity, e),
    };
    identity.ga_sha256 = sha256_hex(&ga);
    identity.up_sha256 = sha256_hex(&up);
    identity.ga_size = ga.len() as u64;
    identity.up_size = up.len() as u64;
    resolve_bytes(&ga, &up, config, identity)
}

/// Core resolver over already-read image bytes. `identity` carries the file
/// identity fields filled by the caller (hash/size/parser/canonical).
pub fn resolve_bytes(
    ga: &[u8],
    up: &[u8],
    config: &ResolveConfig,
    mut identity: BuildIdentity,
) -> Resolution {
    identity.schema = IDENTITY_SCHEMA;
    identity.parser_version = config.parser_version;
    identity.canonical_count = config.canonical.len() as u32;
    identity.canonical_sha256 = canonical_digest(config.canonical);
    identity.ga_sha256 = sha256_hex(ga);
    identity.up_sha256 = sha256_hex(up);
    identity.ga_size = ga.len() as u64;
    identity.up_size = up.len() as u64;
    let canonical = config.canonical;
    if canonical.is_empty() {
        return Resolution::failed(
            identity,
            ResolveError::CanonicalInvalid("基准为空".into()),
        );
    }
    let mut seen = HashSet::new();
    for name in canonical {
        if name.is_empty() || !seen.insert(name.as_str()) {
            return Resolution::failed(
                identity,
                ResolveError::CanonicalInvalid(format!("重复或空名称: {name}")),
            );
        }
    }
    let ga_pe = match PeImage::parse(ga) {
        Ok(image) => image,
        Err(e) => {
            return Resolution::failed(
                identity,
                ResolveError::Image(format!("{GAME_ASSEMBLY}: {e}")),
            )
        }
    };
    let up_pe = match PeImage::parse(up) {
        Ok(image) => image,
        Err(e) => {
            return Resolution::failed(
                identity,
                ResolveError::Image(format!("{UNITY_PLAYER}: {e}")),
            )
        }
    };
    identity.export_count = ga_pe.named_export_count() as u32;
    if ga_pe.named_export_count() == 0 {
        return Resolution::failed(identity, ResolveError::NoExports);
    }
    let direct = canonical
        .iter()
        .filter(|name| ga_pe.export(name).is_some_and(|e| e.forwarder.is_none()))
        .count();
    if direct == canonical.len() {
        identity.strategy = Strategy::Standard;
        identity.reference_count = canonical.len() as u32;
        identity.unique_reference_count = canonical.len() as u32;
        identity.pairing_digest = pairing_digest(canonical, canonical);
        let mapping: BTreeMap<String, String> = canonical
            .iter()
            .map(|name| (name.clone(), name.clone()))
            .collect();
        let expected = config
            .audited
            .iter()
            .find(|build| {
                build_sha_matches(build, &identity, config.parser_version, Strategy::Standard)
            })
            .map(|build| build.pairing_digest.as_str());
        return match expected {
            Some(expected) if expected == identity.pairing_digest => Resolution {
                identity,
                support: Support::Supported,
                mapping,
                error: None,
                cached: false,
                cache_file: None,
                callable: true,
            },
            Some(expected) => {
                let actual = identity.pairing_digest.clone();
                let expected = expected.to_owned();
                Resolution::unverified(
                    identity,
                    mapping,
                    ResolveError::PairingDigestMismatch { expected, actual },
                    Support::Rejected,
                )
            }
            None => Resolution::unverified(
                identity,
                mapping,
                ResolveError::BuildUnknown,
                Support::Unknown,
            ),
        };
    }
    if direct > 0 {
        return Resolution::failed(
            identity,
            ResolveError::MixedStandard {
                direct: direct as u32,
                total: canonical.len() as u32,
            },
        );
    }
    if let Some(name) = canonical
        .iter()
        .find(|name| ga_pe.export(name).is_some_and(|e| e.forwarder.is_some()))
    {
        return Resolution::failed(identity, ResolveError::ForwardedCanonical(name.clone()));
    }
    identity.strategy = Strategy::OrderedLea;

    // Cache lookup happens after the cheap GA export scan and both file hashes
    // have been verified; a hit still revalidates mapping members and digest.
    let cache_path = config.cache_dir.map(|dir| cache_file_path(dir, &identity));
    if let Some(path) = cache_path.as_ref() {
        if !config.refresh {
            if let Some(hit) = load_cache(path, &ga_pe, config, &identity) {
                return hit;
            }
        }
    }

    let scan = scan_ordered_lea(&ga_pe, &up_pe);
    identity.string_count = scan.string_count;
    identity.unique_string_count = scan.unique_string_count;
    identity.reference_count = scan.ordered.len() as u32;
    identity.unique_reference_count = scan.unique_count as u32;
    let expected_len = canonical.len() as u32;
    let refs = scan.ordered.len() as u32;
    let unique = scan.unique_count as u32;

    let structural_error = if refs > expected_len && unique == expected_len {
        // A complete second sequence (or an extra reference reusing the
        // already-seen names) is ambiguous rather than merely duplicate.
        Some(ResolveError::MultipleCandidates {
            references: refs,
            expected: expected_len,
        })
    } else if refs > expected_len && unique > expected_len {
        Some(ResolveError::ReferenceOutOfBounds {
            references: refs,
            expected: expected_len,
        })
    } else if scan.duplicate.is_some() {
        Some(ResolveError::DuplicateReference {
            name: scan.duplicate.clone().unwrap_or_default(),
        })
    } else if refs < expected_len {
        Some(ResolveError::MissingReference {
            references: refs,
            expected: expected_len,
        })
    } else if refs != expected_len || unique != expected_len {
        Some(ResolveError::MissingReference {
            references: refs,
            expected: expected_len,
        })
    } else {
        None
    };
    if let Some(error) = structural_error {
        return Resolution::failed(identity, error);
    }
    for name in &scan.ordered {
        let Some(entry) = ga_pe.export(name) else {
            return Resolution::failed(
                identity,
                ResolveError::UnknownReference { name: name.clone() },
            );
        };
        if entry.forwarder.is_some() {
            return Resolution::failed(
                identity,
                ResolveError::UnknownReference { name: name.clone() },
            );
        }
    }
    identity.pairing_digest = pairing_digest(canonical, &scan.ordered);
    let mapping: BTreeMap<String, String> = canonical
        .iter()
        .cloned()
        .zip(scan.ordered.iter().cloned())
        .collect();
    let expected = config
        .audited
        .iter()
        .find(|build| {
            build_sha_matches(build, &identity, config.parser_version, Strategy::OrderedLea)
        })
        .map(|build| build.pairing_digest.clone());
    let (support, error) = match expected {
        Some(expected) if expected == identity.pairing_digest => {
            let mut resolution = Resolution {
                identity: identity.clone(),
                support: Support::Supported,
                mapping: mapping.clone(),
                error: None,
                cached: false,
                cache_file: None,
                callable: true,
            };
            if let Some(path) = cache_path {
                if write_cache(&path, &resolution) {
                    resolution.cache_file = Some(path.to_string_lossy().into_owned());
                }
            }
            return resolution;
        }
        Some(expected) => (
            Support::Rejected,
            ResolveError::PairingDigestMismatch {
                expected,
                actual: identity.pairing_digest.clone(),
            },
        ),
        None => (Support::Unknown, ResolveError::BuildUnknown),
    };
    Resolution::unverified(identity, mapping, error, support)
}

fn build_sha_matches(
    build: &AuditedBuild,
    identity: &BuildIdentity,
    parser_version: u32,
    strategy: Strategy,
) -> bool {
    build.parser_version == parser_version
        && build.strategy == strategy
        && build.ga_sha256.eq_ignore_ascii_case(&identity.ga_sha256)
        && build.up_sha256.eq_ignore_ascii_case(&identity.up_sha256)
        && build
            .canonical_sha256
            .eq_ignore_ascii_case(&identity.canonical_sha256)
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

/// Locate null-terminated export-name strings in UnityPlayer, then collect
/// RIP-relative `lea` references to them from executable sections in code
/// order by decoding instruction boundaries with iced-x86.
fn scan_ordered_lea(ga: &PeImage, up: &PeImage) -> ScanResult {
    let names: HashMap<&[u8], &str> = ga
        .exports
        .entries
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
            // `lea r64, m` stores the register destination in op0; the memory
            // operand (possibly RIP-relative) is op1.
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

fn cache_file_path(dir: &Path, identity: &BuildIdentity) -> PathBuf {
    let key_material = format!(
        "v{}|p{}|{}|{}|{}|x64",
        CACHE_SCHEMA,
        identity.parser_version,
        identity.ga_sha256,
        identity.up_sha256,
        identity.canonical_sha256
    );
    dir.join(format!("{}.json", sha256_hex(key_material.as_bytes())))
}

fn load_cache(
    path: &Path,
    ga: &PeImage,
    config: &ResolveConfig,
    expected: &BuildIdentity,
) -> Option<Resolution> {
    let bytes = fs::read(path).ok()?;
    let cache: CacheFile = serde_json::from_slice(&bytes).ok()?;
    if cache.schema != CACHE_SCHEMA || cache.parser_version != config.parser_version {
        return None;
    }
    let identity = &cache.identity;
    if identity.schema != IDENTITY_SCHEMA
        || identity.parser_version != config.parser_version
        || identity.ga_sha256 != expected.ga_sha256
        || identity.up_sha256 != expected.up_sha256
        || identity.ga_size != expected.ga_size
        || identity.up_size != expected.up_size
        || identity.canonical_sha256 != expected.canonical_sha256
        || identity.canonical_count != config.canonical.len() as u32
        || identity.strategy != Strategy::OrderedLea
        || identity.export_count != expected.export_count
        || identity.reference_count != config.canonical.len() as u32
        || identity.unique_reference_count != config.canonical.len() as u32
    {
        return None;
    }
    if cache.mapping.len() != config.canonical.len() {
        return None;
    }
    let mut actual: Vec<String> = Vec::with_capacity(config.canonical.len());
    let mut values: HashSet<&str> = HashSet::new();
    for name in config.canonical {
        let value = cache.mapping.get(name)?;
        if value.is_empty() || !values.insert(value.as_str()) {
            return None;
        }
        let entry = ga.export(value)?;
        if entry.forwarder.is_some() {
            return None;
        }
        actual.push(value.clone());
    }
    if pairing_digest(config.canonical, &actual) != identity.pairing_digest {
        return None;
    }
    let audited = config.audited.iter().find(|build| {
        build_sha_matches(build, identity, config.parser_version, Strategy::OrderedLea)
    })?;
    if !audited
        .pairing_digest
        .eq_ignore_ascii_case(&identity.pairing_digest)
    {
        return None;
    }
    Some(Resolution {
        identity: identity.clone(),
        support: Support::Supported,
        mapping: cache.mapping,
        error: None,
        cached: true,
        cache_file: Some(path.to_string_lossy().into_owned()),
        callable: true,
    })
}

fn write_cache(path: &Path, resolution: &Resolution) -> bool {
    let Some(dir) = path.parent() else {
        return false;
    };
    if fs::create_dir_all(dir).is_err() {
        return false;
    }
    let cache = CacheFile {
        schema: CACHE_SCHEMA,
        parser_version: resolution.identity.parser_version,
        identity: resolution.identity.clone(),
        mapping: resolution.mapping.clone(),
    };
    let Ok(bytes) = serde_json::to_vec(&cache) else {
        return false;
    };
    let tmp = dir.join(format!(
        "{}.{}.tmp",
        path.file_stem().and_then(|s| s.to_str()).unwrap_or("cache"),
        std::process::id()
    ));
    if fs::write(&tmp, &bytes).is_err() {
        let _ = fs::remove_file(&tmp);
        return false;
    }
    let _ = fs::remove_file(path);
    let ok = fs::rename(&tmp, path).is_ok();
    if !ok {
        let _ = fs::remove_file(&tmp);
    }
    ok
}

/// Deletes a cache file; callers may always rebuild it from the images.
pub fn remove_cache(path: &Path) -> bool {
    match fs::remove_file(path) {
        Ok(()) => true,
        Err(e) if e.kind() == ErrorKind::NotFound => true,
        Err(_) => false,
    }
}
