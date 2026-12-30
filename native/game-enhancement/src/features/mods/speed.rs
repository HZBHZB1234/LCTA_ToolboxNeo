//! Unity exposes timeScale as a property, never a Field. As with E08, keep
//! its typed write ledger on the game thread. Do not fabricate a Slot or
//! issue UnityEngine.Time calls from the control thread.
use super::*;
use std::{
    sync::atomic::AtomicI32,
    time::{Duration, Instant},
};

fn percent(option: NumberOption) -> Result<Option<i32>> {
    Ok(setting(option, 50, 2000)?.map(|n| n.min(1000)))
}

#[derive(Clone, Copy, Default, Debug, PartialEq)]
enum Ownership {
    #[default]
    Free,
    Written(f32),
    Conflict,
}

struct TimeLedger {
    get: Method,
    set: Method,
    owner: Ownership,
}

impl TimeLedger {
    fn read(&self, rt: &dyn Runtime) -> Result<f32> {
        match invoke(rt, self.get, Receiver::Static, &[])? {
            Value::F32(value) => Ok(value),
            _ => Err(Error::FieldType),
        }
    }

    fn conflict(&mut self) -> Result<bool> {
        self.owner = Ownership::Conflict;
        Err(Error::StateConflict)
    }

    // Only claim a normal 1x baseline. A pause, slow motion or any external
    // write yields ownership until the next activation, including at stop.
    fn reconcile(&mut self, rt: &dyn Runtime, target: Option<f32>) -> Result<bool> {
        let expected = match self.owner {
            Ownership::Free if target.is_none() => return Ok(false),
            Ownership::Free => 1.0,
            Ownership::Written(value) => value,
            Ownership::Conflict => return Ok(false),
        };
        let now = self.read(rt)?;
        if now.to_bits() != expected.to_bits() {
            return self.conflict();
        }
        let next = target.unwrap_or(1.0);
        if now == next {
            return Ok(false);
        }
        // Record before invoking: even an exception during readback must
        // leave a restoration obligation. A failed restore remains retryable.
        let previous = self.owner;
        if target.is_some() {
            self.owner = Ownership::Written(next);
        }
        let write = invoke(rt, self.set, Receiver::Static, &[Value::F32(next)]);
        let back = self.read(rt)?;
        if back == next {
            self.owner = if next == 1.0 {
                Ownership::Free
            } else {
                Ownership::Written(next)
            };
        } else if back == now {
            self.owner = previous;
            if let Err(e) = write {
                return Err(e);
            }
            if previous == Ownership::Free {
                return self.conflict();
            }
            // Still own the earlier value. Keep the obligation to restore it.
            return Err(Error::StateConflict);
        } else {
            return self.conflict();
        }
        if write? != Value::Void {
            return Err(Error::FieldType);
        }
        Ok(target.is_some())
    }
}

struct Active {
    ledger: Mutex<TimeLedger>,
    // Zero requests release. Valid active targets start at 50 percent.
    requested: AtomicI32,
    stats: Stats,
}

impl Active {
    fn tick(&self, rt: &dyn Runtime) {
        let Ok(mut ledger) = self.ledger.try_lock() else {
            return;
        };
        let percent = self.requested.load(Ordering::Acquire);
        let target = (percent != 0).then_some(percent as f32 / 100.0);
        match ledger.reconcile(rt, target) {
            Ok(true) => self.stats.hit(),
            Ok(false) => {}
            Err(e) => self.stats.fail(e),
        }
    }

