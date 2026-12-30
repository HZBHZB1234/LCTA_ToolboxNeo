//! Apply all description options to the same source text. Never rescan emitted markup.
use super::*;
use std::fmt::Write;

#[derive(Clone, Copy)]
pub(super) struct Format {
    pub terms: bool,
    pub comparisons: bool,
    pub numbers: bool,
    pub spacing: bool,
}

// Keep engine tokens intact, including quoted tag attributes and double braces.
// A bare '<' can also be a comparison, so require a tag or a numeric reference.
static CODE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r#"</?(?:[\p{L}#](?:[^<>"'\n]|"[^"\n]*"|'[^'\n]*')*|[0-9]+)>"#,
        r"|\{\{?[^{}\n]*\}?\}|\[[^\[\]\n]*\]",
        // A broken reference must not turn its ID into a formatted number.
        r"|[\[{][^\n]*",
    ))
    .unwrap()
});

// Alternatives are ordered longest first so a phrase receives only one style.
static TOKEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"[+-]?[0-9]+(?:\.[0-9]+)?%?",
        "|大于等于|小于等于|不低于|不高于|不大于|不小于|大于|小于|高于|低于",
        "|硬币威力|技能威力|基础威力|最终威力|拼点威力|攻击等级|防御等级|弱点分析",
        "|呼吸法|破裂|震颤|沉沦|烧伤|振动|流血|充能|本回合|下回合|每回合|回合结束",
        "|首个波次|首个回合|首个|回合|波次|结束|行动槽|重复使用|混乱阈值|陷入混乱|混乱|恐慌类型",
        "|敌方单位|友方单位|常驻效果|不稳定E\\.G\\.O状态|战斗开始|攻击者|己方|敌方|自身|目标",
        "|护盾|理智值|体力|速度值|无法使用|无法解除|无法进入|无法生效|无法|解除",
        "|正面命中|反面命中|命中|正面|反面|加算硬币|减算硬币|本硬币|硬币|减算|加算"
    ))
    .unwrap()
});

fn term_color(word: &str) -> &'static str {
    match word {
        "烧伤" | "流血" => "f48364",
        "沉沦" | "充能" => "63c6ef",
        "破裂" | "呼吸法" => "92cf7f",
        "震颤" | "振动" => "eac364",
        "护盾" | "理智值" => "81BBE8",
        "体力" => "61DA61",
        "速度值" => "FFA500",
        "无法使用" | "无法解除" | "无法进入" | "无法生效" | "无法" | "解除" => {
            "FF2828"
        }
        "正面命中" | "反面命中" | "命中" | "正面" | "反面" => "CAFE98",
        "加算硬币" | "减算硬币" | "硬币威力" | "本硬币" | "硬币" | "加算" | "减算" => {
            "d1a261"
        }
        "敌方单位" | "友方单位" | "常驻效果" | "不稳定E.G.O状态" | "战斗开始" | "攻击者" => {
            "936E46"
        }
        "攻击等级" | "防御等级" | "弱点分析" | "技能威力" => "f4ce93",
        _ => "7C5738",
    }
}

fn number(out: &mut String, word: &str) {
    let (digits, cap) = word.strip_suffix('%').map_or((word, 10.), |n| (n, 100.));
    let Ok(n) = digits.parse::<f64>() else {
        out.push_str(word);
        return;
    };
    if n < 0. {
        write!(out, "<b><color=#FF0000>{word}</color></b>").unwrap();
    } else {
        let blue = (255. * (1. - (n / cap).min(1.))) as u8;
        write!(out, "<b><color=#ffff{blue:02x}>{word}</color></b>").unwrap();
    }
}

// Only visit visible, unstyled runs. Game <style> wraps whole sentences, so
// preserve its tags while allowing the text between them to be enhanced.
pub(super) fn segments(s: &str, mut plain: impl FnMut(&mut String, &str)) -> String {
    let mut out = String::with_capacity(s.len());
    let mut start = 0;
    let mut protected = 0usize;
    let mut literal = false;
    for m in CODE.find_iter(s) {
        let run = &s[start..m.start()];
        if !literal && protected == 0 && !run.is_empty() {
            plain(&mut out, run);
        } else {
            out.push_str(run);
        }
        let token = m.as_str();
        out.push_str(token);
        if literal {
            literal = !token.eq_ignore_ascii_case("</noparse>");
        } else if token.eq_ignore_ascii_case("<noparse>") {
            literal = true;
        } else if let Some(tag) = token.strip_prefix('<') {
            let name = tag
                .trim_start_matches('/')
                .split(['=', ' ', '>'])
                .next()
                .unwrap();
            if name.starts_with('#')
                || ["color", "b", "u"]
                    .iter()
                    .any(|k| k.eq_ignore_ascii_case(name))
            {
                if tag.starts_with('/') {
                    protected = protected.saturating_sub(1);
                } else if !tag.ends_with("/>") {
                    protected += 1;
                }
            }
        }
        start = m.end();
    }
    if !literal && protected == 0 && start < s.len() {
        plain(&mut out, &s[start..]);
    } else {
        out.push_str(&s[start..]);
    }
    out
}

impl Format {
    pub fn enabled(self) -> bool {
        self.terms || self.comparisons || self.numbers || self.spacing
    }

    fn render(self, s: &str) -> String {
        segments(s, |out, run| {
            let normalized;
            let plain = if self.spacing {
                normalized = neo_translation::normalize("技能", run);
                &normalized[..]
            } else {
                run
            };
            if !(self.numbers || self.comparisons || self.terms) {
                out.push_str(plain);
                return;
            }
            let mut start = 0;
            for m in TOKEN.find_iter(plain) {
                out.push_str(&plain[start..m.start()]);
                let word = m.as_str();
                match word {
                    "不低于" | "不小于" | "大于等于" if self.comparisons => out.push('≥'),
                    "不高于" | "不大于" | "小于等于" if self.comparisons => out.push('≤'),
                    "高于" | "大于" if self.comparisons => out.push('>'),
                    "低于" | "小于" if self.comparisons => out.push('<'),
                    _ if word.is_ascii() => {
                        if self.numbers {
                            number(out, word);
                        } else {
                            out.push_str(word);
                        }
                    }
                    _ if self.terms => {
                        write!(out, "<u><color=#{}>{word}</color></u>", term_color(word)).unwrap()
                    }
                    _ => out.push_str(word),
                }
                start = m.end();
            }
            out.push_str(&plain[start..]);
        })
    }

    pub fn apply(self, v: &mut Value) -> usize {
        match v {
            Value::Array(items) => items.iter_mut().map(|r| self.apply(r)).sum(),
            Value::Object(fields) => fields
                .iter_mut()
                .map(|(k, v)| {
                    if matches!(
                        k.as_str(),
                        "desc" | "summary" | "simpleDesc" | "abilityDesc"
                    ) {
                        if let Value::String(s) = v {
                            let new = self.render(s);
                            if new != *s {
                                *s = new;
                                return 1;
                            }
                            return 0;
                        }
                    }
                    self.apply(v)
                })
                .sum(),
            _ => 0,
        }
    }
}
