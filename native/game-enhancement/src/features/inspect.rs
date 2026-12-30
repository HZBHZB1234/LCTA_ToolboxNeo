use super::*;
use neo_game_enhancement::display::{Buff, Unit};
const INFO: &str = "BattleUI.Information.UnitInformationController";
const UNIT: &str = "BattleUnitModel";
const ITEM: &str = "MainUI.InventoryUIScrollItem";
pub(super) fn bind(b: &mut Binder) -> Result<()> {
    if b.id == "A23" {
        return keywords(b);
    }
    b.scene()?;
    match b.id {
        "E09" | "A16" => {
            b.listen(INFO, "Close", &[], Some(close))?;
            b.listen(INFO, "ActivateBattleUnitView", &[K::Class], Some(unit))
        }
        "A15" => b.listen(
            "BattleUI.BattleUIRoot",
            "UpdateTurnCount",
            &[K::I4],
            Some(turn),
        ),
        "A22" => {
            b.listen(INFO, "Close", &[], Some(close))?;
            b.listen(
                "BattleUI.Information.UnitInformationBuffIconUI",
                "SetData",
                &[K::Class, K::Class],
                Some(buff),
            )
        }
        "A26" => {
            b.listen("MainUI.InventoryUIPopup", "Close", &[], Some(clear_items))?;
            b.listen(ITEM, "SetData", &[K::I4], Some(item))
        }
        _ => Err("unsupported"),
    }
}
fn turn(s: &Source, c: &HookCall) -> Result<()> {
    let n = c.args[1] as i32;
    if (0..100000).contains(&n) {
        s.update(|v| v.data.panel.turn = Some(n));
        s.hit()
    }
    Ok(())
}
fn close(s: &Source, _: &HookCall) -> Result<()> {
    s.update(|v| {
        v.owner = None;
        v.data.panel.unit = None;
        v.data.panel.buffs.clear()
    });
    Ok(())
}
fn select(v: &mut View, id: i32) {
    if v.owner != Some(id) {
        v.data.panel.buffs.clear();
        v.data.panel.unit = None;
        v.owner = Some(id);
    }
}
fn unit(s: &Source, c: &HookCall) -> Result<()> {
    let obj = c.args[1];
    if obj == 0 {
        return close(s, c);
    }
    let a = &s.a;
    let get = |name| a.number(obj, UNIT, name, K::I4);
    let id = get("get_InstanceID")?;
    let card = s.o.features.cards;
    let row = Unit {
        id,
        faction: a.number(obj, "UnitModel", "get_Faction", K::ValueType)?,
        hp: get("get_Hp")?,
        max_hp: get("get_MaxHp")?,
        sp: get("get_Mp")?,
        max_sp: get("GetMaxMp")?,
        speed: if card {
            get("GetIntegerOfOriginSpeed").ok()
        } else {
            None
        },
        shield: if card { get("GetShield").ok() } else { None },
        age_ms: 0,
    };
    s.update(|v| {
        select(v, id);
        v.data.panel.unit = Some(row);
        v.unit_at = Some(Instant::now())
    });
    s.hit();
    Ok(())
}
fn buff(s: &Source, c: &HookCall) -> Result<()> {
    let obj = c.args[1];
    if obj == 0 {
        return Ok(());
    }
    let a = &s.a;
    let owner = a.int(obj, "BuffInfo", "_ownerInstanceID")?;
    let name = a.string(a.reference(obj, "BuffInfo", "_name", K::String)?, 64)?;
    let row = Buff {
        name,
        stack: a.int(obj, "BuffInfo", "_stack")?,
        turn: a.int(obj, "BuffInfo", "_turn")?,
    };
    s.update(|v| {
        select(v, owner);
        let rows = &mut v.data.panel.buffs;
        rows.retain(|b| b.name != row.name);
        if rows.len() < 32 {
            rows.push(row)
        }
        v.buff_at = Some(Instant::now())
    });
    s.hit();
    Ok(())
}
fn clear_items(s: &Source, _: &HookCall) -> Result<()> {
    s.update(|v| v.data.panel.inventory.clear());
    Ok(())
}
fn item(s: &Source, c: &HookCall) -> Result<()> {
    let id = c.args[1] as i32;
    if id <= 0 {
        return Ok(());
    }
    let text = s.a.reference(c.args[0], ITEM, "itemStackText", K::Class)?;
    let value =
        s.a.string(s.a.get(text, "TMPro.TMP_Text", "get_text", K::String)?, 16)?;
    if let Ok(n) = value.parse::<i32>() {
        s.update(|v| {
            let items = &mut v.data.panel.inventory;
            items.retain(|(key, _)| *key != id);
            if items.len() < 128 {
                items.push((id, n))
            }
        });
        s.hit()
    }
    Ok(())
}
fn accepts(name: &str, filter: &str) -> bool {
    name.len() <= 96
        && name != "value__"
        && name.is_ascii()
        && name.to_ascii_lowercase().contains(filter)
}
fn keywords(b: &Binder) -> Result<()> {
    // Metadata only. No save, unit or gameplay calls.
    let class = b.a.class("BUFF_UNIQUE_KEYWORD")?;
    let fields = b.a.api.class_get_fields.ok_or("field_api")?;
    let name = b.a.api.field_get_name.ok_or("field_api")?;
    let filter = String::from_utf8_lossy(&b.o.features.keyword_filter)
        .trim_end_matches('\0')
        .to_ascii_lowercase();
    let mut rows = Vec::new();
    let mut iter = std::ptr::null_mut();
    for _ in 0..crate::members::MAX_FIELDS {
        let field = unsafe { fields(class.class as *mut _, &mut iter) };
        if field.is_null() {
            break;
        }
        let ptr = unsafe { name(field) };
        if ptr.is_null() {
            continue;
        }
        let key = unsafe { std::ffi::CStr::from_ptr(ptr) }.to_string_lossy();
        if accepts(&key, &filter) {
            rows.push(key.into_owned())
        }
        if rows.len() == 60 {
            break;
        }
    }
    let s = b.source(None);
    s.update(|v| v.data.panel.keywords = rows);
    s.hit();
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn e09_a16_visible_card_expires() {
        let mut v = View::default();
        v.data.panel.unit = Some(Unit {
            id: 9,
            faction: 7,
            hp: 2,
            max_hp: 30,
            sp: -1,
            max_sp: 45,
            shield: Some(1),
            speed: Some(2),
            age_ms: 0,
        });
        v.unit_at = Some(Instant::now() - Duration::from_secs(7));
        assert!(v.snapshot().panel.unit.is_none())
    }
    #[test]
    fn a15_a26_scene_clear() {
        let mut v = View::default();
        v.data.panel.turn = Some(8);
        v.data.panel.inventory.push((1, 3));
        v.clear_scene();
        assert_eq!(v.snapshot().panel, Panel::default());
    }
    #[test]
    fn a22_change_owner() {
        let mut v = View::default();
        select(&mut v, 1);
        v.data.panel.buffs.push(Buff {
            name: "X".into(),
            stack: 1,
            turn: 2,
        });
        select(&mut v, 2);
        assert!(v.data.panel.buffs.is_empty())
    }
    #[test]
    fn a23_ascii() {
        assert!(accepts("Agility", "gili"));
        assert!(!accepts("value__", ""))
    }
}
