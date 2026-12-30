//! Rpg.cs GetRuntimeDatas, SetHpAll, RestoreAll. Only the public RPG
//! properties and methods see HP. Validate the full roster before any call
//! that changes it. Never let a second setter rely on an unverified first.
use super::*;

fn team(rt: &dyn Runtime, player: Class, pm: Object, data: Class) -> Result<Vec<Object>> {
    let profiles = reference(rt.read(slot(rt.field(player, "_allProfiles")?, pm))?)?;
    let mut units = Vec::new();
    if let Some(array) = profiles {
        let array = Collection::Array(array);
        let profile = class(rt, "RpgPlayerProfileData")?;
        let id = rt.field(profile, "playerId")?;
        let get = rt.method(player, "GetRuntimeData", &[Type::I32], Type::Object(data))?;
        let mut seen = BTreeSet::new();
        for index in 0..length(rt, array, 128)? {
            let Some(entry) = reference(rt.element(array, index)?)? else {
                continue;
            };
            let n = integer(rt.read(slot(id, checked(rt, entry, profile)?))?)?;
            if n == 0 || !seen.insert(n) {
                continue;
            }
            if let Some(unit) = reference(invoke(rt, get, pm, &[Value::I32(n)])?)? {
                if !units.contains(&unit) {
                    units.push(checked(rt, unit, data)?);
                }
            }
        }
    }
    if units.is_empty() {
        let current = rt.method(player, "GetCurrentRuntimeData", &[], Type::Object(data))?;
        units.push(checked(rt, required(invoke(rt, current, pm, &[])?)?, data)?);
    }
    Ok(units)
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
struct Hp {
    current: i32,
    max: i32,
}

impl Hp {
    fn checked(current: i32, max: i32) -> Result<Self> {
        if max < 1 || !(0..=max).contains(&current) {
            return Err(Error::StateConflict);
        }
        Ok(Self { current, max })
    }
}

enum Operation {
    Heal(Method),
    Set {
        current: Method,
        max: Method,
        target: i32,
    },
}

struct Health {
    current: Method,
    max: Method,
    op: Operation,
}

impl Health {
    fn bind(rt: &dyn Runtime, data: Class, value: Option<i32>) -> Result<Self> {
        let op = match value {
            Some(target) => Operation::Set {
                current: rt.method(data, "SetCurrentHpDirect", &[Type::I32], Type::Void)?,
                max: rt.method(data, "SetMaxHpDirect", &[Type::I32], Type::Void)?,
                target,
            },
            None => Operation::Heal(rt.method(data, "RestoreToFull", &[], Type::Void)?),
        };
        Ok(Self {
            current: rt.method(data, "get_CurrentHp", &[], Type::I32)?,
            max: rt.method(data, "get_MaxHp", &[], Type::I32)?,
            op,
        })
    }

    fn read(&self, rt: &dyn Runtime, unit: Object) -> Result<Hp> {
        Hp::checked(
            integer(invoke(rt, self.current, unit, &[])?)?,
            integer(invoke(rt, self.max, unit, &[])?)?,
        )
    }

    fn apply(&self, rt: &dyn Runtime, unit: Object, before: Hp) -> Result<()> {
        if self.read(rt, unit)? != before {
            return Err(Error::StateConflict);
        }
        let expected = match self.op {
            Operation::Heal(restore) => {
                void(invoke(rt, restore, unit, &[])?)?;
                before.max
            }
            Operation::Set {
                current,
                max,
                target,
            } => {
                // Preserve 0 <= current <= max even when shrinking below current.
                let lower_first = target < before.current;
                let (first, second) = if lower_first {
                    (current, max)
                } else {
                    (max, current)
                };
                let args = [Value::I32(target)];
                void(invoke(rt, first, unit, &args)?)?;
                let between = self.read(rt, unit)?;
                let written = if lower_first {
                    between.current
                } else {
                    between.max
                };
                if written != target {
                    return Err(Error::StateConflict);
                }
                void(invoke(rt, second, unit, &args)?)?;
                target
            }
        };
        let after = self.read(rt, unit)?;
        if after.current != expected || after.max != expected {
            return Err(Error::StateConflict);
        }
        Ok(())
    }
}

// Rpg.cs RaiseVitalsEvents is a best-effort UI notification after HP changed.
fn notify(rt: &dyn Runtime, player: Class, pm: Object) -> Result<()> {
    let vitals = class(rt, "RpgPlayerVitalsAgent")?;
    let get = rt.method(player, "GetVitals", &[], Type::Object(vitals))?;
    let agent = checked(rt, required(invoke(rt, get, pm, &[])?)?, vitals)?;
    let raise = rt.method(vitals, "RaiseOnRestored", &[], Type::Void)?;
    void(invoke(rt, raise, agent, &[])?)
}

pub(super) fn apply(rt: &dyn Runtime, value: Option<i32>, receipt: &mut Receipt) -> Result<()> {
    if value.is_some_and(|n| !(1..=99_999_999).contains(&n)) {
        receipt.message = Some("RPG 指定生命须在 1 至 99999999 之间".into());
        return Err(Error::InvalidArgument);
    }
    let player = class(rt, "RpgPlayerManager")?;
    let pm = manager(rt, player)?.ok_or(Error::FeatureFailed)?;
    let data = class(rt, "RpgPlayerRuntimeData")?;
    let units = team(rt, player, pm, data)?;
    let health = Health::bind(rt, data, value)?;
    let plan = units
        .iter()
        .map(|&obj| Ok((obj, health.read(rt, obj)?)))
        .collect::<Result<Vec<_>>>()
        .inspect_err(|e| {
            receipt.message = Some(format!("RPG 全队生命与上限预检失败（{e}），未写入"));
        })?;
    let mut failure = None;
    for (unit, before) in plan {
        match health.apply(rt, unit, before) {
            Ok(()) => receipt.hits += 1,
            Err(e) => {
                failure.get_or_insert(e);
            }
        }
    }
    let label = value.map_or_else(
        || "恢复至各自上限".into(),
        |n| format!("生命和上限设为 {n}"),
    );
    let mut message = format!(
        "RPG 全队{label}，回读成功 {}/{} 人",
        receipt.hits,
        units.len()
    );
    if receipt.hits > 0 {
        receipt.value = Some(value.map_or_else(|| receipt.hits.into(), Into::into));
        if let Err(e) = notify(rt, player, pm) {
            message.push_str(&format!("，界面刷新通知失败（{e}）"));
        }
    }
    if let Some(error) = failure {
        message.push_str(&format!("，部分调用或回读失败（{error}）"));
    }
    receipt.message = Some(message);
    failure.map_or(Ok(()), Err)
}
