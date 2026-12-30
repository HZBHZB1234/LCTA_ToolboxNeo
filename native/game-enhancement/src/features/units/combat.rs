use super::*;
use std::collections::BTreeSet;

// Bind once for the entire snapshot, including both setters before the first change.
struct Restore {
    hp: Method,
    max_hp: Method,
    change_hp: Method,
    source: Class,
    timing: Class,
    keyword: Class,
    has_mp: Method,
    mp: Method,
    max_mp: Method,
    change_mp: Method,
}

impl Restore {
    fn bind(rt: &dyn Runtime, class: Class) -> Result<Self> {
        let getter = |name| rt.method(class, name, &[], Type::I32);
        Ok(Self {
            hp: getter("get_Hp")?,
            max_hp: getter("get_MaxHp")?,
            change_hp: rt.method_by_arity(class, "ChangeHp", 10, Some(Type::I32))?,
            source: rt.class("", "DAMAGE_SOURCE_TYPE")?,
            timing: rt.class("", "BATTLE_EVENT_TIMING")?,
            keyword: rt.class("", "BUFF_UNIQUE_KEYWORD")?,
            has_mp: rt.method(class, "HasMp", &[], Type::Bool)?,
            mp: getter("get_Mp")?,
            max_mp: getter("GetMaxMp")?,
            change_mp: rt.method(class, "ChangeMp", &[Type::I32], Type::I32)?,
        })
    }

    fn apply(&self, unit: Unit<'_>) -> Result<(i32, Option<i32>)> {
        let hp = unit.number(self.max_hp)?;
        let mp = if unit.check(self.has_mp)? {
            let limit = unit.number(self.max_mp)?;
            if unit.number(self.mp)? > limit {
                return Err(Error::StateConflict);
            }
            Some(limit)
        } else {
            None
        };
        if unit.hp > hp {
            return Err(Error::StateConflict);
        }
        if unit.hp < hp {
            // Same absolute target and null context as M08. No damage or break overrides.
            integer(unit.call(
                self.change_hp,
                &[
                    Value::I32(hp),
                    enum_value(self.source, 10),
                    enum_value(self.timing, NO_TIMING),
                    Value::Object(None),
                    Value::Object(None),
                    Value::Object(None),
                    enum_value(self.keyword, NO_KEYWORD),
                    Value::Bool(false),
                    Value::Bool(false),
                    Value::Bool(false),
                ],
            )?)?;
        }
        if unit.number(self.hp)? != hp {
            return Err(Error::StateConflict);
        }
        if let Some(limit) = mp {
            let current = unit.number(self.mp)?;
            if current < limit {
                integer(unit.call(self.change_mp, &[Value::I32(limit)])?)?;
            }
            if unit.number(self.mp)? != limit || unit.number(self.hp)? != hp {
                return Err(Error::StateConflict);
            }
        }
        Ok((hp, mp))
    }
}

pub(super) fn restore_one(unit: Unit<'_>, receipt: &mut Receipt) -> Result<()> {
    let (hp, mp) = Restore::bind(unit.rt, unit.class)?.apply(unit)?;
    let sp = mp.map_or_else(|| "该单位无理智".into(), |v| format!("理智 {v}"));
    success(receipt, 1, format!("已回满，生命 {hp}，{sp}"));
    Ok(())
}

