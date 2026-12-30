use neo_game_enhancement::resolve::*;
use std::fs;
use std::path::Path;

const TEXT_RVA: u32 = 0x1000;
const RDATA_RVA: u32 = 0x2000;
const FILE_ALIGN: usize = 0x200;
const TEXT_RAW_SIZE: usize = 0x1000;
const RDATA_RAW_OFFSET: usize = 0x400 + TEXT_RAW_SIZE;

fn align(v: usize, a: usize) -> usize {
    (v + a - 1) & !(a - 1)
}

enum Target {
    Rva(u32),
    Forward(String),
}

fn put_u16(buf: &mut [u8], off: usize, v: u16) {
    buf[off..off + 2].copy_from_slice(&v.to_le_bytes());
}
fn put_u32(buf: &mut [u8], off: usize, v: u32) {
    buf[off..off + 4].copy_from_slice(&v.to_le_bytes());
}

/// Builds a minimal PE32+ with a fixed `.text` at 0x1000 and `.rdata` at
/// 0x2000. When `exports` is Some, a synthetic export directory is placed at
/// the start of `.rdata` followed by any extra data.
fn build_pe(code: &[u8], extra_rdata: &[u8], exports: Option<&[(String, Target)]>) -> Vec<u8> {
    assert!(code.len() <= TEXT_RAW_SIZE);
    let mut rdata = Vec::new();
    let mut export_dir_size = 0u32;
    if let Some(list) = exports {
        let n = list.len();
        let funcs_off = 40usize;
        let names_off = funcs_off + 4 * n;
        let ords_off = align(names_off + 4 * n, 2);
        let mut cursor = ords_off + 2 * n;
        // DLL name
        let dll_name = b"synth.dll\0";
        let dll_name_off = cursor;
        cursor += dll_name.len();
        let mut name_offs = Vec::with_capacity(n);
        for (name, _) in list {
            name_offs.push(cursor);
            cursor += name.len() + 1;
        }
        let mut fwd_offs = Vec::new();
        for (_, target) in list {
            match target {
                Target::Forward(text) => {
                    fwd_offs.push(Some(cursor));
                    cursor += text.len() + 1;
                }
                _ => fwd_offs.push(None),
            }
        }
        export_dir_size = cursor as u32;
        rdata = vec![0u8; cursor];
        put_u32(&mut rdata, 12, RDATA_RVA + dll_name_off as u32);
        put_u32(&mut rdata, 16, 1); // Base
        put_u32(&mut rdata, 20, n as u32); // NumberOfFunctions
        put_u32(&mut rdata, 24, n as u32); // NumberOfNames
        put_u32(&mut rdata, 28, RDATA_RVA + funcs_off as u32);
        put_u32(&mut rdata, 32, RDATA_RVA + names_off as u32);
        put_u32(&mut rdata, 36, RDATA_RVA + ords_off as u32);
        rdata[dll_name_off..dll_name_off + dll_name.len()].copy_from_slice(dll_name);
        for (i, (name, target)) in list.iter().enumerate() {
            let func_rva = match target {
                Target::Rva(rva) => *rva,
                Target::Forward(text) => {
                    let off = fwd_offs[i].unwrap();
                    rdata[off..off + text.len()].copy_from_slice(text.as_bytes());
                    rdata[off + text.len()] = 0;
                    RDATA_RVA + off as u32
                }
            };
            put_u32(&mut rdata, funcs_off + i * 4, func_rva);
            put_u32(&mut rdata, names_off + i * 4, RDATA_RVA + name_offs[i] as u32);
            put_u16(&mut rdata, ords_off + i * 2, i as u16);
            let off = name_offs[i];
            rdata[off..off + name.len()].copy_from_slice(name.as_bytes());
            rdata[off + name.len()] = 0;
        }
    }
    rdata.extend_from_slice(extra_rdata);
    let rdata_raw_size = align(rdata.len().max(1), FILE_ALIGN);

    let mut file = vec![0u8; RDATA_RAW_OFFSET + rdata_raw_size];
    file[0..2].copy_from_slice(b"MZ");
    put_u32(&mut file, 0x3c, 0x40);
    let pe = 0x40usize;
    file[pe..pe + 4].copy_from_slice(b"PE\0\0");
    put_u16(&mut file, pe + 4, 0x8664);
    put_u16(&mut file, pe + 6, 2);
    put_u16(&mut file, pe + 20, 0xF0);
    put_u16(&mut file, pe + 22, 0x2022);
    let opt = pe + 24;
    put_u16(&mut file, opt, 0x20b);
    put_u32(&mut file, opt + 16, 0); // entry point
    put_u32(&mut file, opt + 20, TEXT_RVA);
    // ImageBase at +24 (little endian u64)
    file[opt + 24..opt + 32].copy_from_slice(&0x1_8000_0000u64.to_le_bytes());
    put_u32(&mut file, opt + 32, 0x1000); // SectionAlignment
    put_u32(&mut file, opt + 36, FILE_ALIGN as u32);
    put_u16(&mut file, opt + 40, 6); // MajorSubsystemVersion
    put_u16(&mut file, opt + 48, 4); // MajorSubsystemVersion
    put_u32(&mut file, opt + 56, 0x3000); // SizeOfImage
    put_u32(&mut file, opt + 60, 0x400); // SizeOfHeaders
    put_u32(&mut file, opt + 108, 16); // NumberOfRvaAndSizes
    if exports.is_some() {
        put_u32(&mut file, opt + 112, RDATA_RVA);
        put_u32(&mut file, opt + 116, export_dir_size);
    }
    let sec = opt + 0xF0;
    let mut write_section = |idx: usize, name: &[u8], va: u32, vsize: u32, raw_off: u32, raw_size: u32, ch: u32| {
        let at = sec + idx * 40;
        file[at..at + name.len()].copy_from_slice(name);
        put_u32(&mut file, at + 8, vsize);
        put_u32(&mut file, at + 12, va);
        put_u32(&mut file, at + 16, raw_size);
        put_u32(&mut file, at + 20, raw_off);
        put_u32(&mut file, at + 36, ch);
    };
    write_section(
        0,
        b".text",
        TEXT_RVA,
        code.len() as u32,
        0x400,
        TEXT_RAW_SIZE as u32,
        0x6000_0020,
    );
    write_section(
        1,
        b".rdata",
        RDATA_RVA,
        rdata.len() as u32,
        RDATA_RAW_OFFSET as u32,
        rdata_raw_size as u32,
        0x4000_0040,
    );
    file[0x400..0x400 + code.len()].copy_from_slice(code);
    file[RDATA_RAW_OFFSET..RDATA_RAW_OFFSET + rdata.len()].copy_from_slice(&rdata);
    file
}

