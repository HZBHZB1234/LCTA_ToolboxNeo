//! Follow only verified transitions. Never infer outcomes from missing data.
use super::*;

fn condition(key: &str, idx: &Index) -> Option<String> {
    if matches!(key, "" | "None" | "Prob_1") {
        return Some(String::new());
    }
    let (kind, arg) = key.split_once('_')?;
    let tag = match kind {
        "Prob" => {
            let p = arg.parse::<f64>().ok()?;
            if !(0.0..=1.0).contains(&p) {
                return None;
            }
            format!("{}%", (p * 10000.).round() / 100.)
        }
        "Failed" if arg == "Under3" => "失败不足 3 次".into(),
        "Failed" if arg == "NotLessThan3" => "失败至少 3 次".into(),
        "HasNotEnoughCost" => format!("经费 ≥ {}", arg.parse::<u32>().ok()?),
        "HasNotEgoGift" => {
            let names = arg
                .split(',')
                .map(|id| idx.gift(id.parse().ok()?))
                .collect::<Option<Vec<_>>>()?;
            format!("需持有{}", names.join("、"))
        }
        "HasNotEnoughEgoGift" => {
            // This gate blocks counts up to and including the encoded value.
            let (id, threshold) = arg.split_once('_')?;
            let minimum = threshold.parse::<u32>().ok()?.checked_add(1)?;
            format!("需持有{} ×{minimum}", idx.gift(id.parse().ok()?)?)
        }
        "HasNotEgoGiftList" => {
            let (count, ids) = arg.split_once('_')?;
            let names = ids
                .split(':')
                .map(|id| idx.gift(id.parse().ok()?))
                .collect::<Option<Vec<_>>>()?;
            format!(
                "需持有下列饰品中的 {} 件 · {}",
                count.parse::<u32>().ok()?,
                names.join("、")
            )
        }
        "HasEnoughEgoGift" => {
            let (id, amount) = arg.trim_end_matches(":Not").split_once('-')?;
            let op = if arg.ends_with(":Not") {
                "少于"
            } else {
                "至少"
            };
            format!(
                "持有{}{} {}",
                idx.gift(id.parse().ok()?)?,
                op,
                amount.parse::<u32>().ok()?
            )
        }
        "ChooseUnit" => {
            let what = if arg.ends_with(":Not") {
                "未选择"
            } else {
                "选择"
            };
            let names = arg
                .trim_end_matches(":Not")
                .split(',')
                .map(|k| idx.labels.character(k))
                .collect::<Option<Vec<_>>>()?;
            format!("{what}{}", names.join("、"))
        }
        "MpAverage" => {
            let (op, n) = if let Some(n) = arg.strip_prefix("NotLessThan") {
                ("≥", n)
            } else {
                ("低于", arg.strip_prefix("Under")?)
            };
            format!(
                "平均{} {op} {}",
                idx.labels.battle("battle_mp")?,
                n.parse::<i32>().ok()?
            )
        }
        _ => return None,
    };
    Some(format!("【{tag}】"))
}

fn judgement(p: &Value, idx: &Index) -> Option<String> {
    let v = &p["judgement"];
    let kinds = v["judgementDataList"]
        .as_array()?
        .iter()
        .map(|x| idx.labels.attribute(text(x, "attributeType")))
        .collect::<Option<Vec<_>>>()?;
    if kinds.is_empty() {
        return None;
    }
    let names = kinds.join("、");
    let title = idx
        .labels
        .battle("crime_state_judgment")
        .filter(|s| s.contains("{0}"))
        .map_or_else(|| names.clone(), |s| s.replace("{0}", &names));
    let mut line = format!(
        "{title} <color=#ECCCA3>{}/{}</color>",
        v["inclusiveValue"].as_i64()?,
        v["exclusiveValue"].as_i64()?
    );
    for m in p["adderInfo"].as_array().into_iter().flatten() {
        let (kind, keys) = text(m, "correctionCase").split_once('_')?;
        let targets = keys
            .split(',')
            .map(|k| idx.labels.modifier(kind, k))
            .collect::<Option<Vec<_>>>()?;
        line.push_str(&format!(
            " · {} {:+}",
            targets.join("、"),
            m["adder"].as_i64()?
        ));
    }
    Some(line)
}

fn destination(idx: &Index, id: i64) -> Option<&Value> {
    if idx.conflicts.contains(&id) {
        return None;
    }
    idx.events.get(&id)
}

