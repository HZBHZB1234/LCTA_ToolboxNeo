//! Status keywords are exact enum identifiers, never numbers or display text.
//! Only an actually empty A25 name is destructive for the whole list.
use super::managed::{boxed, Granted, Managed};
use super::*;
use std::collections::BTreeSet;

pub(super) fn validate_name(name: &str, receipt: &mut Receipt) -> Result<()> {
    let mut bytes = name.bytes();
    if name.len() > 128
        || name == "None"
        || !matches!(bytes.next(), Some(b'a'..=b'z' | b'A'..=b'Z' | b'_'))
        || !bytes.all(|c| c.is_ascii_alphanumeric() || c == b'_')
    {
        return reject(
            receipt,
            Error::InvalidArgument,
            "请输入有效的状态枚举名，区分大小写且不能含空格",
        );
    }
    Ok(())
}

impl Managed<'_> {
    fn keyword(&self, name: &str, receipt: &mut Receipt) -> Result<Object> {
        let ty = self.resolve("BUFF_UNIQUE_KEYWORD, Assembly-CSharp")?;
        let defined = self.rt.method(
            self.rt.class("System", "Enum")?,
            "IsDefined",
            &[Type::Object(self.ty), self.object],
            Type::Bool,
        )?;
        if !flag(self.call(defined, &[boxed(ty), boxed(self.rt.new_string(name)?)])?)? {
            return reject(
                receipt,
                Error::InvalidArgument,
                format!("未知状态名称 {name}"),
            );
        }
        let keyword = self.parse(ty, name)?;
        if !(0..NO_KEYWORD).contains(&self.number(keyword)?) {
            return reject(receipt, Error::InvalidArgument, "无效的状态标识");
        }
        Ok(keyword)
    }

    fn try_add(
        &self,
        unit: Unit<'_>,
        keyword: Object,
        amounts: [i32; 3],
    ) -> Result<Option<[i32; 3]>> {
        let rt = self.rt;
        let boolean = rt.method(
            rt.class("System", "Convert")?,
            "ToBoolean",
            &[self.object],
            Type::Bool,
        )?;
        let method = self.method("BattleUnitModel, Assembly-CSharp", "TryAddBuff_NonGiver")?;
        let int = self.resolve("System.Int32")?;
        let amount = |n: i32| self.scalar(int, &n.to_string());
        // Slot 6 is the null action. Invoke populates 7..=9 with keyword, stack and turn.
        let args = self.arguments([
            Some(keyword),
            Some(amount(amounts[0])?),
            Some(amount(amounts[1])?),
            Some(amount(amounts[2])?),
            Some(self.parse(
                self.resolve("ABILITY_SOURCE_TYPE, Assembly-CSharp")?,
                "NONE",
            )?),
            Some(self.parse(
                self.resolve("BATTLE_EVENT_TIMING, Assembly-CSharp")?,
                "NONE",
            )?),
            None,
            None,
            None,
            None,
        ])?;
        let result = method.call(rt, unit.object, Some(args))?;
        if !flag(self.call(boolean, &[boxed(result)])?)? {
            return Ok(None);
        }
        let out = |i| self.number(required(rt.element(Collection::Array(args), i)?)?);
        Ok(Some([out(7)?, out(8)?, out(9)?]))
    }
}

pub(super) fn add(
    unit: Unit<'_>,
    name: &str,
    stacks: i32,
    turns: i32,
    rounds: i32,
    receipt: &mut Receipt,
) -> Result<()> {
    let managed = Managed::bind(unit.rt)?;
    let keyword = managed.keyword(name, receipt)?;
    let result = managed.try_add(unit, keyword, [stacks, turns, rounds])?;
    let Some([id, added, duration]) = result else {
        receipt.value = Some(false.into());
        return reject(
            receipt,
            Error::FeatureFailed,
            format!("游戏拒绝添加 {name}，目标可能免疫或已达上限"),
        );
    };
    if !(0..NO_KEYWORD).contains(&id) || added < 0 || duration < 0 {
        return reject(
            receipt,
            Error::StateConflict,
            format!("{name} 的添加结果异常"),
        );
    }
    receipt.hits = 1;
    receipt.value = Some(serde_json::json!({
        "keyword": id, "stacks": added, "turns": duration, "rounds": rounds
    }));
    receipt.message = Some(format!("添加 {name} 成功，游戏返回状态 {id}，增加 {added} 层、{duration} 回合，指定生效轮 {rounds}"));
    Ok(())
}

struct Buffs {
    detail: Object,
    list: Granted,
    model: Class,
    destroyed: Method,
    keyword: Option<(Method, Class, i32)>,
}

