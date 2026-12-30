use super::*;
use super::exports::{self, AuditedBuild, ResolveError, Strategy};
use super::pe::{PeError, PeImage};
use crate::members;
use crate::runtime::*;
use std::num::NonZeroUsize;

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
        put_u32(&mut rdata, 16, 1);
        put_u32(&mut rdata, 20, n as u32);
        put_u32(&mut rdata, 24, n as u32);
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
    put_u32(&mut file, opt + 16, 0);
    put_u32(&mut file, opt + 20, TEXT_RVA);
    file[opt + 24..opt + 32].copy_from_slice(&0x1_8000_0000u64.to_le_bytes());
    put_u32(&mut file, opt + 32, 0x1000);
    put_u32(&mut file, opt + 36, FILE_ALIGN as u32);
    put_u16(&mut file, opt + 40, 6);
    put_u16(&mut file, opt + 48, 6);
    put_u32(&mut file, opt + 56, 0x3000);
    put_u32(&mut file, opt + 60, 0x400);
    put_u32(&mut file, opt + 108, 16);
    if exports.is_some() {
        put_u32(&mut file, opt + 112, RDATA_RVA);
        put_u32(&mut file, opt + 116, export_dir_size);
    }
    let sec = opt + 0xF0;
    let mut write_section =
        |idx: usize, name: &[u8], va: u32, vsize: u32, raw_off: u32, raw_size: u32, ch: u32| {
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
        code.len().max(1) as u32,
        0x400,
        TEXT_RAW_SIZE as u32,
        0x6000_0020,
    );
    write_section(
        1,
        b".rdata",
        RDATA_RVA,
        rdata.len().max(1) as u32,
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

/// UnityPlayer-like image with export name strings and RIP-relative LEAs.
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

fn leak(text: String) -> &'static str {
    Box::leak(text.into_boxed_str())
}

fn audit_for(
    ga: &[u8],
    up: &[u8],
    canonical: &[String],
    strategy: Strategy,
    expected_actual: &[String],
) -> AuditedBuild {
    audit_custom(ga, up, canonical, strategy, expected_actual, 234, 234)
}

fn audit_custom(
    ga: &[u8],
    up: &[u8],
    canonical: &[String],
    strategy: Strategy,
    expected_actual: &[String],
    export_count: u32,
    unique_rva_count: u32,
) -> AuditedBuild {
    let pairing = match strategy {
        Strategy::Standard => exports::pairing_digest(canonical, canonical),
        Strategy::OrderedLea => exports::pairing_digest(canonical, expected_actual),
    };
    AuditedBuild {
        ga_sha256: leak(exports::sha256_hex(ga)),
        up_sha256: leak(exports::sha256_hex(up)),
        canonical_sha256: leak(exports::canonical_digest(canonical)),
        parser_version: exports::PARSER_VERSION,
        strategy,
        pairing_digest: leak(pairing),
        export_count,
        unique_rva_count,
        string_count: 234,
        unique_string_count: 234,
        reference_count: 234,
        unique_reference_count: 234,
    }
}

fn renamed_fixture() -> (Vec<u8>, Vec<String>, Vec<u8>, Vec<String>, AuditedBuild) {
    let canonical = exports::canonical_names().unwrap();
    let actual: Vec<String> = (0..canonical.len()).map(obfuscated).collect();
    let ga = build_pe(&[], &[], Some(&ga_exports(&actual)));
    let up = build_up(&actual);
    let audit = audit_for(&ga, &up, &canonical, Strategy::OrderedLea, &actual);
    (ga, canonical, up, actual, audit)
}

#[test]
fn canonical_baseline_matches_reference() {
    let names = exports::canonical_names().unwrap();
    assert_eq!(names.len(), 234);
    assert_eq!(
        exports::canonical_digest(&names),
        "12cda5aa53e00eef162e24ff9fb78f472cf16c1a29b0015d4e7ee027ed17d8c5"
    );
    let audited = exports::audited_builds();
    assert_eq!(audited.len(), 1);
    assert_eq!(audited[0].canonical_sha256, exports::canonical_digest(&names));
    assert_eq!(
        audited[0].pairing_digest,
        "dced45fba7f3c175435e99cc1e921cb780567a41a18679d9ea58bac1a8f32801"
    );
    assert_eq!(audited[0].export_count, 251);
    assert_eq!(audited[0].unique_rva_count, 224);
}

