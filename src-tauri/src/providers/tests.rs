use super::*;
use std::io::{Read, Write};
use std::net::TcpListener;

fn fixture() -> Result<tempfile::TempDir> {
    let t = tempfile::tempdir()?;
    fs::create_dir(t.path().join("database"))?;
    Ok(t)
}
fn command(root: &Path, v: Value) -> Result<Value> {
    execute(root, &config(root)?, &v)
}
fn custom(endpoint: &str) -> Value {
    json!({"kind":"custom","name":"Test","model":"test-model","endpoint":endpoint})
}
fn api(status: &str, headers: &str, reply: &str) -> (String, std::thread::JoinHandle<String>) {
    let s = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}/v1", s.local_addr().unwrap());
    let res=format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{reply}",reply.len());
    let server = std::thread::spawn(move || {
        let (mut socket, _) = s.accept().unwrap();
        let mut data = Vec::new();
        let mut buf = [0; 8192];
        loop {
            let n = socket.read(&mut buf).unwrap();
            if n == 0 {
                break;
            }
            data.extend(&buf[..n]);
            let v = String::from_utf8_lossy(&data);
            if let Some((head, body)) = v.split_once("\r\n\r\n") {
                let len = head
                    .lines()
                    .find_map(|l| {
                        l.to_lowercase()
                            .strip_prefix("content-length: ")?
                            .parse::<usize>()
                            .ok()
                    })
                    .unwrap_or(0);
                if body.len() >= len {
                    break;
                }
            }
        }
        socket.write_all(res.as_bytes()).unwrap();
        String::from_utf8(data).unwrap()
    });
    (base, server)
}
#[test]
fn all_presets_and_custom() {
    assert_eq!(CATALOG.len(), 18);
    for t in CATALOG.iter() {
        let mut p = Profile {
            kind: t["id"].as_str().unwrap().into(),
            name: "demo".into(),
            model: "text".into(),
            protocol: t["protocol"].as_str().unwrap().into(),
            ..Default::default()
        };
        for value in
            std::iter::once(&t["endpoint"]).chain(t["regions"].as_object().unwrap().values())
        {
            p.endpoint = value.as_str().unwrap().into();
            validate(&mut p, true).unwrap();
            let mut c = Config::default();
            p.apply(&mut c);
            let url = wire::url(&c).unwrap();
            assert!(url.as_str().starts_with(&p.endpoint));
            assert_eq!(url.scheme(), "https");
            let h = wire::headers(&p.protocol, &p.kind, "", "test-only", false).unwrap();
            assert_eq!(h.contains_key("x-api-key"), p.kind == "anthropic");
            assert_eq!(h.contains_key("authorization"), p.kind != "anthropic");
            assert_eq!(h.contains_key("x-opencode-session"), p.kind == "go");
            for field in ["home", "key", "pricing"] {
                let url = reqwest::Url::parse(t[field].as_str().unwrap()).unwrap();
                assert_eq!(url.scheme(), "https");
                assert!(url.has_host());
            }
        }
        p.endpoint = "https://example.org/v1".into();
        assert!(validate(&mut p, true).is_err())
    }
    for input in [
        "http://example.org",
        "https://key@api.example.org",
        "https://example.org/?token=t",
        "file:///C:/demo",
        "https://example.org#token",
    ] {
        assert!(normalize(input).is_err())
    }
    assert_eq!(
        normalize(" https://example.org/v1/v1/chat/completions/// ").unwrap(),
        "https://example.org/v1"
    );
}
#[test]
fn distinct_accounts_and_binding() -> Result<()> {
    let t = fixture()?;
    let root = t.path();
    assert_eq!(view(root)?["accounts"], json!([]));
    for k in ["first-fixture", "second-fixture"] {
        command(
            root,
            json!({"op":"save","profile":custom("https://example.org/v1"),"secret":k}),
        )?;
    }
    let s = view(root)?;
    let mut first = s["accounts"][0].clone();
    let second = &s["accounts"][1];
    assert_ne!(first["id"], second["id"]);
    assert!(!s.to_string().contains("sealed"));
    assert!(!fs::read_to_string(path(root))?.contains("first-fixture"));
    let c = config(root)?;
    assert_eq!(key(root, &c)?, "first-fixture");
    command(root, json!({"op":"activate","id":second["id"]}))?;
    assert_eq!(key(root, &config(root)?)?, "second-fixture");
    first["endpoint"] = json!("https://other.example.org/v1");
    assert!(command(root, json!({"op":"save","profile":first})).is_err());
    assert!(command(root, json!({"op":"probe","profile":first})).is_err());
    command(root, json!({"op":"delete","id":second["id"]}))?;
    assert!(config(root)?.model.is_empty());
    assert_eq!(view(root)?["active"], "");
    assert_eq!(view(root)?["accounts"].as_array().unwrap().len(), 1);
    assert!(command(root, json!({"op":"test","id":first["id"]})).is_err());
    Ok(())
}
#[test]
fn migrate_once_and_keep_history() -> Result<()> {
    let t = fixture()?;
    let root = t.path();
    let conn = rusqlite::Connection::open(root.join("database/neo.db"))?;
    conn.execute_batch("CREATE TABLE usage_log(at INTEGER,model TEXT,prompt INTEGER,completion INTEGER,estimate REAL); INSERT INTO usage_log VALUES(5,'old',7,3,0.1)")?;
    let c = Config {
        model: "old".into(),
        endpoint: "https://api.deepseek.com/v1/".into(),
        timeout: 56,
        concurrency: 3,
        ..Default::default()
    };
    save(&root.join("config.json"), &c)?;
    write(
        &root.join("database/key.bin"),
        &crypt(
            &serde_json::to_vec(&json!({"endpoint":c.endpoint,"key":"legacy-fixture"}))?,
            true,
        )?,
    )?;
    for _ in 0..2 {
        let c = config(root)?;
        assert_eq!(key(root, &c)?, "legacy-fixture");
        assert_eq!(c.provider_kind, "deepseek");
        assert_eq!(c.timeout, 56);
        assert_eq!(c.concurrency, 3);
    }
    assert_eq!(view(root)?["accounts"].as_array().unwrap().len(), 1);
    let rows = usage(&db(root)?, &config(root)?)?.1;
    assert_eq!(rows[0]["provider"], "legacy");
    assert_eq!(rows[0]["input"], 7);
    command(root, json!({"op":"delete","id":"legacy"}))?;
    assert!(config(root)?.provider_id.is_empty());
    assert!(config(root)?.model.is_empty());
    Ok(())
}
#[test]
fn discovery_cache_and_favorites() -> Result<()> {
    let t = fixture()?;
    let root = t.path();
    let (url, s) = api(
        "200 OK",
        "",
        r#"{"data":[{"id":"a"},{"id":"a"},{"id":"bge-embedding"},{"id":"chat","context_length":32000,"supported_parameters":["reasoning","response_format"]}]}"#,
    );
    command(
        root,
        json!({"op":"save","profile":custom(&url),"secret":"test-value"}),
    )?;
    let id = view(root)?["active"].clone();
    let v = command(root, json!({"op":"refresh","id":id}))?;
    assert_eq!(v["models"].as_array().unwrap().len(), 3);
    assert_eq!(v["models"][1]["other"], true);
    assert_eq!(v["models"][2]["reasoning"], true);
    let raw = s.join().unwrap().to_ascii_lowercase();
    assert!(raw.starts_with("get /v1/models "));
    assert!(raw.contains("authorization: bearer test-value"));
    command(root, json!({"op":"favorite","id":id,"model":"a"}))?;
    command(root, json!({"op":"activate","id":id,"model":"manual"}))?;
    assert!(command(root, json!({"op":"refresh","id":id})).is_err());
    let p = &view(root)?["accounts"][0];
    assert_eq!(p["recent"][0], "manual");
    assert_eq!(p["favorites"][0], "a");
    assert_eq!(p["models"], v["models"]);
    Ok(())
}
#[test]
fn reject_redirect_and_sanitize_errors() -> Result<()> {
    for (code, headers) in [
        ("302 Found", "Location: https://example.org/\r\n"),
        ("401 Unauthorized", ""),
        ("429 Too Many Requests", ""),
    ] {
        let (url, server) = api(code, headers, "secret-only-error");
        let p = Profile {
            endpoint: url,
            ..Default::default()
        };
        let msg = models::discover(&p, "fixture-secret")
            .unwrap_err()
            .to_string();
        assert!(!msg.contains("secret") && msg.contains(&code[..3]));
        server.join().unwrap();
    }
    Ok(())
}
#[test]
fn both_protocols_sample_and_usage() -> Result<()> {
    let t = fixture()?;
    let root = t.path();
    for anth in [false, true] {
        let content = json!({"items":[{"id":0,"cn":"⟦T0⟧ 对目标施加2层[Laceration]"}]}).to_string();
        let body = if anth {
            json!({"type":"message","content":[{"type":"text","text":content}],"usage":{"input_tokens":91,"cache_read_input_tokens":9,"output_tokens":15}})
        } else {
            json!({"choices":[{"message":{"content":content}}],"usage":{"prompt_tokens":100,"completion_tokens":15,"completion_tokens_details":{"reasoning_tokens":5}}})
        };
        let (url, s) = api("200 OK", "", &body.to_string());
        let mut profile = custom(&url);
        if anth {
            profile["protocol"] = json!("anthropic")
        }
        profile["prices"] = json!({"test-model":{"input":1,"output":2,"currency":"CNY"}});
        command(
            root,
            json!({"op":"save","profile":profile,"secret":"abc-fixture","activate":true}),
        )?;
        let c = config(root)?;
        let result = command(
            root,
            json!({"op":"test","id":c.provider_id,"confirmed":true}),
        )?;
        let request = s.join().unwrap();
        assert_eq!(result["input"], 100);
        assert_eq!(result["output"], 15);
        assert!((result["cost"].as_f64().unwrap() - 0.00013).abs() < 1e-9);
        assert_eq!(result["issues"], json!([]));
        assert!(request.contains("⟦T0⟧"));
        if anth {
            assert!(request.starts_with("POST /v1/messages "));
            assert!(request.contains("x-api-key: abc-fixture"));
            assert!(!request.contains("authorization:"));
            assert!(request.contains("max_tokens"))
        } else {
            assert!(request.starts_with("POST /v1/chat/completions "));
        }
        let (v, _) = usage(&db(root)?, &c)?;
        assert_eq!(v["calls"], 1);
        assert_eq!(v["currency"], "CNY")
    }
    assert_eq!(usage(&db(root)?, &config(root)?)?.1.len(), 2);
    assert!(!root.join("translations/current.json").exists());
    Ok(())
}
#[test]
fn account_headers_and_modes() {
    let h = wire::headers("openai", "bailian", "ws1", "test", false).unwrap();
    assert_eq!(h["x-dashscope-workspace"], "ws1");
    let c = Config {
        provider_kind: "openrouter".into(),
        reasoning: "off".into(),
        ..Default::default()
    };
    assert_eq!(
        wire::adapt(&c, json!({}), false, false)["reasoning"]["effort"],
        "none"
    );
    let c = Config {
        provider_kind: "bailian".into(),
        model: "qwen".into(),
        ..c
    };
    assert_eq!(
        wire::adapt(&c, json!({}), false, false)["enable_thinking"],
        false
    );
    let c = Config {
        provider_kind: "deepseek".into(),
        model: "deepseek-v4-flash".into(),
        reasoning: "auto".into(),
        ..c
    };
    assert_eq!(
        wire::adapt(&c, json!({}), false, false)["thinking"]["type"],
        "disabled"
    );
    assert_eq!(
        wire::adapt(&c, json!({}), true, false)["reasoning_effort"],
        "low"
    );
}
#[test]
fn no_credentials_in_model_cache() -> Result<()> {
    let (url, server) = api(
        "200 OK",
        "",
        r#"{"data":[{"id":"test","name":"simulated-echo"}]}"#,
    );
    let p = Profile {
        endpoint: url,
        ..Default::default()
    };
    assert!(models::discover(&p, "simulated-echo").is_err());
    server.join().unwrap();
    Ok(())
}
#[test]
fn model_catalog_metadata() -> Result<()> {
    let m = models::parse(
        &json!({"data":[{"id":"text","pricing":{"prompt":"0.000001","completion":"0.000003"},"architecture":{"output_modalities":["text"]}},{"id":"img","architecture":{"output_modalities":["image"]}}]}),
        "openrouter",
    )?;
    assert_eq!(m[0].price.as_ref().unwrap().input, 1.0);
    assert_eq!(json!(m[1])["other"], true);
    let m = models::parse(
        &json!({"data":[{"id":"example","cost":{"text":{"input":{"price":0.12},"output":{"price":0.48}}}}]}),
        "zen",
    )?;
    assert_eq!(m[0].price.as_ref().unwrap().output, 0.48);
    assert!(models::parse(&json!({"error":"invalid"}), "custom").is_err());
    Ok(())
}

