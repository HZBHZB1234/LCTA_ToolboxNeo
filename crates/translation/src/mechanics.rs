//! Conservative extraction of explicit combat clauses. Unknown grammar stays with the model.
use super::*;
use protection::LINKED_STATUS;
macro_rules! pattern {
    ($name:ident,$s:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($s).unwrap());
    };
}
pattern!(
    EFFECT,
    r"(?i)\b(gain|inflict)\s+\+?(\d+)\s+(\[[a-z0-9_.:-]+\]|(?:Poise|Bleed|Burn|Tremor|Rupture|Sinking|Charge)\b)(?:\s+(Count\b|Potency\b))?(?:\s+and\s+\+?(\d+)\s+(\[[a-z0-9_.:-]+\]|\w+)\s+Count\b)?"
);
pattern!(ORDINAL, r"(?i)\bCoin\s+([1-9]\d*)\b");
pattern!(LIMIT, r"(?i)(?:\bmax(?:imum)?\.?|\bup to)\s*\+?(\d+%?)");
pattern!(
    THRESHOLD,
    r"(\d+%?)\s*(?:개|회|명|단계|만|스택|칸)?\s*(이상|이하|미만|초과)"
);
pattern!(
    TRIGGER,
    r"^\s*(\[(?:WhenUse|OnSucceedAttack|CriticalOnSucceedAttack|StartBattle|BeforeAttack|EndSkill|TurnStart|OnUse|OnClashWin|OnClashLose|OnKill|OnHit)\])\s*"
);
pattern!(
    DIRECT,
    r"(?i)^(Inflict|Gain) \+?(\d+) (\[[a-z0-9_.:-]+\])(?: (Count|Potency))?( next turn)?\.?$"
);
pattern!(
    ACTIVATE,
    r"(?i)^Activate (\[[a-z0-9_.:-]+\]) on target\. Target loses (\d+) (\[[a-z0-9_.:-]+\]) Count\.?$"
);
pattern!(
    CRIT,
    r"(?i)^(?:On Crit,? )?(?:deal |Damage |Crit Damage |Deal damage )?([+-]\d+%)(?: damage)? (?:on (?:a )?(?:Critical Hit|Crit)|on Critical Strike)\.?$"
);
pattern!(
    CRIT2,
    r"(?i)^(?:On Crit, (?:deal |damage )?([+-]\d+%)(?: damage)?|(?:Critical|Crit) Damage ([+-]\d+%))\.?$"
);
pattern!(COIN_KR, r"^크리티컬 피해량 ([+-]\d+%)$");
pattern!(
    SCALE,
    r"^\s*자신의 (\[[a-zA-Z0-9_]+\])만큼 (\[[a-zA-Z0-9_]+\]) 부여 \(최대 (\d+)\)$"
);
pattern!(
    KR_EFFECT,
    r"^(\[[a-zA-Z0-9_]+\]) (횟수 |위력 )?(\d+) (부여|얻음|증가)$"
);
pattern!(
    POWER_KR,
    r"^자신의 (\[[a-zA-Z0-9_]+\])(?:이|가) (\d+) 이상이면,? (코인|최종|합|기본|스킬) 위력 ([+-]\d+)$"
);
pattern!(STYLE, r#"</?style(?:="highlight")?>"#);
pattern!(
    INTERVAL,
    r"(?i)\b(at least|at most|less than|more than)\s+(\d+%?)"
);
pattern!(CN_NUMBER, r"[0-9]+(?:\.[0-9]+)?%?");
pattern!(CN_COIN, r"第\s*(\d+)\s*(?:枚|个)?硬币");
pattern!(
    MAX_CN,
    r"(?:最多|至多|最大(?:值)?|上限|不超过|最高)[为至是增加共可造成额外 +：:]*([0-9]+%?)"
);
pattern!(
    NUMBER_KR,
    r"열다섯번째|두 번째|첫 번째|이틀|사흘|나흘|닷새|하루|첫번째|두번째"
);
pattern!(NAME_NOTE, r"^([^\[\]]+?)\s*\[([\p{Han}]+)\]$");

pub fn is_name(u: &Unit) -> bool {
    matches!(
        u.label.rsplit('/').next(),
        Some(
            "name"
                | "displayName"
                | "abName"
                | "skillName"
                | "passiveName"
                | "speakerName"
                | "modelName"
                | "nickName"
                | "teller"
                | "speaker"
                | "panicName"
                | "shortName"
                | "longName"
        )
    ) || (u.kind == "剧情" && u.label.ends_with("/title"))
}
pub fn known_name(u: &Unit) -> Option<&str> {
    if !is_name(u) {
        return None;
    }
    if let Some(hit) = u.hints.get(u.source().trim()) {
        return Some(hit);
    }
    None
}
pub fn simplify_name(s: &str) -> String {
    if let Some(c) = NAME_NOTE.captures(s) {
        if c[1].trim() == &c[2] {
            return c[1].trim().to_string();
        }
    }
    s.to_owned()
}
fn tag_for(s: &str) -> &str {
    match s.to_ascii_lowercase().as_str() {
        "poise" => "[Breath]",
        "bleed" => "[Laceration]",
        "burn" => "[Combustion]",
        "tremor" => "[Vibration]",
        "rupture" => "[Burst]",
        "sinking" => "[Sinking]",
        "charge" => "[Charge]",
        _ => s,
    }
}
fn unit(tag: &str, explicit: &str) -> Option<&'static str> {
    if explicit.eq_ignore_ascii_case("count") {
        return Some("层");
    }
    if explicit.eq_ignore_ascii_case("potency") {
        return Some("强度");
    }
    match tag {
        "[Breath]" | "[Laceration]" | "[Combustion]" | "[Vibration]" | "[Burst]" | "[Sinking]" => {
            Some("强度")
        }
        "[Charge]"
        | "[PhantomIncisionID]"
        | "[SlashTakeDamageUp]"
        | "[PenetrateTakeDamageUp]"
        | "[HitTakeDamageUp]"
        | "[DefenseDown]"
        | "[DefenseLevelDown]"
        | "[DefenseLevelUp]"
        | "[AttackLevelUp]"
        | "[AttackLevelDown]"
        | "[Quickness]"
        | "[Binding]"
        | "[Protection]"
        | "[Vulnerable]"
        | "[DamageUp]"
        | "[DamageDown]" => Some("层"),
        _ => None,
    }
}
fn action(tag: &str, n: &str, what: &str, gain: bool) -> String {
    let target = if gain { "自身" } else { "目标" };
    if what == "强度" {
        format!("使{target}增加{n}级{tag}强度")
    } else if gain {
        format!("使自身获得{n}层{tag}")
    } else {
        format!("对目标施加{n}层{tag}")
    }
}

