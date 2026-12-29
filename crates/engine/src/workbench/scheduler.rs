//! One bounded ready queue per desktop translation job, shared by every file and review.
//! The coordinator owns project state, workers own HTTP and the writer owns SQLite.
use super::*;
use std::collections::VecDeque;
use std::time::{Duration, Instant};
use tokio::task::JoinSet;
mod router;
use router::Router;

#[derive(Clone)]
struct Batch {
    preferred: Option<usize>,
    file: usize,
    ids: Vec<usize>,
    review: bool,
    attempt: u8,
    ready: Instant,
}
struct Session {
    remaining: usize,
    p: Project,
    keys: memory::Keys,
    copies: HashMap<String, Vec<usize>>,
}
struct Reservation {
    at: Instant,
    tokens: u64,
    reconciled: bool,
}

#[derive(Default)]
struct Limits {
    window: VecDeque<Reservation>,
    reserved: u64,
}
impl Limits {
    fn expire(&mut self, now: Instant) {
        while self
            .window
            .front()
            .is_some_and(|v| now.duration_since(v.at) >= Duration::from_secs(60))
        {
            self.reserved = self
                .reserved
                .saturating_sub(self.window.pop_front().unwrap().tokens);
        }
    }
    fn full(&self, c: &Config) -> bool {
        (c.rpm > 0 && self.window.len() as u64 >= c.rpm) || (c.tpm > 0 && self.reserved >= c.tpm)
    }
    fn admit(&mut self, c: &Config, cost: u64, now: Instant) -> bool {
        if c.rpm == 0 && c.tpm == 0 {
            return true;
        }
        self.expire(now);
        let tokens = if c.tpm == 0 { 0 } else { cost };
        if self.full(c) || tokens > c.tpm.saturating_sub(self.reserved) {
            return false;
        }
        self.window.push_back(Reservation {
            at: now,
            tokens,
            reconciled: c.tpm == 0,
        });
        self.reserved += tokens;
        true
    }
    fn account(&mut self, sent: Instant, used: Option<u64>) {
        let Some(n) = used else { return };
        // Many replies can arrive out of order. The admission window is sorted
        // by send time, so a late response need not scan every request.
        let i = self.window.partition_point(|v| v.at < sent);
        if let Some(entry) = self
            .window
            .range_mut(i..)
            .take_while(|v| v.at == sent)
            .find(|v| !v.reconciled)
        {
            self.reserved = self.reserved.saturating_sub(entry.tokens).saturating_add(n);
            entry.tokens = n;
            entry.reconciled = true;
        }
    }
}
fn tokens(text: &str) -> usize {
    // Conservative mixed-script estimate. Never claim provider-exact tokenization.
    let ascii = text.bytes().filter(u8::is_ascii).count();
    (ascii + 2) / 3 + (text.len() - ascii).div_ceil(2)
}
fn plan(p: &Project, todo: &[usize], idx: usize, q: &mut VecDeque<Batch>, c: &Config) {
    let mut at = 0;
    while at < todo.len() {
        let head = todo[at];
        let u = &p.rows[head];
        let (max, mut budget) = match u.kind.as_str() {
            "技能" | "状态" => (28, 2900),
            "剧情" => (18, 2350),
            _ => (60, 3550),
        };
        if c.tpm > 0 {
            budget = budget.min(((c.tpm as usize).saturating_sub(400) / 2).max(100))
        }
        let mut total = 0;
        let mut end = at;
        while end < todo.len() && end - at < max {
            let id = todo[end];
            let row = &p.rows[id];
            if end > at
                && (matches!(u.kind.as_str(), "技能" | "状态") && row.group != u.group
                    || u.kind == "剧情" && !memory::nearby(p, todo[end - 1], id))
            {
                break;
            }
            let size =
                60 + tokens(&row.en) + tokens(&row.kr) + tokens(&row.jp) + tokens(row.source());
            if end > at && total + size > budget {
                break;
            }
            total += size;
            end += 1;
        }
        q.push_back(Batch {
            preferred: None,
            file: idx,
            ids: todo[at..end].to_vec(),
            review: false,
            attempt: 0,
            ready: Instant::now(),
        });
        at = end
    }
}
fn resolve_rows(
    p: &mut Project,
    c: &Config,
    j: &Job,
    db: &mut rusqlite::Connection,
    only: Option<usize>,
    mut unresolved: impl FnMut(usize, &str),
) -> Result<memory::Keys> {
    let keys = memory::keys(db, p, c, j, only)?;
    let (mut hits, mut rules) = (0, 0);
    // One read snapshot per document keeps simultaneous model writes from
    // changing the lookup order half way through the same file.
    let snapshot = db.transaction()?;
    let mut reader = memory::Reader::new(&snapshot)?;
    for i in keys.range.clone() {
        j.check()?;
        let u = &mut p.rows[i];
        if only.is_none() && !u.cn.is_empty() && u.issues.is_empty() {
            continue;
        }
        let k = &keys[i];
        if only.is_none() {
            let mut cached = reader.lookup(k)?;
            for alt in &c.routes {
                if cached.is_some() || reader.empty() {
                    break;
                }
                cached = reader.lookup(&memory::scoped_key(
                    &p.relative,
                    &p.contexts,
                    &p.chapter,
                    alt,
                    u,
                )?)?;
            }
            if let Some(cn) = cached {
                u.cn = cn;
                hits += 1;
                u.method = "记忆".into()
            } else if let Some(cn) = rule(u) {
                u.cn = cn;
                rules += 1;
                u.method = if mechanics::known_name(u).is_some() {
                    "统一译名"
                } else {
                    "句型"
                }
                .into()
            }
        }
        u.issues = validate(u, &u.cn, &p.dict);
        if only.is_some() || !u.issues.is_empty() {
            unresolved(i, k);
        }
    }
    drop(reader);
    snapshot.commit()?;
    if p.file != "@names" {
        j.traffic.memory.fetch_add(hits, Ordering::Relaxed);
        j.traffic.rules.fetch_add(rules, Ordering::Relaxed);
    }
    Ok(keys)
}

