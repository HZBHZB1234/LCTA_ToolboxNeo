//! A30 changes the current action's main target, never the selection or an
//! inventory/check field. In D 654587 _CHECK_TARGET isn't even an Int32.
use super::game::*;
use super::*;

const LIMIT: usize = 128;

#[derive(Clone, Copy, Eq, PartialEq)]
#[repr(i32)]
enum Side {
    Player = 0,
    Enemy = 1,
}

fn list(rt: &dyn Runtime, value: Value) -> Result<Vec<Object>> {
    let Some(obj) = reference(value)? else {
        return Ok(Vec::new());
    };
    let list = Collection::List(obj);
    let len = rt.len(list)?;
    if len > LIMIT {
        return Err(Error::StateLimit);
    }
    let mut objects = Vec::with_capacity(len);
    for i in 0..len {
        if let Some(o) = reference(rt.element(list, i)?)? {
            objects.push(o);
        }
    }
    Ok(objects)
}

fn first_live(
    units: impl IntoIterator<Item = Object>,
    mut live: impl FnMut(Object) -> Result<bool>,
) -> Result<Option<Object>> {
    for unit in units {
        if live(unit)? {
            return Ok(Some(unit));
        }
    }
    Ok(None)
}

pub(super) struct Targeting {
    manager: Singleton,
    roster: Method,
    unit: Class,
    faction: Class,
    side: Method,
    alive: Method,
    retired: Method,
    dead: Method,
    hp: Method,
    slots: Method,
    player_slot: Class,
    slot: Class,
    owner: Method,
    first: Method,
    current: Method,
    action: Class,
    actor: Method,
    target: Method,
    change: Method,
    clear: Method,
}

impl Targeting {
    pub fn bind(rt: &dyn Runtime) -> Result<Self> {
        let manager = Singleton::bind(rt, "", "BattleObjectManager")?;
        let unit = rt.class("", "BattleUnitModel")?;
        let slot = rt.class("", "SinActionModel")?;
        let action = rt.class("", "BattleActionModel")?;
        let faction = rt.class("", "UNIT_FACTION")?;
        let check = |name| rt.method(unit, name, &[], Type::Bool);
        Ok(Self {
            roster: rt.method_by_arity(manager.class, "GetAliveList", 2, None)?,
            manager,
            unit,
            slot,
            action,
            faction,
            side: rt.method(
                rt.class("", "UnitModel")?,
                "get_Faction",
                &[],
                Type::ValueType(faction),
            )?,
            alive: check("IsAliveOnBattleField")?,
            dead: check("IsDead")?,
            retired: check("IsRetreated")?,
            hp: rt.method(unit, "get_Hp", &[], Type::I32)?,
            slots: rt.method_by_arity(unit, "GetSinActionList", 0, None)?,
            player_slot: rt.class("", "SinActionModel_Player")?,
            owner: rt.method(slot, "get_UnitModel", &[], Type::Object(unit))?,
            first: rt.method(unit, "GetFirstTargetSinAction", &[], Type::Object(slot))?,
            current: rt.method(slot, "get_CurrentBattleAction", &[], Type::Object(action))?,
            actor: rt.method(action, "get_Model", &[], Type::Object(unit))?,
            target: rt.method(action, "GetMainTargetSinAction", &[], Type::Object(slot))?,
            clear: rt.method(action, "RemoveTargetData", &[Type::Bool], Type::Void)?,
            change: rt.method(
                action,
                "ChangeMainTargetSinAction",
                &[Type::Object(slot), Type::Object(action), Type::Bool],
                Type::Void,
            )?,
        })
    }

    fn units(&self, rt: &dyn Runtime, manager: Object, side: Side) -> Result<Vec<Object>> {
        let faction = Value::ValueType(self.faction, (side as i32).to_le_bytes().to_vec());
        list(
            rt,
            invoke(rt, self.roster, manager, &[Value::Bool(true), faction])?,
        )
    }

    fn live(&self, rt: &dyn Runtime, unit: Object, side: Side) -> Result<bool> {
        let get = |method| invoke(rt, method, unit, &[]);
        Ok(rt.is_instance(unit, self.unit)?
            && enum_number(get(self.side)?, self.faction)? == side as i32
            && flag(get(self.alive)?)?
            && !flag(get(self.dead)?)?
            && !flag(get(self.retired)?)?
            && number(get(self.hp)?)? > 0)
    }

