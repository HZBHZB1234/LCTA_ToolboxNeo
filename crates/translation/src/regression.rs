//! Minimal, synthetic mechanics derived from the e1ef31bf failures.
use super::*;
fn skill(kr: &str, en: &str) -> Unit {
    Unit {
        kind: "技能".into(),
        label: "/dataList/=1/coinlist/0/coindescs/0/desc".into(),
        kr: kr.into(),
        en: en.into(),
        ..Default::default()
    }
}
#[test]
fn potency_count_and_style() {
    let suffix = r#"<style="highlight"></style>"#;
    for (k, e, cn) in [
        (
            "[Laceration] 횟수 2 증가",
            "Inflict +2 [Laceration] Count",
            "对目标施加2层[Laceration]",
        ),
        (
            "[Laceration] 2 부여",
            "Inflict 2 [Laceration]",
            "使目标增加2级[Laceration]强度",
        ),
        (
            "[Combustion] 4 부여",
            "Inflict 4 [Combustion]",
            "使目标增加4级[Combustion]强度",
        ),
        (
            "[PhantomIncisionID] 2 부여",
            "Inflict 2 [PhantomIncisionID]",
            "对目标施加2层[PhantomIncisionID]",
        ),
        (
            "[SlashTakeDamageUp] 1 부여",
            "Inflict 1 [SlashTakeDamageUp]",
            "对目标施加1层[SlashTakeDamageUp]",
        ),
        (
            "[Breath] 5 얻음",
            "Gain 5 [Breath]",
            "使自身增加5级[Breath]强度",
        ),
    ] {
        let tag = "[CriticalOnSucceedAttack] ";
        let u = skill(&format!("{tag}{k}{suffix}"), &format!("{tag}{e}{suffix}"));
        let got = rule(&u).unwrap();
        assert_eq!(got, format!("{tag}{cn}{suffix}"));
        assert_eq!(validate(&u, &got, &Glossary::new()), Vec::<String>::new());
        let wrong = if got.contains("强度") {
            got.replace('级', "层").replace("强度", "")
        } else {
            got.replace('层', "级")
        };
        assert!(!validate(&u, &wrong, &Glossary::new()).is_empty());
    }
}
#[test]
fn target_boundaries_limits_and_ordinals() {
    let d = Glossary::new();
    let u = skill("[Breath] 3 얻음", "Gain 3 [Breath]");
    assert!(!validate(&u, "使目标增加3级[Breath]强度", &d).is_empty());
    let u = skill("6 이상", "At least 6");
    for t in ["不低于6级", "6级以上", "至少6"] {
        assert!(validate(&u, t, &d).is_empty())
    }
    assert!(!validate(&u, "高于6级", &d).is_empty());
    let u = skill("6 초과", "More than 6");
    assert!(validate(&u, "超过6级", &d).is_empty());
    assert!(!validate(&u, "不超过6级", &d).is_empty());
    let u = skill("", "Gain an extra Coin 1 before Coin 2 (max 3)");
    assert!(validate(&u, "在第2枚硬币前额外使用第1枚硬币(最多3次)", &d).is_empty());
    assert!(!validate(&u, "在第2枚硬币前追加1枚硬币(3次)", &d).is_empty());
}
#[test]
fn nonmechanical_digits() {
    let d = Glossary::new();
    assert!(validate(&skill("이상", "Yi Sang"), "李箱", &d).is_empty());
    let mut u = skill("4번째 성냥불", "4th Match Flame");
    u.label = "/dataList/=2/name".into();
    u.hints.insert(u.kr.clone(), "终末火柴之光".into());
    assert!(validate(&u, "终末火柴之光", &d).is_empty());
    assert!(validate(&skill("이틀 뒤", "Two days later"), "2天后", &d).is_empty());
}
#[test]
fn slot_identity_and_markup() {
    let u = skill("[OnHit] <b>{0}[Burn][Burn]</b>", "[OnHit] <i>abc</i>");
    let mask = protection::Protected::new(&u.kr);
    let wire = mask.mask(&u.kr);
    assert_eq!(mask.restore(&wire), u.kr);
    assert!(!mask.mask(&u.en).contains("<i>"));
    for s in [
        wire.replace("⟦T1⟧", ""),
        wire.replace("⟦T3⟧", "⟦T4⟧"),
        wire.replace("⟦T3⟧", "⟦T42⟧"),
    ] {
        assert!(!validate(&u, &mask.restore(&s), &Glossary::new()).is_empty());
    }
}

#[test]
fn highlighted_amount_moves_with_the_number() {
    let u = skill(
        r#"[OnSucceedAttack] [Breath] <style="highlight">2</style> 얻음"#,
        r#"[OnSucceedAttack] Gain <style="highlight">2</style> [Breath]"#,
    );
    let answer = rule(&u).unwrap();
    assert_eq!(
        answer,
        r#"[OnSucceedAttack] 使自身增加<style="highlight">2</style>级[Breath]强度"#
    );
    assert!(validate(&u, &answer, &Glossary::new()).is_empty());
    assert!(!validate(&u, &answer.replace(">2<", ">3<"), &Glossary::new()).is_empty());
}

#[test]
fn scale_and_sum_bind_potency() {
    let u=skill("[WhenUse] 자신의 [Breath]과 대상의 [Laceration]의 합 3당, 합 위력 +1 (최대 4)\n[WhenUse] 자신의 [Breath] 3당 피해량 +10% (최대 40%)","[WhenUse] Clash Power +1 for every 3 ([Breath] on self + [Laceration] on target) (max 4)\n[WhenUse] Deal +10% damage for every 3 [Breath] on self (max 40%)");
    let t = rule(&u).unwrap();
    assert!(t.contains("强度之和每有3级") && t.contains("3级[Breath]强度"));
    assert!(validate(&u, &t, &Glossary::new()).is_empty(), "{t}");
    assert!(!validate(
        &u,
        &t.replace("3级[Breath]强度", "3层[Breath]"),
        &Glossary::new()
    )
    .is_empty());
}

#[test]
fn validation_levels_and_dialogue() {
    let d = Glossary::new();
    let mut u = Unit {
        kr: "<여보세요?>".into(),
        kind: "剧情".into(),
        ..Unit::default()
    };
    assert!(rule(&u).is_none());
    assert_eq!(protection::Protected::new(&u.kr).mask(&u.kr), u.kr);
    assert!(validate(&u, "<你好？>", &d).is_empty());
    assert_eq!(highest(&validate(&u, &u.kr, &d)), Some(Severity::Warning));
    assert!(!untranslated("하나协会，有件事需要确认。"));
    assert!(untranslated("하나协会 한글"));
    u.kr = "1,708개".into();
    assert!(validate(&u, "1708个", &d).is_empty());
    assert_eq!(
        highest(&validate(&u, "1709个", &d)),
        Some(Severity::Warning)
    );
    u.kr = "<color=#abcdef>2</color>{0} <1>".into();
    for bad in [
        "",
        "2{0} <1>",
        "<color=#abcdef>2</color>{0}",
        "⟦T0⟧",
        "<color=#abcdef>2</color>{1} <1>",
    ] {
        assert_eq!(
            highest(&validate(&u, bad, &d)),
            Some(Severity::Error),
            "{bad}"
        );
    }
    u.kr = r#"<style="highlight">2</style>"#.into();
    assert_eq!(highest(&validate(&u, "2", &d)), Some(Severity::Error));
    let changed = r#"<style="highlight">3</style>"#;
    assert_eq!(highest(&validate(&u, changed, &d)), Some(Severity::Warning));
    assert_eq!(severity("韩英数值不同，请复核"), Severity::Info);
}
