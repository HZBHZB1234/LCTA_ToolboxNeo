use super::*;
use crate::runtime::Class;

fn nz(value: usize) -> NonZeroUsize {
    NonZeroUsize::new(value).unwrap()
}

#[test]
fn percentages_preserve_invalid_or_out_of_range_results() {
    for (rate, expected) in [
        (-0.0, "0.0%"),
        (0.0, "0.0%"),
        (0.7641, "76.4%"),
        (1.0, "100.0%"),
    ] {
        assert_eq!(percentage(rate).as_deref(), Some(expected));
    }
    for rate in [-0.01, 1.01, f32::NAN, f32::NEG_INFINITY, f32::INFINITY] {
        assert_eq!(percentage(rate), None);
    }
}

struct Missing(Error);
impl Runtime for Missing {
    fn wait_ready(&self, _: Duration) -> Result<()> {
        Ok(())
    }
    fn class(&self, _: &str, _: &str) -> Result<Class> {
        if self.0 == Error::ClassNotFound {
            Err(self.0)
        } else {
            Ok(Class(nz(1)))
        }
    }
    fn method(&self, _: Class, _: &str, _: &[Type], _: Type) -> Result<Method> {
        if self.0 == Error::MethodNotFound {
            Err(self.0)
        } else {
            Ok(Method(nz(1)))
        }
    }
    fn field(&self, _: Class, _: &str) -> Result<Field> {
        Err(self.0)
    }
    fn target(&self, _: Method) -> Result<Target> {
        Err(self.0)
    }
}

fn initialized(rt: Arc<dyn Runtime>) -> Features {
    let mut f = Features::initialize(rt, Duration::from_secs(1)).unwrap();
    register(&mut f).unwrap();
    f.configure(&Options::default()).unwrap();
    f
}

#[test]
fn all_display_ids_are_unique_lazy_and_report_their_own_failure() {
    let mut f = initialized(Arc::new(Missing(Error::ClassNotFound)));
    let baseline = f.feedback();
    assert_eq!(
        baseline
            .receipts
            .keys()
            .filter(|id| matches!(id, FeatureId::Display(_)))
            .count(),
        DisplayId::ALL.len()
    );
    assert_eq!(register(&mut f), Err(Error::DuplicateFeature));
    for &id in DisplayId::ALL {
        let mut next = Options::default();
        match id {
            DisplayId::E01 => next.display.precise_win_rate = true,
            DisplayId::E02 => next.display.shake_percent = 0,
            DisplayId::E03 => next.display.lock_skill_zoom = true,
            DisplayId::E04 => next.display.skill_zoom_percent = Some(60),
            DisplayId::E07 => next.display.hidden.hud = true,
            DisplayId::E08 => next.display.unlock_auto_fps = true,
            DisplayId::M01 => next.display.auto_skip_story = true,
        }
        assert!(f.validate(&Options::default(), &next, &[]).is_empty());
        assert_eq!(f.configure(&next), Err(Error::ClassNotFound));
        f.rollback(&Options::default()).unwrap();
        let feedback = f.feedback();
        for (key, receipt) in &feedback.receipts {
            assert_eq!(
                receipt.error.as_deref(),
                (*key == FeatureId::Display(id)).then_some("class_not_found")
            );
        }
        f.configure(&Options::default()).unwrap();
    }
    f.stop().unwrap();
    f.stop().unwrap();
}

#[test]
fn unsupported_abi_and_missing_members_are_not_silent() {
    for error in [
        Error::MethodNotFound,
        Error::AbiUnsupported,
        Error::FieldNotFound,
    ] {
        let mut f = initialized(Arc::new(Missing(error)));
        let mut options = Options::default();
        let id = if error == Error::FieldNotFound {
            options.display.shake_percent = 50;
            DisplayId::E02
        } else {
            options.display.precise_win_rate = true;
            DisplayId::E01
        };
        assert_eq!(f.configure(&options), Err(error));
        assert_eq!(
            f.feedback().receipts[&FeatureId::Display(id)]
                .error
                .as_deref(),
            Some(error.code())
        );
    }
}

#[cfg(all(windows, target_arch = "x86_64", target_env = "msvc"))]
mod win64 {
    use super::*;
    use crate::hooks::{Abi, PatchGate, PatchGuard};
    use std::sync::atomic::AtomicU32;

    // Private, non-overlapping leaf functions. Only this test calls them,
    // synchronously, while its own registry holds the corresponding targets.
    std::arch::global_asm!(
        r#"
.text
.p2align 4
.globl neo_display_text
neo_display_text:
    mov eax, 17
    ret
.macro neo_display_observe name
.p2align 4
.globl \name
\name:
    mov eax, [rcx]
    mov [rcx+4], eax
    ret
.endm
neo_display_observe neo_display_shake
neo_display_observe neo_display_detail
neo_display_observe neo_display_rotation
neo_display_observe neo_display_zoom
"#
    );
    unsafe extern "system" {
        fn neo_display_text(rate: f32) -> usize;
        fn neo_display_shake(marker: *const AtomicU32, actor: usize);
        fn neo_display_detail(marker: *const AtomicU32, actor: usize);
        fn neo_display_rotation(marker: *const AtomicU32, actor: usize);
        fn neo_display_zoom(camera: *const AtomicU32);
    }

