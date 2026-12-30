use super::*;
use crate::{events::EventBus, hooks::HookRegistry, state::StateStore};
use neo_game_enhancement::Feedback;
use std::{cell::RefCell, sync::atomic::AtomicU8};

// A hook cannot borrow the control thread's context across the native call.
// Keep a separate write ledger per invocation, paired by the dispatcher's
// Before/After on the same thread. Nested entries must not scale twice.
thread_local! {
    static SCOPES: RefCell<Vec<(FeatureId, StateStore)>> = const { RefCell::new(Vec::new()) };
}

fn scoped(
    rt: &Arc<dyn Runtime>,
    id: FeatureId,
    phase: Phase,
    before: impl FnOnce(&mut FeatureContext<'_>) -> Result<bool>,
) -> Result<bool> {
    if phase == Phase::After {
        let mut state = SCOPES.with(|stack| {
            let mut stack = stack.borrow_mut();
            let (owner, state) = stack.pop().ok_or(Error::RestoreIncomplete)?;
            if owner != id {
                return Err(Error::RestoreIncomplete);
            }
            Ok(state)
        })?;
        state.restore(rt.as_ref(), id)?;
        return Ok(false);
    }
    let nested = SCOPES.with(|stack| {
        let mut stack = stack.borrow_mut();
        let nested = stack.iter().any(|(owner, _)| *owner == id);
        stack.push((id, StateStore::default()));
        nested
    });
    if nested {
        return Ok(false);
    }
    let mut state = StateStore::default();
    // This short-lived context shares only the owner and runtime. No patch,
    // event, feedback or persistent ledger from the host crosses threads.
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        before(&mut FeatureContext {
            id,
            runtime: rt,
            state: &mut state,
            out: super::super::output(&mut Feedback::default(), id),
            hooks: &mut HookRegistry::default(),
            events: &EventBus::default(),
        })
    }))
    .unwrap_or(Err(Error::FeatureFailed));
    // On a failed second input undo the first one before entering Zoom.
    // Keep any failed restore in the scope for another attempt at After.
    let result = result.or_else(|error| {
        state.restore(rt.as_ref(), id)?;
        Err(error)
    });
    SCOPES.with(|stack| {
        if let Some((_, entry)) = stack.borrow_mut().last_mut() {
            *entry = state;
        }
    });
    result
}

fn scalar(value: Value) -> Result<f32> {
    match value {
        Value::F32(x) if x.is_finite() => Ok(x),
        Value::F32(_) => Err(Error::InvalidArgument),
        _ => Err(Error::FieldType),
    }
}

fn strength(value: f32, percent: u8) -> Option<f32> {
    // Zero skips a void CamShake. No random draws, reseeding, or changes
    // to the randomness, vibrato, direction or duration inputs.
    (percent != 0).then(|| value * (f32::from(percent) / 100.0))
}

pub(super) struct Shake(Arc<AtomicU8>);

impl Effect for Shake {
    const ID: DisplayId = DisplayId::E02;
    type Setting = u8;
    fn setting(options: &DisplayOptions) -> Option<u8> {
        let percent = options.shake_percent.clamp(0, 100) as u8;
        (percent < 100).then_some(percent)
    }
    fn update(&self, value: u8) {
        self.0.store(value, Ordering::Relaxed);
    }
    fn start(ctx: &mut FeatureContext<'_>, hooks: &mut Hooks, value: u8) -> Result<Self> {
        let rt = ctx.runtime.clone();
        let appearance = rt.class("SD", "CharacterAppearance")?;
        let base = rt.class("", "CharacterAppearanceMarker_CameraShaker")?;
        let field = rt.field(base, "strength")?;
        let classes = [
            base,
            rt.class("", "CharacterAppearanceMarker_CameraShaker_Detail")?,
            rt.class("", "CharacterAppearanceMarker_CameraShaker_Rotation")?,
        ];
        let targets = classes
            .into_iter()
            .map(|class| {
                rt.target(rt.method(class, "CamShake", &[Type::Object(appearance)], Type::Void)?)
            })
            .collect::<Result<Vec<_>>>()?;
        let percent = Arc::new(AtomicU8::new(value));
        for target in targets {
            let percent = percent.clone();
            let rt = rt.clone();
            let id = ctx.id();
            // SAFETY: D 727848-727909. All three receive only this and
            // CharacterAppearance. Strength is the inherited float input.
            unsafe {
                hooks.add(ctx, target, move |call| {
                    scoped(&rt, id, call.phase(), |ctx| {
                        let amount = percent.load(Ordering::Relaxed);
                        if amount == 0 {
                            call.set_result(None)?;
                            return Ok(true);
                        }
                        let marker = this(call)?;
                        let original = scalar(read(rt.as_ref(), field, marker)?)?;
                        if let Some(next) = strength(original, amount) {
                            ctx.write(
                                Slot {
                                    field,
                                    on: Receiver::Instance(marker),
                                },
                                Value::F32(next),
                            )?;
                        }
                        Ok(true)
                    })
                })?
            }
        }
        Ok(Self(percent))
    }
}