impl Buffs {
    fn bind(unit: Unit<'_>, filter: Option<i32>) -> Result<Self> {
        let rt = unit.rt;
        let detail = required(rt.read(Slot {
            field: rt.field(unit.class, "_buffDetail")?,
            on: Receiver::Instance(unit.object),
        })?)?;
        let class = rt.class("", "BuffDetail")?;
        if !rt.is_instance(detail, class)? {
            return Err(Error::InstanceType);
        }
        let model = rt.class("", "BuffModel")?;
        let keyword = if let Some(id) = filter {
            let key = rt.class("", "BUFF_UNIQUE_KEYWORD")?;
            Some((
                rt.method(model, "GetMainKeyword", &[], Type::ValueType(key))?,
                key,
                id,
            ))
        } else {
            None
        };
        Ok(Self {
            detail,
            model,
            keyword,
            list: Granted::bind(rt, class)?,
            destroyed: rt.method(model, "IsDestroyed", &[], Type::Bool)?,
        })
    }

    // GetBuffAll also includes destroyed history. Count each granted model once,
    // including pending rounds. Copy identities before running any destroy callback.
    fn snapshot(&self, rt: &dyn Runtime) -> Result<BTreeSet<Object>> {
        let list = self.list.list(rt, self.detail)?;
        let len = rt.len(list)?;
        if len > 1024 {
            return Err(Error::StateLimit);
        }
        let mut active = BTreeSet::new();
        for i in 0..len {
            let buff = required(rt.element(list, i)?)?;
            if !rt.is_instance(buff, self.model)? {
                return Err(Error::InstanceType);
            }
            if flag(invoke(rt, self.destroyed, buff, &[])?)? {
                continue;
            }
            if let Some((get, key, id)) = self.keyword {
                if enum_number(key, invoke(rt, get, buff, &[])?)? != id {
                    continue;
                }
            }
            active.insert(buff);
        }
        Ok(active)
    }

    fn destroy(&self, unit: Unit<'_>, before: &BTreeSet<Object>) -> Result<()> {
        let rt = unit.rt;
        let timing = rt.class("", "BATTLE_EVENT_TIMING")?;
        let when = enum_value(timing, NO_TIMING);
        if self.keyword.is_none() {
            let clear = unit.method("ClearBuff", &[Type::ValueType(timing)], Type::Void)?;
            return void(unit.call(clear, &[when])?);
        }
        // Mirror ClearBuff's model-level destruction only for exact main keywords.
        // DestroyBuff(keyword, timing) can also match sub-keywords and lose only stacks.
        let destroy = rt.method(
            self.model,
            "Destroy",
            &[Type::Object(unit.class), Type::ValueType(timing)],
            Type::Void,
        )?;
        let sweep = rt.method(
            rt.class("", "BuffDetail")?,
            "CheckBuffsDestroyed",
            &[],
            Type::Void,
        )?;
        let result = before.iter().try_for_each(|&buff| {
            if !flag(invoke(rt, self.destroyed, buff, &[])?)? {
                void(invoke(
                    rt,
                    destroy,
                    buff,
                    &[boxed(unit.object), when.clone()],
                )?)?;
            }
            Ok(())
        });
        let cleanup = invoke(rt, sweep, self.detail, &[]).and_then(void);
        result.and(cleanup)
    }
}

pub(super) fn remove(unit: Unit<'_>, name: &str, receipt: &mut Receipt) -> Result<()> {
    let (filter, label) = if name.is_empty() {
        (None, "清空全部状态（不区分正负）".to_owned())
    } else {
        let managed = Managed::bind(unit.rt)?;
        (
            Some(managed.number(managed.keyword(name, receipt)?)?),
            format!("移除状态 {name}"),
        )
    };
    let buffs = Buffs::bind(unit, filter)?;
    let before = buffs.snapshot(unit.rt)?;
    if before.is_empty() {
        receipt.value = Some(0.into());
        receipt.message = Some(format!("{label}，无匹配状态，移除 0 个"));
        return Ok(());
    }
    let result = buffs.destroy(unit, &before);
    let after = buffs.snapshot(unit.rt).inspect_err(|e| {
        receipt.message = Some(format!("{label}后回读失败，移除数量未知（{e}）"));
    })?;
    let count = before.difference(&after).count() as u64;
    receipt.hits = count;
    receipt.value = Some(count.into());
    receipt.message = Some(format!(
        "{label}，已移除 {count} 个，仍有 {} 个匹配状态",
        after.len()
    ));
    result?;
    if !after.is_empty() {
        return Err(Error::StateConflict);
    }
    Ok(())
}