fn roll(event: &Value, idx: &Index, expand: bool) -> Option<String> {
    let p = &event["personalityEvent"];
    if event.get("eventType").is_some() && event["eventType"] != "COIN_EVENT" {
        return None;
    }
    let mut check = judgement(p, idx)?;
    // Some battle tables only publish a threshold. Never invent a reward.
    if !expand || p.get("eventResults").is_none() {
        return Some(check);
    }
    for branch in p["eventResults"].as_array()? {
        let key = match text(branch, "eventResult") {
            "SUCCESS" => "choice_result_success",
            "FAILURE" => "choice_result_fail",
            _ => return None,
        };
        let label = idx.labels.battle(key)?;
        let effects = results(&branch["eventResultDataList"], idx, Stage::AfterRoll)?;
        check.push_str(&format!("\n{label}　{effects}"));
    }
    Some(check)
}

enum Stage {
    Option { has_hint: bool },
    AfterRoll,
}

// Show a second roll's requirements, but do not recursively expand a possible loop.
fn results(list: &Value, idx: &Index, stage: Stage) -> Option<String> {
    let expand = matches!(stage, Stage::Option { .. });
    let branches = list.as_array()?;
    let mut output = Vec::new();
    for r in branches {
        let mut line = condition(text(r, "resultCondition"), idx)?;
        let mut actions = Vec::new();
        let forms = match r.get("eventResultDataList") {
            Some(list) => list.as_array()?.as_slice(),
            None => &[],
        };
        let next = r["nextEventID"].as_i64().filter(|i| *i > 0);
        let single = expand && branches.len() == 1 && line.is_empty();

        // Nothing may be a placeholder for a scripted effect described by the translator.
        if single
            && matches!(stage, Stage::Option { has_hint: true })
            && next.is_none()
            && forms.len() == 1
            && forms[0]["resultForm"]["resultEffect"] == "Nothing"
            && text(&forms[0]["resultForm"], "resultDescId").is_empty()
        {
            return Some(String::new());
        }
        for data in forms {
            actions.push(event_text::effect(&data["resultForm"], idx)?);
        }
        if let Some(id) = next {
            let dest = destination(idx, id)?;
            if dest["eventType"] == "EVENT" {
                if single && actions.is_empty() {
                    return Some(String::new());
                }
                actions.push("进入后续选项".into());
            } else {
                let check = roll(dest, idx, expand)?;
                if expand {
                    actions.push(check);
                } else if let Some(last) = actions.last_mut() {
                    last.push_str(&format!(" → {check}"));
                } else {
                    actions.push(format!("→ {check}"));
                }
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

fn describe(o: &Value, idx: &Index, has_hint: bool) -> Option<String> {
    let gate = condition(text(o, "cantSelectInThisCase"), idx)?;
    let body = results(&o["resultList"], idx, Stage::Option { has_hint })?;
    let line = format!("{gate}{body}");
    (!line.contains(['{', '}'])).then_some(line)
}

#[derive(Default, Debug, PartialEq)]
pub(super) struct Counts {
    pub(super) descriptions: usize,
    pub(super) labels_only: usize,
    pub(super) skipped: usize,
}

pub(super) fn annotate(row: &mut Value, idx: &Index, counts: &mut Counts) -> usize {
    let id = row["id"].as_i64();
    let Some(options) = row.get_mut("options").and_then(Value::as_array_mut) else {
        return 0;
    };
    counts.skipped += options.len();
    let Some(linked) = id
        .and_then(|id| destination(idx, id))
        .map(|event| &event["actionEvent"])
        .filter(|event| event["isHideHint"] != true)
        .and_then(|event| event["eachOptionList"].as_array())
        .filter(|list| list.len() == options.len())
    else {
        return 0;
    };
    let mut changed = 0;
    for (i, option) in options.iter_mut().enumerate() {
        let mut found = linked
            .iter()
            .filter(|o| o["index"].as_u64() == Some(i as u64));
        let Some(x) = found.next() else { continue };
        if found.next().is_some() || !option.is_object() {
            continue;
        }
        let old = text(option, "messageDesc");
        if old.contains(['{', '<']) {
            continue;
        }
        let Some(line) = describe(x, idx, !old.trim().is_empty()) else {
            continue;
        };
        let wrote = !line.is_empty() && old.trim() != line;
        if wrote {
            option["messageDesc"] = json!(if old.is_empty() {
                line
            } else {
                format!("{old}\n<size=90%>{line}</size>")
            });
        }
        let label = text(option, "message");
        let colored = !label.is_empty() && !label.contains(['<', '{']);
        if colored {
            option["message"] = json!(format!("<color=#ECCCA3>{label}</color>"));
        }
        if wrote {
            counts.descriptions += 1;
        } else if colored {
            counts.labels_only += 1;
        } else {
            continue;
        }
        changed += 1;
    }
    counts.skipped -= changed;
    changed
}
