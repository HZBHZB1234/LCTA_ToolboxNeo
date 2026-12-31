//! A single connection budget for both files and subranges.
use super::*;
use std::sync::Condvar;
use std::time::Instant;
pub(crate) const MAX: usize = 8;
const STEPS: [usize; 4] = [3, 4, 6, MAX];

struct Window {
    step: usize,
    active: usize,
    peak: usize,
    bytes: u64,
    since: Instant,
    baseline: Option<f64>,
    settled: bool,
    total: u64,
    splits: usize,
    retries: usize,
}

impl Window {
    fn advance(&mut self, speed: f64) {
        if let Some(previous) = self.baseline {
            if speed < previous * 1.08 {
                self.step = self.step.saturating_sub(1);
                self.settled = true;
                return;
            }
        }
        if self.step + 1 < STEPS.len() {
            self.baseline = Some(speed);
            self.step += 1;
        } else {
            self.settled = true;
        }
    }
}
pub(crate) struct Limit {
    window: Mutex<Window>,
    wake: Condvar,
}
pub(crate) struct Slot<'a>(&'a Limit);
impl Drop for Slot<'_> {
    fn drop(&mut self) {
        self.0.window.lock().unwrap().active -= 1;
        self.0.wake.notify_one();
    }
}
impl Limit {
    pub fn new() -> Self {
        Self {
            window: Mutex::new(Window {
                step: 0,
                active: 0,
                peak: 0,
                bytes: 0,
                since: Instant::now(),
                baseline: None,
                settled: false,
                total: 0,
                splits: 0,
                retries: 0,
            }),
            wake: Condvar::new(),
        }
    }
    fn grant<'a>(&'a self, w: &mut Window) -> Slot<'a> {
        if w.active == 0 {
            w.since = Instant::now();
            w.bytes = 0
        }
        w.active += 1;
        w.peak = w.peak.max(w.active);
        Slot(self)
    }
    pub(super) fn acquire(&self, j: &Job, split: bool) -> Result<(Slot<'_>, Option<Slot<'_>>)> {
        let mut w = self.window.lock().unwrap();
        while w.active >= STEPS[w.step] {
            j.check()?;
            w = self
                .wake
                .wait_timeout(w, Duration::from_millis(120))
                .unwrap()
                .0;
        }
        j.check()?;
        let slot = self.grant(&mut w);
        let extra = (split && w.active < STEPS[w.step]).then(|| self.grant(&mut w));
        Ok((slot, extra))
    }
    pub(super) fn received(&self, n: usize) {
        let mut w = self.window.lock().unwrap();
        w.bytes += n as u64;
        w.total += n as u64;
        let secs = w.since.elapsed().as_secs_f64();
        if !w.settled && secs >= 5.0 && w.active >= STEPS[w.step] {
            let bps = w.bytes as f64 / secs;
            w.advance(bps);
            w.bytes = 0;
            w.since = Instant::now();
            self.wake.notify_all();
        }
    }
    pub(super) fn split(&self) {
        self.window.lock().unwrap().splits += 1
    }
    pub(super) fn retry(&self) {
        self.window.lock().unwrap().retries += 1
    }
    pub fn summary(&self) -> Value {
        let w = self.window.lock().unwrap();
        json!({"limit":STEPS[w.step],"peak":w.peak,"received":w.total,"splits":w.splits,"retries":w.retries})
    }
}

#[test]
fn backs_off_when_more_connections_do_not_help() {
    let limit = Limit::new();
    let mut w = limit.window.lock().unwrap();
    for (speed, n) in [(500., 4), (750., 6), (1000., 8), (1010., 6)] {
        w.advance(speed);
        assert_eq!(STEPS[w.step], n);
    }
    assert!(w.settled);
}

#[test]
fn spare_range_uses_a_real_slot() {
    let limit = Limit::new();
    let j = Job::default();
    let (_a, b) = limit.acquire(&j, true).unwrap();
    assert!(b.is_some());
    let (_c, d) = limit.acquire(&j, true).unwrap();
    assert!(d.is_none());
    assert_eq!(limit.summary()["peak"], 3);
    j.stop.store(true, Ordering::Relaxed);
    assert!(limit.acquire(&j, false).is_err());
}