fn obfuscated(index: usize) -> String {
    format!("sym{index:03}")
}

/// UnityPlayer-like image: string table in `.rdata`, and ordered
/// `48 8D 05 disp32` (lea rax,[rip+disp]) references in `.text`.
fn build_up(ordered: &[String]) -> Vec<u8> {
    let mut data = Vec::new();
    let mut rvas = Vec::new();
    for name in ordered {
        rvas.push(RDATA_RVA + data.len() as u32);
        data.extend_from_slice(name.as_bytes());
        data.push(0);
    }
    let mut code = Vec::new();
    for rva in &rvas {
        let next_ip = TEXT_RVA as i64 + code.len() as i64 + 7;
        let disp = *rva as i64 - next_ip;
        assert!(disp >= i32::MIN as i64 && disp <= i32::MAX as i64);
        code.extend_from_slice(&[0x48, 0x8D, 0x05]);
        code.extend_from_slice(&(disp as i32).to_le_bytes());
    }
    build_pe(&code, &data, None)
}

fn ga_exports(names: &[String]) -> Vec<(String, Target)> {
    names
        .iter()
        .enumerate()
        .map(|(i, n)| (n.clone(), Target::Rva(TEXT_RVA + (i as u32) * 16)))
        .collect()
}

fn audit_for(ga: &[u8], up: &[u8], canonical: &[String], strategy: Strategy, expected_actual: &[String]) -> AuditedBuild {
    AuditedBuild {
        ga_sha256: sha256_hex(ga),
        up_sha256: sha256_hex(up),
        canonical_sha256: canonical_digest(canonical),
        parser_version: PARSER_VERSION,
        strategy,
        pairing_digest: pairing_digest(canonical, expected_actual),
    }
}

