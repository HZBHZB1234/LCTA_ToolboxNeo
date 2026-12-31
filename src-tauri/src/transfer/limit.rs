//! Share a fixed connection budget across bundles and their subranges.
//! Account for received bytes for the final report only.
use super::*;
use std::sync::Condvar;

pub(crate) const MAX: usize = 3;

#[derive(Default)]
struct Counters {
    active: usize,
    peak: usize,
    total: u64,
    splits: usize,
    retries: usize,
}
#[derive(Default)]
pub(crate) struct Limit {
    state: Mutex<Counters>,
    wake: Condvar,
}
pub(crate) struct Slot<'a>(&'a Limit);
impl Drop for Slot<'_> {
    fn drop(&mut self) {
        self.0.state.lock().unwrap().active -= 1;
        self.0.wake.notify_one();
    }
}
impl Limit {
    pub fn new() -> Self {
        Self::default()
    }
    pub(super) fn acquire(&self, j: &Job, split: bool) -> Result<(Slot<'_>, Option<Slot<'_>>)> {
        let mut state = self.state.lock().unwrap();
        while state.active >= MAX {
            j.check()?;
            state = self
                .wake
                .wait_timeout(state, Duration::from_millis(120))
                .unwrap()
                .0;
        }
        j.check()?;
        let extra = split && state.active + 1 < MAX;
        state.active += 1 + usize::from(extra);
        state.peak = state.peak.max(state.active);
        Ok((Slot(self), extra.then(|| Slot(self))))
    }
    pub(super) fn received(&self, n: usize) {
        self.state.lock().unwrap().total += n as u64
    }
    pub(super) fn split(&self) {
        self.state.lock().unwrap().splits += 1
    }
    pub(super) fn retry(&self) {
        self.state.lock().unwrap().retries += 1
    }
    pub fn summary(&self) -> Value {
        let w = self.state.lock().unwrap();
        json!({"limit":MAX,"peak":w.peak,"received":w.total,"splits":w.splits,"retries":w.retries})
    }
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
