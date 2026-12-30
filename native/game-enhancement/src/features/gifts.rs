use super::*;
use neo_game_enhancement::display::Gift;
const SLOT: &str = "EGOGift.EgoGiftCombineSlot";
const CONFIRM: &str = "EGOGift.EgoGiftCombineConfirmSlot";
const SHOP: &str = "Dungeon.Shop.MirrorDungeonShopItemSlot";
const PRODUCT: &str = "Dungeon.Shop.DungeonShopProduct_EgoGift";
const DATA: &str = "EGOGiftStaticData";
pub(super) fn bind(b: &mut Binder) -> Result<()> {
    b.scene()?;
    b.listen("UISlot", "OnPointerExit", &[K::Class], Some(clear))?;
    if b.id == "E05" {
        b.listen("EGOGift.EgoGiftCombinePanelUI", "Close", &[], Some(clear))?;
        b.listen(SLOT, "SetBaseData", &[K::Class], Some(clear))?;
    } else {
        b.a.class(SHOP)?;
        b.a.class(PRODUCT)?;
        b.a.method(
            "UnityEngine.Component",
            "GetComponentInParent",
            access::PARENT_ARGS,
            K::Class,
            false,
        )?;
    }
    b.listen("UISlot", "OnPointerEnter", &[K::Class], Some(hover))
}
fn clear(s: &Source, _: &HookCall) -> Result<()> {
    s.update(|v| v.data.panel.gift = None);
    Ok(())
}
fn valid(data: usize, level: i32, sold: bool) -> bool {
    data != 0 && !sold && (0..=10).contains(&level)
}
fn shop_data(a: &Access, slot: usize) -> Result<usize> {
    if !a.is(slot, "UIButton")? {
        return Ok(0);
    }
    let shop = a.parent(slot, SHOP)?;
    if shop == 0 {
        return Ok(0);
    }
    let item = a.reference(shop, SHOP, "_item", K::Class)?;
    if !a.is(item, PRODUCT)? {
        return Ok(0);
    }
    let sold = a.get(
        item,
        "Dungeon.Shop.DungeonShopProductBase",
        "get_IsSoldOut",
        K::Boolean,
    )?;
    if unsafe { *a.unbox(sold)? } != 0 {
        return Ok(0);
    }
    a.reference(item, PRODUCT, "_egoGiftData", K::Class)
}
fn hover(s: &Source, call: &HookCall) -> Result<()> {
    let a = &s.a;
    let slot = call.args[0];
    let shop = s.id == "E06";
    s.update(|v| {
        if v.data.panel.gift.as_ref().is_some_and(|g| g.shop == shop) {
            v.data.panel.gift = None
        }
    });
    let (data, level) = if shop {
        (shop_data(a, slot)?, 0)
    } else if a.is(slot, SLOT)? {
        (
            a.get(slot, SLOT, "get_Data", K::Class)?,
            a.number(slot, SLOT, "get_UpgradeLevel", K::I4)?,
        )
    } else if a.is(slot, CONFIRM)? {
        (
            a.reference(slot, CONFIRM, "_data", K::Class)?,
            a.int(slot, CONFIRM, "_upgradeLevel")?,
        )
    } else {
        return Ok(());
    };
    if !valid(data, level, false) {
        return Ok(());
    }
    let tier = a.number(data, DATA, "GetTier", K::I4)?;
    let mut name = a.string(a.get(data, DATA, "GetName", K::String)?, 96)?;
    let description = match localized(a, data, level) {
        Ok((title, desc)) => {
            if !title.is_empty() {
                name = title
            };
            desc
        }
        Err(_) => "本级说明不可用".into(),
    };
    if name.is_empty() {
        return Ok(());
    }
    s.update(|v| {
        v.data.panel.gift = Some(Gift {
            shop,
            name,
            tier,
            level,
            description,
        });
        v.gift_at = Some(Instant::now())
    });
    s.hit();
    Ok(())
}
fn localized(a: &Access, data: usize, mut level: i32) -> Result<(String, String)> {
    let id = a.invoke(
        data,
        DATA,
        "GetEgoGiftLocalizeID",
        &[K::I4],
        &mut [(&mut level as *mut i32) as usize],
        K::I4,
    )?;
    let mut key = unsafe { a.unbox(id)?.cast::<i32>().read_unaligned() };
    if key < 0 {
        return Err("gift_level");
    }
    let dataset = a.existing("TextDataSet")?;
    let list = a.reference(dataset, "TextDataSet", "_egoGiftData", K::Other(21))?;
    let class = a.members.object_class(list).map_err(|e| e.code())?;
    let actual = crate::members::ResolvedClass {
        class,
        image: 0,
        assembly: "Assembly-CSharp".into(),
        namespace: String::new(),
        name: "JsonDataList".into(),
        source: crate::members::ClassSource::Exact,
    };
    let method = a
        .members
        .method(&actual, "GetData", &[K::I4], Some(K::Class))
        .map_err(|e| e.code())?;
    let mut exc = std::ptr::null_mut();
    let mut arg = (&mut key as *mut i32).cast();
    let text = unsafe {
        (a.api.runtime_invoke.ok_or("invoke_api")?)(
            method.info as *mut _,
            list as *mut _,
            &mut arg,
            &mut exc,
        )
    } as usize;
    if !exc.is_null() || !a.is(text, "TextData_EgoGift")? {
        return Err("gift_text");
    }
    let params = a.get(data, DATA, "GetDescParams", K::SzArray)?;
    let desc = a.invoke(
        text,
        "TextData_EgoGift",
        "GetDesc",
        &[K::SzArray],
        &mut [params],
        K::String,
    )?;
    let name = a.get(text, "TextData_EgoGift", "GetName", K::String)?;
    Ok((a.string(name, 96)?, a.string(desc, 640)?))
}
#[test]
fn e05_empty_and_level() {
    assert!(!valid(0, 0, false));
    assert!(valid(1, 2, false));
    assert!(!valid(1, -1, false))
}
#[test]
fn e06_sold_and_expiry() {
    assert!(!valid(1, 0, true));
    let mut v = View::default();
    v.data.panel.gift = Some(Gift {
        shop: true,
        name: "sample".into(),
        level: 0,
        tier: 1,
        description: String::new(),
    });
    v.gift_at = Some(Instant::now() - Duration::from_secs(6));
    assert!(v.snapshot().panel.gift.is_none())
}
