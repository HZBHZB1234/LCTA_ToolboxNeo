//! Commands are synchronous, never queued across a scene transition. Runtime
//! owns thread affinity for Invoke. Keep no managed objects beyond this action.
use super::*;
use crate::runtime::Collection;
use neo_game_enhancement::AllyOrTeam;

const MAX_UNITS: usize = 128;

pub(super) enum Command {
    Heal,
    SetSanity,
}

impl Feature for Command {
    fn id(&self) -> FeatureId {
        FeatureId::Mod(match self {
            Self::Heal => ModId::M08,
            Self::SetSanity => ModId::M10,
        })
    }

    fn configure(&mut self, _: &mut FeatureContext<'_>, _: &Options) -> Result<()> {
        Ok(())
    }

    fn action(&mut self, ctx: &mut FeatureContext<'_>, action: &Action) -> Result<()> {
        let receipt = &mut *ctx.out.receipt;
        *receipt = Receipt::default();
        let (target, value) = match (self, action) {
            (Self::Heal, Action::M08 {}) => (AllyOrTeam::Team, None),
            (Self::SetSanity, Action::M10 { target, value }) if (-45..=45).contains(value) => {
                (*target, Some(*value))
            }
            _ => {
                receipt.message = Some("动作无效，理智须在 -45 至 45 之间".into());
                return Err(Error::InvalidArgument);
            }
        };
        if matches!(target, AllyOrTeam::Ally(index) if index as usize >= MAX_UNITS) {
            receipt.message = Some("我方单位索引越界".into());
            return Err(Error::InvalidArgument);
        }
        let rt = ctx.runtime.as_ref();
        let team = Team::current(rt).inspect_err(|e| {
            receipt.message = Some(if *e == Error::FeatureFailed {
                "当前不在战斗场景或在场单位列表尚未就绪".into()
            } else {
                format!("无法取得当前战斗的我方单位（{e}）")
            });
        })?;
        let range = match target {
            AllyOrTeam::Team => 0..team.len,
            AllyOrTeam::Ally(n) if (n as usize) < team.len => n as usize..n as usize + 1,
            AllyOrTeam::Ally(_) => {
                receipt.message = Some("我方单位索引越界或已退场".into());
                return Err(Error::InvalidArgument);
            }
        };
        if range.is_empty() {
            receipt.message = Some("当前战斗没有在场的我方单位".into());
            return Err(Error::FeatureFailed);
        }
        let operation = Operation::bind(rt, team.units, value).inspect_err(|e| {
            receipt.message = Some(format!("无法解析单位属性或修改方法（{e}）"));
        })?;
        // Reject an impossible team SP value before changing the first ally.
        // Repeat the checks at use time because earlier calls can retire units.
        if value.is_some() && target == AllyOrTeam::Team {
            for index in range.clone() {
                let check = team.member(rt, index).and_then(|unit| {
                    if let Some(unit) = unit {
                        operation.check_mp(rt, unit)?;
                    }
                    Ok(())
                });
                if let Err(e) = check {
                    if e != Error::InstanceType {
                        receipt.message =
                            Some(format!("我方索引 {index} 理智校验失败（{e}），未写入"));
                        return Err(e);
                    }
                }
            }
        }
        let mut skipped = 0;
        let mut failed = 0;
        let mut first = None;
        for index in range {
            let result = team.member(rt, index).and_then(|unit| match unit {
                Some(unit) => operation.apply(rt, unit),
                None => Ok(false),
            });
            match result {
                Ok(true) => receipt.hits += 1,
                Ok(false) | Err(Error::InstanceType) => skipped += 1,
                Err(e) => {
                    failed += 1;
                    first.get_or_insert((index, e));
                }
            }
        }
        let name = if value.is_some() {
            "指定理智"
        } else {
            "全体回血"
        };
        let mut message = format!("{name}成功 {}，跳过 {skipped}，失败 {failed}", receipt.hits);
        if receipt.hits > 0 {
            receipt.value = Some(value.map_or_else(|| receipt.hits.into(), Into::into));
        }
        let result = if let Some((index, e)) = first {
            message.push_str(&format!("。我方索引 {index} 调用或回读失败（{e}）"));
            Err(e)
        } else if receipt.hits == 0 {
            message.push_str("。没有可操作的我方单位");
            Err(Error::FeatureFailed)
        } else {
            Ok(())
        };
        receipt.message = Some(message);
        result
    }
}

fn enum_value(class: Class, n: i32) -> Value {
    Value::ValueType(class, n.to_le_bytes().to_vec())
}

struct Team {
    units: Units,
    list: Collection,
    len: usize,
    alive: Method,
    retreated: Method,
}

