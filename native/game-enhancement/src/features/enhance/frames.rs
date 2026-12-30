use super::*;

const UNLIMITED: i32 = -1;

#[derive(Clone, Copy)]
struct Preference {
    index: Field,
    rate: Field,
}

fn auto(index: i32, rate: i32) -> bool {
    index == 2 && (1..=144).contains(&rate)
}

struct FrameRate {
    get: Method,
    set: Method,
    original: Option<i32>,
    last: Option<Instant>,
}

impl FrameRate {
    fn current(&self, rt: &dyn Runtime) -> Result<i32> {
        integer(invoke(rt, self.get, Receiver::Static, &[])?)
    }

    fn write(&self, rt: &dyn Runtime, rate: i32) -> Result<()> {
        invoke(rt, self.set, Receiver::Static, &[Value::I32(rate)])?;
        if self.current(rt)? == rate {
            Ok(())
        } else {
            Err(Error::StateConflict)
        }
    }

    fn apply(&mut self, rt: &dyn Runtime, index: i32, rate: i32) -> Result<bool> {
        if !auto(index, rate) {
            // A manual selection may already have replaced our target.
            if self.original.is_some() && rate != UNLIMITED && self.current(rt)? == rate {
                self.original = None;
            }
            self.restore(rt)?;
            return Ok(false);
        }
        let now = self.current(rt)?;
        if self.original.is_some() && now == UNLIMITED {
            return Ok(false);
        }
        self.original = None;
        if now != rate {
            // This includes -1 set by somebody else. Never claim it.
            return Err(Error::StateConflict);
        }
        self.original = Some(now);
        self.write(rt, UNLIMITED)?;
        Ok(true)
    }
}

impl Properties for FrameRate {
    fn dirty(&self) -> bool {
        self.original.is_some()
    }

    fn restore(&mut self, rt: &dyn Runtime) -> Result<()> {
        let Some(original) = self.original else {
            return Ok(());
        };
        let now = self.current(rt)?;
        if now == UNLIMITED {
            self.write(rt, original)?;
        }
        self.original = None;
        if now != UNLIMITED && now != original {
            return Err(Error::StateConflict);
        }
        Ok(())
    }
}

pub(super) struct Frames(Arc<GameThread<FrameRate>>);

impl Effect for Frames {
    const ID: DisplayId = DisplayId::E08;
    type Setting = ();
    fn setting(options: &DisplayOptions) -> Option<()> {
        options.unlock_auto_fps.then_some(())
    }
    fn release(&self) -> Result<()> {
        self.0.release()
    }

