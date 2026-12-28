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
    let generic = payload(&c, &p, &[1], false);
    assert!(generic.get("thinking").is_none() && generic.get("reasoning_effort").is_none());
    c.endpoint = "https://opencode.ai/inference/go/openai/v1".into();
    c.model = "deepseek-v4.1-flash".into();
    c.mode = "standard".into();
    let first = payload(&c, &p, &[1], false);
    assert_eq!(first["thinking"]["type"], "disabled");
    assert_eq!(payload(&c, &p, &[1], true)["reasoning_effort"], "low");
    let doc: Value = serde_json::from_str(first["messages"][1]["content"].as_str().unwrap())?;
    assert_eq!(doc["items"][0]["id"], 0);
    assert_eq!(doc["items"][0]["slots"]["⟦T0⟧"], "[Breath]");
    let reply = json!({"choices":[{"message":{"content":GOOD}}]});
    assert_eq!(decode(&reply, &[1])?[&1], "打开");
    assert!(decode(&reply, &[0, 1]).is_err());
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