struct Zoom {
    v1: Field,
    v2: Field,
    view: Field,
    battle: Field,
    encounter: Field,
    current: Field,
    use_fov: Field,
    fov: Field,
    blending: Field,
    target: Field,
    default_fov: Method,
}

// Build D Vector3 is three consecutive Single fields. Zoom and ResetZoom
// consume x (maximum zoom). Reject other layouts instead of guessing.
fn default_size(value: Value) -> Result<f32> {
    let Value::ValueType(_, bytes) = value else {
        return Err(Error::FieldType);
    };
    let [a, b, c, d, _, _, _, _, _, _, _, _] = bytes.as_slice() else {
        return Err(Error::FieldType);
    };
    let size = f32::from_le_bytes([*a, *b, *c, *d]);
    if (1.0..179.0).contains(&size) {
        Ok(size)
    } else {
        Err(Error::InvalidArgument)
    }
}

fn scaled(base: f32, original: f32, percent: u8) -> Result<f32> {
    if percent == 100 {
        return Ok(original);
    }
    let value = base + (original - base) * (f32::from(percent) / 100.0);
    if (0.0..180.0).contains(&value) {
        Ok(value)
    } else {
        Err(Error::InvalidArgument)
    }
}

impl Zoom {
    fn install(
        ctx: &mut FeatureContext<'_>,
        hooks: &mut Hooks,
        percent: Arc<AtomicU8>,
    ) -> Result<()> {
        let id = ctx.id();
        let rt = ctx.runtime.clone();
        let class = rt.class("", "BattleCamManager")?;
        let field = |name| rt.field(class, name);
        let zoom = Self {
            v1: field("_isActorAlone")?,
            v2: field("_isZoomActorAloneV2Active")?,
            view: field("_curViewType")?,
            battle: field("defaultZoom_Battle")?,
            encounter: field("defaultZoom_Encounter")?,
            current: field("_curMaxZoom")?,
            use_fov: field("_zoomActorAloneV2UseFov")?,
            fov: field("_zoomActorAloneV2Fov")?,
            blending: field("_zoomActorAloneV2EntryBlendActive")?,
            target: field("_zoomActorAloneV2TargetMaxZoom")?,
            default_fov: rt.method(class, "GetDefaultTargetFov", &[Type::F32], Type::F32)?,
        };
        let target = rt.target(rt.method(class, "Zoom", &[], Type::Void)?)?;
        // SAFETY: D 65067-65073, instance void Zoom(). Keep the original
        // camera motion and only substitute the close-up inputs it consumes.
        unsafe {
            hooks.add(ctx, target, move |call| {
                scoped(&rt, id, call.phase(), |ctx| {
                    zoom.apply(ctx, this(call)?, percent.load(Ordering::Relaxed))
                })
            })
        }
    }

