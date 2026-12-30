use super::*;
use neo_game_enhancement::display::Point;
const EFFECT: &str = "RPGSystem.RpgInteractableEffect";
const HUD: &str = "RPGSystem.RPGUIMainHud";
const VM: &str = "RPGSystem.RpgMainHudViewModel";
pub(super) fn bind(b: &mut Binder) -> Result<()> {
    b.scene()?;
    b.listen(HUD, "OnDisable", &[], Some(exit))?;
    if b.id == "B14" {
        return b.listen(HUD, "Update", &[], Some(hud));
    }
    if b.id == "E11" {
        b.listen(HUD, "Update", &[], Some(player))?
    }
    b.listen(EFFECT, "Update", &[], Some(marker))
}
fn exit(s: &Source, _: &HookCall) -> Result<()> {
    s.update(|v| {
        v.points.clear();
        v.data.panel.exploration = None
    });
    Ok(())
}
fn hud(s: &Source, c: &HookCall) -> Result<()> {
    let mut skip = false;
    s.update(|v| {
        skip = v
            .rpg_at
            .is_some_and(|t| t.elapsed() < Duration::from_millis(300))
    });
    if skip {
        return Ok(());
    }
    let vm = s.a.reference(c.args[0], HUD, "_vm", K::Class)?;
    if vm == 0 {
        return Ok(());
    }
    let data = s.a.get(vm, VM, "get_CurrentRuntimeData", K::Class)?;
    if data == 0 {
        return Ok(());
    }
    let n = |getter| {
        s.a.number(data, "RPGSystem.RpgPlayerRuntimeData", getter, K::I4)
    };
    let label = format!(
        "探索角色已就绪 · HP {} / {} · MP {} / {}",
        n("get_CurrentHp")?,
        n("get_MaxHp")?,
        n("get_CurrentMp")?,
        n("get_MaxMp")?
    );
    s.update(|v| {
        v.rpg_at = Some(Instant::now());
        v.data.panel.exploration = Some(label)
    });
    s.hit();
    Ok(())
}
fn player(s: &Source, c: &HookCall) -> Result<()> {
    let vm = s.a.reference(c.args[0], HUD, "_vm", K::Class)?;
    if vm == 0 {
        return Ok(());
    }
    let player = s.a.reference(vm, VM, "_player", K::Class)?;
    if !s.a.is(player, "RPGSystem.RpgPlayerManager")? {
        return Ok(());
    }
    let pos = s.a.get(
        player,
        "RPGSystem.RpgPlayerManager",
        "GetPlayerPosition",
        K::ValueType,
    )?;
    record(s, pos, 0)
}
fn category(key: &str) -> u8 {
    match key.to_ascii_lowercase().as_str() {
        "chest" => 1,
        "door" | "theaterfloorentry" | "theaterseat" | "teleport" => 2,
        "switch" | "sign" | "hiddenobject" => 4,
        _ => 8,
    }
}
fn marker(s: &Source, c: &HookCall) -> Result<()> {
    if s.id == "E11"
        && s.o.features.markers != 0
        && s.shared.view.lock().is_ok_and(|v| {
            v.data
                .receipts
                .get("E10")
                .is_some_and(|r| r.error.is_none())
        })
    {
        // E10 already samples these markers for the shared map.
        return Ok(());
    }
    let a = &s.a;
    let obj = c.args[0];
    if !a.flag(obj, EFFECT, "_visible")? || !a.flag(obj, EFFECT, "_resolved")? {
        return Ok(());
    }
    let renderer = a.reference(obj, EFFECT, "_sortRef", K::Class)?;
    if renderer == 0 {
        return Ok(());
    }
    let visible = a.get(
        renderer,
        "UnityEngine.Renderer",
        "get_isVisible",
        K::Boolean,
    )?;
    if unsafe { *a.unbox(visible)? } == 0 {
        return Ok(());
    }
    // The effect key identifies a particle prefab, not an object category.
    let stationary = "RPGSystem.RpgStationaryObject";
    let prop = a.parent(obj, stationary)?;
    let kind = if prop != 0 {
        let data = a.get(prop, stationary, "get_Data", K::Class)?;
        if data == 0 {
            return Ok(());
        }
        let key = a.string(
            a.reference(data, "RPGSystem.RpgStationaryObjectData", "type", K::String)?,
            64,
        )?;
        category(&key)
    } else if a.parent(obj, "RPGSystem.NPC.RpgNpcController")? != 0 {
        16
    } else {
        8
    };
    let mask = s.o.features.markers;
    if mask != 0 && mask & kind == 0 {
        return Ok(());
    }
    let transform = a.get(obj, "UnityEngine.Component", "get_transform", K::Class)?;
    record(
        s,
        a.get(
            transform,
            "UnityEngine.Transform",
            "get_position",
            K::ValueType,
        )?,
        kind,
    )
}
fn point(x: f32, y: f32, kind: u8) -> Option<Point> {
    if !x.is_finite() || !y.is_finite() || x.abs() > 100000. || y.abs() > 100000. {
        return None;
    }
    Some(Point {
        x: (x * 10.).round() as i32,
        y: (y * 10.).round() as i32,
        kind,
    })
}
fn record(s: &Source, boxed: usize, kind: u8) -> Result<()> {
    let pos = unsafe { s.a.unbox(boxed)?.cast::<[f32; 3]>().read_unaligned() };
    let Some(p) = point(pos[0], pos[1], kind) else {
        return Ok(());
    };
    s.update(|v| {
        let now = Instant::now();
        v.points.retain(|(t, q)| {
            t.elapsed() < Duration::from_millis(650) && *q != p && !(kind == 0 && q.kind == 0)
        });
        if v.points.len() < 96 {
            v.points.push((now, p))
        }
    });
    s.hit();
    Ok(())
}
#[test]
fn e10_categories() {
    assert_eq!(category("Chest"), 1);
    assert_eq!(category("Custom"), 8);
    assert_eq!(category("Teleport"), 2)
}
#[test]
fn e11_bounds_and_b14_exit() {
    let mut v = View::default();
    assert!(point(f32::NAN, 3., 0).is_none());
    v.points.push((Instant::now(), point(-1.2, 3., 1).unwrap()));
    v.data.panel.exploration = Some("ready".into());
    assert_eq!(v.snapshot().panel.map[0].x, -12);
    v.clear_scene();
    assert_eq!(v.snapshot().panel, Panel::default())
}