#[test]
fn standard_passthrough_is_audited() {
    let canonical = exports::canonical_names().unwrap();
    let ga = build_pe(&[], &[], Some(&ga_exports(&canonical)));
    let up = build_pe(&[], &[], None);
    let audit = audit_for(&ga, &up, &canonical, Strategy::Standard, &canonical);
    let resolved = exports::resolve(&ga, &up, &canonical, &[audit]).unwrap();
    assert_eq!(resolved.identity.strategy, Strategy::Standard);
    assert_eq!(resolved.identity.export_count, 234);
    assert_eq!(resolved.mapping.len(), 234);
    assert_eq!(resolved.mapping["il2cpp_init"].actual, "il2cpp_init");
}

#[test]
fn renamed_ordered_lea_pairs_and_verifies() {
    let (ga, canonical, up, actual, audit) = renamed_fixture();
    let resolved = exports::resolve(&ga, &up, &canonical, &[audit]).unwrap();
    assert_eq!(resolved.identity.strategy, Strategy::OrderedLea);
    assert_eq!(resolved.identity.export_count, 234);
    assert_eq!(resolved.identity.unique_rva_count, 234);
    assert_eq!(resolved.identity.string_count, 234);
    assert_eq!(resolved.identity.unique_string_count, 234);
    assert_eq!(resolved.identity.reference_count, 234);
    assert_eq!(resolved.identity.unique_reference_count, 234);
    assert_eq!(resolved.mapping["il2cpp_init"].actual, actual[0]);
    assert_eq!(
        resolved.mapping["il2cpp_unity_set_android_network_up_state_func"].actual,
        actual[233]
    );
}

#[test]
fn equal_length_reorder_is_rejected_by_pairing_digest() {
    let (ga, canonical, _up, actual, _audit) = renamed_fixture();
    let mut swapped = actual.clone();
    swapped.swap(10, 11);
    let up = build_up(&swapped);
    let audit = audit_for(&ga, &up, &canonical, Strategy::OrderedLea, &actual);
    let err = exports::resolve(&ga, &up, &canonical, &[audit]).unwrap_err();
    assert!(matches!(err, ResolveError::PairingDigestMismatch { .. }), "{err:?}");
    assert!(err.to_string().contains("digest"));
}

#[test]
fn unknown_build_and_count_mismatches_fail_closed() {
    let (ga, canonical, up, _actual, audit) = renamed_fixture();
    assert_eq!(
        exports::resolve(&ga, &up, &canonical, &[]).unwrap_err(),
        ResolveError::BuildUnknown
    );
    let wrong_exports = audit_for(&ga, &up, &canonical, Strategy::OrderedLea, &_actual);
    let mut wrong_exports = wrong_exports;
    wrong_exports.export_count = 251;
    assert_eq!(
        exports::resolve(&ga, &up, &canonical, &[wrong_exports]).unwrap_err(),
        ResolveError::ExportCountMismatch {
            expected: 251,
            actual: 234
        }
    );
    let mut wrong_rva = audit;
    wrong_rva.unique_rva_count = 224;
    assert_eq!(
        exports::resolve(&ga, &up, &canonical, &[wrong_rva]).unwrap_err(),
        ResolveError::UniqueRvaMismatch {
            expected: 224,
            actual: 234
        }
    );
}

#[test]
fn structural_reference_errors_are_specific() {
    let (ga, canonical, _up, actual, _audit) = renamed_fixture();

    let mut bad = actual.clone();
    bad[233] = actual[0].clone();
    let up = build_up(&bad);
    let audit = audit_for(&ga, &up, &canonical, Strategy::OrderedLea, &actual);
    let err = exports::resolve(&ga, &up, &canonical, &[audit]).unwrap_err();
    assert!(matches!(err, ResolveError::DuplicateReference { .. }), "{err:?}");

    let up = build_up(&actual[..233]);
    let audit = audit_for(&ga, &up, &canonical, Strategy::OrderedLea, &actual);
    let err = exports::resolve(&ga, &up, &canonical, &[audit]).unwrap_err();
    assert!(matches!(err, ResolveError::MissingReference { .. }), "{err:?}");

    let mut twice = actual.clone();
    twice.extend(actual.iter().cloned());
    let up = build_up(&twice);
    let audit = audit_for(&ga, &up, &canonical, Strategy::OrderedLea, &actual);
    let err = exports::resolve(&ga, &up, &canonical, &[audit]).unwrap_err();
    assert!(matches!(err, ResolveError::MultipleCandidates { .. }), "{err:?}");

    let mut exports: Vec<String> = actual.clone();
    exports.push("symExtra".into());
    let ga_extra = build_pe(&[], &[], Some(&ga_exports(&exports)));
    let mut refs = actual.clone();
    refs.push("symExtra".into());
    let up = build_up(&refs);
    let audit = audit_for(&ga_extra, &up, &canonical, Strategy::OrderedLea, &actual);
    let err = exports::resolve(&ga_extra, &up, &canonical, &[audit]).unwrap_err();
    assert!(matches!(err, ResolveError::ReferenceOutOfBounds { .. }), "{err:?}");
}