fn renamed_fixture() -> (Vec<u8>, Vec<String>, Vec<u8>, Vec<String>, AuditedBuild) {
    let canonical = canonical_names();
    let actual: Vec<String> = (0..canonical.len()).map(obfuscated).collect();
    let ga = build_pe(&[], &[], Some(&ga_exports(&actual)));
    let up = build_up(&actual);
    let audit = audit_for(&ga, &up, &canonical, Strategy::OrderedLea, &actual);
    (ga, canonical, up, actual, audit)
}

fn resolve_temp(ga: &[u8], up: &[u8], canonical: &[String], audited: &[AuditedBuild], cache: Option<&Path>, refresh: bool) -> Resolution {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(GAME_ASSEMBLY), ga).unwrap();
    fs::write(dir.path().join(UNITY_PLAYER), up).unwrap();
    let mut cfg = ResolveConfig::new(canonical, audited);
    if let Some(cache) = cache {
        cfg = cfg.with_cache(cache);
    }
    cfg = cfg.refresh(refresh);
    resolve_game_dir(dir.path(), &cfg)
}

#[test]
fn canonical_baseline_matches_reference() {
    let names = canonical_names();
    assert_eq!(names.len(), 234);
    assert_eq!(
        canonical_digest(&names),
        "12cda5aa53e00eef162e24ff9fb78f472cf16c1a29b0015d4e7ee027ed17d8c5"
    );
}

#[test]
fn standard_passthrough() {
    let canonical = canonical_names();
    let ga = build_pe(&[], &[], Some(&ga_exports(&canonical)));
    let up = build_pe(&[], &[], None);
    let audit = audit_for(&ga, &up, &canonical, Strategy::Standard, &canonical);
    let result = resolve_temp(&ga, &up, &canonical, &[audit], None, false);
    assert!(result.callable, "{:?}", result.error);
    assert_eq!(result.identity.strategy, Strategy::Standard);
    assert_eq!(result.identity.export_count, 234);
    assert_eq!(result.mapping.len(), 234);
    assert_eq!(result.actual("il2cpp_init"), Some("il2cpp_init"));
}

#[test]
fn mixed_standard_is_rejected() {
    let canonical = canonical_names();
    let mut names: Vec<String> = canonical.clone();
    for item in names.iter_mut().skip(100) {
        *item = format!("ren_{item}");
    }
    let ga = build_pe(&[], &[], Some(&ga_exports(&names)));
    let up = build_pe(&[], &[], None);
    let result = resolve_temp(&ga, &up, &canonical, &[], None, false);
    assert!(!result.callable);
    assert!(matches!(
        result.error,
        Some(ResolveError::MixedStandard { direct: 100, total: 234 })
    ));
}

#[test]
fn forwarded_canonical_export_is_rejected() {
    let canonical = canonical_names();
    let mut list = ga_exports(&canonical);
    // Replace the first entry with a forwarder; direct hits become 233.
    list[0].1 = Target::Forward("KERNEL32.Sleep".into());
    let ga = build_pe(&[], &[], Some(&list));
    let up = build_pe(&[], &[], None);
    let result = resolve_temp(&ga, &up, &canonical, &[], None, false);
    assert!(!result.callable);
    // 233 direct matches is a mixed table, which must be rejected before
    // any renamed fallback is attempted.
    assert!(matches!(
        result.error,
        Some(ResolveError::MixedStandard { direct: 233, .. })
    ));
}

#[test]
fn renamed_ordered_lea_is_supported_when_audited() {
    let (ga, canonical, up, actual, audit) = renamed_fixture();
    let result = resolve_temp(&ga, &up, &canonical, &[audit], None, false);
    assert!(result.callable, "{:?}", result.error);
    assert_eq!(result.identity.strategy, Strategy::OrderedLea);
    assert_eq!(result.identity.reference_count, 234);
    assert_eq!(result.identity.unique_reference_count, 234);
    assert_eq!(result.identity.string_count, 234);
    assert_eq!(result.identity.unique_string_count, 234);
    assert_eq!(result.actual("il2cpp_init"), Some(actual[0].as_str()));
    assert_eq!(result.actual("il2cpp_unity_set_android_network_up_state_func"), Some(actual[233].as_str()));
}