pattern!(
    SUM_POWER,
    r"^자신의 (\[[A-Za-z0-9_]+\])(?:과|와) (?:대상|타겟)의 (\[[A-Za-z0-9_]+\])의 합(?:이)? (\d+)(당| 이상이면),? (코인|최종|합|기본|스킬) 위력 ([+-]\d+)(?: \(최대 (\d+)\))?$"
);
pattern!(
    PER_DAMAGE,
    r"^(자신의|소모한) (\[[A-Za-z0-9_]+\]) (\d+)당 (크리티컬 )?피해량 ([+-]\d+%)(?: \(최대 (\d+%)\))?$"
);
pattern!(
    PER_STACK,
    r"^자신의 (\[[A-Za-z0-9_]+\]) (\d+)당 (코인|최종|합|기본|스킬) 위력 ([+-]\d+)(?: \(최대 (\d+)\))?$"
);
pattern!(
    NEXT,
    r"^다음 턴에 (\[[A-Za-z0-9_]+\]) (\d+) 부여 \(턴당 (\d+)회\)$"
);
fn power(s: &str) -> &'static str {
    match s {
        "코인" => "的硬币",
        "최종" => "的最终",
        "합" => "的拼点",
        "기본" => "的基础",
        _ => "",
    }
}
fn cap(value: Option<regex::Match<'_>>) -> String {
    value
        .map(|s| format!("(最多+{})", s.as_str()))
        .unwrap_or_default()
}
fn scaled(body: &str) -> Option<String> {
    if let Some(c) = SUM_POWER.captures(body) {
        if unit(&c[1], "") != Some("强度") || unit(&c[2], "") != Some("强度") {
            return None;
        }
        let props = format!("自身的{}强度与目标的{}强度之和", &c[1], &c[2]);
        let condition = if &c[4] == "당" {
            format!("{props}每有{}级，使", &c[3])
        } else {
            format!("若{props}不低于{}级，则使", &c[3])
        };
        return Some(format!(
            "{condition}本技能{}威力{}{}",
            power(&c[5]),
            &c[6],
            cap(c.get(7))
        ));
    }
    if let Some(c) = PER_DAMAGE.captures(body) {
        let clause = if &c[1] == "소모한" {
            format!("自身每消耗{}层{}", &c[3], &c[2])
        } else if unit(&c[2], "") == Some("强度") {
            format!("自身每带有{}级{}强度", &c[3], &c[2])
        } else {
            return None;
        };
        let crit = if c.get(4).is_some() { "暴击时" } else { "" };
        return Some(format!(
            "{clause}，使本技能{crit}造成的伤害{}{}",
            &c[5],
            cap(c.get(6))
        ));
    }
    if let Some(c) = PER_STACK.captures(body) {
        if unit(&c[1], "") != Some("强度") {
            return None;
        }
        return Some(format!(
            "自身每带有{}级{}强度，使本技能{}威力{}{}",
            &c[2],
            &c[1],
            power(&c[3]),
            &c[4],
            cap(c.get(5))
        ));
    }
    if let Some(c) = NEXT.captures(body) {
        return Some(format!(
            "下回合{}(每回合最多{}次)",
            action(&c[1], &c[2], unit(&c[1], "")?, false),
            &c[3]
        ));
    }
    None
}
fn direct(text: &str, coin: bool) -> Option<String> {
    let text = text.trim();
    let (prefix, body) = if let Some(t) = TRIGGER.captures(text) {
        (format!("{} ", &t[1]), &text[t.get(0)?.end()..])
    } else {
        (String::new(), text)
    };
    let result = if let Some(t) = scaled(body) {
        t
    } else if let Some(c) = DIRECT.captures(body) {
        let what = unit(&c[3], c.get(4).map_or("", |m| m.as_str()))?;
        let turn = if c.get(5).is_some() { "下回合" } else { "" };
        format!(
            "{turn}{}",
            action(&c[3], &c[2], what, c[1].eq_ignore_ascii_case("gain"))
        )
    } else if let Some(c) = ACTIVATE.captures(body) {
        if c[1] != c[3] {
            return None;
        }
        format!("触发目标的{}，并使其{}层数减少{}层", &c[1], &c[3], &c[2])
    } else if let Some(c) = SCALE.captures(body) {
        if unit(&c[2], "") != Some("层") {
            return None;
        }
        format!(
            "对目标施加层数相当于自身{}层数的{}(最多{}层)",
            &c[1], &c[2], &c[3]
        )
    } else if let Some(c) = KR_EFFECT.captures(body) {
        let what = unit(
            &c[1],
            match c.get(2).map(|v| v.as_str().trim()) {
                Some("횟수") => "Count",
                Some("위력") => "Potency",
                _ => "",
            },
        )?;
        let gain = match &c[4] {
            "얻음" => true,
            "부여" => false,
            "증가" if matches!(&c[1], "[Breath]" | "[Charge]") => true,
            _ => return None,
        };
        action(&c[1], &c[3], what, gain)
    } else if let Some(c) = POWER_KR.captures(body) {
        let prop = match &c[3] {
            "코인" => "的硬币",
            "최종" => "的最终",
            "합" => "的拼点",
            "기본" => "的基础",
            _ => "",
        };
        if unit(&c[1], "") != Some("强度") {
            return None;
        }
        format!(
            "若自身的{}强度不低于{}级，则使本技能{prop}威力{}",
            &c[1], &c[2], &c[4]
        )
    } else if coin {
        let c = CRIT
            .captures(body)
            .or_else(|| CRIT2.captures(body))
            .or_else(|| COIN_KR.captures(body))?;
        format!(
            "使本硬币暴击时造成的伤害{}",
            c.get(1).or_else(|| c.get(2))?.as_str()
        )
    } else {
        return None;
    };
    Some(prefix + &result)
}
/// Only move formatting around an unambiguous unit: whole line, numeric slot or empty suffix.
pub(super) fn line(u: &Unit) -> Option<String> {
    let src = u.source();
    let coin = u.label.contains("/coindescs/") || u.path.contains("/coindescs/");
    let clean = STYLE.replace_all(src, "");
    let en = STYLE.replace_all(&u.en, "");
    let mut rendered = direct(&clean, coin)
        .or_else(|| direct(&en, coin))
        .or_else(|| {
            if src == clean {
                return None;
            }
            super::single(&Unit {
                en: en.to_string(),
                kind: u.kind.clone(),
                ..Default::default()
            })
        })?;
    if src != clean {
        let open = r#"<style="highlight">"#;
        let close = "</style>";
        let (before, rest) = src.split_once(open)?;
        let (span, after) = rest.split_once(close)?;
        if after.contains(open) || span.contains(open) {
            return None;
        }
        if before.is_empty() && after.is_empty() {
            rendered = format!("{open}{rendered}{close}")
        } else if span.is_empty() && after.is_empty() {
            rendered.push_str(&format!("{open}{close}"))
        } else if !span.is_empty()
            && NUM.find(span).is_some_and(|v| v.as_str() == span)
            && rendered.matches(span).count() == 1
        {
            rendered = rendered.replacen(span, &format!("{open}{span}{close}"), 1);
        } else {
            return None;
        }
    }
    if !u.kr.is_empty() && protection::signature(src) != protection::signature(&rendered) {
        return None;
    }
    Some(rendered)
}
#[derive(Serialize, Debug, Default)]
pub struct Mechanics {
    pub triggers: Vec<String>,
    pub effects: Vec<Effect>,
    pub ordinal: Vec<String>,
    pub thresholds: Vec<(String, String)>,
    pub caps: Vec<String>,
    pub next_turn: bool,
}
#[derive(Serialize, Debug)]
pub struct Effect {
    pub status: String,
    pub amount: String,
    pub unit: String,
    pub target: String,
}
impl Mechanics {
    pub fn complex(&self) -> bool {
        self.effects.len() > 1
            || !self.ordinal.is_empty()
            || !self.thresholds.is_empty()
            || !self.caps.is_empty()
    }
}
pub fn parse(u: &Unit) -> Mechanics {
    let mut m = Mechanics::default();
    let visible_en = literal::masked(&u.en);
    let visible_kr = literal::masked(&u.kr);
    let en = STYLE.replace_all(&visible_en, "");
    let kr = STYLE.replace_all(&visible_kr, "");
    m.next_turn = kr.contains("다음 턴") || en.to_ascii_lowercase().contains("next turn");
    for line in literal::masked(u.source()).lines() {
        if let Some(c) = TRIGGER.captures(&STYLE.replace_all(line, "")) {
            m.triggers.push(c[1].into())
        }
    }
    for c in EFFECT.captures_iter(&en) {
        let tag = tag_for(&c[3]);
        if let Some(what) = unit(tag, c.get(4).map_or("", |v| v.as_str())) {
            let target = if c[1].eq_ignore_ascii_case("gain") {
                "自身"
            } else {
                "目标"
            };
            m.effects.push(Effect {
                status: tag.into(),
                amount: c[2].into(),
                unit: what.into(),
                target: target.into(),
            });
            if let (Some(n), Some(second)) = (c.get(5), c.get(6)) {
                if tag_for(second.as_str()) == tag {
                    m.effects.push(Effect {
                        status: tag.into(),
                        amount: n.as_str().into(),
                        unit: "层".into(),
                        target: target.into(),
                    });
                }
            }
        }
    }
    // For an exact Korean clause the source dictionary supplies the ID even
    // without an English translation. Do not infer a target for an unknown verb.
    if m.effects.is_empty() && u.buffs.len() == 1 && u.buffs[0].ids.len() == 1 {
        let reference = &u.buffs[0];
        let tag = format!("[{}]", reference.ids[0]);
        let body = TRIGGER.replace(&kr, "");
        if let Some(rest) = body.strip_prefix(&reference.word) {
            if let Some(c) = KR_EFFECT.captures(&format!("{tag}{rest}")) {
                let explicit = match c.get(2).map(|v| v.as_str().trim()) {
                    Some("횟수") => "Count",
                    Some("위력") => "Potency",
                    _ => "",
                };
                if let Some(what) = unit(&tag, explicit) {
                    let target = match &c[4] {
                        "얻음" => "自身",
                        "부여" => "目标",
                        _ => "",
                    };
                    m.effects.push(Effect {
                        status: tag,
                        amount: c[3].into(),
                        unit: what.into(),
                        target: target.into(),
                    });
                }
            }
        }
    }
    for c in THRESHOLD.captures_iter(&kr) {
        let op = match &c[2] {
            "이상" => ">=",
            "이하" => "<=",
            "미만" => "<",
            _ => ">",
        };
        m.thresholds.push((op.into(), c[1].into()));
    }
    if m.thresholds.is_empty() {
        for c in INTERVAL.captures_iter(&en) {
            let op = match c[1].to_lowercase().as_str() {
                "at least" => ">=",
                "at most" => "<=",
                "less than" => "<",
                _ => ">",
            };
            m.thresholds.push((op.into(), c[2].into()));
        }
    }
    m.ordinal = ORDINAL
        .captures_iter(&en)
        .map(|c| c[1].to_string())
        .collect();
    m.caps = LIMIT.captures_iter(&en).map(|c| c[1].to_string()).collect();
    m
}
fn bound(cn: &str, op: &str, n: &str) -> bool {
    let (pre, post): (&[&str], &[&str]) = match op {
        ">=" => (
            &["不低于", "不少于", "大于等于", "至少", "达到", "≥"],
            &["以上", "或更多", "及以上"],
        ),
        "<=" => (
            &["不高于", "不超过", "小于等于", "至多", "最多", "≤"],
            &["以下", "或更少", "及以下"],
        ),
        ">" => (&["高于", "大于", "超过", ">"], &[]),
        _ => (&["低于", "小于", "少于", "不足", "<"], &[]),
    };
    CN_NUMBER.find_iter(cn).any(|v| {
        if v.as_str() != n {
            return false;
        }
        let a = cn[..v.start()].trim_end();
        let b = cn[v.end()..].trim_start_matches(['级', '层', '名', '个', '点', '次', '枚', ' ']);
        pre.iter()
            .any(|w| a.strip_suffix(w).is_some_and(|s| !s.ends_with('不')))
            || post.iter().any(|w| b.starts_with(w))
    })
}
pattern!(THRESHOLD_TAG, r"\[[\w.-]+\]$");
pattern!(AMMO_COST, r"消耗\d+\[Bullet\]");
pattern!(BEFORE_STATUS, r"(\d+)(层|级)(及?以上|及?以下)?$");
pattern!(
    CHARGE_COUNT,
    r"(?i)(?:\b(?:at|has)\s+(\d+)\+\s+(?:\[Charge\]|Charge) Count\b|(?:\[Charge\]|\bCharge) Count (?:is )?(?:at )?(\d+)\+)"
);
pattern!(
    COMPARISON,
    r"(?:不低于|不少于|至少|达到|不高于|不超过|至多|高于|超过|低于|少于|[≥≤<>])$"
);