impl Team {
    fn current(rt: &dyn Runtime) -> Result<Self> {
        let scene = rt.method(
            rt.class("Utils", "UnityUtils")?,
            "IsBattleScene",
            &[],
            Type::Bool,
        )?;
        if !flag(invoke(rt, scene, Receiver::Static, &[])?)? {
            return Err(Error::FeatureFailed);
        }
        let class = rt.class("", "BattleObjectManager")?;
        // Read the existing SingletonBehavior<T>. Never create one outside battle.
        let instance = reference(rt.read(Slot {
            field: rt.field(class, "_instance")?,
            on: Receiver::Static,
        })?)?
        .ok_or(Error::FeatureFailed)?;
        if !rt.is_instance(instance, class)? {
            return Err(Error::InstanceType);
        }
        let units = Units::bind(rt)?;
        let get_list = rt.method_by_arity(class, "GetAliveList", 2, None)?;
        let list = reference(invoke(
            rt,
            get_list,
            Receiver::Instance(instance),
            &[Value::Bool(true), enum_value(units.faction, 0)],
        )?)?
        .ok_or(Error::FeatureFailed)?;
        let list = Collection::List(list);
        let len = rt.len(list)?;
        if len > MAX_UNITS {
            return Err(Error::StateLimit);
        }
        Ok(Self {
            units,
            list,
            len,
            alive: rt.method(units.class, "IsAliveOnBattleField", &[], Type::Bool)?,
            retreated: rt.method(units.class, "IsRetreated", &[], Type::Bool)?,
        })
    }

    fn member(&self, rt: &dyn Runtime, index: usize) -> Result<Option<Object>> {
        // Never compact invalid slots: Ally(n) must not fall through to n+1.
        let Some(unit) = reference(rt.element(self.list, index)?)? else {
            return Ok(None);
        };
        let on = Receiver::Instance(unit);
        if self.units.side(rt, unit)? == Side::Ally
            && flag(invoke(rt, self.alive, on, &[])?)?
            && !flag(invoke(rt, self.retreated, on, &[])?)?
        {
            Ok(Some(unit))
        } else {
            Ok(None)
        }
    }
}

enum Operation {
    Heal {
        hp: Method,
        max: Method,
        change: Method,
        source: Class,
        timing: Class,
        keyword: Class,
    },
    Sanity {
        mp: Method,
        has_mp: Method,
        min: Method,
        max: Method,
        change: Method,
        value: i32,
    },
}

impl Operation {
    fn bind(rt: &dyn Runtime, units: Units, value: Option<i32>) -> Result<Self> {
        let getter = |name| rt.method(units.class, name, &[], Type::I32);
        Ok(match value {
            None => Self::Heal {
                hp: units.hp(rt)?,
                max: getter("get_MaxHp")?,
                change: units.change_hp(rt)?,
                source: rt.class("", "DAMAGE_SOURCE_TYPE")?,
                timing: rt.class("", "BATTLE_EVENT_TIMING")?,
                keyword: rt.class("", "BUFF_UNIQUE_KEYWORD")?,
            },
            Some(value) => Self::Sanity {
                mp: units.mp(rt)?,
                has_mp: rt.method(units.class, "HasMp", &[], Type::Bool)?,
                min: getter("GetMinMp")?,
                max: getter("GetMaxMp")?,
                change: units.change_mp(rt)?,
                value,
            },
        })
    }

    fn check_mp(&self, rt: &dyn Runtime, unit: Object) -> Result<Option<i32>> {
        let Self::Sanity {
            mp,
            has_mp,
            min,
            max,
            value,
            ..
        } = *self
        else {
            return Err(Error::InvalidArgument);
        };
        if !flag(invoke(rt, has_mp, Receiver::Instance(unit), &[])?)? {
            return Ok(None);
        }
        let range = number(rt, min, unit)?..=number(rt, max, unit)?;
        if !range.contains(&value) {
            return Err(Error::InvalidArgument);
        }
        let current = number(rt, mp, unit)?;
        if !range.contains(&current) {
            return Err(Error::StateConflict);
        }
        Ok(Some(current))
    }

    fn apply(&self, rt: &dyn Runtime, unit: Object) -> Result<bool> {
        let on = Receiver::Instance(unit);
        let (getter, expected) = match *self {
            Self::Heal {
                hp,
                max,
                change,
                source,
                timing,
                keyword,
            } => {
                let current = number(rt, hp, unit)?;
                let limit = number(rt, max, unit)?;
                if current <= 0 || limit < current {
                    return Ok(false);
                }
                if current < limit {
                    // RecoverHp uses NONE, null attacker/action/coin and no
                    // keyword. Build D adds ignoreOnChangeHpAbility (false).
                    integer(invoke(
                        rt,
                        change,
                        on,
                        &[
                            Value::I32(limit),
                            enum_value(source, 10),
                            enum_value(timing, 39),
                            Value::Object(None),
                            Value::Object(None),
                            Value::Object(None),
                            enum_value(keyword, health::NO_KEYWORD),
                            Value::Bool(false),
                            Value::Bool(false),
                            Value::Bool(false),
                        ],
                    )?)?;
                }
                (hp, limit)
            }
            Self::Sanity {
                mp, change, value, ..
            } => {
                let Some(current) = self.check_mp(rt, unit)? else {
                    return Ok(false);
                };
                if current != value {
                    power::set_mp(rt, change, unit, value)?;
                }
                (mp, value)
            }
        };
        if number(rt, getter, unit)? != expected {
            return Err(Error::StateConflict);
        }
        Ok(true)
    }
}