pub(super) fn restore_team(roster: &Roster<'_>, receipt: &mut Receipt) -> Result<()> {
    if roster.len == 0 {
        return reject(receipt, Error::FeatureFailed, "当前战斗没有在场的我方单位");
    }
    let members = (0..roster.len)
        .map(|i| roster.at(i))
        .collect::<Result<Vec<_>>>()?;
    let restore = Restore::bind(roster.rt, roster.class)?;
    let mut seen = BTreeSet::new();
    let mut skipped = 0;
    let mut failed = 0;
    let mut first = None;
    for (i, member) in members.into_iter().enumerate() {
        let result = match roster.member(member.filter(|o| seen.insert(*o))) {
            Ok(Member::Live(unit)) => restore.apply(unit),
            Ok(Member::Dead | Member::Invalid) | Err(Error::InstanceType) => {
                skipped += 1;
                continue;
            }
            Err(e) => Err(e),
        };
        match result {
            Ok(_) => receipt.hits += 1,
            Err(e) => {
                failed += 1;
                first.get_or_insert((i, e));
            }
        }
    }
    receipt.value = Some(receipt.hits.into());
    let mut message = format!("我方回满 {}，跳过 {skipped}，失败 {failed}", receipt.hits);
    if let Some((i, e)) = first {
        message.push_str(&format!("。索引 {i} 调用或回读失败（{e}）"));
        return reject(receipt, e, message);
    }
    if receipt.hits == 0 {
        message.push_str("。没有可操作的我方单位");
        return reject(receipt, Error::FeatureFailed, message);
    }
    receipt.message = Some(message);
    Ok(())
}

pub(super) fn shield(unit: Unit<'_>, amount: i32, receipt: &mut Receipt) -> Result<()> {
    let rt = unit.rt;
    let get = unit.method("GetShield", &[], Type::I32)?;
    let old = unit.number(get)?;
    let Some(expected) = old.checked_add(amount).filter(|_| old >= 0) else {
        return reject(receipt, Error::StateConflict, "当前护盾异常或增加后溢出");
    };
    let source = rt.class("", "ABILITY_SOURCE_TYPE")?;
    let timing = rt.class("", "BATTLE_EVENT_TIMING")?;
    let kind = rt.class("", "SHIELD_MANAGABLE_TYPE")?;
    let add = unit.method(
        "AddShield",
        &[
            Type::I32,
            Type::Bool,
            Type::ValueType(source),
            Type::ValueType(timing),
            Type::ValueType(kind),
            Type::Object(rt.class("", "AbilityBase")?),
        ],
        Type::Void,
    )?;
    void(unit.call(
        add,
        &[
            Value::I32(amount),
            Value::Bool(true),
            enum_value(source, 0),
            enum_value(timing, NO_TIMING),
            enum_value(kind, 0),
            Value::Object(None),
        ],
    )?)?;
    let actual = unit.number(get)?;
    if actual != expected {
        return reject(
            receipt,
            Error::StateConflict,
            format!("护盾预期 {expected}，回读 {actual}"),
        );
    }
    success(
        receipt,
        actual,
        format!("临时护盾增加 {amount}，总护盾 {actual}"),
    );
    Ok(())
}

// D 647513/647516. Preserve the ordering fraction even at the minimum speed.
fn adjusted_speed(raw: i32, delta: i32) -> Result<i32> {
    if raw < 1000 {
        return Err(Error::StateConflict);
    }
    (raw / 1000)
        .checked_add(delta)
        .ok_or(Error::StateConflict)?
        .max(1)
        .checked_mul(1000)
        .and_then(|whole| whole.checked_add(raw % 1000))
        .ok_or(Error::StateConflict)
}

pub(super) fn speed(unit: Unit<'_>, delta: i32, receipt: &mut Receipt) -> Result<()> {
    let get = unit.method("GetOriginSpeedForCompare", &[], Type::I32)?;
    let old = unit.number(get)?;
    let next = adjusted_speed(old, delta).inspect_err(|_| {
        receipt.message = Some("当前速度尚未就绪或调整后溢出".into());
    })?;
    if old != next {
        // The active override shadows _originSpeed. Change it in raw units,
        // otherwise use the current three-argument setter and retain isFixed.
        let overridden =
            unit.number(unit.method("GetIntegerOfOverwritedSpeed", &[], Type::I32)?)? >= 0;
        if overridden {
            let set = unit.method(
                "ChangeIntegerPartOfSpeed",
                &[Type::I32, Type::Bool],
                Type::Void,
            )?;
            void(unit.call(set, &[Value::I32(next), Value::Bool(false)])?)?;
        } else {
            let fixed = unit.check(unit.method("IsSpeedFixed", &[], Type::Bool)?)?;
            let set = unit.method("SetSpeed", &[Type::I32, Type::Bool, Type::Bool], Type::Void)?;
            void(unit.call(
                set,
                &[Value::I32(next), Value::Bool(false), Value::Bool(fixed)],
            )?)?;
        }
    }
    if unit.number(get)? != next {
        return reject(
            receipt,
            Error::StateConflict,
            "速度回读不符，可能受固定速度或其他效果限制",
        );
    }
    success(
        receipt,
        next / 1000,
        format!("速度从 {} 调整为 {}，最低为 1", old / 1000, next / 1000),
    );
    Ok(())
}