    struct Gate;
    impl PatchGuard for Gate {}
    impl PatchGate for Gate {
        fn enter(&self) -> Result<Box<dyn PatchGuard + '_>> {
            Ok(Box::new(Gate))
        }
    }

    struct Fake([AtomicU32; 2]);
    impl Runtime for Fake {
        fn wait_ready(&self, _: Duration) -> Result<()> {
            Ok(())
        }
        fn class(&self, ns: &str, name: &str) -> Result<Class> {
            Ok(Class(nz(match (ns, name) {
                ("UI.Utility", "UITextMaker") => 1,
                ("", "CharacterAppearanceMarker_CameraShaker") => 2,
                ("", "CharacterAppearanceMarker_CameraShaker_Detail") => 3,
                ("", "CharacterAppearanceMarker_CameraShaker_Rotation") => 4,
                ("", "BattleCamManager") => 5,
                ("SD", "CharacterAppearance") => 6,
                _ => return Err(Error::ClassNotFound),
            })))
        }
        fn method(&self, class: Class, name: &str, args: &[Type], ret: Type) -> Result<Method> {
            match (class.0.get(), name, args, ret) {
                (1, "GetSuccessRateToText", [Type::F32], Type::String)
                | (2..=4, "CamShake", [Type::Object(_)], Type::Void)
                | (5, "Zoom", [], Type::Void)
                | (5, "GetDefaultTargetFov", [Type::F32], Type::F32) => Ok(Method(class.0)),
                _ => Err(Error::MethodNotFound),
            }
        }
        fn new_string(&self, text: &str) -> Result<Object> {
            if text == "76.4%" {
                Ok(Object(nz(0x1_0000_0001)))
            } else {
                Err(Error::InvokeFailed)
            }
        }
        fn field(&self, _: Class, name: &str) -> Result<Field> {
            Ok(Field(nz(match name {
                "strength" | "_curMaxZoom" => 1,
                "_isActorAlone" => 2,
                "_isZoomActorAloneV2Active" => 3,
                "_curViewType" => 4,
                "defaultZoom_Battle" => 5,
                _ => 6,
            })))
        }
        fn read(&self, slot: Slot) -> Result<Value> {
            Ok(match slot.field.0.get() {
                1 => Value::F32(f32::from_bits(self.0[0].load(Ordering::Relaxed))),
                2 => Value::Bool(true),
                3 => Value::Bool(false),
                4 => Value::ValueType(Class(nz(7)), 2i32.to_le_bytes().into()),
                5 => Value::ValueType(
                    Class(nz(8)),
                    [40f32, 1., 2.]
                        .into_iter()
                        .flat_map(f32::to_le_bytes)
                        .collect(),
                ),
                _ => return Err(Error::FieldNotFound),
            })
        }
        fn compare_exchange(&self, _: Slot, expected: &Value, next: &Value) -> Result<bool> {
            let (Value::F32(old), Value::F32(new)) = (expected, next) else {
                return Err(Error::FieldType);
            };
            Ok(self.0[0]
                .compare_exchange(
                    old.to_bits(),
                    new.to_bits(),
                    Ordering::SeqCst,
                    Ordering::SeqCst,
                )
                .is_ok())
        }
        fn target(&self, method: Method) -> Result<Target> {
            use Abi::*;
            let (addr, args, ret): (*const (), &[Abi], _) = match method.0.get() {
                1 => (neo_display_text as *const (), &[F32], Some(Pointer)),
                2 => (neo_display_shake as *const (), &[Pointer, Pointer], None),
                3 => (neo_display_detail as *const (), &[Pointer, Pointer], None),
                4 => (neo_display_rotation as *const (), &[Pointer, Pointer], None),
                5 => (neo_display_zoom as *const (), &[Pointer], None),
                _ => return Err(Error::MethodNotFound),
            };
            // SAFETY: the test owns each private leaf and has no concurrent callers.
            unsafe { Target::new(nz(addr as usize), args, ret, Arc::new(Gate)) }
        }
    }

    #[test]
    fn pointer_result_void_skip_field_scopes_and_hot_switch() {
        let rt = Arc::new(Fake([AtomicU32::new(20f32.to_bits()), AtomicU32::new(0)]));
        let mut f = initialized(rt.clone());
        let mut options = Options::default();
        options.display.precise_win_rate = true;
        options.display.shake_percent = 50;
        options.display.skill_zoom_percent = Some(60);
        f.configure(&options).unwrap();
        f.configure(&options).unwrap();
        let ptr = rt.0.as_ptr();
        let observed = || f32::from_bits(rt.0[1].load(Ordering::Relaxed));
        // SAFETY: ptr refers to the two live contiguous words in Fake.
        unsafe {
            assert_eq!(neo_display_text(0.7641), 0x1_0000_0001);
            assert_eq!(neo_display_text(f32::NAN), 17);
            assert_eq!(neo_display_text(2.), 17);
            for shake in [neo_display_shake, neo_display_detail, neo_display_rotation] {
                rt.0[1].store(0, Ordering::Relaxed);
                shake(ptr, 0);
                assert_eq!(observed(), 10.);
                assert_eq!(rt.0[0].load(Ordering::Relaxed), 20f32.to_bits());
            }
            neo_display_zoom(ptr);
            assert_eq!(observed(), 28.);
            options.display.shake_percent = 0;
            options.display.lock_skill_zoom = true;
            f.configure(&options).unwrap();
            neo_display_shake(ptr, 0);
            assert_eq!(observed(), 28.);
            neo_display_zoom(ptr);
            assert_eq!(observed(), 40.);
            assert!(f.feedback().receipts[&FeatureId::Display(DisplayId::E04)]
                .message
                .is_some());
            options.display.lock_skill_zoom = false;
            f.configure(&options).unwrap();
            neo_display_zoom(ptr);
            assert_eq!(observed(), 28.);
            f.configure(&Options::default()).unwrap();
            neo_display_zoom(ptr);
            assert_eq!(observed(), 20.);
            assert_eq!(neo_display_text(0.7641), 17);
            f.configure(&options).unwrap();
            f.stop().unwrap();
            f.stop().unwrap();
            assert_eq!(neo_display_text(0.7641), 17);
        }
    }
}