    fn apply(&self, ctx: &mut FeatureContext<'_>, camera: Object, percent: u8) -> Result<bool> {
        let rt = ctx.runtime.as_ref();
        let get = |field| read(rt, field, camera);
        let v2 = flag(get(self.v2)?)?;
        if !v2 && !flag(get(self.v1)?)? {
            return Ok(false);
        }
        let defaults = match integer(get(self.view)?)? {
            2 | 4 => self.battle, // VIEW_TYPE.BATTLE / SKILL
            3 => self.encounter,
            _ => return Ok(false),
        };
        let base = default_size(get(defaults)?)?;
        let on = Receiver::Instance(camera);
        let fov = v2 && flag(get(self.use_fov)?)?;
        let (base, first, second) = if fov {
            (
                scalar(invoke(rt, self.default_fov, on, &[Value::F32(base)])?)?,
                self.fov,
                None,
            )
        } else {
            let blend = v2 && flag(get(self.blending)?)?;
            (base, self.current, blend.then_some(self.target))
        };
        for field in [Some(first), second].into_iter().flatten() {
            let original = scalar(get(field)?)?;
            let next = scaled(base, original, percent)?;
            if next != original {
                ctx.write(Slot { field, on }, Value::F32(next))?;
            }
        }
        Ok(true)
    }
}

pub(super) struct Lock;
impl Effect for Lock {
    const ID: DisplayId = DisplayId::E03;
    type Setting = ();
    fn setting(options: &DisplayOptions) -> Option<()> {
        options.lock_skill_zoom.then_some(())
    }
    fn start(ctx: &mut FeatureContext<'_>, hooks: &mut Hooks, (): ()) -> Result<Self> {
        Zoom::install(ctx, hooks, Arc::new(AtomicU8::new(0)))?;
        Ok(Self)
    }
}