// No Tokio worker threads, HTTP client, duplicate map or batch plan offline.
pub(super) fn offline(
    root: &Path,
    c: &Config,
    j: &Job,
    mut p: Project,
    only: Option<usize>,
) -> Result<Project> {
    resolve_rows(&mut p, c, j, &mut db(root)?, only, |_, _| {})?;
    j.check()?;
    Ok(p)
}

fn seed(
    mut p: Project,
    c: &Config,
    j: &Job,
    db: &mut rusqlite::Connection,
    only: Option<usize>,
    file: usize,
    q: &mut VecDeque<Batch>,
) -> Result<Session> {
    let mut todo = vec![];
    let mut copies = HashMap::<String, Vec<usize>>::new();
    let keys = resolve_rows(&mut p, c, j, db, only, |i, k| {
        let ids = copies.entry(k.to_owned()).or_default();
        if ids.is_empty() {
            todo.push(i)
        }
        ids.push(i)
    })?;
    let start = q.len();
    plan(&p, &todo, file, q, c);
    // Small projects may fit a single request. Distribute distinct rows,
    // never copies of the same request, to the explicitly enabled workers.
    if c.parallel && !c.routes.is_empty() {
        let target = (1 + c.routes.len()).min(todo.len());
        while q.len() - start < target {
            let Some(i) = (start..q.len()).max_by_key(|i| q[*i].ids.len()) else {
                break;
            };
            if q[i].ids.len() < 2 {
                break;
            }
            let mut part = q[i].clone();
            part.ids = q[i].ids.split_off(part.ids.len() / 2);
            q.insert(i + 1, part);
        }
    }
    Ok(Session {
        remaining: todo.len(),
        p,
        keys,
        copies,
    })
}
enum Save {
    Usage(Arc<Config>, Value),
    Rows(Vec<(String, String)>),
}
fn writer(root: &Path, _c: &Config, _j: &Job, rx: std::sync::mpsc::Receiver<Save>) -> Result<()> {
    let mut db = db(root)?;
    // Group adjacent completions and accounting records into one short transaction.
    while let Ok(first) = rx.recv() {
        let mut pending = vec![first];
        if let Ok(second) = rx.recv_timeout(Duration::from_millis(2)) {
            pending.push(second)
        }
        pending.extend(rx.try_iter().take(62));
        let tx = db.transaction()?;
        for msg in pending {
            match msg {
                Save::Usage(cfg, value) => record(&tx, &cfg, &value)?,
                Save::Rows(rows) => memory::insert(
                    &tx,
                    rows.iter().map(|(key, text)| (key.as_str(), text.as_str())),
                    &Job::default(),
                )?,
            }
        }
        tx.commit()?;
    }
    Ok(())
}
struct Response {
    batch: Batch,
    sent: Instant,
    retry: u64,
    fatal: bool,
    status: u16,
    result: Result<Value>,
}
/// Resolve DPAPI and the provider session once, on the first online batch.
/// Terminology, translation and review all use the same connection pool.
struct Target {
    url: reqwest::Url,
    auth: reqwest::header::HeaderMap,
    model: String,
    account: String,
}
impl Target {
    fn open(root: &Path, c: &Config) -> Result<Self> {
        let (url, secret) = endpoint(root, c)?;
        Ok(Self {
            url,
            auth: wire::headers(&c.protocol, &c.provider_kind, &c.workspace, &secret, go(c))?,
            model: c.model.clone(),
            account: c.provider_id.clone(),
        })
    }
    fn check(&self, c: &Config) -> Result<()> {
        ensure!(
            self.model == c.model && self.account == c.provider_id && self.url == wire::url(c)?,
            "任务中不能更换供应商或模型"
        );
        Ok(())
    }
    fn echoes_key(&self, content: &str) -> bool {
        let key = self
            .auth
            .get("x-api-key")
            .and_then(|v| v.to_str().ok())
            .or_else(|| {
                self.auth
                    .get("authorization")?
                    .to_str()
                    .ok()?
                    .strip_prefix("Bearer ")
            });
        key.is_some_and(|s| s.len() >= 8 && content.contains(s))
    }
}
async fn send(
    http: reqwest::Client,
    target: Arc<Target>,
    body: Value,
    batch: Batch,
    sent: Instant,
) -> Response {
    let mut retry = 0;
    let mut fatal = false;
    let mut status = 0;
    let result = async {
        let request = http
            .post(target.url.clone())
            .headers(target.auth.clone())
            .json(&body);
        let r = request.send().await.map_err(wire::network_error)?;
        retry = r
            .headers()
            .get("retry-after")
            .and_then(|x| x.to_str().ok())
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);
        status = r.status().as_u16();
        fatal = matches!(status, 400..=499) && !matches!(status, 408 | 413 | 429);
        if !(200..300).contains(&status) {
            fatal |= status < 400;
            return Err(wire::status(status, false));
        }
        let reply = wire::unpack(r.json::<Value>().await.context("服务响应不是有效的 JSON")?)?;
        if reply["choices"][0]["message"]["content"]
            .as_str()
            .is_some_and(|v| target.echoes_key(v))
        {
            fatal = true;
            bail!("服务响应中存在异常凭据回显，已停止翻译");
        }
        Ok(reply)
    }
    .await;
    Response {
        batch,
        sent,
        retry,
        fatal,
        status,
        result,
    }
}
fn split(q: &mut VecDeque<Batch>, mut b: Batch) {
    let second = b.ids.split_off(b.ids.len() / 2);
    b.attempt = 0;
    q.push_front(Batch {
        ids: second,
        ..b.clone()
    });
    q.push_front(b)
}
fn metrics(
    j: &Job,
    file_count: usize,
    active: usize,
    limit: usize,
    done: usize,
    total: usize,
    start: Instant,
    router: &Router,
) {
    let cfg = &router.first().current;
    router.publish(j);
    let seconds = start.elapsed().as_secs_f64().max(0.001);
    let speed = done as f64 / seconds;
    let percent = if total == 0 { 100 } else { done * 100 / total };
    *j.stats.lock().unwrap() = json!({"completed":done,"total":total,"active":active,"limit":limit,"speed":speed,"eta":if speed>0.{Some(((total-done)as f64/speed).ceil() as u64)}else{None}});
    let target = if router.lanes.len() > 1 && router.parallel {
        format!(
            "{} 个模型并行",
            router.lanes.iter().filter(|l| !l.disabled).count()
        )
    } else {
        format!("{} · {}", cfg.account_name, cfg.model)
    };
    j.set(
        &format!("{target} · {done}/{total} · 并发 {active}/{limit} · {file_count} 文件"),
        percent as u32,
    )
}
async fn pump(
    root: &Path,
    c: &Config,
    j: &Job,
    states: &mut HashMap<usize, Session>,
    q: &mut VecDeque<Batch>,
    feed: Option<&Feed>,
    tx: &std::sync::mpsc::SyncSender<Save>,
    router: &mut Router,
) -> Result<()> {
    if q.is_empty() && feed.is_none() {
        return Ok(());
    }
    #[cfg(test)]
    let trace = root.join("trace").is_dir();
    let primary = c;
    let mut tasks = JoinSet::new();
    // This marker is released as soon as dispatch stops, before disk flush and draft saving.
    struct Dispatch<'a>(&'a Job);
    impl Drop for Dispatch<'_> {
        fn drop(&mut self) {
            self.0.dispatching.store(false, Ordering::Release)
        }
    }
    j.dispatching.store(true, Ordering::Release);
    let _dispatch = Dispatch(j);
    let start = Instant::now();
    let mut total: usize = states.values().map(|s| s.keys.range.len()).sum();
    let pending: usize = q
        .iter()
        .map(|b| {
            b.ids
                .iter()
                .map(|i| states[&b.file].copies[&states[&b.file].keys[*i]].len())
                .sum::<usize>()
        })
        .sum();
    let mut done = total - pending;

    let mut n = states.len();
    let mut eof = feed.is_none();
    let mut next_update = start;
    loop {
        j.check()?;
        let limit = router.limit();
        if let Some(f) = feed {
            while !eof && states.len() < (limit + 8).min(512) && q.len() < (limit * 3).min(8192) {
                j.check()?;
                match f.input.try_recv() {
                    Ok(next) => {
                        let (i, s, batches) = next?;
                        n += 1;
                        total += s.p.rows.len();
                        done += s.p.rows.len() - s.copies.values().map(Vec::len).sum::<usize>();
                        if s.remaining == 0 {
                            f.finish(i, s.p)?
                        } else {
                            states.insert(i, s);
                            q.extend(batches)
                        }
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => eof = true,
                }
            }
        }
        router.dispatch(root, primary, j, states, q, &mut tasks)?;
        // A streaming feeder can wake the coordinator every millisecond.
        // Serialize progress at most ten times a second, plus the final sample.
        if Instant::now() >= next_update || (tasks.is_empty() && q.is_empty() && eof) {
            metrics(
                j,
                n,
                tasks.len(),
                router.limit(),
                done,
                total,
                start,
                router,
            );
            next_update = Instant::now() + Duration::from_millis(100);
        }

        if tasks.is_empty() {
            if q.is_empty() && eof {
                break;
            }
            let idle = if eof || !q.is_empty() { 25 } else { 1 };
            tokio::select! {
                _=j.wake.notified()=>{},
                _=tokio::time::sleep(Duration::from_millis(idle))=>{}
            }
            continue;
        }
        let tick = if !eof && tasks.len() < limit && q.is_empty() {
            1
        } else {
            25
        };
        let completed = tokio::select! {v=tasks.join_next()=>v,
        _=j.wake.notified()=>continue,
        _=tokio::time::sleep(Duration::from_millis(tick))=>continue};
        let (
            worker,
            Response {
                mut batch,
                sent,
                retry,
                fatal,
                status,
                result,
            },
        ) = completed.unwrap()?;
        j.check()?;
        let can_retire = router.can_retire(worker, primary);
        let lane = &mut router.lanes[worker];
        lane.complete(sent, result.is_ok());
        let chosen = lane.current.clone();
        let c = chosen.as_ref();
        let decoded = match result {
            Ok(reply) => {
                #[cfg(test)]
                if trace {
                    println!(
                        "METER {}",
                        json!({"file":states[&batch.file].p.relative,"audit":batch.review,"model":reply["model"],"rows":batch.ids.len(),"in":reply["usage"]["prompt_tokens"],"out":reply["usage"]["completion_tokens"],"reasoning":reply["usage"]["completion_tokens_details"]["reasoning_tokens"],"duration":sent.elapsed().as_secs_f64()})
                    );
                }
                let usage = &reply["usage"];
                let total_tokens = usage["total_tokens"].as_u64();
                if c.tpm > 0 {
                    lane.limits.account(sent, total_tokens);
                }
                j.traffic.replies.fetch_add(1, Ordering::Relaxed);
                let tokens = total_tokens.unwrap_or_else(|| {
                    usage["prompt_tokens"]
                        .as_u64()
                        .unwrap_or(0)
                        .saturating_add(usage["completion_tokens"].as_u64().unwrap_or(0))
                });
                j.traffic
                    .tokens
                    .fetch_add(tokens as usize, Ordering::Relaxed);
                lane.tokens(tokens);
                lane.failures = 0;
                if !lane.throttled && Instant::now() >= lane.delay {
                    lane.window = (lane.window + 1).min(c.concurrency.clamp(1, 4096));
                    lane.limited_rounds = 0;
                }
                tx.send(Save::Usage(lane.current.clone(), reply["usage"].clone()))
                    .map_err(|_| anyhow!("用量记录失败"))?;
                decode(&reply, &batch.ids)
            }
            Err(e) => {
                let too_large = status == 413;
                let temporary = matches!(status, 0 | 408 | 429 | 500..=599);
                if lane.disabled && (temporary || matches!(status, 401..=404 | 451)) {
                    q.push_back(batch);
                    continue;
                }
                if matches!(status, 401..=404 | 451) && can_retire {
                    router.retire(worker, primary, j, format!("HTTP {status}"))?;
                    batch.attempt = 0;
                    q.push_back(batch);
                    continue;
                }
                if fatal {
                    return Err(e);
                }
                let limited = status == 429;
                if temporary {
                    lane.failures += 1;
                    if limited && !lane.throttled {
                        lane.limited_rounds += 1;
                        lane.throttled = true;
                        lane.window = (lane.window / 2).max(1);
                    }
                    if (limited && (lane.limited_rounds >= 3 || retry > 120)
                        || !limited && lane.failures >= 3
                        || batch.attempt >= 3)
                        && can_retire
                    {
                        router.retire(
                            worker,
                            primary,
                            j,
                            if status == 0 {
                                "网络故障".into()
                            } else {
                                format!("HTTP {status}")
                            },
                        )?;
                        batch.attempt = 0;
                        batch.ready = Instant::now();
                        q.push_back(batch);
                        continue;
                    }
                }
                if !too_large && batch.attempt < 3 {
                    let wait = retry.max(1u64 << batch.attempt);
                    ensure!(wait < 86400, "服务要求延迟时间过长，请稍后继续");
                    batch.ready = Instant::now() + Duration::from_secs(wait);
                    if limited {
                        lane.delay = lane.delay.max(batch.ready);
                    }
                    batch.attempt += 1;
                    q.push_back(batch);
                    continue;
                }
                if too_large {
                    Err(e)
                } else {
                    return Err(e);
                }
            }
        };
        let out = match decoded {
            Ok(o) => o,
            Err(_) if batch.ids.len() > 1 => {
                split(q, batch);
                continue;
            }
            Err(_) if batch.attempt < 2 => {
                batch.attempt += 1;
                q.push_back(batch);
                continue;
            }
            Err(e) => return Err(e),
        };
        let s = states.get_mut(&batch.file).unwrap();
        let mut review = vec![];
        let mut rows = Vec::with_capacity(batch.ids.len());
        for &i in &batch.ids {
            let u = &mut s.p.rows[i];
            let restored = Protected::new(u.source()).restore(&out[&i]);
            let mut text = if c.short {
                normalize(&u.kind, &restored)
            } else {
                restored
            };
            if u.kind == "术语" || mechanics::is_name(u) {
                text = mechanics::simplify_name(&text)
            }
            let issues = validate(u, &text, &s.p.dict);
            let rank = |issues: &[String]| {
                (
                    issues
                        .iter()
                        .filter(|v| {
                            v.contains("标签")
                                || v.contains("保护标记")
                                || v.contains("占位符")
                                || v.contains("缺少译文")
                        })
                        .count(),
                    issues.len(),
                )
            };
            if !batch.review || rank(&issues) <= rank(&u.issues) {
                u.cn = text;
                u.issues = issues;
                u.method = if batch.review { "审校" } else { "模型" }.into()
            }
            let actionable = u.issues.iter().any(|x| x != "韩英数值不同，请复核");
            if !batch.review && (c.mode == "quality" || c.mode == "standard" && actionable) {
                review.push(i);
                continue;
            }
            s.remaining -= 1;
            let key = &s.keys[i];
            done += s.copies[key].len();
            if u.issues.is_empty() {
                let stored_key = if worker == 0 {
                    key.clone()
                } else {
                    memory::scoped_key(&s.p.relative, &s.p.contexts, &s.p.chapter, c, u)?
                };
                rows.push((stored_key, u.cn.clone()));
            }
            if s.copies[key].len() > 1 {
                let cn = u.cn.clone();
                for &target in s.copies[key].iter().skip(1) {
                    let copy = &mut s.p.rows[target];
                    copy.cn.clone_from(&cn);
                    copy.method = "同组复用".into();
                    copy.issues = validate(copy, &cn, &s.p.dict);
                }
            }
        }
        router.record(worker, &batch, &s.p);
        if !rows.is_empty() {
            tx.send(Save::Rows(rows))
                .map_err(|_| anyhow!("译文写入队列已关闭"))?;
        }
        if s.remaining == 0 {
            if let Some(f) = feed {
                f.finish(batch.file, states.remove(&batch.file).unwrap().p)?;
            }
        }
        if !review.is_empty() {
            q.push_front(Batch {
                ids: review,
                review: true,
                attempt: 0,
                ready: Instant::now(),
                ..batch
            })
        }
    }
    Ok(())
}
pub(super) fn process(
    root: &Path,
    c: &Config,
    j: &Job,
    projects: Vec<Project>,
    online: bool,
    only: Option<usize>,
    pool: &mut Pool,
) -> Result<Vec<Project>> {
    let mut q = VecDeque::new();
    let mut db = db(root)?;
    let mut states = HashMap::new();
    for (n, p) in projects.into_iter().enumerate() {
        states.insert(n, seed(p, c, j, &mut db, only, n, &mut q)?);
    }
    drop(db);
    if online && !q.is_empty() {
        let (tx, rx) = std::sync::mpsc::sync_channel(256);
        let result = std::thread::scope(|scope| {
            let handle = scope.spawn(move || writer(root, c, j, rx));
            let r = pool.rt.block_on(pump(
                root,
                c,
                j,
                &mut states,
                &mut q,
                None,
                &tx,
                &mut pool.router,
            ));
            drop(tx);
            handle.join().map_err(|_| anyhow!("数据库线程中断"))??;
            r
        });
        if let Err(e) = result {
            if let Some(s) = states.get_mut(&0) {
                if c.mode == "quality" {
                    for u in &mut s.p.rows {
                        if u.method == "模型" {
                            u.issues.push("待审校".into())
                        }
                    }
                }
                if s.p.file != "@names" {
                    save_draft(root, &s.p)?;
                }
            }
            return Err(e);
        }
    }
    Ok((0..states.len())
        .map(|n| states.remove(&n).unwrap().p)
        .collect())
}
pub struct Pool {
    rt: tokio::runtime::Runtime,
    router: Router,
}
impl Pool {
    pub fn new(c: &Config) -> Result<Self> {
        Ok(Self {
            rt: tokio::runtime::Builder::new_multi_thread()
                .worker_threads(3)
                .enable_all()
                .build()?,
            router: Router::new(c)?,
        })
    }
}
type Input = Result<(usize, Session, VecDeque<Batch>)>;
struct Feed {
    input: std::sync::mpsc::Receiver<Input>,
    out: std::sync::mpsc::SyncSender<(usize, Project)>,
}
impl Feed {
    fn finish(&self, i: usize, p: Project) -> Result<()> {
        self.out.send((i, p)).map_err(|_| anyhow!("写入译文失败"))
    }
}
#[cfg(test)]
pub fn stream<F, G, T>(
    root: &Path,
    c: &Config,
    j: &Job,
    count: usize,
    prepare: F,
    finish: G,
) -> Result<T>
where
    F: Fn(usize) -> Result<Option<Project>> + Send,
    G: FnOnce(std::sync::mpsc::Receiver<(usize, Project)>) -> Result<T> + Send,
    T: Send,
{
    stream_with_pool(&mut Pool::new(c)?, root, c, j, count, prepare, finish)
}
pub fn stream_with_pool<F, G, T>(
    pool: &mut Pool,
    root: &Path,
    c: &Config,
    j: &Job,
    count: usize,
    prepare: F,
    finish: G,
) -> Result<T>
where
    F: Fn(usize) -> Result<Option<Project>> + Send,
    G: FnOnce(std::sync::mpsc::Receiver<(usize, Project)>) -> Result<T> + Send,
    T: Send,
{
    // Establish WAL and the schema once before the reader and writer race to open a new file.
    let mut conn = db(root)?;
    std::thread::scope(|scope| {
        let (s, input) = std::sync::mpsc::sync_channel(5);
        let (out, r) = std::sync::mpsc::sync_channel(16);
        let (tx, rx) = std::sync::mpsc::sync_channel(256);
        let prep = scope.spawn(move || -> Result<()> {
            for i in 0..count {
                j.check()?;
                let Some(p) = prepare(i)? else { continue };
                let mut q = VecDeque::new();
                let state = seed(p, c, j, &mut conn, None, i, &mut q)?;
                if s.send(Ok((i, state, q))).is_err() {
                    break;
                }
                j.wake.notify_one();
            }
            Ok(())
        });
        let exporter = scope.spawn(move || finish(r));
        let handle = scope.spawn(move || writer(root, c, j, rx));
        let f = Feed { input, out };
        let result = pool.rt.block_on(pump(
            root,
            c,
            j,
            &mut HashMap::new(),
            &mut VecDeque::new(),
            Some(&f),
            &tx,
            &mut pool.router,
        ));
        drop(f);
        drop(tx);
        let output = exporter.join().map_err(|_| anyhow!("导出任务中断"))??;
        handle.join().map_err(|_| anyhow!("写入任务中断"))??;
        prep.join().map_err(|_| anyhow!("原文读取中断"))??;
        result?;
        Ok(output)
    })
}

#[cfg(test)]
mod tests;
