//! Display features. All bindings are lazy, scoped to a single activation.
mod camera;
mod frames;
mod story;
mod ui;

use super::{Feature, FeatureContext, Features, Output};
use crate::{
    hooks::{Call, Phase, Subscription, Target},
    runtime::{
        CallMode, Error, Field, Method, Object, Receiver, Result, Runtime, Slot, Type, Value,
    },
};
use neo_game_enhancement::{DisplayId, DisplayOptions, FeatureId, Options};
use std::{
    num::NonZeroUsize,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

pub(super) fn register(features: &mut Features) -> Result<()> {
    features.register(Module::<Precise>::default())?;
    features.register(Module::<camera::Shake>::default())?;
    features.register(Module::<camera::Lock>::default())?;
    features.register(Module::<camera::Scale>::default())?;
    features.register(Module::<ui::BattleUi>::default())?;
    features.register(Module::<frames::Frames>::default())?;
    features.register(Module::<story::Story>::default())
}

// Both modes own the same physical entry. Always release the outgoing
// subscriber first, including a single Apply switching E04 directly to E03.
pub(super) fn order_zoom(order: &mut [FeatureId], options: &DisplayOptions) {
    if options.lock_skill_zoom {
        let pos = |id| order.iter().position(|key| *key == FeatureId::Display(id));
        if let (Some(lock), Some(scale)) = (pos(DisplayId::E03), pos(DisplayId::E04)) {
            order.swap(lock, scale);
        }
    }
}

trait Effect: Sized + Send {
    const ID: DisplayId;
    type Setting;
    fn setting(options: &DisplayOptions) -> Option<Self::Setting>;
    fn start(ctx: &mut FeatureContext<'_>, hooks: &mut Hooks, value: Self::Setting)
        -> Result<Self>;
    fn update(&self, _value: Self::Setting) {}
    fn release(&self) -> Result<()> {
        Ok(())
    }
}

struct Module<T> {
    active: Option<T>,
    hooks: Hooks,
}

impl<T> Default for Module<T> {
    fn default() -> Self {
        Self {
            active: None,
            hooks: Hooks::default(),
        }
    }
}

impl<T: Effect> Feature for Module<T> {
    fn id(&self) -> FeatureId {
        FeatureId::Display(T::ID)
    }

    fn configure(&mut self, ctx: &mut FeatureContext<'_>, options: &Options) -> Result<()> {
        let display = &options.display;
        let setting = T::setting(display);
        ctx.out.receipt.message = None;
        if let Some(value) = setting {
            if let Some(active) = &self.active {
                active.update(value);
            } else {
                self.hooks.remove(ctx)?;
                self.hooks.stats = Arc::default();
                match T::start(ctx, &mut self.hooks, value) {
                    Ok(active) => self.active = Some(active),
                    Err(error) => {
                        self.hooks.remove(ctx)?;
                        return Err(error);
                    }
                }
            }
        } else {
            self.stop(ctx)?;
            // Same precedence as the source's zoom_lock / elif scale.
            if T::ID == DisplayId::E04
                && display.lock_skill_zoom
                && display.skill_zoom_percent.is_some()
            {
                ctx.out.receipt.message = Some("锁定技能缩放优先，比例暂不生效".into());
            }
        }
        let key = serde_json::to_value(T::ID).map_err(|_| Error::FeatureFailed)?;
        let values = serde_json::to_value(display).map_err(|_| Error::FeatureFailed)?;
        ctx.out.receipt.value = values
            .get(key.as_str().ok_or(Error::FeatureFailed)?)
            .cloned();
        Ok(())
    }

    fn feedback(&self, out: Output<'_>) {
        out.receipt.hits = self.hooks.stats.hits.load(Ordering::Relaxed);
        if self.active.is_some() {
            self.hooks.stats.report(T::ID, out.receipt);
        }
    }

    fn stop(&mut self, ctx: &mut FeatureContext<'_>) -> Result<()> {
        if let Some(active) = &self.active {
            active.release()?;
        }
        self.hooks.remove(ctx)?;
        if self.active.is_some() {
            // A property can have been taken over just before the final tick.
            self.hooks.stats.report(T::ID, ctx.out.receipt);
        }
        self.active = None;
        ctx.restore()
    }
}

#[derive(Default)]
struct Stats {
    hits: AtomicU64,
    error: Mutex<Option<Error>>,
}

impl Stats {
    fn report(&self, id: DisplayId, receipt: &mut neo_game_enhancement::Receipt) {
        if receipt.error.is_none() {
            if let Ok(error) = self.error.try_lock() {
                receipt.error = error.map(|e| match (id, e) {
                    (DisplayId::E08, Error::StateConflict) => "fps_conflict".into(),
                    _ => e.to_string(),
                });
            }
        }
    }
}

#[derive(Default)]
struct Hooks {
    handles: Vec<Subscription>,
    stats: Arc<Stats>,
}

impl Hooks {
    /// Returns true for an effective change, false for an observation.
    /// # Safety
    /// The caller must bind the exact signature and preserve foreign invariants.
    unsafe fn add(
        &mut self,
        ctx: &mut FeatureContext<'_>,
        target: Target,
        callback: impl Fn(&mut Call<'_>) -> Result<bool> + Send + Sync + 'static,
    ) -> Result<()> {
        let stats = self.stats.clone();
        // SAFETY: the caller supplies a typed target and callback. The hook
        // dispatcher catches panics at the boundary. No lifecycle lock is held.
        let handle = unsafe {
            ctx.install(target, move |call| match callback(call) {
                Ok(true) => {
                    stats.hits.fetch_add(1, Ordering::Relaxed);
                }
                Ok(false) => {}
                Err(e) => {
                    if let Ok(mut error) = stats.error.try_lock() {
                        *error = Some(e);
                    }
                }
            })?
        };
        self.handles.push(handle);
        Ok(())
    }

    fn remove(&mut self, ctx: &mut FeatureContext<'_>) -> Result<()> {
        self.handles.retain(|&id| ctx.uninstall(id).is_err());
        if self.handles.is_empty() {
            Ok(())
        } else {
            Err(Error::RestoreIncomplete)
        }
    }
}

// Unity properties have accessors, not writable metadata fields. Keep their
// originals on the owning game thread. Only the serial control thread may wait.
trait Properties {
    fn dirty(&self) -> bool;
    fn restore(&mut self, rt: &dyn Runtime) -> Result<()>;
}

struct GameThread<T> {
    state: Mutex<T>,
    releasing: AtomicBool,
}

impl<T: Properties> GameThread<T> {
    fn new(state: T) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(state),
            releasing: AtomicBool::new(false),
        })
    }

    fn tick(&self, rt: &dyn Runtime, work: impl FnOnce(&mut T) -> Result<bool>) -> Result<bool> {
        // The control thread only holds this lock for a brief probe or a short
        // restore/apply. Waiting here guarantees a releasing request is
        // serviced by the next game tick instead of being starved by probes.
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if self.releasing.load(Ordering::Acquire) {
            state.restore(rt)?;
            return Ok(false);
        }
        work(&mut state)
    }

    fn release(&self) -> Result<()> {
        self.releasing.store(true, Ordering::Release);
        let start = Instant::now();
        loop {
            if self.state.try_lock().is_ok_and(|s| !s.dirty()) {
                return Ok(());
            }
            if start.elapsed() >= Duration::from_millis(450) {
                return Err(Error::RestoreIncomplete);
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

fn this(call: &Call<'_>) -> Result<Object> {
    call.args()
        .first()
        .and_then(|&raw| NonZeroUsize::new(raw as usize))
        .map(Object)
        .ok_or(Error::InstanceType)
}

fn read(rt: &dyn Runtime, field: Field, object: Object) -> Result<Value> {
    rt.read(Slot {
        field,
        on: Receiver::Instance(object),
    })
}

fn object(value: Value) -> Result<Option<Object>> {
    match value {
        Value::Object(o) => Ok(o),
        _ => Err(Error::FieldType),
    }
}

fn flag(value: Value) -> Result<bool> {
    match value {
        Value::Bool(v) => Ok(v),
        _ => Err(Error::FieldType),
    }
}

// SCENE_STATE and VIEW_TYPE both have an Int32 underlying type in build D.
fn integer(value: Value) -> Result<i32> {
    match value {
        Value::I32(n) => Ok(n),
        Value::ValueType(_, data) => Ok(i32::from_le_bytes(
            data.try_into().map_err(|_| Error::FieldType)?,
        )),
        _ => Err(Error::FieldType),
    }
}

fn invoke(rt: &dyn Runtime, method: Method, on: Receiver, args: &[Value]) -> Result<Value> {
    rt.call(method, on, args, CallMode::Invoke)
}

struct Precise;

fn percentage(rate: f32) -> Option<String> {
    (0.0..=1.0)
        .contains(&rate)
        .then(|| format!("{:.1}%", f64::from(rate.abs()) * 100.0))
}

impl Effect for Precise {
    const ID: DisplayId = DisplayId::E01;
    type Setting = ();
    fn setting(options: &DisplayOptions) -> Option<()> {
        options.precise_win_rate.then_some(())
    }
    fn start(ctx: &mut FeatureContext<'_>, hooks: &mut Hooks, (): ()) -> Result<Self> {
        let rt = ctx.runtime.clone();
        let maker = rt.class("UI.Utility", "UITextMaker")?;
        let method = rt.method(maker, "GetSuccessRateToText", &[Type::F32], Type::String)?;
        let target = rt.target(method)?;
        // SAFETY: dump D 1125943, static float in slot zero, managed String
        // reference (Pointer in RAX). target rejects hidden return buffers.
        unsafe {
            hooks.add(ctx, target, move |call| {
                if call.phase() != Phase::After {
                    return Ok(false);
                }
                let &[bits] = call.args() else {
                    return Err(Error::AbiUnsupported);
                };
                let Some(label) = percentage(f32::from_bits(bits as u32)) else {
                    return Ok(false);
                };
                let string = rt.new_string(&label)?;
                call.set_result(Some(string.0.get() as u64))?;
                Ok(true)
            })?
        }
        Ok(Self)
    }
}

#[cfg(test)]
mod tests;
