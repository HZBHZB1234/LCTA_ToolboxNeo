use super::*;
use std::ffi::CString;
pub(super) fn bind(b: &mut Binder) -> Result<()> {
    b.a.api.string_new.ok_or("string_api")?;
    b.listen(
        "UI.Utility.UITextMaker",
        "GetSuccessRateToText",
        &[K::R4],
        None,
    )
}
fn label(rate: f32) -> Option<String> {
    (0.0..=1.0)
        .contains(&rate)
        .then(|| format!("{:.1}%", rate.abs() * 100.0))
}
pub(super) fn replace(s: &Source, rate: f32) -> Result<Option<usize>> {
    let Some(value) = label(rate) else {
        return Ok(None);
    };
    let text = CString::new(value).map_err(|_| "invalid_text")?;
    let result = unsafe { (s.a.api.string_new.ok_or("string_api")?)(text.as_ptr()) } as usize;
    if result == 0 {
        return Err("string_allocation");
    }
    if !s.active() {
        return Ok(None);
    }
    s.hit();
    Ok(Some(result))
}
#[test]
fn e01_bounds_and_original() {
    for (x, t) in [
        (0., "0.0%"),
        (0.5, "50.0%"),
        (0.7641, "76.4%"),
        (1., "100.0%"),
    ] {
        assert_eq!(label(x).as_deref(), Some(t))
    }
    for x in [f32::NAN, f32::INFINITY, -0.1, 1.01] {
        assert!(label(x).is_none())
    }
}
