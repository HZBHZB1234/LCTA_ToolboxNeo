use super::*;
fn plan() -> Change {
    Some([
        Some("172.64.159.111".parse().unwrap()),
        Some("18.245.31.11".parse().unwrap()),
        Some("18.154.144.127".parse().unwrap()),
    ])
}
#[test]
fn replace_and_remove_only_managed_blocks() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let file = tmp.path().join("hosts");
    let orig = b"\xef\xbb\xbf# local\r\n127.0.0.1\tlocalhost\r\n192.168.1.12 test.local";
    fs::write(&file, orig)?;
    assert!(replace(&file, plan(), &digest(orig))?);
    let after = fs::read(&file)?;
    let (current, without) = edit(&after, None)?;
    assert_eq!(current.len(), 5);
    assert_eq!(without, orig);
    assert!(!replace(&file, plan(), &digest(&after))?);
    let update = Some([None, None, Some("18.154.144.128".parse()?)]);
    assert!(replace(&file, update, &digest(&after))?);
    assert!(replace(&file, None, &digest(&after)).is_err());
    let changed = fs::read(&file)?;
    let (current, without) = edit(&changed, None)?;
    assert_eq!(current[APIS[0]].to_string(), "18.245.31.11");
    assert_eq!(current[APIS[1]].to_string(), "18.154.144.128");
    for domain in DOWNLOADS {
        assert_eq!(current[domain].to_string(), "172.64.159.111")
    }
    assert_eq!(without, orig);
    assert!(replace(&file, None, &digest(&changed))?);
    assert_eq!(fs::read(file)?, orig);
    Ok(())
}
#[test]
fn round_trip_different_encodings_and_line_endings() -> Result<()> {
    let raw = b"# \xd6\xd0\xce\xc4\n127.0.0.1 localhost\n";
    let utf16: Vec<u8> = "\u{feff}# 中文\r\n"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    for bytes in [&raw[..], &utf16, b"", b"one line without trailing newline"] {
        let (_, written) = edit(bytes, plan())?;
        assert_eq!(edit(&written, None)?.1, bytes);
    }
    Ok(())
}
#[test]
fn malformed_conflicting_or_unrelated_entries_are_safe() {
    for value in [
        START[0].to_string(),
        END[0].to_string(),
        format!("{}\n{}\n", START[0], END[1]),
        format!("{}\n127.0.0.1 another.site\n{}\n", START[0], END[0]),
        format!("{}\n{}\n{}\n{}\n", START[0], END[0], START[0], END[0]),
    ] {
        assert!(edit(value.as_bytes(), None).is_err());
        assert!(edit(value.as_bytes(), plan()).is_err());
    }
    let outside = b"1.2.3.4 download.LIMBUSCOMPANYCDN.org # pinned\n";
    assert!(edit(outside, plan()).is_err());
    assert_eq!(edit(outside, None).unwrap().1, outside);
}
#[test]
fn helper_protocol_has_no_path_or_domain_arguments() {
    let expected = digest(b"sample");
    for op in [None, plan()] {
        let args: Vec<_> = params(op, &expected)
            .split_whitespace()
            .skip(1)
            .map(String::from)
            .collect();
        assert_eq!(parse_args(&args).unwrap(), (op, expected.as_str()));
    }
    for forbidden in [
        "- - -",
        "127.0.0.1 - -",
        "1.1.1.1 - -",
        "- 192.168.2.2 -",
        "remove extra",
        "- - example.com",
        "- - ../../hosts",
    ] {
        let args: Vec<_> = format!("{expected} {forbidden}")
            .split_whitespace()
            .map(String::from)
            .collect();
        assert!(parse_args(&args).is_err());
    }
}
