//! Per-account connection pools, admission limits and local display counters.
//! All scheduling decisions happen on the coordinator thread.
use super::*;

#[derive(Default)]
struct Meter {
    active: usize,
    peak: usize,
    sent: usize,
    replies: usize,
    returned: usize,
    errors: usize,
    tokens: u64,
    latency: u64,
}

pub(super) struct Lane {
    pub(super) index: usize,
    pub(super) current: Arc<Config>,
    target: Option<Arc<Target>>,
    pub(super) limits: Limits,
    pub(super) window: usize,
    pub(super) delay: Instant,
    http: reqwest::Client,
    meter: Meter,
    pub(super) failures: usize,
    pub(super) limited_rounds: usize,
    pub(super) throttled: bool,
    pub(super) disabled: bool,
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
            meter: Meter::default(),
            failures: 0,
            limited_rounds: 0,
            throttled: false,
            disabled: false,
            current: Arc::new(c.clone()),
            target: None,
            limits: Limits::default(),
            window: ceiling.min(32),
            delay: Instant::now(),
            http,
        })
    }

    fn available(&mut self) -> bool {
        let now = Instant::now();
        if self.disabled || self.meter.active >= self.window || now < self.delay {
            return false;
        }
        // Skip JSON construction, token estimates and credential lookup for
        // lanes which cannot currently accept even the smallest request.
        self.limits.expire(now);
        if self.limits.full(&self.current) {
            return false;
        }
        self.throttled = false;
        true
    }
    fn snapshot(&self) -> Value {
        let m = &self.meter;
        json!({"id":self.current.provider_id, "name":self.current.account_name,"kind":self.current.provider_kind,
          "model":self.current.model,"active":m.active,"limit":self.window,"peak":m.peak,
          "requests":m.sent,"replies":m.replies,"rows":m.returned,"errors":m.errors,
          "tokens":m.tokens,"ms":m.latency,"disabled":self.disabled,
          "waiting":!self.disabled && (Instant::now()<self.delay || self.limits.full(&self.current))})
    }
    pub(super) fn complete(&mut self, sent: Instant, success: bool) {
        self.meter.active -= 1;
        self.meter.latency = sent.elapsed().as_millis() as u64;
        if success {
            self.meter.replies += 1;
        } else {
            self.meter.errors += 1
        }
    }
    pub(super) fn tokens(&mut self, count: u64) {
        self.meter.tokens = self.meter.tokens.saturating_add(count);
    }
}

