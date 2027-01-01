use super::*;
use std::io::Write;
use zip::{write::SimpleFileOptions, ZipWriter};

fn entry(path: &str, body: &[u8]) -> Entry {
    Entry {
        relative: path.into(),
        expected: Fingerprint::of(body),
    }
}
fn archive(path: &Path, entries: &[(&str, &[u8])]) -> Result<()> {
    let mut z = ZipWriter::new(fs::File::create(path)?);
    for (name, bytes) in entries {
        z.start_file(*name, SimpleFileOptions::default())?;
        z.write_all(bytes)?;
    }
    z.finish()?;
    Ok(())
}
fn available() -> Result<()> {
    Ok(())
}

#[test]
fn manifest_paths_and_limits() {
    let f = json!({"Hash":"99914B932BD37A50B983C5E7C90AE93B","Size":2});
    let patch = |key: &str| serde_json::to_vec(&json!({"Files":{(key):f}})).unwrap();
    assert_eq!(
        parse(&patch(&format!("{PREFIX}kr/StoryData/KR_A.json"))).unwrap()[0]
            .expected
            .hash,
        "99914b932bd37a50b983c5e7c90ae93b"
    );
    for rel in [
        "../lang/c.json",
        "/test.json",
        "kr/./t.json",
        "en/NUL.json",
        "kr\\test.json",
        "en/test.dll",
        "a:b.json",
        "en/foo?bar.json",
        "en//x.json",
    ] {
        assert!(parse(&patch(&format!("{PREFIX}{rel}"))).is_err(), "{rel}");
    }
    assert!(parse(&patch("other.json")).is_err());
    let duplicate =
        json!({"Files":{(format!("{PREFIX}en/x.json")):f,(format!("{PREFIX}en/X.json")):f}});
    assert!(parse(&serde_json::to_vec(&duplicate).unwrap()).is_err());
    assert!(parse(br#"{"Files":{}}"#).is_err());
    assert!(parse(
        br#"{"Files":{"Assets/Resources_moved/Localize/a.json":{"Hash":"abc","Size":2}}}"#
    )
    .is_err());
}

#[test]
fn changed_missing_shared_and_unchanged() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("Localize");
    let job = Job::default();
    let entries = [
        entry("kr/sub/KR_A.json", b"[2]"),
        entry("en/EN_A.json", b"[]"),
        entry("jp/JP_A.json", b"{}"),
        entry("etc/VoiceTable.json", b"[42]"),
        entry(INDEX, b"[6]"),
    ];
    write(&dir.join("kr/sub/KR_A.json"), b"[1]")?;
    write(&dir.join("jp/JP_A.json"), b"{}")?;
    write(&dir.join("mine.json"), b"original")?;
    let changes = diff(&dir, &entries, &job)?;
    assert_eq!(changes.len(), 4);
    assert_eq!(changes.last().unwrap().entry.relative, INDEX);
    let stage = tempfile::tempdir_in(tmp.path())?;
    install::stage(
        &changes,
        stage.path(),
        tmp.path(),
        &job,
        |name, out| match name {
            "localize_kr.zip" => archive(
                out,
                &[
                    ("LocalizeTemp_kr/sub/KR_A.json", b"[2]"),
                    ("LocalizeTemp_kr/../../outside.json", b"[]"),
                ],
            ),
            "localize_en.zip" => archive(out, &[("LocalizeTemp_en/EN_A.json", b"[]")]),
            "etc/VoiceTable.json" => write(out, b"[42]"),
            INDEX => write(out, b"[6]"),
            _ => bail!("unexpected request {name}"),
        },
    )?;
    assert!(!dir.join(INDEX).exists());
    install::commit(&dir, &changes, stage, &job, available)?;
    assert!(diff(&dir, &entries, &job)?.is_empty());
    assert_eq!(fs::read(dir.join("mine.json"))?, b"original");
    assert!(!tmp.path().join("outside.json").exists());
    Ok(())
}

#[test]
fn corrupt_download_never_reaches_live_tree() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("Localize");
    let job = Job::default();
    let entries = [entry("en/EN_A.json", b"[2]"), entry(INDEX, b"[3]")];
    write(&dir.join("en/EN_A.json"), b"[1]")?;
    let changes = diff(&dir, &entries, &job)?;
    let stage = tempfile::tempdir_in(tmp.path())?;
    let err = install::stage(&changes, stage.path(), tmp.path(), &job, |_, out| {
        archive(out, &[("LocalizeTemp_en/EN_A.json", b"[0]")])
    });
    assert!(err.is_err());
    assert_eq!(fs::read(dir.join("en/EN_A.json"))?, b"[1]");
    assert!(!dir.join(INDEX).exists());
    Ok(())
}