#[test]
fn mixed_and_forwarded_tables_are_rejected() {
    let canonical = exports::canonical_names().unwrap();
    let mut names = canonical.clone();
    for item in names.iter_mut().skip(100) {
        *item = format!("ren_{item}");
    }
    let ga = build_pe(&[], &[], Some(&ga_exports(&names)));
    let up = build_pe(&[], &[], None);
    let err = exports::resolve(&ga, &up, &canonical, &[]).unwrap_err();
    assert!(matches!(
        err,
        ResolveError::MixedStandard {
            direct: 100,
            total: 234
        }
    ));

    // Forwarded canonical export with no direct canonical names.
    let mut list: Vec<(String, Target)> = (0..234).map(|i| (obfuscated(i), Target::Rva(TEXT_RVA))).collect();
    list[0] = ("il2cpp_init".into(), Target::Forward("KERNEL32.Sleep".into()));
    let ga = build_pe(&[], &[], Some(&list));
    let err = exports::resolve(&ga, &up, &canonical, &[]).unwrap_err();
    assert_eq!(err, ResolveError::ForwardedCanonical("il2cpp_init".into()));
}

#[test]
fn invalid_images_and_duplicate_exports_are_rejected_without_panics() {
    let canonical = exports::canonical_names().unwrap();
    let ga = build_pe(&[], &[], Some(&ga_exports(&canonical)));
    let up = build_pe(&[], &[], None);
    for bad in [b"MZ".as_slice(), b"not a pe".as_slice(), &ga[..ga.len() / 2]] {
        let err = exports::resolve(bad, &up, &canonical, &[]).unwrap_err();
        assert!(matches!(err, ResolveError::InvalidImage(_)), "{err:?}");
    }
    let err = exports::resolve(&ga, b"garbage", &canonical, &[]).unwrap_err();
    assert!(matches!(err, ResolveError::InvalidImage(_)), "{err:?}");

    let mut dup = ga_exports(&canonical);
    dup[1].0 = dup[0].0.clone();
    let dup_ga = build_pe(&[], &[], Some(&dup));
    assert!(matches!(
        PeImage::parse(&dup_ga),
        Err(PeError::DuplicateExport(_))
    ));
}

#[test]
fn pe_parser_validates_exports() {
    let canonical = exports::canonical_names().unwrap();
    let ga = build_pe(&[], &[], Some(&ga_exports(&canonical)));
    let image = PeImage::parse(&ga).unwrap();
    assert_eq!(image.exports.len(), 234);
    assert_eq!(image.unique_function_rvas(), 234);
    assert!(image.export("il2cpp_init").is_some());
    assert!(image.is_executable_rva(TEXT_RVA));
    assert_eq!(image.offset_to_rva(0x400), Some(TEXT_RVA));
}

#[test]
fn bind_fails_in_process_without_game_modules() {
    // The test host does not load GameAssembly.dll/UnityPlayer.dll.
    assert!(matches!(bind(), Err(Error::RuntimeUnavailable)));
    let unbound = Unbound;
    assert_eq!(
        unbound.wait_ready(Duration::ZERO).unwrap_err().code(),
        "runtime_unavailable"
    );
    assert_eq!(unbound.build(), Err(Error::RuntimeUnavailable));
    assert_eq!(unbound.class("", "Test"), Err(Error::RuntimeUnavailable));
    let class = Class(NonZeroUsize::MIN);
    assert_eq!(
        unbound.method(class, "test", &[], Type::Void),
        Err(Error::RuntimeUnavailable)
    );
    assert_eq!(unbound.field(class, "n"), Err(Error::RuntimeUnavailable));
    assert_eq!(
        unbound.method_by_arity(class, "test", 2, None),
        Err(Error::Unsupported)
    );
    assert_eq!(
        members::resolve(&unbound, "", "Test"),
        Err(Error::RuntimeUnavailable)
    );
}