pub(super) fn recover(unit: Unit<'_>, receipt: &mut Receipt) -> Result<()> {
    let rt = unit.rt;
    let timing = rt.class("", "BATTLE_EVENT_TIMING")?;
    let broken = unit.method("IsBreak", &[], Type::Bool)?;
    let pending = unit.method("IsNextTurnBreak", &[], Type::Bool)?;
    let forced = unit.method("IsForcelyBreak", &[], Type::Bool)?;
    let staggered = || -> Result<bool> {
        Ok(unit.check(broken)? || unit.check(pending)? || unit.check(forced)?)
    };
    let reset = unit.method(
        "RecoverBreakStateOnly",
        &[Type::ValueType(timing)],
        Type::Void,
    )?;
    let rebuild = unit.method("RecoverAllBreakSections", &[], Type::Void)?;
    let original = managed::Sections::bind(unit, "GetOriginBreakSections")?;
    let current = managed::Sections::bind(unit, "GetBreakSections")?;
    let section = rt.class("", "BreakSection")?;
    let active = rt.method(section, "get_IsActive", &[], Type::Bool)?;
    let count = rt.len(original.list(unit)?)?;
    if count > 128 {
        return Err(Error::StateLimit);
    }
    if staggered()? {
        void(unit.call(reset, &[enum_value(timing, NO_TIMING)])?)?;
    }
    void(unit.call(rebuild, &[])?)?;
    let sections = current.list(unit)?;
    if staggered()? || rt.len(sections)? != count {
        return reject(receipt, Error::StateConflict, "混乱状态或区段数量回读不符");
    }
    for i in 0..count {
        let item = required(rt.element(sections, i)?)?;
        if !rt.is_instance(item, section)? || !flag(invoke(rt, active, item, &[])?)? {
            return reject(receipt, Error::StateConflict, "仍有未恢复的混乱区段");
        }
    }
    success(
        receipt,
        count as i32,
        format!("已解除混乱并恢复 {count} 个区段"),
    );
    Ok(())
}

pub(super) fn kill(unit: Unit<'_>, receipt: &mut Receipt) -> Result<()> {
    let rt = unit.rt;
    let dead = unit.method("IsDead", &[], Type::Bool)?;
    let hp = unit.method("get_Hp", &[], Type::I32)?;
    let source = rt.class("", "DAMAGE_SOURCE_TYPE")?;
    let timing = rt.class("", "BATTLE_EVENT_TIMING")?;
    let death = unit.method(
        "InstantDeath",
        &[
            Type::ValueType(source),
            Type::ValueType(timing),
            Type::Object(unit.class),
            Type::Object(rt.class("", "BattleActionModel")?),
        ],
        Type::Void,
    )?;
    void(unit.call(
        death,
        &[
            enum_value(source, 9),
            enum_value(timing, NO_TIMING),
            Value::Object(None),
            Value::Object(None),
        ],
    )?)?;
    if !unit.check(dead)? && unit.number(hp)? > 0 {
        return reject(
            receipt,
            Error::StateConflict,
            "即死后目标仍存活，可能受不死或剧情保护",
        );
    }
    success(receipt, 1, "已触发死亡流程".into());
    Ok(())
}