#[test]
fn rollback_and_preserve_concurrent_edits() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("Localize");
    let job = Job::default();
    let entries = [
        entry("a.json", b"1"),
        entry("b.json", b"2"),
        entry(INDEX, b"3"),
    ];
    write(&dir.join("a.json"), b"0")?;
    let changes = diff(&dir, &entries, &job)?;
    let stage = tempfile::tempdir_in(tmp.path())?;
    install::stage(&changes, stage.path(), tmp.path(), &job, |name, out| {
        write(
            out,
            match name {
                "a.json" => b"1",
                "b.json" => b"2",
                _ => b"3",
            },
        )
    })?;
    write(&dir.join(INDEX), b"external")?;
    assert!(install::commit(&dir, &changes, stage, &job, available).is_err());
    assert_eq!(fs::read(dir.join("a.json"))?, b"0");
    assert!(!dir.join("b.json").exists());
    assert_eq!(fs::read(dir.join(INDEX))?, b"external");
    job.stop.store(true, Ordering::Relaxed);
    assert!(diff(&dir, &entries, &job).is_err());
    Ok(())
}

#[test]
fn workbench_opens_installed_originals_not_cached_zip_copies() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let c = Config {
        game: root.to_string_lossy().into_owned(),
        lang: "en".into(),
        ..Config::default()
    };
    fs::write(root.join("LimbusCompany.exe"), [])?;
    let data = root.join("LimbusCompany_Data");
    let raw = data.join("Assets/Resources_moved/Localize");
    for (locale, text) in [("en", "game"), ("kr", "한국어"), ("jp", "日本語")] {
        save(
            &raw.join(locale)
                .join(format!("{}_Skills.json", locale.to_uppercase())),
            &json!({"dataList":[{"id":1,"name":text}]}),
        )?;
    }
    save(&data.join("lang/config.json"), &json!({"lang":"Chinese"}))?;
    save(
        &root.join("cache/localize/old/en/EN_Skills.json"),
        &json!({"dataList":[{"id":1,"name":"stale"}]}),
    )?;
    let path = language_dir(&c)?.join("EN_Skills.json");
    assert_eq!(paths(&c)?.0, raw);
    assert_eq!(path, raw.join("en/EN_Skills.json"));
    let project = workbench::parse_with(&path, &c, &workbench::Dictionary::new(&c), false)?;
    assert_eq!(project.doc["dataList"][0]["name"], "game");
    assert_eq!(project.rows[0].kr, "한국어");
    assert_eq!(project.rows[0].jp, "日本語");
    Ok(())
}

/// Real CDN, private game copy. The optional file lists manifest-relative names
/// to alter only inside the copy, so an already patched machine can test repairs.
#[test]
#[ignore = "Read-only installed originals, real official language archives"]
fn online_copy() -> Result<()> {
    let live = Config {
        game: find_game(),
        ..Config::default()
    };
    let version_id = version(lang(&live)?.parent().unwrap())?;
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let game = root.join("isolated");
    let data = game.join("LimbusCompany_Data");
    fs::create_dir_all(root.join("temp"))?;
    fs::create_dir_all(&data)?;
    fs::write(game.join("LimbusCompany.exe"), [])?;
    fs::write(
        data.join("resources.assets"),
        format!("downloadcommon.limbuscompanycdn.org/{version_id}"),
    )?;
    let c = Config {
        game: game.display().to_string(),
        ..Config::default()
    };
    let job = Job::default();
    let dir = game_originals(&c)?;
    packages::copy_tree(&game_originals(&live)?, &dir, &job)?;
    let sentinel = data.join("lang/Chinese/keep.json");
    write(&sentinel, b"unchanged")?;
    if let Some(list) = std::env::var_os("NEO_LOCALIZE_FIXTURE") {
        let manifest = manifest(
            &network::resource_client(false)?,
            &format!("https://downloadcommon.limbuscompanycdn.org/{version_id}"),
            &job,
        )?;
        for rel in fs::read_to_string(list)?.lines() {
            ensure!(
                manifest.iter().any(|e| e.relative == rel),
                "not in official manifest: {rel}"
            );
            let path = dir.join(rel);
            if rel.ends_with("_AbnormalityGuideBookUI.json") {
                if path.is_file() {
                    fs::remove_file(path)?
                }
            } else {
                write(&path, b"{}")?;
            }
        }
    }
    let scan = sync(root, &c, &job, false, available)?;
    println!("scan {scan}");
    let first = sync(root, &c, &job, true, available)?;
    println!("first {first}");
    assert_eq!(first["written"], scan["missing"]);
    let second = sync(root, &c, &job, true, available)?;
    println!("second {second}");
    assert_eq!(second["written"], 0);
    assert_eq!(second["received"], 0);
    assert_eq!(fs::read(sentinel)?, b"unchanged");
    assert!(!root.join("cache/localize").exists());
    Ok(())
}
