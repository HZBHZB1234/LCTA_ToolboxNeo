//! Keep the original text for ambiguous outcomes. Never infer hidden effects.
use super::*;
fn chinese(s: &str) -> Option<&'static str> {
    Some(match s {
        "INDIGO" => "傲慢",
        "CRIMSON" => "暴怒",
        "SCARLET" => "色欲",
        "VIOLET" => "嫉妒",
        "SHAMROCK" => "暴食",
        "AMBER" => "懈怠",
        "AZURE" => "忧郁",
        "Yisang" => "李箱",
        "Faust" => "浮士德",
        "Donquixote" => "堂吉诃德",
        "Ryosyu" => "良秀",
        "Meursault" => "默尔索",
        "Honglu" => "鸿璐",
        "Heathcliff" => "希斯克利夫",
        "Ishmael" => "以实玛利",
        "Rodion" => "罗佳",
        "Sinclair" => "辛克莱",
        "Outis" => "奥提斯",
        "Gregor" => "格里高尔",
        "ChosenPersonality" => "所选人格",
        "EveryAlly" => "全体友方",
        "RandomAlly" | "RandomAlly_1" => "随机一名友方",
        "NotAffectedAlly" => "未受影响的友方",
        "LowestHpAlly_1" => "体力最低的友方",
        "LowestMpAlly_1" => "理智最低的友方",
        "W_CORP" => "W 公司",
        "BLADE_LINEAGE" => "剑契组",
        "BLACK_CLOUD" => "黑云会",
        "LOBOTOMY_HEAD" => "脑叶公司本部",
        "YURODIVY" => "圣愚",
        "R_CORP" => "R 公司",
        "T_CORP" => "T 公司",
        "N_CORP" => "N 公司",
        "K_CORP" => "K 公司",
        "LIU_ASSOCIATION" => "六协会",
        "ZWEI_ASSOCIATION" => "二协会",
        "SHI_ASSOCIATION" => "四协会",
        "SEVEN_ASSOCIATION" => "七协会",
        "CINQ_ASSOCIATION" => "五协会",
        "MIDDLE" => "中指",
        "PEQUOD" => "裴廓德号",
        "LIMBUS_COMPANY" => "边狱公司",
        "LIMBUS_COMPANY_LCE" => "边狱公司 LCE",
        "BLACK_BEAST_RABBIT" => "黑兽·卯",
        "BLACK_BEAST_SNAKE" => "黑兽·巳",
        "BLACK_BEAST_CHICKEN" => "黑兽·酉",
        "BLACK_BEAST_HORSE" => "黑兽·午",
        "FULL_STOP" => "句点事务所",
        "RING_FINGER" => "环指",
        "MIDDLE_FINGER" => "中指",
        "BLOODFIEND" => "血魔",
        "MACHINE_BOUND_ORGANISM" => "机械融合生命体",
        "RING_FINGER_PHYSICAL" => "环指·人体派",
        "RING_FINGER_FAUVISM" => "环指·野兽派",
        "LE_ROUGE" => "红派",
        "LE_NOIR" => "黑派",
        "RandomAlly_3" => "随机三名友方",
        "HEISHOU" => "黑兽",
        _ => return None,
    })
}
fn gift(idx: &Index, id: i64) -> Option<String> {
    let (local, _) = idx.gift_keys.get(&id)?;
    let name = idx.gifts.get(local)?;
    Some(format!("「{name}」"))
}
fn condition(k: &str, idx: &Index) -> Option<String> {
    if matches!(k, "" | "None" | "Prob_1") {
        return Some(String::new());
    }
    if k == "SUCCESS" {
        return Some("【成功时】".into());
    }
    if k == "FAILURE" {
        return Some("【失败时】".into());
    }
    let (what, n) = k.split_once('_')?;
    let tag = match what {
        "Prob" => format!("{}% 概率", (n.parse::<f64>().ok()? * 100.).round()),
        "Failed" if n == "Under3" => "失败不足 3 次".into(),
        "Failed" if n == "NotLessThan3" => "失败至少 3 次".into(),
        "HasNotEnoughCost" => format!("经费不足 {n} 时不可选"),
        "HasNotEgoGift" => {
            let names = n
                .split(',')
                .map(|id| gift(idx, id.parse().ok()?))
                .collect::<Option<Vec<_>>>()?;
            format!("所需饰品 · {}", names.join("、"))
        }
        "HasNotEgoGiftList" => {
            let (count, ids) = n.split_once('_')?;
            let list = ids
                .split(':')
                .map(|id| gift(idx, id.parse().ok()?))
                .collect::<Option<Vec<_>>>()?;
            format!("需持有下列饰品中的 {count} 件 · {}", list.join("、"))
        }
        "MpAverage" if n.starts_with("NotLessThan") => {
            format!("平均理智不低于 {}", n.trim_start_matches("NotLessThan"))
        }
        "NotIncludeSkillAttribute" => format!(
            "无{}技能",
            n.split(',')
                .map(chinese)
                .collect::<Option<Vec<_>>>()?
                .join("、")
        ),
        "IncludeSkillAttribute" => format!("有{}技能", chinese(n)?),
        "MpAverage" if n.starts_with("Under") => {
            format!("平均理智低于 {}", n.trim_start_matches("Under"))
        }
        _ => return None,
    };
    Some(format!("【{tag}】"))
}
fn effect(f: &Value, idx: &Index) -> Option<String> {
    let when = condition(text(f, "resultEffectCondition1"), idx)?;
    let item = &f["itemReward"];
    let form = text(f, "resultEffect");
    let value = match form {
        "Nothing" => "无效果".into(),
        "StartBattle" | "StartBattle_Normal" => "进入战斗".into(),
        "StartBattle_Abnormality" => "进入异想体战斗".into(),
        "GetConfirmedEgogift" | "GetConfirmedEgogiftOnWinBattle" | "DestroyEgogift" => {
            let verb = match form {
                "DestroyEgogift" => "失去",
                "GetConfirmedEgogiftOnWinBattle" => "战斗胜利后获得",
                _ => "获得",
            };
            let reward = gift(idx, item["rewardId"].as_i64()?)?;
            format!("{verb}{reward}")
        }
        "MirrorDungeonAcquireCost" => format!("获得 {} 经费", item["num"].as_i64()?),
        "MirrorDungeonLossCost" => format!("失去 {} 经费", item["num"].as_i64()?),
        _ => {
            let target = chinese(text(f, "resultEffectTarget"))?;
            let (op, unit) = if let Some(u) = form.strip_prefix("Lose") {
                ("失去", u)
            } else {
                ("恢复", form.strip_prefix("Recover")?)
            };
            let mut parts = unit.split('_');
            let kind = parts.next()?;
            let desc = if kind == "HpOnlyUntilMax" {
                "全部体力".into()
            } else {
                let amount = parts.next()?.parse::<u32>().ok()?;
                match kind {
                    "HpOnly" => format!("{amount} 点体力"),
                    "MpOnly" => format!("{amount} 点理智"),
                    "RatioHpOnly" => format!("{amount}% 体力"),
                    "RatioMpOnly" => format!("{amount}% 理智"),
                    "HpMpSameAmount" => format!("{amount} 点体力与理智"),
                    "HpMpDifferentAmount" => format!(
                        "{amount} 点体力、{} 点理智",
                        parts.next()?.parse::<u32>().ok()?
                    ),
                    _ => return None,
                }
            };
            format!("{target}{op}{desc}")
        }
    };
    Some(format!("{when}{value}"))
}
fn judgement(p: &Value, idx: &Index) -> Option<String> {
    let v = &p["judgement"];
    let kinds = v["judgementDataList"]
        .as_array()?
        .iter()
        .map(|x| chinese(text(x, "attributeType")))
        .collect::<Option<Vec<_>>>()?;
    let mut line = format!(
        "{}判定 <color=#ECCCA3>{}/{}</color>",
        kinds.join("、"),
        v["inclusiveValue"].as_i64()?,
        v["exclusiveValue"].as_i64()?
    );
    for m in p["adderInfo"].as_array().into_iter().flatten() {
        let (kind, key) = text(m, "correctionCase").split_once('_')?;
        let target = if kind == "SpecificPersonality" {
            idx.names.get(&key.parse::<i64>().ok()?)?.clone()
        } else {
            key.split(',')
                .map(chinese)
                .collect::<Option<Vec<_>>>()?
                .join("、")
        };
        line.push_str(&format!(" · {target} {:+}", m["adder"].as_i64()?));
    }
    Some(line)
}
fn results(list: &Value, idx: &Index) -> Option<String> {
    let mut output = vec![];
    for r in list.as_array()? {
        let mut line = condition(text(r, "resultCondition"), idx)?;
        let mut actions = vec![];
        for data in r["eventResultDataList"].as_array().into_iter().flatten() {
            actions.push(effect(&data["resultForm"], idx)?);
        }
        if let Some(next) = r["nextEventID"].as_i64().filter(|i| *i > 0) {
            if idx.conflicts.contains(&next) {
                return None;
            }
            let dest = idx.events.get(&next)?;
            // A sub-choice may return to the parent. Keep that transition explicit.
            if dest["eventType"] == "EVENT" {
                actions.push("进入后续选项".into());
            } else {
                return None;
            }
        }
        if actions.is_empty() {
            return None;
        }
        line.push_str(&actions.join("，"));
        output.push(line);
    }
    (!output.is_empty()).then(|| output.join("；"))
}
fn describe(o: &Value, idx: &Index) -> Option<String> {
    let gate = condition(text(o, "cantSelectInThisCase"), idx)?;
    let list = o["resultList"].as_array()?;
    if let [next] = list.as_slice() {
        if let Some(id) = next["nextEventID"].as_i64().filter(|i| *i > 0) {
            if idx.conflicts.contains(&id) {
                return None;
            }
            let dest = idx.events.get(&id)?;
            if dest["eventType"] == "COIN_EVENT" {
                let p = &dest["personalityEvent"];
                let mut lines = vec![format!(
                    "{gate}{}{}",
                    condition(text(next, "resultCondition"), idx)?,
                    judgement(p, idx)?
                )];
                if next["eventResultDataList"]
                    .as_array()
                    .is_some_and(|v| !v.is_empty())
                {
                    return None;
                }
                for branch in p["eventResults"].as_array()? {
                    let label = match text(branch, "eventResult") {
                        "SUCCESS" => "成功",
                        "FAILURE" => "失败",
                        _ => return None,
                    };
                    lines.push(format!(
                        "{label}　{}",
                        results(&branch["eventResultDataList"], idx)?
                    ));
                }
                return (lines.len() > 1).then(|| lines.join("\n"));
            }
        }
    }
    Some(format!("{gate}{}", results(&o["resultList"], idx)?))
}
pub(super) fn annotate(row: &mut Value, idx: &Index) -> (usize, usize) {
    let Some(id) = row["id"].as_i64() else {
        return (0, 0);
    };
    let Some(options) = row.get_mut("options").and_then(Value::as_array_mut) else {
        return (0, 0);
    };
    let Some(linked) = idx
        .events
        .get(&id)
        .and_then(|v| v["actionEvent"]["eachOptionList"].as_array())
    else {
        return (0, options.len());
    };
    if idx.conflicts.contains(&id) || linked.len() != options.len() {
        return (0, options.len());
    }
    let mut done = 0;
    for (i, option) in options.iter_mut().enumerate() {
        let mut found = linked
            .iter()
            .filter(|o| o["index"].as_u64() == Some(i as u64));
        let Some(x) = found.next() else { continue };
        if found.next().is_some() || !option.is_object() {
            continue;
        }
        if let Some(line) = describe(x, idx) {
            let old = text(option, "messageDesc");
            if old.contains(['{', '<']) {
                continue;
            }
            // Preserve any original guidance that the static table cannot express.
            if old != line && !line.ends_with("进入后续选项") {
                option["messageDesc"] = json!(if old.is_empty() {
                    line
                } else {
                    format!("{old}\n<size=90%>{line}</size>")
                });
            }
            let label = text(option, "message");
            if !label.is_empty() && !label.contains(['<', '{']) {
                option["message"] = json!(format!("<color=#ECCCA3>{label}</color>"));
            }
            done += 1;
        }
    }
    (done, options.len() - done)
}