#[test]
fn equal_length_reorder_is_rejected_by_pairing_digest() {
    let (ga, canonical, _up, actual, _audit) = renamed_fixture();
    let mut up_ordered = actual.clone();
    up_ordered.swap(10, 11);
    let up = build_up(&up_ordered);
    // Same GA and UP hashes get an audited record expecting the original
    // pairing. Counts and uniqueness still match, but the pairing digest
    // differs and the build must not become callable.
    let audit = audit_for(&ga, &up, &canonical, Strategy::OrderedLea, &actual);
    let result = resolve_temp(&ga, &up, &canonical, &[audit], None, false);
    assert!(!result.callable);
    assert_eq!(result.identity.reference_count, 234);
    assert_eq!(result.identity.unique_reference_count, 234);
    assert!(matches!(
        result.error,
        Some(ResolveError::PairingDigestMismatch { .. })
    ));
    assert_eq!(result.support, Support::Rejected);
}

#[test]
fn unknown_build_is_unknown_and_not_callable() {
    let (ga, canonical, up, actual, _audit) = renamed_fixture();
    let result = resolve_temp(&ga, &up, &canonical, &[], None, false);
    assert!(!result.callable);
    assert_eq!(result.support, Support::Unknown);
    assert!(matches!(result.error, Some(ResolveError::BuildUnknown)));
    // Diagnostic mapping is preserved but cannot be used to bind.
    assert_eq!(result.mapping.len(), 234);
    assert_eq!(result.actual("il2cpp_init"), Some(actual[0].as_str()));
}

#[test]
fn duplicate_reference_is_rejected() {
    let (ga, canonical, _up, actual, _audit) = renamed_fixture();
    let mut bad = actual.clone();
    bad[233] = actual[0].clone(); // sym000 twice, sym233 missing
    let up = build_up(&bad);
    let audit = audit_for(&ga, &up, &canonical, Strategy::OrderedLea, &actual);
    let result = resolve_temp(&ga, &up, &canonical, &[audit], None, false);
    assert!(!result.callable);
    assert_eq!(result.identity.reference_count, 234);
    assert_eq!(result.identity.unique_reference_count, 233);
    assert!(matches!(result.error, Some(ResolveError::DuplicateReference { .. })));
}

#[test]
fn missing_reference_is_rejected() {
    let (ga, canonical, _up, actual, _audit) = renamed_fixture();
    let up = build_up(&actual[..233]);
    let result = resolve_temp(&ga, &up, &canonical, &[], None, false);
    assert!(!result.callable);
    assert_eq!(result.identity.reference_count, 233);
    assert!(matches!(
        result.error,
        Some(ResolveError::MissingReference { references: 233, expected: 234 })
    ));
}

#[test]
fn multiple_candidate_sequences_are_rejected() {
    let (ga, canonical, _up, actual, _audit) = renamed_fixture();
    let mut twice = actual.clone();
    twice.extend(actual.iter().cloned());
    let up = build_up(&twice);
    let result = resolve_temp(&ga, &up, &canonical, &[], None, false);
    assert!(!result.callable);
    assert_eq!(result.identity.reference_count, 468);
    assert_eq!(result.identity.unique_reference_count, 234);
    assert!(matches!(
        result.error,
        Some(ResolveError::MultipleCandidates { references: 468, expected: 234 })
    ));
}

#[test]
fn extra_reference_beyond_baseline_is_out_of_bounds() {
    let canonical = canonical_names();
    let actual: Vec<String> = (0..canonical.len()).map(obfuscated).collect();
    let mut exports: Vec<String> = actual.clone();
    exports.push("symExtra".into());
    let ga = build_pe(&[], &[], Some(&ga_exports(&exports)));
    let mut refs = actual.clone();
    refs.push("symExtra".into());
    let up = build_up(&refs);
    let audit = audit_for(&ga, &up, &canonical, Strategy::OrderedLea, &actual);
    let result = resolve_temp(&ga, &up, &canonical, &[audit], None, false);
    assert!(!result.callable);
    assert_eq!(result.identity.reference_count, 235);
    assert!(matches!(
        result.error,
        Some(ResolveError::ReferenceOutOfBounds { references: 235, expected: 234 })
    ));
}

#[test]
fn invalid_images_are_rejected_without_panicking() {
    let canonical = canonical_names();
    let ga = build_pe(&[], &[], Some(&ga_exports(&canonical)));
    let up = build_pe(&[], &[], None);
    for bad in [b"MZ".as_slice(), b"not a pe".as_slice(), &ga[..ga.len() / 2]] {
        let result = resolve_temp(bad, &up, &canonical, &[], None, false);
        assert!(!result.callable);
        assert!(matches!(result.error, Some(ResolveError::Image(_))));
    }
    // Truncated / broken UP is also a rejection.
    let result = resolve_temp(&ga, b"garbage", &canonical, &[], None, false);
    assert!(!result.callable);
    assert!(matches!(result.error, Some(ResolveError::Image(_))));
}

