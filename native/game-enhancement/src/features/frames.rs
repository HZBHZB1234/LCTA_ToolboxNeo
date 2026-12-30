//! E08. Restore on the engine thread, even after normal subscribers detach.
//!
//! Current metadata (12-24) exposes `QualitySettings.vSyncCount { set; }` and
//! `set_vSyncCount(int)` but no getter, so vertical sync cannot be read back
//! or restored safely. E08 therefore owns only `Application.targetFrameRate`
//! and leaves vertical sync untouched. If the game runs with vertical sync
//! enabled the frame cap may stay in effect; that is the documented downgrade
//! instead of guessing a restore value.
use super::*;
use crate::state::{StateStore, Value};
const MANAGER: &str = "LocalSave.LocalPlayerPrefsManager";
const OPTIONS: &str = "LocalSave.LocalGameOptionData";
const APP: &str = "UnityEngine.Application";
const GLOBAL: &str = "GlobalGameManager";
const UNLOCKED: i32 = -1;
#[derive(Default)]
struct State {
    /// Original `Application.targetFrameRate` while we own the unlock.
    owned: Option<i32>,
    release: bool,
    failed: bool,
    last: Option<Instant>,
}
#[derive(Default)]
pub(super) struct Override {
    state: Mutex<State>,
    listener: Mutex<Option<Subscription>>,
}
impl Override {
    pub(super) fn release(&self) {
        if let Ok(mut state) = self.state.lock() {
            state.release = true
        }
    }
    pub(super) fn wait_restored(&self) -> bool {
        let start = Instant::now();
        loop {
            if let Ok(state) = self.state.lock() {
                if state.owned.is_none() {
                    return !state.failed;
                }
            }
            if start.elapsed() > Duration::from_millis(450) {
                return false;
            }
            std::thread::sleep(Duration::from_millis(5))
        }
    }
}
fn auto(index: i32, rate: i32) -> bool {
    index == 2 && (1..=144).contains(&rate)
}
fn read(a: &Access, path: &str, get: &str) -> Result<i32> {
    let boxed = a.invoke(0, path, get, &[], &mut [], K::I4)?;
    Ok(unsafe { a.unbox(boxed)?.cast::<i32>().read_unaligned() })
}
fn current(a: &Access) -> Result<i32> {
    read(a, APP, "get_targetFrameRate")
}
fn write(a: &Access, path: &str, set: &str, mut value: i32) -> Result<()> {
    a.invoke(
        0,
        path,
        set,
        &[K::I4],
        &mut [(&mut value as *mut i32) as usize],
        K::Void,
    )?;
    Ok(())
}
/// Only restore our own unlock (`targetFrameRate == -1`); if the game or
/// another plugin already replaced it, leave the value alone.
fn restore_plan(rate: i32, now: i32) -> Option<i32> {
    (now == -1).then_some(rate)
}
fn restore(a: &Access, state: &mut State) -> Result<()> {
    let Some(rate) = state.owned else {
        return Ok(());
    };
    let now = current(a)?;
    // Never overwrite a value taken over by the game or a different plugin.
    if let Some(value) = restore_plan(rate, now) {
        write(a, APP, "set_targetFrameRate", value)?
    }
    state.owned = None;
    if now != -1 && now != rate {
        return Err("fps_conflict");
    }
    if current(a)? != rate {
        state.failed = true;
        return Err("restore_incomplete");
    }
    Ok(())
}
struct RestoreTick {
    shared: Arc<Shared>,
    a: Access,
}
impl HookSubscriber for RestoreTick {
    fn on_phase(&self, c: &HookCall) {
        if c.phase != Phase::Return || self.shared.shutdown.load(Ordering::Acquire) {
            return;
        }
        if let Ok(mut state) = self.shared.fps.state.try_lock() {
            if state.release
                && state.owned.is_some()
                && self.a.current()
                && restore(&self.a, &mut state).is_err()
            {
                state.failed = true
            }
        }
    }
}
pub(super) fn bind(b: &mut Binder) -> Result<()> {
    // QualitySettings exposes only a vSyncCount setter in the current build;
    // do not bind a getter that does not exist. Only the frame-rate property is
    // read and restored.
    b.a.method(APP, "get_targetFrameRate", &[], K::I4, true)?;
    b.a.method(APP, "set_targetFrameRate", &[K::I4], K::Void, true)?;
    let fps = &b.shared.fps;
    let mut sub = fps.listener.lock().map_err(|_| "fps_listener")?;
    if sub.is_none() {
        let method = b.a.method(GLOBAL, "FixedUpdate", &[], K::Void, false)?;
        *sub = Some(
            b.hooks
                .subscribe(
                    method.pointer,
                    Arc::new(RestoreTick {
                        shared: b.shared.clone(),
                        a: b.a.clone(),
                    }),
                )
                .map_err(|e| e.code())?,
        );
    }
    b.listen(GLOBAL, "FixedUpdate", &[], Some(tick))?;
    let mut state = fps.state.lock().map_err(|_| "fps_state")?;
    state.release = false;
    state.last = None;
    Ok(())
}
fn tick(s: &Source, call: &HookCall) -> Result<()> {
    let mut state = s.shared.fps.state.try_lock().map_err(|_| "fps_busy")?;
    if state.release
        || state
            .last
            .is_some_and(|t| t.elapsed() < Duration::from_millis(250))
    {
        return Ok(());
    }
    state.last = Some(Instant::now());
    let result = apply(s, call, &mut state);
    if result.is_err() {
        state.release = true;
    }
    result
}
fn apply(s: &Source, call: &HookCall, state: &mut State) -> Result<()> {
    let a = &s.a;
    let (key, bound) = a.location(call.args[0], GLOBAL, "sceneState", K::ValueType)?;
    let scene = StateStore::new(1)
        .read(key, K::I4, bound)
        .map_err(|_| "scene_state")?;
    let prefix = match scene {
        Value::I32(1) => "_battleFrameRate",
        Value::I32(0 | 2..=9) => "_frameRate",
        _ => return restore(a, state),
    };
    let prefs = a.existing(MANAGER)?;
    if prefs == 0 {
        return restore(a, state);
    }
    let opts = a.reference(prefs, MANAGER, "_optionData", K::Class)?;
    if opts == 0 {
        return restore(a, state);
    }
    let rate = a.int(opts, OPTIONS, prefix)?;
    let index = a.int(opts, OPTIONS, &format!("{prefix}Index"))?;
    if !auto(index, rate) {
        // A manual setting can already have been applied by the game.
        if state.owned.is_some() {
            let now = current(a)?;
            if now == rate {
                state.owned = None;
                return Ok(());
            }
        }
        return restore(a, state);
    }
    let now = current(a)?;
    if state.owned.is_some() {
        if now == UNLOCKED {
            s.hit();
            return Ok(());
        }
        if now != rate {
            return Err("fps_conflict");
        }
        // A settings or scene callback has already replaced our target.
        state.owned = None;
    }
    if now != rate {
        return Err("fps_conflict");
    }
    if !s.active() {
        return Ok(());
    }
    state.owned = Some(now);
    write(a, APP, "set_targetFrameRate", UNLOCKED)?;
    if current(a)? != UNLOCKED {
        return Err("fps_readback");
    }
    s.hit();
    Ok(())
}
#[test]
fn e08_index_not_rate() {
    assert!(!auto(0, 30));
    assert!(!auto(1, 60));
    assert!(auto(2, 60));
    assert!(auto(2, 144));
    assert!(!auto(3, 144));
    assert!(!auto(2, -1));
}
#[test]
fn e08_release_only_owned_rate() {
    assert_eq!(restore_plan(144, -1), Some(144));
    assert_eq!(restore_plan(144, 30), None);
    assert_eq!(restore_plan(60, -1), Some(60));
    // Already restored by the game: nothing to write.
    assert_eq!(restore_plan(60, 60), None);
    assert_eq!(UNLOCKED, -1);
}
