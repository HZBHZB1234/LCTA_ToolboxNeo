//! Use the managed AddItem path for both acquisition and topping up.
//! The count limit applies per item ID, not independently to every stack.
use super::*;
use std::collections::BTreeMap;

struct Inventory {
    object: Object,
    count: Method,
    add: Method,
    reason: Class,
}

impl Inventory {
    fn count(&self, rt: &dyn Runtime, id: i32) -> Result<i32> {
        let count = integer(invoke(rt, self.count, self.object, &[Value::I32(id)])?)?;
        if count < 0 {
            return Err(Error::StateConflict);
        }
        Ok(count)
    }

    fn fill(&self, rt: &dyn Runtime, item: &Item) -> Result<()> {
        let before = self.count(rt, item.id)?;
        if before != item.count || before > item.max {
            return Err(Error::StateConflict);
        }
        let missing = item.max - before;
        if missing == 0 {
            return Ok(());
        }
        let added = integer(invoke(
            rt,
            self.add,
            self.object,
            &[
                Value::Object(Some(item.data)),
                Value::I32(missing),
                Value::ValueType(self.reason, 0i32.to_le_bytes().to_vec()),
            ],
        )?)?;
        let actual = self.count(rt, item.id)?;
        if added != missing || actual != item.max {
            return Err(Error::StateConflict);
        }
        Ok(())
    }
}

struct Item {
    data: Object,
    id: i32,
    count: i32,
    max: i32,
}

pub(super) fn fill(rt: &dyn Runtime, receipt: &mut Receipt) -> Result<()> {
    let inventory = class(rt, "RpgInventoryManager")?;
    let object = manager(rt, inventory)?.ok_or(Error::FeatureFailed)?;
    let data = class(rt, "RpgItemData")?;
    let reason = class(rt, "RpgItemAddReason")?;
    let inv = Inventory {
        object,
        count: rt.method(inventory, "GetItemCount", &[Type::I32], Type::I32)?,
        add: rt.method(
            inventory,
            "AddItem",
            &[Type::Object(data), Type::I32, Type::ValueType(reason)],
            Type::I32,
        )?,
        reason,
    };
    let id = rt.field(data, "itemId")?;
    let max = rt.field(data, "maxStack")?;
    let group = rt.field(data, "replaceGroupKey")?;
    let effects = managed::ListField::bind(rt, data, "RpgItemData", "inventoryEffects")?;
    let items = managed::ListField::bind(rt, inventory, "RpgInventoryManager", "_items")?
        .read(rt, object)?
        .ok_or(Error::FeatureFailed)?;
    let stack = class(rt, "RpgItemStack")?;
    let definition = rt.field(stack, "Data")?;

    // Snapshot before AddItem can change the list. Prefer a held stack's
    // own definition over an alternate floor's copy of the same item.
    let mut known = BTreeMap::new();
    for i in 0..length(rt, items, 1024)? {
        let entry = checked(rt, required(rt.element(items, i)?)?, stack)?;
        let item = checked(rt, required(rt.read(slot(definition, entry))?)?, data)?;
        let key = integer(rt.read(slot(id, item))?)?;
        if key != 0 {
            known.insert(key, item);
        }
    }
    let definitions = managed::definitions(rt, "RpgItemData", data).inspect_err(|e| {
        receipt.message = Some(format!("无法取得 RPG 物品定义（{e}），背包未改动"));
    })?;
    for item in definitions {
        let key = integer(rt.read(slot(id, item))?)?;
        if key != 0 {
            known.entry(key).or_insert(item);
        }
    }

    let mut groups = BTreeSet::new();
    let mut plan = Vec::new();
    let mut missing = Vec::new();
    let mut skipped = 0;
    for (id, data) in known {
        let count = inv.count(rt, id)?;
        // Rpg.cs CollectEffectItems: never create unowned quest/story items
        // without inventory effects. Already owned items remain eligible.
        if count == 0 {
            let Some(list) = effects.read(rt, data)? else {
                continue;
            };
            if rt.len(list)? == 0 {
                continue;
            }
        }
        let Value::String(group) = rt.read(slot(group, data))? else {
            return Err(Error::FieldType);
        };
        let group = group.filter(|s| !s.is_empty());
        if count > 0 && group.as_ref().is_some_and(|g| !groups.insert(g.clone())) {
            // A previously inconsistent inventory could otherwise lose a
            // held item when we top up a different member of its group.
            receipt.message = Some("RPG 背包已有多种同组互斥物品，未改动背包".into());
            return Err(Error::StateConflict);
        }
        let max = integer(rt.read(slot(max, data))?)?;
        if max < 1 {
            skipped += 1;
            continue;
        }
        let item = Item {
            data,
            id,
            count,
            max,
        };
        if count > 0 {
            plan.push(item);
        } else {
            missing.push((item, group));
        }
    }
    // AddItem removes other IDs in the same replacement group. Preserve
    // existing members, and acquire at most one member of an empty group.
    for (item, group) in missing {
        if group.is_some_and(|g| !groups.insert(g)) {
            skipped += 1;
        } else {
            plan.push(item);
        }
    }
    if plan.is_empty() {
        receipt.message = Some("RPG 背包没有可补充的物品或有效堆叠上限".into());
        return Err(Error::FeatureFailed);
    }

    let mut added = 0;
    let mut failure = None;
    for item in &plan {
        match inv.fill(rt, item) {
            Ok(()) => {
                receipt.hits += 1;
                if item.count == 0 {
                    added += 1;
                }
            }
            Err(e) => {
                failure.get_or_insert((item.id, e));
            }
        }
    }
    let mut message = format!(
        "RPG 物品新增 {added} 种，已叠满 {}/{} 种，跳过同组或无上限物品 {skipped} 种",
        receipt.hits,
        plan.len()
    );
    if let Some((id, e)) = failure {
        message.push_str(&format!("，物品 {id} 调用或回读失败（{e}）"));
    }
    receipt.message = Some(message);
    receipt.value = Some(receipt.hits.into());
    failure.map_or(Ok(()), |(_, e)| Err(e))
}