pub(super) struct Router {
    pub(super) lanes: Vec<Lane>,
    cursor: usize,
    pub(super) parallel: bool,
    // The tape is short lived and never persisted. Only decoded translations,
    // never prompts, URLs, credentials or raw model responses, are sampled.
    tape: VecDeque<Value>,
    serial: usize,
}
impl Router {
    pub(super) fn new(c: &Config) -> Result<Self> {
        let mut lanes = vec![Lane::new(c, 0)?];
        if c.parallel {
            for (n, alt) in c.routes.iter().enumerate() {
                lanes.push(Lane::new(alt, n + 1)?);
            }
        }
        Ok(Self {
            lanes,
            cursor: 0,
            parallel: c.parallel,
            tape: VecDeque::new(),
            serial: 0,
        })
    }
    pub(super) fn limit(&self) -> usize {
        self.lanes
            .iter()
            .filter(|l| !l.disabled)
            .map(|l| l.window)
            .sum::<usize>()
            .clamp(1, 4096)
    }
    pub(super) fn first(&self) -> &Lane {
        self.lanes
            .iter()
            .find(|l| !l.disabled)
            .unwrap_or(&self.lanes[0])
    }
    pub(super) fn can_retire(&self, i: usize, c: &Config) -> bool {
        self.lanes.iter().any(|l| l.index != i && !l.disabled) || self.lanes.len() <= c.routes.len()
    }
    pub(super) fn retire(&mut self, i: usize, c: &Config, j: &Job, reason: String) -> Result<()> {
        if self.lanes[i].disabled {
            return Ok(());
        }
        if !self.parallel {
            let next = self.lanes.len();
            self.lanes.push(Lane::new(&c.routes[next - 1], next)?);
        }
        self.lanes[i].disabled = true;
        let next = self.first();
        let event = json!({"from":self.lanes[i].current.account_name,"to":next.current.account_name,
          "provider":next.current.provider_id,"model":next.current.model,"reason":reason,
          "concurrency":next.current.concurrency});
        j.events.lock().unwrap().push(event);
        Ok(())
    }
    pub(super) fn publish(&self, j: &Job) {
        let network = json!({"parallel":self.parallel,"lanes":self.lanes.iter().map(Lane::snapshot).collect::<Vec<_>>(),"tape":self.tape});
        *j.traffic.network.lock().unwrap_or_else(|p| p.into_inner()) = network;
    }
    pub(super) fn record(&mut self, i: usize, b: &Batch, p: &Project) {
        let lane = &mut self.lanes[i];
        lane.meter.returned += b.ids.len();
        self.serial += 1;
        if self.tape.len() >= 32 {
            self.tape.pop_front();
        }
        let row = &p.rows[b.ids[0]];
        self.tape
            .push_back(json!({"seq":self.serial,"id":lane.current.provider_id,
          "phase":if b.review{"审校"}else if p.file=="@names"{"专名"}else{"翻译"},
          "count":b.ids.len(),"ms":lane.meter.latency,
          "text":row.cn.chars().take(56).collect::<String>()}));
    }
    pub(super) fn dispatch(
        &mut self,
        root: &Path,
        primary: &Config,
        j: &Job,
        states: &HashMap<usize, Session>,
        q: &mut VecDeque<Batch>,
        tasks: &mut JoinSet<(usize, Response)>,
    ) -> Result<()> {
        // In failover mode drain already sent requests before using a new account.
        if !self.parallel && self.lanes.iter().any(|l| l.disabled && l.meter.active > 0) {
            return Ok(());
        }
        // Admission windows change while processing replies. A failed target exits this loop,
        // so the limit is stable for this fill pass.
        let capacity = self.limit();
        let mut attempts = q.len();
        'batch: while attempts > 0 && tasks.len() < capacity {
            j.check()?;
            attempts -= 1;
            let mut batch = q.pop_front().unwrap();
            if batch.ready > Instant::now() {
                q.push_back(batch);
                continue;
            }
            let p = &states[&batch.file].p;
            let n = self.lanes.len();
            let start = batch
                .preferred
                .filter(|i| *i < n && !self.lanes[*i].disabled)
                .unwrap_or(self.cursor % n);
            let mut too_large = 0;
            let mut checked = 0;
            for offset in 0..n {
                let i = (start + offset) % n;
                let lane = &mut self.lanes[i];
                if lane.disabled {
                    continue;
                }
                if !lane.available() {
                    continue;
                }
                checked += 1;
                let c = &lane.current;
                if lane.target.is_none() {
                    match Target::open(root, c) {
                        Ok(t) => lane.target = Some(Arc::new(t)),
                        Err(e) => {
                            if !self.can_retire(i, primary) {
                                return Err(e);
                            }
                            self.retire(i, primary, j, e.to_string())?;
                            q.push_front(batch);
                            break 'batch;
                        }
                    }
                }
                let target = lane.target.as_ref().context("尚未连接供应商")?;
                target.check(c)?;
                let body = payload(c, p, &batch.ids, batch.review);
                let cost = if c.tpm == 0 {
                    0
                } else {
                    (tokens(&body.to_string())
                        + batch
                            .ids
                            .iter()
                            .map(|ix| tokens(p.rows[*ix].source()) + 18)
                            .sum::<usize>()) as u64
                };
                if c.tpm > 0 && cost > c.tpm {
                    too_large += 1;
                    continue;
                }
                let sent = Instant::now();
                if !lane.limits.admit(c, cost, sent) {
                    continue;
                }
                j.check()?;
                j.traffic.requests.fetch_add(1, Ordering::Relaxed);
                if batch.review {
                    j.traffic.reviews.fetch_add(1, Ordering::Relaxed);
                }
                if p.file == "@names" {
                    j.traffic.terms.fetch_add(1, Ordering::Relaxed);
                }
                lane.meter.sent += 1;
                lane.meter.active += 1;
                lane.meter.peak = lane.meter.peak.max(lane.meter.active);
                batch.preferred = Some(i);
                let request = send(lane.http.clone(), target.clone(), body, batch, sent);
                tasks.spawn(async move { (i, request.await) });
                self.cursor = (i + 1) % n;
                continue 'batch;
            }
            if too_large > 0 && too_large == self.lanes.iter().filter(|l| !l.disabled).count() {
                ensure!(
                    batch.ids.len() > 1,
                    "单条输入超出每分钟 Token 预算，请提高上限"
                );
                split(q, batch);
                continue;
            }
            // All workers are busy or rate-limited. Avoid rebuilding the
            // whole pending queue's JSON while waiting for the next slot.
            if checked == 0 {
                q.push_front(batch);
                break;
            }
            q.push_back(batch);
            attempts = attempts.min(8);
        }
        Ok(())
    }
}