#[test]
fn sha256_known_game_digest_shape() {
    let canonical = exports::canonical_names().unwrap();
    assert_eq!(exports::parse_canonical("il2cpp_a\nil2cpp_b\n").unwrap().len(), 2);
    assert!(exports::parse_canonical("bad name\n").is_err());
    assert!(exports::parse_canonical("il2cpp_a\nil2cpp_a\n").is_err());
    assert!(exports::parse_canonical("").is_err());
    assert_eq!(canonical.len(), 234);
}

mod bound_pure {
    use super::super::bound::*;
    use crate::runtime::*;
    use std::num::NonZeroUsize;

    #[test]
    fn parse_hex_and_normalize_are_strict() {
        assert_eq!(
            parse_hex32("b3ceb74b9b349d691272f5b8456aac02eaea2859c9dd50c7720bac4905ea59a1")
                .unwrap()[0],
            0xb3
        );
        assert!(parse_hex32("zz").is_none());
        assert!(parse_hex32(&"0".repeat(63)).is_none());
        assert_eq!(normalize_assembly(" Assembly-CSharp.DLL "), "assembly-csharp");
    }

    #[test]
    fn handle_ids_are_nonzero_monotonic_and_never_reused() {
        let mut state = State::new();
        let a = state.alloc_id().unwrap();
        let b = state.alloc_id().unwrap();
        assert!(a != 0 && b > a);
        state.reset_domain(0x1000);
        let c = state.alloc_id().unwrap();
        assert!(c > b, "domain reset must not reuse stale handle ids");
        assert!(state.is_cleared());
    }

    #[test]
    fn object_handles_are_raw_addresses_and_zero_is_rejected() {
        let object = raw_object_handle(0x1234_5678_9abc).unwrap();
        assert_eq!(object.0.get(), 0x1234_5678_9abc);
        assert_eq!(raw_object_handle(0), Err(Error::InstanceType));
        // Value::Object(Some(o)) carries the raw pointer as its handle value.
        let value = crate::runtime::Value::Object(Some(object));
        assert_eq!(value, crate::runtime::Value::Object(Some(Object(
            NonZeroUsize::new(0x1234_5678_9abc).unwrap()
        ))));
    }

    #[test]
    fn scalar_marshaling_is_bit_exact_and_type_checked() {
        let nan_bits = 0x7fc0_1234u32;
        let nan = f32::from_bits(nan_bits);
        let cases = [
            (ArgType::I8, crate::runtime::Value::I8(-5), (-5i64) as u64),
            (ArgType::I16, crate::runtime::Value::I16(-300), (-300i64) as u64),
            (ArgType::I32, crate::runtime::Value::I32(-70_000), (-70_000i64) as u64),
            (ArgType::I64, crate::runtime::Value::I64(i64::MIN), i64::MIN as u64),
            (ArgType::F32, crate::runtime::Value::F32(nan), u64::from(nan_bits)),
            (ArgType::Bool, crate::runtime::Value::Bool(true), 1),
            (ArgType::Pointer, crate::runtime::Value::Pointer(0xdead_beef), 0xdead_beef),
        ];
        for (ty, value, expected) in cases {
            let slot = encode_scalar_slot(ty, &value).unwrap().unwrap();
            assert_eq!(slot, expected, "{ty:?} {value:?}");
        }
        // Type mismatches are rejected before any write/call.
        assert_eq!(
            encode_scalar_slot(ArgType::Bool, &crate::runtime::Value::I8(1)),
            Err(Error::FieldType)
        );
        assert_eq!(
            encode_scalar_slot(ArgType::Bytes { size: 4 }, &crate::runtime::Value::Bytes(vec![0; 4])),
            Ok(None)
        );
        // Direct return decoding reads the right bank and keeps NaN bits.
        match decode_scalar_direct(ArgType::F32, [0, u64::from(nan_bits)]) {
            Some(crate::runtime::Value::F32(v)) => assert_eq!(v.to_bits(), nan_bits),
            other => panic!("unexpected f32 decode: {other:?}"),
        }
        assert_eq!(
            decode_scalar_direct(ArgType::I32, [u64::from((-7i32) as u32), 0]),
            Some(crate::runtime::Value::I32(-7))
        );
        assert_eq!(
            decode_scalar_direct(ArgType::I8, [0xff, 0]),
            Some(crate::runtime::Value::I8(-1))
        );
        assert_eq!(
            decode_scalar_direct(ArgType::Bool, [0x100, 0]),
            Some(crate::runtime::Value::Bool(false))
        );
        assert_eq!(decode_scalar_direct(ArgType::Void, [1, 0]), None);
        assert_eq!(decode_scalar_direct(ArgType::String, [1, 0]), None);
    }
}


