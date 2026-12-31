use super::*;
use std::{
    io::{Read, Write},
    net::TcpListener,
    sync::atomic::AtomicUsize,
};
fn test_config() -> Result<(tempfile::TempDir, Config, TcpListener)> {
    let t = tempfile::tempdir()?;
    fs::create_dir(t.path().join("database"))?;
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let c = Config {
        game: String::new(),
        endpoint: format!("http://{}/v1", listener.local_addr()?),
        model: "mock".into(),
        mode: "quick".into(),
        concurrency: 8,
        ..Default::default()
    };
    Ok((t, c, listener))
}
fn sample(t: &Path, c: &Config, n: usize) -> Result<Project> {
    let path = t.join(format!("EN_UI{n}.json"));
    fs::write(&path, r#"{"dataList":[{"id":1,"text":"Open"}]}"#)?;
    parse_with(&path, c, &Dictionary::new(c), false)
}
#[test]
fn rolling_limits() {
    let mut l = Limits::default();
    let now = Instant::now();
    let c = Config {
        rpm: 2,
        tpm: 200,
        ..Default::default()
    };
    assert!(l.admit(&c, 150, now));
    assert!(!l.admit(&c, 60, now));
    l.account(now, Some(100));
    assert!(l.admit(&c, 60, now));
    assert!(!l.admit(&c, 1, now));
    assert!(l.admit(&c, 200, now + Duration::from_secs(60)));
}
#[test]
fn cancel_in_flight() -> Result<()> {
    let (t, c, s) = test_config()?;
    let j = Job::default();
    let p = sample(t.path(), &c, 0)?;
    let mut pool = Pool::new(&c)?;
    std::thread::scope(|scope| -> Result<()> {
        let handle = scope.spawn(|| process(t.path(), &c, &j, vec![p], true, None, &mut pool));
        let socket = s.accept()?.0;
        let now = Instant::now();
        j.stop.store(true, Ordering::Relaxed);
        j.wake.notify_one();
        while j.dispatching.load(Ordering::Acquire) && now.elapsed() < Duration::from_millis(500) {
            std::thread::sleep(Duration::from_millis(1));
        }
        let stopped = now.elapsed();
        assert!(handle.join().unwrap().is_err());
        println!(
            "cancel dispatch {stopped:?}, including final disk flush {:?}",
            now.elapsed()
        );
        assert!(stopped < Duration::from_millis(200));
        drop(socket);
        Ok(())
    })
}
fn serve(mut socket: std::net::TcpStream, delay: u64, status: u16, result: &str) -> Result<()> {
    let mut buf = vec![0; 65536];
    let mut offset = 0;
    loop {
        let n = socket.read(&mut buf[offset..])?;
        ensure!(n > 0, "early close");
        offset += n;
        if String::from_utf8_lossy(&buf[..offset])
            .split_once("\r\n\r\n")
            .is_some_and(|(_, body)| serde_json::from_str::<Value>(body).is_ok())
        {
            break;
        }
    }
    let body = json!({"choices":[{"message":{"content":result}}],"usage":{"total_tokens":300}})
        .to_string();
    std::thread::sleep(Duration::from_millis(delay));
    write!(socket,"HTTP/1.1 {status} Mock\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",body.len())?;
    Ok(())
}
const GOOD: &str = r#"{"items":[{"id":0,"cn":"打开"}]}"#;
#[test]
fn backoff_and_audit() -> Result<()> {
    let (t, mut c, s) = test_config()?;
    c.mode = "quality".into();
    let p = sample(t.path(), &c, 0)?;
    let mut pool = Pool::new(&c)?;
    let server = std::thread::spawn(move || -> Result<()> {
        for status in [429, 200, 200] {
            serve(s.accept()?.0, 5, status, GOOD)?
        }
        Ok(())
    });
    let result = process(
        t.path(),
        &c,
        &Job::default(),
        vec![p],
        true,
        None,
        &mut pool,
    )?;
    server.join().unwrap()?;
    assert_eq!(result[0].rows[0].method, "审校");
    Ok(())
}
#[test]
#[ignore = "fixed-latency local loopback load"]
fn saturation() -> Result<()> {
    const N: usize = 160;
    const DELAY: u64 = 300;
    let (t, c, s) = test_config()?;
    let j = Job::default();
    let peak = Arc::new(AtomicUsize::new(0));
    let high = peak.clone();
    // Exercise the same keep-alive behavior as a model gateway. One server worker per connection.
    let workers = c.concurrency;
    let server = std::thread::spawn(move || {
        let active = Arc::new(AtomicUsize::new(0));
        let mut threads = vec![];
        for _ in 0..workers {
            let mut socket = s.accept().unwrap().0;
            let a = active.clone();
            let p = high.clone();
            threads.push(std::thread::spawn(move||->Result<()>{
                socket.set_nodelay(true)?;
                socket.set_read_timeout(Some(Duration::from_secs(8)))?;
                let mut buf=[0u8;16384];
                let body=json!({"choices":[{"message":{"content":GOOD}}],"usage":{"total_tokens":300}}).to_string();
                let response=format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: keep-alive\r\nContent-Length: {}\r\n\r\n{body}",body.len());
                loop{
                    let mut offset=0;
                    loop{
                        let n=socket.read(&mut buf[offset..])?;if n==0{return Ok(())}
                        offset+=n;
                        if String::from_utf8_lossy(&buf[..offset]).split_once("\r\n\r\n").is_some_and(|(_,body)|serde_json::from_str::<Value>(body).is_ok()){break}
                    }
                    p.fetch_max(a.fetch_add(1,Ordering::SeqCst)+1,Ordering::SeqCst);
                    std::thread::sleep(Duration::from_millis(DELAY));
                    a.fetch_sub(1,Ordering::SeqCst);
                    socket.write_all(response.as_bytes())?;
                }
            }))
        }
        for worker in threads {
            worker.join().unwrap().unwrap()
        }
    });
    let start = Instant::now();
    let n = stream(
        t.path(),
        &c,
        &j,
        N,
        |i| Ok(Some(sample(t.path(), &c, i)?)),
        |rx| {
            let mut n = 0;
            for (_, p) in rx {
                assert_eq!(p.rows[0].cn, "打开");
                n += 1;
            }
            Ok(n)
        },
    )?;
    let elapsed = start.elapsed().as_secs_f64();
    server.join().unwrap();
    let ratio = (N as f64 * DELAY as f64 / 1000.) / (elapsed * c.concurrency as f64);
    println!("files={n} delay={DELAY}ms peak={} elapsed={elapsed:.3}s throughput={:.2}/s efficiency={:.2}%",peak.load(Ordering::Relaxed),n as f64/elapsed,ratio*100.);
    assert_eq!(peak.load(Ordering::Relaxed), c.concurrency);
    assert_eq!(n, N);
    assert!(ratio >= 0.95);
    Ok(())
}

#[test]
fn truncated_retry_preserves_order() -> Result<()> {
    let (t, c, s) = test_config()?;
    let path = t.path().join("EN_UI.json");
    save(
        &path,
        &json!({"dataList":[{"id":1,"text":"Open"},{"id":2,"text":"Close"}]}),
    )?;
    let p = parse(t.path(), &path, &c, &Dictionary::new(&c))?;
    let server = std::thread::spawn(move || -> Result<()> {
        serve(s.accept()?.0, 1, 200, "{")?;
        let mut tasks = vec![];
        for _ in 0..2 {
            let socket = s.accept()?.0;
            tasks.push(std::thread::spawn(move || -> Result<()> {
                let mut bytes = [0; 8192];
                let n = socket.peek(&mut bytes)?;
                if String::from_utf8_lossy(&bytes[..n]).contains("Open") {
                    serve(socket, 70, 200, GOOD)
                } else {
                    serve(socket, 1, 200, r#"{"items":[{"id":0,"cn":"关闭"}]}"#)
                }
            }));
        }
        for task in tasks {
            task.join().unwrap()?
        }
        Ok(())
    });
    let mut pool = Pool::new(&c)?;
    let r = process(
        t.path(),
        &c,
        &Job::default(),
        vec![p],
        true,
        None,
        &mut pool,
    )?;
    server.join().unwrap()?;
    assert_eq!(r[0].rows[0].cn, "打开");
    assert_eq!(r[0].rows[1].cn, "关闭");
    Ok(())
}

#[test]
fn scoped_model_options_and_local_ids() -> Result<()> {
    let (t, mut c, _) = test_config()?;
    let mut p = sample(t.path(), &c, 0)?;
    let mut second = p.rows[0].clone();
    second.en = "Gain 2 [Breath] Count next turn (max 4)".into();
    second.kind = "技能".into();
    p.rows.push(second);
    let generic = payload(&c, &p, &[1], Pass::Draft);
    assert!(generic.get("thinking").is_none() && generic.get("reasoning_effort").is_none());
    c.endpoint = "https://opencode.ai/inference/go/openai/v1".into();
    c.model = "deepseek-v4.1-flash".into();
    c.mode = "standard".into();
    let first = payload(&c, &p, &[1], Pass::Draft);
    assert_eq!(first["thinking"]["type"], "disabled");
    assert_eq!(
        payload(&c, &p, &[1], Pass::Review)["reasoning_effort"],
        "low"
    );
    let doc: Value = serde_json::from_str(first["messages"][1]["content"].as_str().unwrap())?;
    assert_eq!(doc["items"][0]["id"], 0);
    assert_eq!(doc["items"][0]["slots"]["⟦T0⟧"], "[Breath]");
    let reply = json!({"choices":[{"message":{"content":GOOD}}]});
    assert_eq!(
        decode(&reply, &[1], Pass::Draft)?[&1],
        Answer::Fix("打开".into())
    );
    assert!(decode(&reply, &[0, 1], Pass::Draft).is_err());
    c.endpoint = "https://opencode.ai.example.org/inference/go/openai/v1".into();
    assert!(!go(&c));
    Ok(())
}

#[test]
fn one_target_per_job_and_no_key_in_results() -> Result<()> {
    let (t, mut c, _) = test_config()?;
    c.endpoint = "https://opencode.ai/inference/go/openai/v1".into();
    let mut target = Target::open(t.path(), &c)?;
    assert!(target.auth.contains_key("x-opencode-session"));
    target.check(&c)?;
    c.model = "replacement".into();
    assert!(target.check(&c).is_err());
    c.model = target.model.clone();
    c.provider_id = "second".into();
    assert!(target.check(&c).is_err());
    for protocol in ["anthropic", "openai"] {
        target.auth = wire::headers(protocol, "custom", "", "example-credential", false)?;
        assert!(target.echoes_key("echo: example-credential"));
        assert!(!target.echoes_key("正常返回"));
    }
    Ok(())
}

#[test]
fn failover_and_accounting() -> Result<()> {
    let (t, mut c, s) = test_config()?;
    c.provider_id = "first".into();
    c.concurrency = 2000;
    let (_, mut alt, backup) = test_config()?;
    alt.provider_id = "second".into();
    alt.model = "backup".into();
    alt.concurrency = 20;
    c.routes.push(alt);
    let mut pool = Pool::new(&c)?;
    let j = Job::default();
    let server = std::thread::spawn(move || -> Result<()> {
        serve(s.accept()?.0, 1, 402, GOOD)?;
        for _ in 0..2 {
            serve(backup.accept()?.0, 1, 200, GOOD)?;
        }
        Ok(())
    });
    for i in 0..2 {
        let p = sample(t.path(), &c, i)?;
        let result = process(t.path(), &c, &j, vec![p], true, None, &mut pool)?;
        assert_eq!(result[0].rows[0].cn, "打开");
        assert_eq!(pool.lane.window, 20);
    }
    server.join().unwrap()?;
    assert_eq!(j.events.lock().unwrap().len(), 1);
    let db = db(t.path())?;
    assert_eq!(
        db.query_row(
            "select count(*) from usage_log where provider='second' and model='backup'",
            [],
            |r| r.get::<_, usize>(0)
        )?,
        2
    );
    Ok(())
}

#[test]
fn buff_review_rechecks_name_spacing_and_reuses_only_safe_results() -> Result<()> {
    let (t, mut c, _) = test_config()?;
    c.mode = "standard".into();
    let kr = t.path().join("kr");
    let cn = t.path().join("cn");
    fs::create_dir(&kr)?;
    fs::create_dir(&cn)?;
    c.raw = Some(t.path().into());
    c.cooked = Some(cn.clone());
    save(
        &kr.join("KR_BattleKeywords.json"),
        &json!({"dataList":[{"id":"Vibration","name":"진동"},{"id":"Laceration","name":"출혈"}]}),
    )?;
    save(
        &cn.join("BattleKeywords.json"),
        &json!({"dataList":[{"id":"Vibration","name":"震颤"},{"id":"Laceration","name":"流血"}]}),
    )?;
    let path = kr.join("KR_Skills.json");
    save(&path, &json!({"dataList":[{"id":1,"desc":"진동 3 부여"}]}))?;
    let dic = Dictionary::new(&c);
    let parse = || parse_with(&path, &c, &dic, false);
    let mut p = parse()?;
    let fix = |s: &str| Answer::Fix(s.into());
    assert_eq!(
        evaluate(
            &mut p.rows[0],
            &p.dict,
            &c,
            Pass::Draft,
            fix("使目标增加3级流血强度")
        ),
        Some(Pass::Review)
    );
    let req = payload(&c, &p, &[0], Pass::Review);
    let content: Value = serde_json::from_str(req["messages"][1]["content"].as_str().unwrap())?;
    assert_eq!(
        content["items"][0]["expected_effects"][0]["names"],
        json!(["震颤"])
    );
    assert_eq!(
        evaluate(
            &mut p.rows[0],
            &p.dict,
            &c,
            Pass::Review,
            fix("使目标增加3级震颤强度")
        ),
        None
    );
    let u = &p.rows[0];
    assert_eq!(u.cn, "使目标增加3级震颤 强度");
    assert!(u.trusted());
    let mut stats = buffs::Stats::default();
    stats.record(u, &check(u, &u.cn, &p.dict));
    assert_eq!(
        (
            stats.spaces,
            stats.repaired,
            stats.warnings,
            stats.mismatches
        ),
        (1, 1, 0, 1)
    );
    let mut conn = db(t.path())?;
    let job = Job::default();
    let keys = memory::keys(&mut conn, &p, &c, &job)?;
    memory::commit_batch(&mut conn, &keys, &p.rows, &[0], &job)?;
    assert_eq!(memory::lookup(&conn, &keys[0])?.as_ref(), Some(&u.cn));
    conn.execute("UPDATE memory SET cn='使目标增加3级震颤强度'", [])?;
    let mut queue = VecDeque::new();
    let cached = seed(parse()?, &c, &job, &mut conn, None, 0, &mut queue)?;
    assert!(queue.is_empty());
    assert_eq!(cached.p.rows[0].cn, u.cn);
    export_project(t.path(), &cached.p)?;
    let output = read(&t.path().join("translations/output/Skills.json"))?;
    assert_eq!(output["dataList"][0]["desc"], u.cn);
    Ok(())
}

#[test]
fn newly_resolved_keyword_is_available_to_other_files_in_this_job() -> Result<()> {
    let (t, mut c, listener) = test_config()?;
    let kr = t.path().join("kr");
    fs::create_dir(&kr)?;
    let cn = t.path().join("cn");
    fs::create_dir(&cn)?;
    c.raw = Some(t.path().into());
    c.cooked = Some(cn);
    let file = kr.join("KR_BattleKeywords-New.json");
    save(
        &file,
        &json!({"dataList":[{"id":"NewStatus","name":"새효과"}]}),
    )?;
    let skills = kr.join("KR_Passive.json");
    save(
        &skills,
        &json!({"dataList":[{"id":2,"desc":"새효과 횟수 2 증가"}]}),
    )?;
    let dic = Dictionary::new(&c);
    let mut planner = planning::Planner::default();
    planner.collect(&parse_with(&file, &c, &dic, false)?);
    let mut p = parse_with(&skills, &c, &dic, false)?;
    assert!(p.dict.is_empty());
    let server = std::thread::spawn(move || -> Result<()> {
        serve(
            listener.accept()?.0,
            0,
            200,
            r#"{"items":[{"id":0,"cn":"新效果"}]}"#,
        )
    });
    planner
        .resolve(t.path(), &c, &Job::default(), &mut Pool::new(&c)?)?
        .apply(&mut p);
    server.join().unwrap()?;
    assert_eq!(p.dict["NewStatus"], "新效果");
    let u = &mut p.rows[0];
    assert_eq!(
        evaluate(
            u,
            &p.dict,
            &c,
            Pass::Draft,
            Answer::Fix("使自身获得2层新效果".into())
        ),
        None
    );
    assert_eq!(u.cn, "使自身获得2层新效果 ");
    assert_eq!(u.issues, [buffs::FIXED]);
    Ok(())
}

#[test]
fn scope_review_uses_actual_draft_positions_and_checks_each_choice() -> Result<()> {
    let (tmp, mut c, _) = test_config()?;
    c.mode = "standard".into();
    let mut p = sample(tmp.path(), &c, 0)?;
    p.dict.insert("Sinking".into(), "沉沦".into());
    let mut u = Unit {
        kind: "技能".into(),
        label: "/dataList/=1/desc".into(),
        kr: "[WhenUse] 침잠 및 침잠".into(),
        en: "[WhenUse] <noparse>Sinking</noparse> and Sinking".into(),
        ..Default::default()
    };
    let index = |name: &str| buffs::Index::new(Glossary::from([("Sinking".into(), name.into())]));
    buffs::annotate(&mut u, &[index("침잠"), index("Sinking"), None]);
    assert_eq!(
        evaluate(
            &mut u,
            &p.dict,
            &c,
            Pass::Draft,
            Answer::Fix("⟦T0⟧沉沦和沉沦".into())
        ),
        Some(Pass::Review)
    );
    p.rows[0] = u.clone();
    let req = payload(&c, &p, &[0], Pass::Review);
    let content: Value = serde_json::from_str(req["messages"][1]["content"].as_str().unwrap())?;
    let choices = content["items"][0]["reference_choices"].as_array().unwrap();
    assert_eq!(choices.len(), 2);
    assert_eq!(choices[1]["index"], 1);
    let response = |index| {
        let content = json!({"items":[{"id":0,"decision":"KEEP","references":[
             {"index":0,"name":"沉沦","intent":"LITERAL"},{"index":index,"name":"沉沦","intent":"LINK"}]}]});
        json!({"choices":[{"message":{"content":content.to_string()}}]})
    };
    for i in [0, 7, 1] {
        let answer = decode(&response(i), &[0], Pass::Review)?
            .remove(&0)
            .unwrap();
        let mut candidate = u.clone();
        evaluate(&mut candidate, &p.dict, &c, Pass::Review, answer);
        if i == 1 {
            assert_eq!(candidate.cn, "[WhenUse]<noparse>沉沦</noparse>和沉沦 ");
            assert!(candidate.trusted());
            assert_eq!(candidate.buff_stats.repaired, 1);
        } else {
            assert_eq!(candidate.cn, u.cn);
            assert!(!candidate.trusted());
        }
    }
    assert_eq!(
        evaluate(
            &mut u,
            &p.dict,
            &c,
            Pass::Draft,
            Answer::Fix("<noparse>⟦T0⟧</noparse>沉沦".into())
        ),
        Some(Pass::Repair)
    );
    Ok(())
}

#[test]
fn review_payload_and_decisions() -> Result<()> {
    let (tmp, mut c, _) = test_config()?;
    c.mode = "standard".into();
    c.endpoint = "https://opencode.ai/inference/go/openai/v1".into();
    c.model = "deepseek-v4.1-flash".into();
    let mut p = sample(tmp.path(), &c, 0)?;
    p.rows[0].kind = "剧情".into();
    p.rows[0].cn = "열기".into();
    p.rows[0].issues = vec!["残留韩文".into()];
    let low = payload(&c, &p, &[0], Pass::Review);
    let body: Value = serde_json::from_str(low["messages"][1]["content"].as_str().unwrap())?;
    assert_eq!(body["items"][0]["draft"], "열기");
    assert_eq!(body["items"][0]["severity"], "warning");
    assert_eq!(low["reasoning_effort"], "low");
    for pass in [Pass::Repair, Pass::Retranslate] {
        assert_eq!(payload(&c, &p, &[0], pass)["reasoning_effort"], "high");
    }
    c.reasoning = "off".into();
    assert_eq!(
        payload(&c, &p, &[0], Pass::Repair)["thinking"]["type"],
        "disabled"
    );
    for (decision, expected) in [("KEEP", Answer::Keep), ("FALLBACK", Answer::Fallback)] {
        let content = json!({"items":[{"id":0,"decision":decision}]}).to_string();
        let reply = json!({"choices":[{"message":{"content":content}}]});
        assert_eq!(decode(&reply, &[4], Pass::Review)?[&4], expected);
        assert!(decode(&reply, &[4], Pass::Draft).is_err());
    }
    Ok(())
}

#[test]
fn reject_worse_edits_and_check_each_fallback() {
    let c = Config {
        mode: "standard".into(),
        ..Config::default()
    };
    let d = Glossary::new();
    let mut u = Unit {
        kr: "{0} 2회".into(),
        ..Default::default()
    };
    let fix = |s: &str| Answer::Fix(s.to_owned());
    assert_eq!(
        evaluate(&mut u, &d, &c, Pass::Draft, fix("⟦T0⟧两次")),
        Some(Pass::Review)
    );
    assert_eq!(evaluate(&mut u, &d, &c, Pass::Review, fix("2次")), None);
    assert_eq!(u.cn, "{0}两次");
    assert_eq!(highest(&u.issues), Some(Severity::Warning));
    assert_eq!(
        evaluate(&mut u, &d, &c, Pass::Draft, fix("2次")),
        Some(Pass::Repair)
    );
    assert_eq!(
        evaluate(&mut u, &d, &c, Pass::Repair, Answer::Keep),
        Some(Pass::Retranslate)
    );
    u.fallback = Some("不安全的参考".into());
    assert_eq!(
        evaluate(&mut u, &d, &c, Pass::Retranslate, fix("2次")),
        None
    );
    assert_eq!(u.cn, u.kr);
    assert_eq!(u.method, "回退原文");
    u.fallback = Some("{0} 2次".into());
    fallback(&mut u, &d);
    assert_eq!(u.method, "回退零协");
    assert_eq!(
        evaluate(&mut u, &d, &c, Pass::Draft, fix("⟦T0⟧两次")),
        Some(Pass::Review)
    );
    assert_eq!(
        evaluate(&mut u, &d, &c, Pass::Review, Answer::Fallback),
        None
    );
    assert_eq!(u.method, "回退零协");
    assert_eq!(
        evaluate(&mut u, &d, &c, Pass::Draft, fix("2次")),
        Some(Pass::Repair)
    );
    assert_eq!(evaluate(&mut u, &d, &c, Pass::Repair, fix("⟦T0⟧2次")), None);
    assert!(u.issues.is_empty());
    assert_eq!(
        evaluate(&mut u, &d, &c, Pass::Review, Answer::Unavailable),
        None
    );
    assert_eq!(u.cn, "{0}2次");
    assert_eq!(highest(&u.issues), Some(Severity::Warning));
}

#[test]
fn warning_repair_and_single_retry_share_scheduler_without_caching_failures() -> Result<()> {
    let (t, mut c, listener) = test_config()?;
    c.mode = "standard".into();
    c.concurrency = 1;
    let file = t.path().join("KR_UI.json");
    fs::write(
        &file,
        r#"{"dataList":[{"id":1,"text":"열기"},{"id":2,"text":"{0} 닫기"},{"id":3,"text":"한글 3"}]}"#,
    )?;
    let project = parse_with(&file, &c, &Dictionary::new(&c), false)?;
    let mut pool = Pool::new(&c)?;
    let server = std::thread::spawn(move || -> Result<()> {
        for result in [
            r#"{"items":[{"id":0,"cn":"열기"},{"id":1,"cn":"关闭"},{"id":2,"cn":"中文三"}]}"#,
            r#"{"items":[{"id":0,"decision":"KEEP"}]}"#,
            r#"{"items":[{"id":0,"cn":"仍然缺少参数"}]}"#,
            r#"{"items":[{"id":0,"decision":"FIX","cn":"打开"},{"id":1,"decision":"KEEP"}]}"#,
        ] {
            serve(listener.accept()?.0, 0, 200, result)?;
        }
        Ok(())
    });
    let projects = process(
        t.path(),
        &c,
        &Job::default(),
        vec![project],
        true,
        None,
        &mut pool,
    )?;
    server.join().unwrap()?;
    let rows = &projects[0].rows;
    assert_eq!(rows[0].cn, "打开");
    assert!(rows[0].issues.is_empty());
    assert_eq!(rows[1].method, "回退原文");
    assert_eq!(rows[2].cn, "中文三");
    assert_eq!(highest(&rows[2].issues), Some(Severity::Warning));
    let n: i64 = db(t.path())?.query_row("SELECT count(*) FROM memory", [], |r| r.get(0))?;
    assert_eq!(n, 1);
    export_project(t.path(), &projects[0])?;
    Ok(())
}