#[test]
fn routing_changes_as_a_unit() -> Result<()> {
    let t = fixture()?;
    let root = t.path();
    for id in 0..3 {
        command(
            root,
            json!({"op":"save","profile":custom(&format!("https://{id}.example.org/v1"))}),
        )?;
    }
    let items = view(root)?;
    let ids = items["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["id"].clone())
        .collect::<Vec<_>>();
    let route = |primary: usize, backups: Value| {
        command(
            root,
            json!({"op":"routing","id":ids[primary],"enabled":true,"backups":backups}),
        )
    };
    route(2, json!([ids[1], ids[0]]))?;
    let before = fs::read(path(root))?;
    assert!(route(1, json!([ids[1]])).is_err());
    assert!(route(1, json!([ids[2], ids[2]])).is_err());
    assert!(route(1, json!(["missing"])).is_err());
    assert_eq!(fs::read(path(root))?, before);
    let c = config(root)?;
    assert_eq!(c.provider_id, ids[2]);
    assert_eq!(c.routes[0].provider_id, ids[1]);
    assert_eq!(c.routes[1].provider_id, ids[0]);
    Ok(())
}

#[test]
fn parallel_is_explicit_and_preserves_profile_limits() -> Result<()> {
    let t = fixture()?;
    let root = t.path();
    for id in 0..2 {
        command(
            root,
            json!({"op":"save","profile":custom(&format!("https://{id}.example.org/v1"))}),
        )?;
    }
    let v = view(root)?;
    let one = &v["accounts"][0]["id"];
    let two = &v["accounts"][1]["id"];
    command(
        root,
        json!({"op":"fallback","enabled":true,"backups":[two]}),
    )?;
    assert!(!config(root)?.parallel);
    let mut args = json!({"op":"routing","id":one,"enabled":true,"parallel":true,"backups":[two],
        "settings":[{"id":one,"model":"model-a","concurrency":3},{"id":two,"model":"model-b","concurrency":0}]});
    assert!(command(root, args.clone()).is_err());
    assert_ne!(config(root)?.model, "model-a");
    args["settings"][1]["concurrency"] = json!(7);
    command(root, args)?;
    let c = config(root)?;
    assert!(c.parallel);
    assert_eq!((c.model.as_str(), c.concurrency), ("model-a", 3));
    assert_eq!(
        (c.routes[0].model.as_str(), c.routes[0].concurrency),
        ("model-b", 7)
    );
    command(root, json!({"op":"activate","id":two}))?;
    assert_eq!(config(root)?.routes[0].provider_id, *one);
    Ok(())
}
