//! One bounded ready queue per desktop translation job, shared by every file and review.
//! The coordinator owns project state, workers own HTTP and the writer owns SQLite.
use super::*;
use std::collections::VecDeque;
use std::time::{Duration, Instant};
use tokio::task::JoinSet;

#[derive(Clone)]
struct Batch {
    file: usize,
    ids: Vec<usize>,
    pass: Pass,
    attempt: u8,
    ready: Instant,
}
struct Session {
    remaining: usize,
    p: Project,
    keys: Vec<String>,
    copies: HashMap<String, Vec<usize>>,
}
#[derive(Default)]
struct Limits {
    window: VecDeque<(Instant, u64)>,
    reserved: u64,
}
impl Limits {
    fn admit(&mut self, c: &Config, mut cost: u64, now: Instant) -> bool {
        if c.rpm == 0 && c.tpm == 0 {
            return true;
        }
        while self
            .window
            .front()
            .is_some_and(|v| now.duration_since(v.0) >= Duration::from_secs(60))
        {
            self.reserved -= self.window.pop_front().unwrap().1;
        }
        if c.rpm > 0 && self.window.len() as u64 >= c.rpm {
            return false;
        }
        if c.tpm > 0 {
            cost = cost.min(c.tpm);
            if self.reserved + cost > c.tpm {
                return false;
            }
        }
        self.window.push_back((now, cost));
        self.reserved += cost;
        true
    }
    fn account(&mut self, sent: Instant, used: Option<u64>) {
        if let (Some(entry), Some(n)) = (self.window.iter_mut().find(|x| x.0 == sent), used) {
            self.reserved = self.reserved.saturating_sub(entry.1).saturating_add(n);
            entry.1 = n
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
            file: idx,
            ids: todo[at..end].to_vec(),
            pass: Pass::Draft,
            attempt: 0,
            ready: Instant::now(),
        });
        at = end
    }
}
fn seed(
    p: Project,
    c: &Config,
    j: &Job,
    db: &mut rusqlite::Connection,
    only: Option<usize>,
    file: usize,
    q: &mut VecDeque<Batch>,
) -> Result<Session> {
    let mut p = p;
    let keys = memory::keys(db, &p, c, j)?;
    let mut todo = vec![];
    let mut copies = HashMap::<String, Vec<usize>>::new();
    if let Some(ix) = only {
        ensure!(ix < p.rows.len(), "记录不存在")
    }
    for (i, u) in p.rows.iter_mut().enumerate() {
        j.check()?;
        if let Some(ix) = only {
            if i != ix {
                continue;
            }
        } else if u.trusted() {
            check(u, &u.cn, &p.dict).apply(u);
            if u.trusted() {
                continue;
            }
        }
        let k = &keys[i];
        if only.is_none() || neo_translation::scope::literal_only(u.source()) {
            let mut cached = memory::lookup(db, k)?;
            for alt in &c.routes {
                if cached.is_some() {
                    break;
                }
                cached = memory::lookup(
                    db,
                    &memory::scoped_key(&p.relative, &p.contexts, &p.chapter, alt, u)?,
                )?;
            }
            if let Some(cn) = cached {
                u.cn = cn;
                u.method = "记忆".into()
            } else if let Some(cn) = rule(u) {
                u.cn = cn;
                u.method = if mechanics::known_name(u).is_some() {
                    "统一译名"
                } else {
                    "句型"
                }
                .into()
            }
        }
        check(u, &u.cn, &p.dict).apply(u);
        if (only.is_some() || !u.trusted()) && !neo_translation::scope::literal_only(u.source()) {
            let ids = copies.entry(k.clone()).or_default();
            if ids.is_empty() {
                todo.push(i)
            }
            ids.push(i)
        }
    }
    plan(&p, &todo, file, q, c);
    Ok(Session {
        remaining: todo.len(),
        p,
        keys,
        copies,
    })
}
enum Save {
    Usage(Arc<Config>, Value),
    Rows(Vec<String>, Vec<Unit>),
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
                Save::Rows(keys, rows) => {
                    memory::insert(&tx, &keys, &rows, 0..rows.len(), &Job::default())?
                }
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
    cfg: &Config,
) {
    let seconds = start.elapsed().as_secs_f64().max(0.001);
    let speed = done as f64 / seconds;
    let percent = if total == 0 { 100 } else { done * 100 / total };
    *j.stats.lock().unwrap() = json!({"completed":done,"total":total,"active":active,"limit":limit,"speed":speed,"eta":if speed>0.{Some(((total-done)as f64/speed).ceil() as u64)}else{None}});
    j.set(
        &format!(
            "{} · {} · {done}/{total} · 并发 {active}/{limit} · {} 文件",
            cfg.account_name, cfg.model, file_count
        ),
        percent as u32,
    )
}
fn rank(issues: &[String]) -> (usize, usize, usize) {
    let mut counts = (0, 0, 0);
    for issue in issues {
        match neo_translation::severity(issue) {
            Severity::Error => counts.0 += 1,
            Severity::Warning => counts.1 += 1,
            Severity::Info if !buffs::automatic(issue) => counts.2 += 1,
            Severity::Info => (),
        }
    }
    counts
}