fn check_status_units(u: &Unit, target: &str, errors: &mut Vec<String>) {
    if AMMO_COST.is_match(target) {
        errors.push("请核对 Buff 弹药的量词，应写作消耗N发弹药".into());
    }
    if u.kr.is_empty() || !THRESHOLD.is_match(&u.kr) {
        return;
    }
    let visible = literal::masked(&u.kr);
    let source = LINKED_STATUS.replace_all(&visible, "[$1]");
    for c in THRESHOLD.captures_iter(&source) {
        let n = &c[1];
        let before = source[..c.get(0).unwrap().start()].trim_end();
        let before = before
            .strip_suffix(['이', '가'])
            .unwrap_or(before)
            .trim_end();
        let (status, explicit) = if let Some(s) = before.strip_suffix("횟수") {
            (s.trim_end(), "Count")
        } else if let Some(s) = before.strip_suffix("위력") {
            (s.trim_end(), "Potency")
        } else {
            (before, "")
        };
        let named;
        let tag = if let Some(m) = THRESHOLD_TAG.find(status) {
            m.as_str()
        } else if let Some(r) = u
            .buffs
            .iter()
            .find(|r| r.ids.len() == 1 && status.ends_with(&r.word))
        {
            named = format!("[{}]", r.ids[0]);
            &named
        } else {
            continue;
        };
        // Charge thresholds can refer to either potency or count. Its default
        // application unit is not evidence about an unqualified condition.
        let explicit = if explicit.is_empty() && tag == "[Charge]" {
            let en = literal::masked(&u.en);
            if !CHARGE_COUNT.captures_iter(&en).any(|m| {
                m.get(1)
                    .or_else(|| m.get(2))
                    .is_some_and(|v| v.as_str() == n)
            }) {
                continue;
            }
            "Count"
        } else {
            explicit
        };
        let Some(expected) = unit(tag, explicit) else {
            continue;
        };
        let (wrong, property) = if expected == "强度" {
            ("层", "层数")
        } else {
            ("级", "强度")
        };
        let reversed = target.match_indices(tag).any(|(idx, _)| {
            BEFORE_STATUS.captures(&target[..idx]).is_some_and(|m| {
                &m[1] == n
                    && &m[2] == wrong
                    && (m.get(3).is_some()
                        || COMPARISON.is_match(&target[..m.get(0).unwrap().start()]))
            })
        });
        let forward = target.split(tag).skip(1).any(|after| {
            let Some(tail) = after.strip_prefix(property) else {
                return false;
            };
            let clause = tail
                .split(['，', '。', '；', '\n', '['])
                .next()
                .unwrap_or_default();
            CN_NUMBER.find(clause).is_some_and(|v| {
                v.as_str() == n
                    && (v.start() == 0 || COMPARISON.is_match(&clause[..v.start()]))
                    && !clause[v.end()..].starts_with(['名', '个', '次', '人', '枚'])
                    && bound(
                        clause,
                        match &c[2] {
                            "이상" => ">=",
                            "이하" => "<=",
                            "미만" => "<",
                            _ => ">",
                        },
                        n,
                    )
            })
        });
        if reversed || forward {
            errors.push(format!(
                "请核对 Buff {tag} 的条件，数值 {n} 应对应{expected}"
            ));
        }
    }
}
pub fn check(u: &Unit, cn: &str, errors: &mut Vec<String>) {
    let styled = STYLE.replace_all(cn, "");
    let clean = LINKED_STATUS.replace_all(&styled, "[$1]").replace(' ', "");
    check_status_units(u, &clean, errors);
    let m = parse(u);
    for (op, n) in &m.thresholds {
        if !bound(&clean, op, n) {
            errors.push(format!("条件边界应为 {op}{n}"))
        }
    }
    let mut coins = CN_COIN
        .captures_iter(&clean)
        .map(|c| c[1].to_string())
        .collect::<Vec<_>>();
    for n in &m.ordinal {
        if let Some(i) = coins.iter().position(|x| x == n) {
            coins.remove(i);
        } else {
            errors.push(format!("硬币序号应为第{n}枚"))
        }
    }
    for n in &m.caps {
        if !MAX_CN.captures_iter(&clean).any(|c| &c[1] == n)
            && !clean.contains(&format!("最多可获得{n}"))
        {
            errors.push(format!("核对上限 {n}"))
        }
    }
    if m.next_turn && !clean.contains("下回合") && !clean.contains("下一回合") {
        errors.push("请核对 下回合".into())
    }
    for e in m.effects {
        if !clean.contains(&e.status) && !u.source().contains(&e.status) {
            continue;
        }
        let mut associated = false;
        let mut wrong_target = false;
        for part in clean.split(['。', '\n', '，', '；']) {
            if !part.contains(&e.status) {
                continue;
            }
            let correct = if e.unit == "层" {
                part.contains(&format!("{}层{}", e.amount, e.status))
                    || part.contains(&format!("{}层数增加{}", e.status, e.amount))
                    || part.contains(&format!("{}{}层", e.status, e.amount))
                    || part.contains(&format!("{}层数{}", e.status, e.amount))
            } else {
                part.contains(&format!("{}级{}强度", e.amount, e.status))
                    || part.contains(&format!("{}强度增加{}", e.status, e.amount))
                    || part.contains(&format!("{}{}级强度", e.status, e.amount))
                    || part.contains(&format!("{}强度{}级", e.status, e.amount))
            };
            if correct {
                associated = true;
                if e.unit == "强度" && part.contains(&format!("施加{}级{}强度", e.amount, e.status))
                {
                    errors.push(format!(
                        "请核对 Buff {} 的强度，应使用增加而非施加",
                        e.status
                    ));
                }
                if e.target.is_empty() {
                    continue;
                }
                let target = if e.target == "自身" {
                    "目标"
                } else {
                    "自身"
                };
                if part.contains(&format!("使{target}增加"))
                    || part.contains(&format!("对{target}施加"))
                    || part.contains(&format!("使{target}获得"))
                {
                    wrong_target = true;
                }
            }
        }
        if !associated {
            errors.push(format!("核对 {} 的{}与数值 {}", e.status, e.unit, e.amount))
        }
        if wrong_target {
            errors.push(format!("{} 作用对象应为{}", e.status, e.target))
        }
    }
    for (src, rendered) in u.kr.lines().zip(cn.lines()) {
        let plain = STYLE.replace_all(src, "");
        let body = TRIGGER.replace(&plain, "");
        if let Some(clause) = scaled(&body) {
            if clause.contains("强度") && !rendered.contains("强度") {
                errors.push("倍率条件需要强度，不能写成层数".into())
            }
        }
    }
    if clean.contains("自身自身") || clean.contains("目标目标") {
        errors.push("作用对象重复".into())
    }
    if clean.contains("[Breath]息") {
        errors.push("标签后重复翻译了状态名".into())
    }
}
pub fn numeric_source(u: &Unit, cn: &str) -> bool {
    if is_name(u) && known_name(u).is_some_and(|name| name == cn) {
        return true;
    }
    if u.kr.is_empty() || !NUMBER_KR.is_match(&u.kr) {
        return false;
    }
    let replaced = NUMBER_KR.replace_all(&u.kr, |c: &regex::Captures<'_>| match &c[0] {
        "열다섯번째" => "15",
        "나흘" => "4",
        "닷새" => "5",
        "사흘" => "3",
        "이틀" | "두 번째" | "두번째" => "2",
        _ => "1",
    });
    let mut actual = cn.to_string();
    for (s, t) in [
        ("两天", "2天"),
        ("二天", "2天"),
        ("三天", "3天"),
        ("四天", "4天"),
        ("五天", "5天"),
        ("一天", "1天"),
    ] {
        actual = actual.replace(s, t)
    }
    nums(&replaced) == nums(&actual)
}