    fn start(ctx: &mut FeatureContext<'_>, hooks: &mut Hooks, (): ()) -> Result<Self> {
        let rt = ctx.runtime.clone();
        let global = rt.class("", "GlobalGameManager")?;
        let tick = rt.method(global, "FixedUpdate", &[], Type::Void)?;
        let prefs = rt.class("LocalSave", "LocalPlayerPrefsManager")?;
        let instance = rt.field(prefs, "_instance")?; // inherited Singleton<LocalPlayerPrefsManager>
        let data = rt.field(prefs, "_optionData")?;
        let options = rt.class("LocalSave", "LocalGameOptionData")?;
        let battle = Preference {
            index: rt.field(options, "_battleFrameRateIndex")?,
            rate: rt.field(options, "_battleFrameRate")?,
        };
        let normal = Preference {
            index: rt.field(options, "_frameRateIndex")?,
            rate: rt.field(options, "_frameRate")?,
        };
        // Same selector as GlobalGameManager.SetFrameRateOnSceneLoaded,
        // including BattleSceneAdditive. There is no vSync getter in D.
        let is_battle = rt.method(
            rt.class("Utils", "UnityUtils")?,
            "IsBattleScene",
            &[],
            Type::Bool,
        )?;
        let app = rt.class("UnityEngine", "Application")?;
        let rate = GameThread::new(FrameRate {
            get: rt.method(app, "get_targetFrameRate", &[], Type::I32)?,
            set: rt.method(app, "set_targetFrameRate", &[Type::I32], Type::Void)?,
            original: None,
            last: None,
        });
        let state = rate.clone();
        // SAFETY: instance void FixedUpdate(), After only. All Unity calls,
        // including the final readback, run on this thread.
        unsafe {
            hooks.add(ctx, rt.target(tick)?, move |call| {
                if call.phase() != Phase::After {
                    return Ok(false);
                }
                let rt = rt.as_ref();
                state.tick(rt, |rate| {
                    if rate
                        .last
                        .is_some_and(|time| time.elapsed() < Duration::from_millis(250))
                    {
                        return Ok(false);
                    }
                    rate.last = Some(Instant::now());
                    let manager = object(rt.read(Slot {
                        field: instance,
                        on: Receiver::Static,
                    })?)?;
                    let current = manager
                        .map(|m| object(read(rt, data, m)?))
                        .transpose()?
                        .flatten();
                    let Some(current) = current else {
                        rate.restore(rt)?;
                        return Ok(false);
                    };
                    let pref = if flag(invoke(rt, is_battle, Receiver::Static, &[])?)? {
                        battle
                    } else {
                        normal
                    };
                    rate.apply(
                        rt,
                        integer(read(rt, pref.index, current)?)?,
                        integer(read(rt, pref.rate, current)?)?,
                    )
                })
            })?
        }
        Ok(Self(rate))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicI32;

    struct App(AtomicI32);
    impl Runtime for App {
        fn wait_ready(&self, _: Duration) -> Result<()> {
            Ok(())
        }
        fn call(&self, method: Method, on: Receiver, args: &[Value], _: CallMode) -> Result<Value> {
            assert_eq!(on, Receiver::Static);
            match (method.0.get(), args) {
                (1, []) => Ok(Value::I32(self.0.load(Ordering::Relaxed))),
                (2, [Value::I32(rate)]) => {
                    self.0.store(*rate, Ordering::Relaxed);
                    Ok(Value::Void)
                }
                _ => Err(Error::MethodNotFound),
            }
        }
    }

    fn rate() -> FrameRate {
        FrameRate {
            get: Method(NonZeroUsize::new(1).unwrap()),
            set: Method(NonZeroUsize::new(2).unwrap()),
            original: None,
            last: None,
        }
    }

    #[test]
    fn ownership_tracks_only_auto_and_yields_on_external_change() {
        let app = App(AtomicI32::new(60));
        let mut rate = rate();
        for (index, value) in [(0, 30), (1, 60), (2, 0), (2, 145), (3, 144)] {
            assert!(!rate.apply(&app, index, value).unwrap());
            assert_eq!(rate.current(&app), Ok(60));
        }
        assert!(rate.apply(&app, 2, 60).unwrap());
        assert_eq!(rate.current(&app), Ok(-1));
        assert!(!rate.apply(&app, 2, 60).unwrap());
        rate.restore(&app).unwrap();
        rate.restore(&app).unwrap();
        assert_eq!(rate.current(&app), Ok(60));
        rate.apply(&app, 2, 60).unwrap();
        app.0.store(30, Ordering::Relaxed);
        assert_eq!(rate.apply(&app, 2, 60), Err(Error::StateConflict));
        rate.restore(&app).unwrap();
        assert_eq!(rate.current(&app), Ok(30));
        app.0.store(-1, Ordering::Relaxed);
        assert_eq!(rate.apply(&app, 2, 60), Err(Error::StateConflict));
        assert!(!rate.dirty());
    }

    #[test]
    fn manual_selection_and_release_conflict_preserve_the_game_target() {
        let app = App(AtomicI32::new(90));
        let mut rate = rate();
        rate.apply(&app, 2, 90).unwrap();
        rate.apply(&app, 1, 60).unwrap();
        assert_eq!(rate.current(&app), Ok(90));
        rate.apply(&app, 2, 90).unwrap();
        app.0.store(60, Ordering::Relaxed);
        rate.apply(&app, 1, 60).unwrap();
        assert_eq!(rate.current(&app), Ok(60));
        assert!(!rate.dirty());
        rate.apply(&app, 2, 60).unwrap();
        app.0.store(75, Ordering::Relaxed);
        let stats = Stats::default();
        *stats.error.lock().unwrap() = rate.restore(&app).err();
        let mut receipt = neo_game_enhancement::Receipt::default();
        stats.report(DisplayId::E08, &mut receipt);
        assert_eq!(receipt.error.as_deref(), Some("fps_conflict"));
        assert_eq!(rate.current(&app), Ok(75));
    }

    #[test]
    fn release_is_serviced_by_the_next_game_tick() {
        let app = App(AtomicI32::new(144));
        let mut rate = rate();
        rate.apply(&app, 2, 144).unwrap();
        let state = GameThread::new(rate);
        std::thread::scope(|scope| {
            let release = scope.spawn(|| state.release());
            while !state.releasing.load(Ordering::Acquire) {
                std::thread::yield_now();
            }
            state.tick(&app, |_| panic!("must only restore")).unwrap();
            release.join().unwrap().unwrap();
        });
        assert_eq!(app.0.load(Ordering::Relaxed), 144);
    }
}