    fn actions(&self, rt: &dyn Runtime, manager: Object) -> Result<Vec<Object>> {
        let mut actions = Vec::new();
        let mut budget = LIMIT;
        for ally in self.units(rt, manager, Side::Player)? {
            if !self.live(rt, ally, Side::Player)? {
                continue;
            }
            let slots = list(rt, invoke(rt, self.slots, ally, &[])?)?;
            budget = budget.checked_sub(slots.len()).ok_or(Error::StateLimit)?;
            for slot in slots {
                if !rt.is_instance(slot, self.player_slot)?
                    || reference(invoke(rt, self.owner, slot, &[])?)? != Some(ally)
                {
                    continue;
                }
                let Some(action) = reference(invoke(rt, self.current, slot, &[])?)? else {
                    continue;
                };
                if rt.is_instance(action, self.action)?
                    && reference(invoke(rt, self.actor, action, &[])?)? == Some(ally)
                    && !actions.contains(&action)
                {
                    actions.push(action);
                }
            }
        }
        Ok(actions)
    }

    fn read(&self, rt: &dyn Runtime, action: Object) -> Result<Option<Object>> {
        reference(invoke(rt, self.target, action, &[])?)
    }

    fn set(&self, rt: &dyn Runtime, action: Object, target: Option<Object>) -> Result<()> {
        // C BattleActionModel.TargetDataDetail_Ally ignores oppositeAction.
        // Keep the skill and let the game maintain its targeting bookkeeping.
        match target {
            Some(slot) => void(invoke(
                rt,
                self.change,
                action,
                &[
                    Value::Object(Some(slot)),
                    Value::Object(None),
                    Value::Bool(true),
                ],
            )?)?,
            None => void(invoke(rt, self.clear, action, &[Value::Bool(false)])?)?,
        }
        if self.read(rt, action)? != target {
            return Err(Error::StateConflict);
        }
        Ok(())
    }

    pub fn assign(
        &self,
        rt: &dyn Runtime,
        stage: &Stage,
        key: Command,
        confirm: impl FnOnce() -> Result<()>,
    ) -> Result<usize> {
        let manager = self.manager.get(rt)?;
        let enemies = self.units(rt, manager, Side::Enemy)?;
        let enemy =
            first_live(enemies, |o| self.live(rt, o, Side::Enemy))?.ok_or(Error::FeatureFailed)?;
        let target = checked(rt, invoke(rt, self.first, enemy, &[])?, self.slot)?;
        if reference(invoke(rt, self.owner, target, &[])?)? != Some(enemy) {
            return Err(Error::InstanceType);
        }
        let actions = self.actions(rt, manager)?;
        if actions.is_empty() {
            return Err(Error::FeatureFailed);
        }
        // Keep undo data only for the duration of this command. Never retain
        // slot handles into another round or overwrite a later player edit.
        let mut changed = Vec::with_capacity(actions.len());
        let result = (|| {
            for &action in &actions {
                let original = self.read(rt, action)?;
                if original != Some(target) {
                    changed.push((action, original));
                    self.set(rt, action, Some(target))?;
                }
            }
            confirm()
        })();
        if let Err(error) = result {
            if !changed.is_empty() && stage.current(rt) == Ok(Some(key)) {
                let mut failed = false;
                for (action, original) in changed.into_iter().rev() {
                    match self.read(rt, action) {
                        Ok(now) if now == original => {}
                        Ok(Some(now)) if now == target => {
                            failed |= self.set(rt, action, original).is_err();
                        }
                        _ => failed = true,
                    }
                }
                if failed {
                    return Err(Error::RestoreIncomplete);
                }
            }
            return Err(error);
        }
        Ok(actions.len())
    }
}

#[cfg(test)]
#[test]
fn enemy_order_is_stable_and_stops_at_first_live_unit() {
    use std::num::NonZeroUsize;
    let units = [9, 5, 1].map(|n| Object(NonZeroUsize::new(n).unwrap()));
    assert_eq!(first_live(units, |u| Ok(u != units[0])), Ok(Some(units[1])));
    assert_eq!(first_live(units, |_| Ok(false)), Ok(None));
    assert_eq!(first_live([], |_| Ok(true)), Ok(None));
    assert_eq!(
        first_live(units, |_| Err(Error::FieldType)),
        Err(Error::FieldType)
    );
}