pub(super) struct Scale(Arc<AtomicU8>);
impl Effect for Scale {
    const ID: DisplayId = DisplayId::E04;
    type Setting = u8;
    fn setting(options: &DisplayOptions) -> Option<u8> {
        // UI sends Some(SKILL_ZOOM_ON_PERCENT = 60) on first enable.
        // None always means off. Identity needs no patch.
        let percent = options.skill_zoom_percent?.clamp(0, 150) as u8;
        (!options.lock_skill_zoom && percent != 100).then_some(percent)
    }
    fn update(&self, value: u8) {
        self.0.store(value, Ordering::Relaxed);
    }
    fn start(ctx: &mut FeatureContext<'_>, hooks: &mut Hooks, value: u8) -> Result<Self> {
        let percent = Arc::new(AtomicU8::new(value));
        Zoom::install(ctx, hooks, percent.clone())?;
        Ok(Self(percent))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::Class;
    use std::collections::BTreeMap;

    struct Camera(Mutex<BTreeMap<Field, Value>>);

    impl Runtime for Camera {
        fn wait_ready(&self, _: Duration) -> Result<()> {
            Ok(())
        }
        fn read(&self, slot: Slot) -> Result<Value> {
            self.0
                .lock()
                .unwrap()
                .get(&slot.field)
                .cloned()
                .ok_or(Error::FieldNotFound)
        }
        fn compare_exchange(&self, slot: Slot, expected: &Value, next: &Value) -> Result<bool> {
            let mut fields = self.0.lock().unwrap();
            let value = fields.get_mut(&slot.field).ok_or(Error::FieldNotFound)?;
            if !value.same(expected) {
                return Ok(false);
            }
            *value = next.clone();
            Ok(true)
        }
        fn call(&self, _: Method, _: Receiver, args: &[Value], _: CallMode) -> Result<Value> {
            match args {
                [Value::F32(30.)] => Ok(Value::F32(60.)),
                _ => Err(Error::InvalidArgument),
            }
        }
    }

    #[test]
    fn encounter_blend_fov_rollback_and_foreign_writes() {
        let nz = |n| NonZeroUsize::new(n).unwrap();
        let field = |n| Field(nz(n));
        let zoom = Zoom {
            v1: field(1),
            v2: field(2),
            view: field(3),
            battle: field(4),
            encounter: field(5),
            current: field(6),
            use_fov: field(7),
            fov: field(8),
            blending: field(9),
            target: field(10),
            default_fov: Method(nz(11)),
        };
        let defaults = [30f32, 1., 2.]
            .into_iter()
            .flat_map(f32::to_le_bytes)
            .collect();
        let camera = Arc::new(Camera(Mutex::new(BTreeMap::from([
            (zoom.v2, Value::Bool(true)),
            (zoom.view, Value::I32(3)),
            (zoom.encounter, Value::ValueType(Class(nz(12)), defaults)),
            (zoom.current, Value::F32(10.)),
            (zoom.blending, Value::Bool(true)),
            (zoom.use_fov, Value::Bool(false)),
            (zoom.fov, Value::F32(40.)),
        ]))));
        let rt: Arc<dyn Runtime> = camera.clone();
        let owner = FeatureId::Display(DisplayId::E04);
        let apply = |phase| scoped(&rt, owner, phase, |ctx| zoom.apply(ctx, Object(nz(1)), 50));
        let get = |field| camera.0.lock().unwrap()[&field].clone();
        // A missing second input must roll back the first before the call.
        assert_eq!(apply(Phase::Before), Err(Error::FieldNotFound));
        assert_eq!(get(zoom.current), Value::F32(10.));
        apply(Phase::After).unwrap();
        camera
            .0
            .lock()
            .unwrap()
            .insert(zoom.target, Value::F32(20.));
        assert_eq!(apply(Phase::Before), Ok(true));
        assert_eq!(get(zoom.current), Value::F32(20.));
        assert_eq!(get(zoom.target), Value::F32(25.));
        assert_eq!(apply(Phase::Before), Ok(false));
        apply(Phase::After).unwrap();
        assert_eq!(get(zoom.target), Value::F32(25.));
        apply(Phase::After).unwrap();
        assert_eq!(get(zoom.target), Value::F32(20.));
        assert_eq!(get(zoom.current), Value::F32(10.));
        camera
            .0
            .lock()
            .unwrap()
            .insert(zoom.use_fov, Value::Bool(true));
        apply(Phase::Before).unwrap();
        assert_eq!(get(zoom.fov), Value::F32(50.));
        assert_eq!(get(zoom.current), Value::F32(10.));
        camera.0.lock().unwrap().insert(zoom.fov, Value::F32(44.));
        assert_eq!(apply(Phase::After), Err(Error::RestoreIncomplete));
        assert_eq!(get(zoom.fov), Value::F32(44.));
    }

    #[test]
    fn amplitudes_and_identity() {
        assert_eq!(strength(0.25, 0), None);
        assert_eq!(strength(0.25, 40), Some(0.1));
        assert_eq!(strength(0.25, 100), Some(0.25));
        assert_eq!(scaled(40., 20., 0), Ok(40.));
        assert_eq!(scaled(40., 20., 60), Ok(28.));
        assert_eq!(scaled(40., 20., 100), Ok(20.));
        assert_eq!(scaled(40., 20., 150), Ok(10.));
        assert!(scaled(40., 0., 150).is_err());
        assert!(scaled(40., f32::NAN, 30).is_err());
    }

    #[test]
    fn lock_precedes_scale_and_inactive_mode_runs_first() {
        let mut opts = DisplayOptions::default();
        assert_eq!(Scale::setting(&opts), None);
        opts.skill_zoom_percent = Some(neo_game_enhancement::SKILL_ZOOM_ON_PERCENT);
        assert_eq!(Scale::setting(&opts), Some(60));
        opts.skill_zoom_percent = Some(151);
        assert_eq!(Scale::setting(&opts), Some(150));
        opts.lock_skill_zoom = true;
        assert_eq!(Scale::setting(&opts), None);
        assert_eq!(Lock::setting(&opts), Some(()));
        let mut order = [
            FeatureId::Display(DisplayId::E03),
            FeatureId::Display(DisplayId::E04),
        ];
        order_zoom(&mut order, &opts);
        assert_eq!(order[0], FeatureId::Display(DisplayId::E04));
    }
}