    fn release(&self) -> Result<()> {
        self.requested.store(0, Ordering::Release);
        let start = Instant::now();
        loop {
            if self
                .ledger
                .try_lock()
                .is_ok_and(|s| !matches!(s.owner, Ownership::Written(_)))
            {
                return Ok(());
            }
            if start.elapsed() >= Duration::from_millis(450) {
                return Err(Error::RestoreIncomplete);
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn report(&self, receipt: &mut Receipt) {
        self.stats.report(receipt);
        if receipt.error.as_deref() == Some(Error::StateConflict.code()) {
            receipt.error = Some("time_conflict".into());
            receipt.message = Some("全局时间与目标不一致，外部设置的倍率将保留".into());
        }
    }
}

#[derive(Default)]
pub(super) struct Speed {
    active: Option<Arc<Active>>,
    hooks: Hooks,
}

impl Speed {
    fn install(&mut self, ctx: &mut FeatureContext<'_>, active: Arc<Active>) -> Result<()> {
        let rt = ctx.runtime.clone();
        let canvas = rt.class("UnityEngine", "Canvas")?;
        let tick = rt.method(canvas, "SendPreWillRenderCanvases", &[], Type::Void)?;
        // SAFETY: D 2471854 static void, observation only. This entry is
        // distinct from E07's SendWillRenderCanvases and E08's FixedUpdate.
        unsafe {
            self.hooks.add(ctx, rt.target(tick)?, move |call| {
                if call.phase() == Phase::After {
                    active.tick(rt.as_ref());
                }
            })
        }
    }
}

impl Feature for Speed {
    fn id(&self) -> FeatureId {
        FeatureId::Mod(ModId::M02)
    }

    fn configure(&mut self, ctx: &mut FeatureContext<'_>, options: &Options) -> Result<()> {
        if options.mods.damage_layer == DamageLayer::Armor {
            return Ok(()); // Let M06 reject the whole configuration first.
        }
        let Some(pct) = percent(options.mods.speed)? else {
            ctx.out.receipt.value = None;
            ctx.out.receipt.message = None;
            return self.stop(ctx);
        };
        ctx.out.receipt.value = Some(pct.into());
        ctx.out.receipt.message = Some(format!(
            "全局时间 {:.2}×，可能影响演出和计时{}",
            pct as f32 / 100.0,
            if pct < options.mods.speed.value {
                "，已按 10× 上限生效"
            } else {
                ""
            }
        ));
        if let Some(state) = &self.active {
            if self.hooks.0.is_empty() {
                return Err(Error::RestoreIncomplete);
            }
            state.requested.store(pct, Ordering::Release);
            return Ok(());
        }
        let rt = ctx.runtime.clone();
        let time = rt.class("UnityEngine", "Time")?;
        let state = Arc::new(Active {
            ledger: Mutex::new(TimeLedger {
                get: rt.method(time, "get_timeScale", &[], Type::F32)?,
                set: rt.method(time, "set_timeScale", &[Type::F32], Type::Void)?,
                owner: Ownership::Free,
            }),
            requested: AtomicI32::new(pct),
            stats: Stats::default(),
        });
        self.install(ctx, state.clone())?;
        self.active = Some(state);
        Ok(())
    }

    fn feedback(&self, out: Output<'_>) {
        if let Some(active) = &self.active {
            active.report(out.receipt);
        }
    }

    fn stop(&mut self, ctx: &mut FeatureContext<'_>) -> Result<()> {
        if let Some(state) = self.active.clone() {
            // Features::stop also uninstalls all hooks after a timeout.
            // A retry must service the retained ledger on a new game tick.
            if self.hooks.0.is_empty() {
                self.install(ctx, state.clone())?;
            }
            if let Err(e) = state.release() {
                self.hooks.remove(ctx)?;
                return Err(e);
            }
            state.report(ctx.out.receipt);
        }
        self.hooks.remove(ctx)?;
        self.active = None;
        ctx.restore()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU32;

    struct Clock(AtomicU32);
    impl Runtime for Clock {
        fn wait_ready(&self, _: Duration) -> Result<()> {
            Ok(())
        }
        fn call(&self, method: Method, on: Receiver, args: &[Value], _: CallMode) -> Result<Value> {
            assert_eq!(on, Receiver::Static);
            match (method.0.get(), args) {
                (1, []) => Ok(Value::F32(f32::from_bits(self.0.load(Ordering::Relaxed)))),
                (2, [Value::F32(rate)]) => {
                    self.0.store(rate.to_bits(), Ordering::Relaxed);
                    Ok(Value::Void)
                }
                _ => Err(Error::InvalidArgument),
            }
        }
    }

    fn active() -> Active {
        Active {
            ledger: Mutex::new(TimeLedger {
                get: Method(NonZeroUsize::new(1).unwrap()),
                set: Method(NonZeroUsize::new(2).unwrap()),
                owner: Ownership::Free,
            }),
            requested: AtomicI32::new(50),
            stats: Stats::default(),
        }
    }

    #[test]
    fn limit_and_switch() {
        assert_eq!(percent(NumberOption::disabled(175)), Ok(None));
        let target = |value| {
            percent(NumberOption {
                enabled: true,
                value,
            })
        };
        for value in [50, 100, 150, 1000, 1001, 2000] {
            assert_eq!(target(value), Ok(Some(value.min(1000))));
        }
        for value in [49, 2001] {
            assert_eq!(target(value), Err(Error::InvalidArgument));
        }
    }

    #[test]
    fn release_on_tick_restores_and_verifies_once() {
        let rt = Clock(AtomicU32::new(1f32.to_bits()));
        let state = active();
        state.tick(&rt);
        state.tick(&rt);
        assert_eq!(state.stats.hits.load(Ordering::Relaxed), 1);
        assert_eq!(state.ledger.lock().unwrap().read(&rt), Ok(0.5));
        state.requested.store(1000, Ordering::Release);
        state.tick(&rt);
        assert_eq!(state.ledger.lock().unwrap().read(&rt), Ok(10.0));
        std::thread::scope(|scope| {
            let wait = scope.spawn(|| state.release());
            while state.requested.load(Ordering::Acquire) != 0 {
                std::thread::yield_now();
            }
            state.tick(&rt);
            wait.join().unwrap().unwrap();
        });
        assert_eq!(state.ledger.lock().unwrap().read(&rt), Ok(1.0));
        state.release().unwrap();
    }

    #[test]
    fn yields_to_external_time_including_at_stop() {
        for before in [true, false] {
            let rt = Clock(AtomicU32::new(1f32.to_bits()));
            let state = active();
            if !before {
                state.tick(&rt);
                state.requested.store(0, Ordering::Release);
            }
            rt.0.store(0f32.to_bits(), Ordering::Relaxed);
            state.tick(&rt);
            state.tick(&rt);
            state.release().unwrap();
            assert_eq!(state.ledger.lock().unwrap().read(&rt), Ok(0.0));
            let mut receipt = Receipt::default();
            state.report(&mut receipt);
            assert_eq!(receipt.error.as_deref(), Some("time_conflict"));
        }
    }
}