#[test]
#[ignore = "reads the installed game files; run manually for build verification"]
fn local_game_exports_match_audit_record() {
    let dir = std::env::var("LCTA_GAME_DIR").unwrap_or_else(|_| {
        r"C:\Program Files (x86)\Steam\steamapps\common\Limbus Company".to_string()
    });
    let ga = std::fs::read(std::path::Path::new(&dir).join("GameAssembly.dll")).unwrap();
    let up = std::fs::read(std::path::Path::new(&dir).join("UnityPlayer.dll")).unwrap();
    let canonical = exports::canonical_names().unwrap();
    let resolved = exports::resolve(&ga, &up, &canonical, exports::audited_builds()).unwrap();
    assert_eq!(resolved.identity.strategy, Strategy::OrderedLea);
    assert_eq!(resolved.identity.export_count, 251);
    assert_eq!(resolved.identity.unique_rva_count, 224);
    assert_eq!(resolved.identity.canonical_count, 234);
    assert_eq!(resolved.identity.string_count, 234);
    assert_eq!(resolved.identity.unique_string_count, 234);
    assert_eq!(resolved.identity.reference_count, 234);
    assert_eq!(resolved.identity.unique_reference_count, 234);
    assert_eq!(
        resolved.identity.pairing_digest,
        "dced45fba7f3c175435e99cc1e921cb780567a41a18679d9ea58bac1a8f32801"
    );
    assert_eq!(resolved.mapping["il2cpp_init"].actual, "FyWSocdAKlZ");
    assert_eq!(resolved.mapping["il2cpp_domain_get"].actual, "UQTIvwJLJho");
    assert!(resolved.mapping.len() == 234);
}

#[test]
fn unready_bound_rejects_every_operation_before_init() {
    let bound = super::bound::test_unready_bound();
        assert_eq!(bound.wait_ready(Duration::ZERO), Err(Error::InitTimeout));
        assert_eq!(bound.build(), Err(Error::RuntimeUnavailable));
        assert_eq!(bound.class("Server", "ReqPacket_X"), Err(Error::RuntimeUnavailable));
        let class = Class(NonZeroUsize::MIN);
        let method = Method(NonZeroUsize::MIN);
        let field = Field(NonZeroUsize::MIN);
        let object = super::bound::raw_object_handle(0x1000).unwrap();
        assert_eq!(
            bound.method(class, "m", &[], Type::Void),
            Err(Error::RuntimeUnavailable)
        );
        assert_eq!(
            bound.method_by_arity(class, ".ctor", 0, None),
            Err(Error::RuntimeUnavailable)
        );
        assert_eq!(bound.field(class, "f"), Err(Error::RuntimeUnavailable));
        assert!(matches!(
            bound.target(method),
            Err(Error::RuntimeUnavailable)
        ));
        assert_eq!(
            bound.read(Slot {
                field,
                on: Receiver::Static
            }),
            Err(Error::RuntimeUnavailable)
        );
        assert_eq!(
            bound.write(Slot {
                field,
                on: Receiver::Static
            }, &Value::I32(1)),
            Err(Error::RuntimeUnavailable)
        );
        assert_eq!(
            bound.compare_exchange(
                Slot {
                    field,
                    on: Receiver::Static
                },
                &Value::I32(1),
                &Value::I32(2)
            ),
            Err(Error::RuntimeUnavailable)
        );
        assert_eq!(bound.is_instance(object, class), Err(Error::RuntimeUnavailable));
        assert_eq!(bound.read_string(object), Err(Error::RuntimeUnavailable));
        assert_eq!(bound.new_string("x"), Err(Error::RuntimeUnavailable));
        assert_eq!(bound.new_object(class.clone()), Err(Error::RuntimeUnavailable));
        assert_eq!(
            bound.len(Collection::Array(object.clone())),
            Err(Error::RuntimeUnavailable)
        );
        assert_eq!(
            bound.element(Collection::List(object.clone()), 0),
            Err(Error::RuntimeUnavailable)
        );
        assert_eq!(
            bound.call(method, Receiver::Static, &[], CallMode::Invoke),
            Err(Error::RuntimeUnavailable)
        );
        // Non-zero timeout also fails once the deadline passes (init never runs).
        assert_eq!(
            bound.wait_ready(Duration::from_millis(2)),
            Err(Error::InitTimeout)
        );
}