#[test]
fn cache_roundtrip_corruption_and_up_change() {
    let (ga, canonical, up, _actual, audit) = renamed_fixture();
    let cache = tempfile::tempdir().unwrap();
    let first = resolve_temp(&ga, &up, &canonical, &[audit.clone()], Some(cache.path()), false);
    assert!(first.callable);
    assert!(!first.cached);
    let cache_file = first.cache_file.clone().expect("cache file written");
    let bytes = fs::read(&cache_file).unwrap();
    let text = String::from_utf8_lossy(&bytes);
    // Cache has no runtime addresses or file paths.
    assert!(!text.contains("GameAssembly.dll"));
    assert!(!text.contains("0x"));

    let second = resolve_temp(&ga, &up, &canonical, &[audit.clone()], Some(cache.path()), false);
    assert!(second.callable && second.cached);
    let second_file = second.cache_file.clone().unwrap();
    assert_eq!(
        std::path::Path::new(&second_file).file_name(),
        std::path::Path::new(&cache_file).file_name()
    );

    // Corruption is discarded and the mapping is rebuilt once.
    fs::write(&cache_file, b"{broken").unwrap();
    let third = resolve_temp(&ga, &up, &canonical, &[audit.clone()], Some(cache.path()), false);
    assert!(third.callable && !third.cached);
    assert_eq!(third.cache_file.as_deref(), Some(cache_file.as_str()));
    let fourth = resolve_temp(&ga, &up, &canonical, &[audit.clone()], Some(cache.path()), false);
    assert!(fourth.callable && fourth.cached);

    // A schema/parser bump invalidates the cache key and recomputes.
    let refreshed = resolve_temp(&ga, &up, &canonical, &[audit.clone()], Some(cache.path()), true);
    assert!(refreshed.callable && !refreshed.cached);

    // Changing only UP invalidates the cached entry (new key / unknown build).
    let mut changed = up.clone();
    let pos = changed.len() - 16;
    changed[pos] ^= 0x01;
    let changed_up = resolve_temp(&ga, &changed, &canonical, &[audit.clone()], Some(cache.path()), false);
    assert!(!changed_up.callable);
    assert!(!changed_up.cached);
    assert_eq!(changed_up.support, Support::Unknown);
}

#[test]
fn missing_game_files_report_io_error() {
    let dir = tempfile::tempdir().unwrap();
    let canonical = canonical_names();
    let result = resolve_game_dir(dir.path(), &ResolveConfig::new(&canonical, &[]));
    assert!(!result.callable);
    assert_eq!(result.support, Support::Rejected);
    assert!(matches!(result.error, Some(ResolveError::Io(_))));
    assert_eq!(result.error.unwrap().to_string().is_empty(), false);
}

/// Optional local verification: runs only when the game is installed.
#[test]
fn local_sample_if_present() {
    let dir = Path::new(DEFAULT_GAME_DIR);
    if !dir.join(GAME_ASSEMBLY).is_file() || !dir.join(UNITY_PLAYER).is_file() {
        eprintln!("game samples absent; skipping local verification");
        return;
    }
    let result = resolve_default(dir, None, false);
    eprintln!(
        "local sample identity: strategy={:?} exports={} strings={} refs={} unique={} error={:?}",
        result.identity.strategy,
        result.identity.export_count,
        result.identity.string_count,
        result.identity.reference_count,
        result.identity.unique_reference_count,
        result.error
    );
    assert!(result.callable, "local sample must resolve: {:?}", result.error);
    assert_eq!(result.identity.strategy, Strategy::OrderedLea);
    assert_eq!(result.identity.export_count, 251);
    assert_eq!(result.identity.string_count, 234);
    assert_eq!(result.identity.reference_count, 234);
    assert_eq!(result.identity.unique_reference_count, 234);
    assert_eq!(result.mapping.len(), 234);
    assert_eq!(result.actual("il2cpp_init"), Some("FyWSocdAKlZ"));
    assert_eq!(result.actual("il2cpp_domain_get"), Some("UQTIvwJLJho"));
}