fn fallback(u: &mut Unit, dict: &Glossary) {
    let reference = u
        .fallback
        .as_ref()
        .filter(|cn| highest(&validate(u, cn, dict)) != Some(Severity::Error));
    let (method, text) = match reference {
        Some(cn) => ("回退零协", cn.as_str()),
        None => ("回退原文", u.source()),
    };
    let text = text.to_string();
    u.issues = validate(u, &text, dict);
    u.buff_stats = Default::default();
    u.cn = text;
    u.method = method.into();
    u.issues.push(method.into());
}

/// Every candidate is checked locally. Only a structural failure can request
/// a third pass, and the scheduler dispatches it as a single independent row.
fn evaluate(u: &mut Unit, dict: &Glossary, c: &Config, pass: Pass, answer: Answer) -> Option<Pass> {
    let reference_edit = matches!(answer, Answer::References(_));
    let answer = match answer {
        Answer::References(decisions) if pass == Pass::Review => {
            match buffs::resolve(u, dict, &decisions) {
                Some(text) if text == u.cn => Answer::Keep,
                Some(text) => Answer::Fix(text),
                None => Answer::Unavailable,
            }
        }
        other => other,
    };
    match answer {
        Answer::Fix(raw) => {
            // Reference decisions edit an already restored draft. Do not run
            // a second normalization pass over unrelated portions of it.
            let mut text = if reference_edit {
                raw
            } else {
                let restored = Protected::new(u.source()).restore(&raw);
                if c.short {
                    normalize(&u.kind, &restored)
                } else {
                    restored
                }
            };
            if u.kind == "术语" || mechanics::is_name(u) {
                text = mechanics::simplify_name(&text)
            }
            let mut checked = check(u, &text, dict);
            if pass == Pass::Draft || rank(&checked.issues) <= rank(&u.issues) {
                if pass != Pass::Draft {
                    let old = &u.buff_stats;
                    if reference_edit {
                        checked.stats.wraps += old.wraps;
                        checked.stats.spaces += old.spaces;
                        for issue in &u.issues {
                            if buffs::automatic(issue) && !checked.issues.contains(issue) {
                                checked.issues.push(issue.clone());
                            }
                        }
                    }
                    checked.stats.ambiguous = checked.stats.ambiguous.max(old.ambiguous);
                    checked.stats.mismatches = checked.stats.mismatches.max(old.mismatches);
                    if old.errors + old.warnings > 0
                        && checked.stats.warnings + checked.stats.errors == 0
                        && highest(&checked.issues) < Some(Severity::Warning)
                    {
                        checked.stats.repaired = 1;
                    }
                }
                checked.apply(u);
                u.method = match pass {
                    Pass::Draft => "模型",
                    Pass::Retranslate => "单条重译",
                    _ => "审校",
                }
                .into()
            }
        }
        Answer::Fallback if highest(&u.issues) == Some(Severity::Warning) => {
            fallback(u, dict);
            return None;
        }
        Answer::Unavailable if pass == Pass::Review => {
            u.issues.push("审校未完成，保留初稿".into());
        }
        Answer::Unavailable | Answer::Keep | Answer::Fallback | Answer::References(_) => {}
    }
    match (pass, highest(&u.issues)) {
        (Pass::Draft, Some(Severity::Error)) => Some(Pass::Repair),
        (Pass::Draft, level)
            if c.mode == "quality" || c.mode == "standard" && level == Some(Severity::Warning) =>
        {
            Some(Pass::Review)
        }
        (Pass::Repair, Some(Severity::Error)) => Some(Pass::Retranslate),
        (Pass::Retranslate, Some(Severity::Error)) => {
            fallback(u, dict);
            None
        }
        _ => None,
    }
}

