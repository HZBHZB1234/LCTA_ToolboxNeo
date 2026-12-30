use super::*;
use crate::state::{FieldKey, RestorePolicy, StateStore, Value};
const SHAKER: &str = "CharacterAppearanceMarker_CameraShaker";
const CAM: &str = "BattleCamManager";

pub(super) fn bind(b: &mut Binder) -> Result<()> {
    if b.id == "E02" {
        for suffix in ["", "_Detail", "_Rotation"] {
            b.listen(&format!("{SHAKER}{suffix}"), "CamShake", &[K::Class], None)?;
        }
        Ok(())
    } else {
        b.listen(CAM, "Zoom", &[], None)
    }
}
fn scaled(base: f32, original: f32, pct: u8) -> Result<f32> {
    if !base.is_finite() || !original.is_finite() || pct > 150 {
        return Err("camera_range");
    }
    if pct == 100 {
        return Ok(original);
    }
    let n = base + (original - base) * f32::from(pct) / 100.;
    if !n.is_finite() || n < 0. || n >= 180. {
        return Err("camera_range");
    }
    Ok(n)
}
struct Temporary(StateStore);
impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = self.0.restore_all();
    }
}
impl Temporary {
    fn change(&self, loc: (FieldKey, usize), base: f32, pct: u8) -> Result<()> {
        let (key, bound) = loc;
        let Value::F32(original) = self
            .0
            .read(key, K::R4, bound)
            .map_err(|_| "camera_bounds")?
        else {
            return Err("camera_type");
        };
        let next = scaled(base, original, pct)?;
        if next != original {
            self.0
                .write(
                    key,
                    K::R4,
                    Value::F32(next),
                    bound,
                    RestorePolicy::RestoreOnStop,
                    "visual",
                )
                .map_err(|_| "camera_write")?;
        }
        Ok(())
    }
}
pub(super) fn begin(s: &Source, obj: usize) -> Result<Option<Restore>> {
    let a = &s.a;
    let guard = Temporary(StateStore::new(3));
    if s.id == "E02" {
        guard.change(
            a.location(obj, SHAKER, "strength", K::R4)?,
            0.,
            s.o.display.shake,
        )?;
    } else {
        let v2 = a.flag(obj, CAM, "_isZoomActorAloneV2Active")?;
        if !v2 && !a.flag(obj, CAM, "_isActorAlone")? {
            return Ok(None);
        }
        let (key, bound) = a.location(obj, CAM, "_curViewType", K::ValueType)?;
        let view = guard.0.read(key, K::I4, bound).map_err(|_| "view_type")?;
        let field = match view {
            Value::I32(2 | 4) => "defaultZoom_Battle",
            Value::I32(3) => "defaultZoom_Encounter",
            _ => return Ok(None),
        };
        // Vector3.x is the default max zoom set by the game for this view.
        let (key, bound) = a.location(obj, CAM, field, K::ValueType)?;
        let Value::F32(base) = guard
            .0
            .read(key, K::R4, bound)
            .map_err(|_| "camera_bounds")?
        else {
            return Err("camera_type");
        };
        if !(1.0..179.0).contains(&base) {
            return Err("camera_range");
        }
        let pct = if s.id == "E03" {
            0
        } else {
            s.o.features.zoom_percent.ok_or("zoom_missing")?
        };
        if v2 && a.flag(obj, CAM, "_zoomActorAloneV2UseFov")? {
            let result = a.invoke(
                obj,
                CAM,
                "GetDefaultTargetFov",
                &[K::R4],
                &mut [(&base as *const f32) as usize],
                K::R4,
            )?;
            let fov = unsafe { std::ptr::read_unaligned(a.unbox(result)?.cast::<f32>()) };
            guard.change(
                a.location(obj, CAM, "_zoomActorAloneV2Fov", K::R4)?,
                fov,
                pct,
            )?;
        } else {
            guard.change(a.location(obj, CAM, "_curMaxZoom", K::R4)?, base, pct)?;
            if v2 && a.flag(obj, CAM, "_zoomActorAloneV2EntryBlendActive")? {
                guard.change(
                    a.location(obj, CAM, "_zoomActorAloneV2TargetMaxZoom", K::R4)?,
                    base,
                    pct,
                )?;
            }
        }
    }
    let (shared, id, epoch) = (s.shared.clone(), s.id, s.epoch);
    s.hit();
    Ok(Some(Box::new(move || {
        let result = guard.0.restore_all();
        if !result.complete {
            shared.fault(id, epoch, "restore_incomplete")
        }
        drop(guard)
    })))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn e02_scope_and_third_party() {
        for pct in [0, 50, 100] {
            let mut strength = 0.25f32;
            let loc = (FieldKey::new((&mut strength as *mut f32) as usize, 0), 4);
            let tmp = Temporary(StateStore::new(1));
            tmp.change(loc, 0., pct).unwrap();
            assert_eq!(strength, 0.25 * f32::from(pct) / 100.);
            if pct == 50 {
                strength = 0.75;
            }
            drop(tmp);
            assert_eq!(strength, if pct == 50 { 0.75 } else { 0.25 });
        }
    }
    #[test]
    fn e03_lock() {
        assert_eq!(scaled(40., 70., 0), Ok(40.))
    }
    #[test]
    fn e04_amplitude() {
        assert_eq!(scaled(40., 20., 50), Ok(30.));
        assert_eq!(scaled(40., 20., 100), Ok(20.));
        assert!(scaled(40., f32::NAN, 1).is_err())
    }
}
