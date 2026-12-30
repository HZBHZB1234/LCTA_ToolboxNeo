use super::*;
use std::io::{Read, Write};
fn fixture() -> Result<tempfile::TempDir> {
    let t = tempfile::tempdir()?;
    for d in [
        "temp",
        "translations",
        "database",
        "logs",
        "packages",
        "fonts",
    ] {
        fs::create_dir_all(t.path().join(d))?
    }
    Ok(t)
}
#[test]
fn local_model_and_memory() -> Result<()> {
    let t = fixture()?;
    let root = t.path();
    let socket = std::net::TcpListener::bind("127.0.0.1:0")?;
    let c = Config {
        endpoint: format!("http://{}/v1", socket.local_addr()?),
        model: "mock".into(),
        input_rate: 1.0,
        output_rate: 2.0,
        game: String::new(),
        ..Default::default()
    };
    let worker = std::thread::spawn(move || {
        let (mut conn, _) = socket.accept().unwrap();
        let mut raw = vec![0; 16384];
        let mut offset = 0;
        loop {
            let n = conn.read(&mut raw[offset..]).unwrap();
            if n == 0 {
                break;
            }
            offset += n;
            let s = String::from_utf8_lossy(&raw[..offset]);
            if let Some((_, payload)) = s.split_once("\r\n\r\n") {
                if serde_json::from_str::<Value>(payload).is_ok() {
                    break;
                }
            }
        }
        let body = String::from_utf8_lossy(&raw[..offset]);
        assert!(body.contains("POST /v1/chat/completions"));
        assert!(body.contains("Enter"));
        let data =
            json!({"usage":{"prompt_tokens":100,"completion_tokens":20},"choices":[{"message":{"content":"{\"items\":[{\"id\":0,\"cn\":\"进入\"}]}"}}]})
                .to_string();
        write!(conn,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{}",data.len(),data).unwrap();
    });
    let input = root.join("EN_UI.json");
    let doc = json!({"dataList":[{"id":1,"text":"Enter","other":777}]});
    save(&input, &doc)?;
    workbench::from_path(root, &input, &c)?;
    let result = workbench::translate(root, &c, &Job::default(), true, None)?;
    worker.join().unwrap();
    let cost = db(root)?.query_row("SELECT estimate FROM usage_log", [], |r| r.get::<_, f64>(0))?;
    assert!((cost - 0.00014).abs() < 1e-10);
    assert_eq!(result["rows"][0]["cn"], "进入");
    workbench::export(root)?;
    assert_eq!(
        read(&root.join("translations/output/UI.json"))?["dataList"][0]["other"],
        777
    );
    assert_eq!(read(&input)?, doc);
    workbench::from_path(root, &input, &c)?;
    let cached = workbench::translate(root, &c, &Job::default(), false, None)?;
    assert_eq!(cached["rows"][0]["method"], "记忆");
    Ok(())
}
#[test]
fn interrupted() -> Result<()> {
    let t = fixture()?;
    let root = t.path();
    let j = Job::default();
    let f = root.join("EN_UI.json");
    save(&f, &json!({"dataList":[{"id":1,"text":"Enter"}]}))?;
    let c = Config::default();
    workbench::from_path(root, &f, &c)?;
    j.stop.store(true, Ordering::Relaxed);
    assert!(workbench::translate(root, &c, &j, true, None).is_err());
    assert!(workbench::export(root).is_err());
    Ok(())
}
#[test]
fn sample_validation() -> Result<()> {
    let t = fixture()?;
    let p = workbench::demo(t.path())?;
    assert_eq!(p.rows.len(), 6);
    for u in p.rows {
        assert!(u.issues.is_empty(), "{:?}", u)
    }
    assert!(workbench::export(t.path()).is_err());
    Ok(())
}
#[test]
#[ignore = "Local installation required, read-only"]
fn corpus() -> Result<()> {
    let c = Config::default();
    let root = lang(&c)?
        .parent()
        .unwrap()
        .join("Assets/Resources_moved/Localize");
    let t = fixture()?;
    let dict = workbench::Dictionary::new(&c);
    let mut counts = [0usize; 5];
    for f in fs::read_dir(root.join("kr"))?.flatten().filter(|e| {
        e.file_name().to_string_lossy().starts_with("KR_Skills")
            && e.path().extension().is_some_and(|x| x == "json")
    }) {
        let d = read(&f.path())?;
        if !d["dataList"].is_array() {
            continue;
        }
        if d["dataList"].as_array().unwrap().is_empty() {
            continue;
        }
        let p = match workbench::parse(t.path(), &f.path(), &c, &dict) {
            Ok(p) => p,
            Err(e) => {
                println!("skip {e}");
                continue;
            }
        };
        counts[0] += 1;
        for u in &p.rows {
            counts[1] += 1;
            counts[2] += usize::from(!u.en.is_empty() && !u.jp.is_empty());
            if let Some(text) = neo_translation::rule(u) {
                counts[3] += 1;
                if neo_translation::validate(u, &text, &p.dict).is_empty() {
                    counts[4] += 1
                }
            }
        }
    }
    println!("files,rows,aligned,generated,valid: {counts:?}");
    assert!(counts[4] > 0);
    Ok(())
}

#[test]
#[ignore = "Requires local archive and game data"]
fn local_import() -> Result<()> {
    let t = fixture()?;
    let root = t.path();
    let j = Job::default();
    let archive = std::env::var_os("NEO_SAMPLE_ZIP").context("missing fixture")?;
    let id = packages::import(root, Path::new(&archive), "packages", None, &j)?;
    let path = root.join("packages").join(id["id"].as_str().unwrap());
    ensure!(
        path.join("BattleKeywords.json").is_file(),
        "Wrong language root"
    );
    println!("package files {}", packages::files(&path).count());
    let cfg = Config::default();
    let snapshot = gaps::scan(root, &cfg, &j)?;
    println!(
        "missing {} across {} files, skipped {}",
        snapshot["count"],
        snapshot["files"].as_array().unwrap().len(),
        snapshot["skipped"]
    );
    Ok(())
}

#[test]
fn complete_pack_and_scoped_exports() -> Result<()> {
    let t = fixture()?;
    let root = t.path();
    let c = Config {
        game: root.display().to_string(),
        ..Default::default()
    };
    fs::write(root.join("LimbusCompany.exe"), [])?;
    let language = root.join("LimbusCompany_Data/lang");
    save(&language.join("config.json"), &json!({"lang":"LLC_zh-CN"}))?;
    save(
        &language.join("LLC_zh-CN/Extra.json"),
        &json!({"dataList":[{"id":2,"name":"旧版内容"}]}),
    )?;
    let payload = json!({"dataList":[{"id":7,"name":"维护者译文","raw":true}]});
    save(&root.join("packages/LCTAAU/Skills.json"), &payload)?;
    let j = Job::default();
    packages::install(root, &c, "LCTAAU", &j)?;
    let path = language.join(packages::active(&c));
    assert_eq!(read(&path.join("Skills.json"))?, payload);
    assert!(!path.join("Extra.json").exists());
    save(&root.join("translations/output/Extra.json"), &payload)?;
    save(&root.join("translations/output/UI.json"), &payload)?;
    workbench::publish(root, &["UI.json".into()])?;
    packages::install(root, &c, "@translation", &j)?;
    let path = language.join(packages::active(&c));
    assert_eq!(read(&path.join("UI.json"))?, payload);
    assert!(!path.join("Extra.json").exists());
    let mut fancy = c.clone();
    fancy.highlight = true;
    packages::install(root, &fancy, "@enhance", &j)?;
    packages::install(root, &c, "@enhance", &j)?;
    assert_eq!(
        read(&language.join(packages::active(&c)).join("Skills.json"))?,
        payload
    );
    Ok(())
}
#[test]
#[ignore = "published packages; sandbox game only"]
fn published_packs() -> Result<()> {
    let t = fixture()?;
    let root = t.path();
    fs::write(root.join("LimbusCompany.exe"), [])?;
    fs::create_dir_all(root.join("LimbusCompany_Data/lang"))?;
    let c = Config {
        game: root.display().to_string(),
        ..Default::default()
    };
    let j = Job::default();
    for au in [true, false] {
        let result = network::github(root, &c, au, &j)?;
        let id = result["id"].as_str().unwrap();
        println!("imported {id}");
        network::ensure_font(root, &c, id, &j)?;
        packages::install(root, &c, id, &j)?;
        let dst = lang(&c)?.join(packages::active(&c));
        assert!(dst.join("Font").exists());
        assert_eq!(
            fs::read(dst.join("BattleKeywords.json"))?,
            fs::read(root.join("packages").join(id).join("BattleKeywords.json"))?
        );
    }
    Ok(())
}

#[test]
fn increment_to_activation() -> Result<()> {
    let t = fixture()?;
    let root = t.path();
    fs::create_dir_all(root.join("game/LimbusCompany_Data"))?;
    fs::write(root.join("game/LimbusCompany.exe"), [])?;
    let socket = std::net::TcpListener::bind("127.0.0.1:0")?;
    let c = Config {
        game: root.join("game").display().to_string(),
        endpoint: format!("http://{}/v1", socket.local_addr()?),
        model: "mock".into(),
        mode: "quick".into(),
        timeout: 10,
        ..Default::default()
    };
    let dir = lang(&c)?;
    let active = dir.join("Local");
    save(&dir.join("config.json"), &json!({"lang":"Local"}))?;
    let original =
        json!({"dataList":[{"id":9,"text":"额外条目"},{"id":1,"text":"保留","localOnly":123}]});
    save(&active.join("UI.json"), &original)?;
    save(
        &active.join("Keep.json"),
        &json!({"dataList":[{"id":4,"text":"完整"}]}),
    )?;
    save(
        &dir.parent()
            .unwrap()
            .join("Assets/Resources_moved/Localize/kr/KR_UI.json"),
        &json!({"dataList":[{"id":1,"text":"기존"},{"id":2,"text":"입장"}]}),
    )?;
    let j = Job::default();
    assert_eq!(gaps::scan(root, &c, &j)?["count"], 1);
    let worker = std::thread::spawn(move || {
        let (mut conn, _) = socket.accept().unwrap();
        let mut raw = Vec::new();
        loop {
            let mut buf = [0; 4096];
            let n = conn.read(&mut buf).unwrap();
            if n == 0 {
                break;
            }
            raw.extend_from_slice(&buf[..n]);
            if let Some((_, body)) = String::from_utf8_lossy(&raw).split_once("\r\n\r\n") {
                if serde_json::from_str::<Value>(body).is_ok() {
                    break;
                }
            }
        }
        let data =
            json!({"choices":[{"message":{"content":"{\"items\":[{\"id\":0,\"cn\":\"进入\"}]}"}}]})
                .to_string();
        write!(conn,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",data.len(),data).unwrap();
    });
    let result = gaps::batch(root, &c, &json!({"files":["KR_UI.json"],"online":true}), &j)?;
    worker.join().unwrap();
    assert_eq!(result["batchResult"]["generated"], true);
    assert_eq!(packages::active(&c), "Local");
    let output = root
        .join("translations/bases")
        .join(gaps::generated(root, &c)?);
    let doc = read(&output.join("UI.json"))?;
    assert_eq!(doc["dataList"][0]["text"], "保留");
    assert_eq!(doc["dataList"][0]["localOnly"], 123);
    assert_eq!(doc["dataList"][1]["text"], "进入");
    assert_eq!(doc["dataList"][2]["text"], "额外条目");
    assert!(output.join("Keep.json").is_file());
    packages::install(root, &c, "@generated", &j)?;
    assert_ne!(packages::active(&c), "Local");
    assert!(gaps::generated(root, &c).is_err());
    assert_eq!(read(&active.join("UI.json"))?, original);
    packages::restore(root, &c)?;
    assert_eq!(packages::active(&c), "Local");
    Ok(())
}