async fn pump(
    root: &Path,
    c: &Config,
    j: &Job,
    states: &mut HashMap<usize, Session>,
    q: &mut VecDeque<Batch>,
    feed: Option<&Feed>,
    tx: &std::sync::mpsc::SyncSender<Save>,
    lane: &mut Lane,
) -> Result<()> {
    if q.is_empty() && feed.is_none() {
        return Ok(());
    }
    #[cfg(test)]
    let trace = root.join("trace").is_dir();
    let primary = c;
    let mut switching = None::<String>;
    let mut failures = 0usize;
    let mut limited_rounds = 0;
    let mut throttled = false;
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
    let mut total: usize = states.values().map(|s| s.p.rows.len()).sum();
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
    loop {
        j.check()?;
        // Drain already paid requests before handing unsent work to the next account.
        if tasks.is_empty() {
            if let Some(reason) = switching.take() {
                lane.advance(primary, j, reason)?;
                failures = 0;
                limited_rounds = 0;
                throttled = false;
                for b in q.iter_mut() {
                    b.attempt = 0;
                    b.ready = Instant::now();
                }
            }
            if lane.target.is_none() {
                let cfg = lane.current.as_ref();
                match Target::open(root, cfg) {
                    Ok(t) => {
                        lane.target = Some(Arc::new(t));
                    }
                    Err(e) if lane.index < primary.routes.len() => {
                        switching = Some(e.to_string());
                        continue;
                    }
                    Err(e) => return Err(e),
                }
            }
        }
        let c = lane.current.as_ref();
        let target = lane.target.as_ref().context("尚未连接供应商")?;
        target.check(c)?;
        let http = &lane.http;
        let limit = lane.window;
        let limits = &mut lane.limits;
        let rate_delay = lane.delay;
        if Instant::now() >= rate_delay {
            throttled = false;
        }
        if switching.is_none() {
            if let Some(f) = feed {
                while !eof && states.len() < (limit + 8).min(512) && q.len() < (limit * 3).min(8192)
                {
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
            let mut attempts = q.len();
            while attempts > 0 && tasks.len() < limit && rate_delay <= Instant::now() {
                attempts -= 1;
                let b = q.pop_front().unwrap();
                if b.ready > Instant::now() {
                    q.push_back(b);
                    continue;
                }
                j.check()?;
                let p = &states[&b.file].p;
                let body = payload(c, p, &b.ids, b.pass);
                let cost = if c.tpm == 0 {
                    0
                } else {
                    (tokens(&body.to_string())
                        + b.ids
                            .iter()
                            .map(|i| tokens(p.rows[*i].source()) + 18)
                            .sum::<usize>()) as u64
                };
                if c.tpm > 0 && cost > c.tpm && b.ids.len() > 1 {
                    split(q, b);
                    continue;
                }
                ensure!(
                    c.tpm == 0 || cost <= c.tpm,
                    "单条输入超出每分钟 Token 预算，请提高上限"
                );
                let sent = Instant::now();
                if !limits.admit(c, cost, sent) {
                    if c.tpm > 0 && (c.rpm == 0 || limits.window.len() < c.rpm as usize) {
                        q.push_back(b);
                        attempts = attempts.min(8);
                        continue;
                    }
                    q.push_front(b);
                    break;
                }
                j.check()?;
                tasks.spawn(send(http.clone(), target.clone(), body, b, sent));
            }
        }
        metrics(j, n, tasks.len(), limit, done, total, start, c);

        if tasks.is_empty() {
            if q.is_empty() && eof {
                break;
            }
            tokio::time::sleep(Duration::from_millis(if eof || !q.is_empty() {
                25
            } else {
                1
            }))
            .await;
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
        let Response {
            mut batch,
            sent,
            retry,
            fatal,
            status,
            result,
        } = completed.unwrap()?;
        j.check()?;
        let decoded = match result {
            Ok(reply) => {
                #[cfg(test)]
                if trace {
                    println!(
                        "METER {}",
                        json!({"file":states[&batch.file].p.relative,"audit":batch.pass.reviews(),"model":reply["model"],"rows":batch.ids.len(),"in":reply["usage"]["prompt_tokens"],"out":reply["usage"]["completion_tokens"],"reasoning":reply["usage"]["completion_tokens_details"]["reasoning_tokens"],"duration":sent.elapsed().as_secs_f64()})
                    );
                }
                limits.account(sent, reply["usage"]["total_tokens"].as_u64());
                failures = 0;
                if !throttled && Instant::now() >= lane.delay {
                    lane.window = (lane.window + 1).min(c.concurrency.clamp(1, 4096));
                    limited_rounds = 0;
                }
                tx.send(Save::Usage(lane.current.clone(), reply["usage"].clone()))
                    .map_err(|_| anyhow!("用量记录失败"))?;
                decode(&reply, &batch.ids, batch.pass)
            }
            Err(e) => {
                let too_large = status == 413;
                let temporary = matches!(status, 0 | 408 | 429 | 500..=599);
                if switching.is_some() && (temporary || matches!(status, 401..=404 | 451)) {
                    q.push_back(batch);
                    continue;
                }
                if matches!(status, 401..=404 | 451) && lane.index < primary.routes.len() {
                    switching = Some(format!("HTTP {status}"));
                    q.push_back(batch);
                    continue;
                }
                if fatal {
                    return Err(e);
                }
                let limited = status == 429;
                if temporary {
                    failures += 1;
                    if limited && !throttled {
                        limited_rounds += 1;
                        throttled = true;
                        lane.window = (limit / 2).max(1);
                    }
                    if (limited && (limited_rounds >= 3 || retry > 120)
                        || !limited && failures >= 3
                        || batch.attempt >= 3)
                        && lane.index < primary.routes.len()
                    {
                        switching = Some(if status == 0 {
                            "网络故障".into()
                        } else {
                            format!("HTTP {status}")
                        });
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
                } else if batch.pass != Pass::Draft {
                    // Retries and any provider failover have been exhausted.
                    // Keep a safe draft or advance the bounded repair sequence.
                    Ok(batch
                        .ids
                        .iter()
                        .map(|i| (*i, Answer::Unavailable))
                        .collect())
                } else {
                    return Err(e);
                }
            }
        };
        let mut out = match decoded {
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
            // A malformed optional review must not discard a usable draft.
            Err(_) if batch.pass != Pass::Draft => {
                HashMap::from([(batch.ids[0], Answer::Unavailable)])
            }
            Err(e) => return Err(e),
        };
        let s = states.get_mut(&batch.file).unwrap();
        let mut review = vec![];
        let mut repair = vec![];
        let mut keys = vec![];
        let mut rows = vec![];
        for &i in &batch.ids {
            let u = &mut s.p.rows[i];
            let next = evaluate(u, &s.p.dict, c, batch.pass, out.remove(&i).unwrap());
            if let Some(pass) = next {
                match pass {
                    Pass::Review => review.push(i),
                    Pass::Repair => repair.push(i),
                    Pass::Retranslate => q.push_front(Batch {
                        file: batch.file,
                        ids: vec![i],
                        pass,
                        attempt: 0,
                        ready: Instant::now(),
                    }),
                    Pass::Draft => unreachable!(),
                }
                continue;
            }
            s.remaining -= 1;
            let key = &s.keys[i];
            done += s.copies[key].len();
            if u.trusted() {
                keys.push(if lane.index == 0 {
                    key.clone()
                } else {
                    memory::scoped_key(&s.p.relative, &s.p.contexts, &s.p.chapter, c, u)?
                });
                rows.push(u.clone());
            }
            let cn = u.cn.clone();
            let stats = u.buff_stats.clone();
            let method = u.method.clone();
            let review_failed = u.issues.iter().any(|s| s == "审校未完成，保留初稿");
            for &target in s.copies[key].iter().skip(1) {
                let copy = &mut s.p.rows[target];
                copy.cn = cn.clone();
                if method.starts_with("回退") {
                    fallback(copy, &s.p.dict);
                } else {
                    copy.method = "同组复用".into();
                    copy.issues = validate(copy, &cn, &s.p.dict);
                    copy.buff_stats = stats.clone();
                    if stats.spaces > 0 {
                        copy.issues.push(buffs::FIXED.into());
                    }
                    if stats.wraps > 0 {
                        copy.issues.push(buffs::WRAPPED.into());
                    }
                    if review_failed {
                        copy.issues.push("审校未完成，保留初稿".into());
                    }
                }
            }
        }
        if !rows.is_empty() {
            tx.send(Save::Rows(keys, rows))
                .map_err(|_| anyhow!("译文写入队列已关闭"))?;
        }
        if s.remaining == 0 {
            if let Some(f) = feed {
                f.finish(batch.file, states.remove(&batch.file).unwrap().p)?;
            }
        }
        for (pass, ids) in [(Pass::Review, review), (Pass::Repair, repair)] {
            if !ids.is_empty() {
                q.push_front(Batch {
                    ids,
                    pass,
                    file: batch.file,
                    attempt: 0,
                    ready: Instant::now(),
                })
            }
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
                &mut pool.lane,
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
                    save(&project_path(root), &s.p)?;
                }
            }
            return Err(e);
        }
    }
    Ok((0..states.len())
        .map(|n| states.remove(&n).unwrap().p)
        .collect())
}
struct Lane {
    index: usize,
    current: Arc<Config>,
    target: Option<Arc<Target>>,
    limits: Limits,
    window: usize,
    delay: Instant,
    http: reqwest::Client,
}
impl Lane {
    fn new(c: &Config, index: usize) -> Result<Self> {
        let mut builder = reqwest::Client::builder();
        if c.endpoint.starts_with("http://") {
            builder = builder.no_proxy().tls_built_in_root_certs(false)
        }
        let ceiling = c.concurrency.clamp(1, 4096);
        let http = builder
            .timeout(Duration::from_secs(c.timeout.clamp(10, 600)))
            .pool_max_idle_per_host(ceiling)
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        Ok(Self {
            index,
            current: Arc::new(c.clone()),
            target: None,
            limits: Limits::default(),
            window: ceiling.min(32),
            delay: Instant::now(),
            http,
        })
    }
    fn advance(&mut self, primary: &Config, j: &Job, reason: String) -> Result<()> {
        let next = primary
            .routes
            .get(self.index)
            .context("所有供应商均不可用")?;
        let event = json!({"from":self.current.account_name,"to":next.account_name,"model":next.model,"reason":reason,"concurrency":next.concurrency});
        j.events.lock().unwrap().push(event);
        *self = Self::new(next, self.index + 1)?;
        Ok(())
    }
}
pub struct Pool {
    rt: tokio::runtime::Runtime,
    lane: Lane,
}
impl Pool {
    pub fn new(c: &Config) -> Result<Self> {
        Ok(Self {
            rt: tokio::runtime::Builder::new_multi_thread()
                .worker_threads(3)
                .enable_all()
                .build()?,
            lane: Lane::new(c, 0)?,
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
            &mut pool.lane,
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
