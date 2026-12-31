use super::*;

fn fixture(kr: &str, en: &str) -> (Unit, Glossary) {
    let entries = [
        ("Sinking", "침잠", "Sinking", "沉沦"),
        ("Charge", "충전", "Charge", "充能"),
        ("Vulnerable", "취약", "Fragile", "易损"),
        ("KCorpSerum", "K사 앰플", "K Corp Ampule", "K公司的安瓿"),
        ("Burst", "파열", "Rupture", "破裂"),
        ("Bullet", "탄환", "Ammo", "弹药"),
        ("Vibration", "진동", "Tremor", "震颤"),
        (
            "VibrationExplosion",
            "진동 폭발",
            "Tremor Burst",
            "震颤引爆",
        ),
        ("Bleeding", "출혈", "Bleed", "流血"),
        ("Laceration", "출혈", "Bleed", "流血"),
        ("Breath", "호흡", "Poise", "呼吸法"),
        ("A", "잃음", "Loss", "迷失"),
        ("B", "잃음", "Lost", "失落"),
    ];
    let mut u = Unit {
        kind: "技能".into(),
        label: "/dataList/=1/desc".into(),
        kr: kr.into(),
        en: en.into(),
        ..Default::default()
    };
    let languages = [
        Index::new(
            entries
                .iter()
                .map(|(id, k, _, _)| (id.to_string(), k.to_string()))
                .collect(),
        ),
        Index::new(
            entries
                .iter()
                .map(|(id, _, e, _)| (id.to_string(), e.to_string()))
                .collect(),
        ),
        None,
    ];
    annotate(&mut u, &languages);
    (
        u,
        entries
            .iter()
            .map(|(id, _, _, c)| (id.to_string(), c.to_string()))
            .collect(),
    )
}

#[test]
fn translate_visible_literals_without_linking_or_reformatting() {
    let (u, d) = fixture(
        "[WhenUse] <noparse>침잠 횟수 2</noparse> 진동 3 부여",
        "[WhenUse] <noparse>Inflict 2 Sinking Count</noparse> Inflict 3 Tremor",
    );
    assert_eq!(u.buffs.len(), 1);
    assert_eq!(mechanics::parse(&u).effects.len(), 1);
    let slots = protection::Protected::new(u.source());
    assert_eq!(
        slots.mask(u.source()),
        "⟦T0⟧ ⟦T1⟧침잠 횟수 2⟦T2⟧ 진동 3 부여"
    );
    let cn = slots.restore("⟦T0⟧ ⟦T1⟧施加2层沉沦⟦T2⟧使目标增加3级震颤强度");
    let c = check(&u, &cn, &d);
    assert_eq!(
        c.text,
        "[WhenUse] <noparse>施加2层沉沦</noparse>使目标增加3级震颤 强度"
    );
    assert_eq!(c.issues, [FIXED]);
    assert_eq!(c.stats.literals, 1);
    assert!(validate(&u, &c.text, &d).is_empty());
    assert_eq!(
        normalize("状态", "<noparse>～（...）</noparse>～"),
        "<noparse>～（...）</noparse>~"
    );
    for bad in [
        "[WhenUse] 施加2层沉沦使目标增加3级震颤 强度",
        "<noparse>施加2层沉沦</noparse>[WhenUse]使目标增加3级震颤 强度",
    ] {
        assert_eq!(highest(&validate(&u, bad, &d)), Some(Severity::Error));
    }
}

#[test]
fn optional_scopes_are_narrow_and_cannot_hide_codes() {
    let (mixed, dict) = fixture("특수 침잠과 <noparse>일반 문구</noparse>", "");
    let combined = "特殊<noparse>沉沦</noparse>和<noparse>普通文字</noparse>";
    assert!(check(&mixed, combined, &dict).issues.is_empty());
    let (u, d) = fixture("[WhenUse] {0} 특수 침잠", "");
    let valid = "[WhenUse] {0} 特殊<noparse>沉沦</noparse>";
    assert!(validate(&u, valid, &d).is_empty());
    for body in [
        "<noparse>{0}沉沦</noparse>",
        "{0}<noparse>[Sinking]</noparse>",
        "{0}<noparse><b>沉沦</b></noparse>",
        "{0}<noparse>整句都不解析沉沦</noparse>",
        "{0}<noparse><noparse>沉沦</noparse></noparse>",
        "{0}<noparse></noparse>",
        "{0}<noparse>沉沦",
        "{0}沉沦</noparse>",
        "{0}<noparse=1>沉沦</noparse>",
        "{0}<noparse>沉沦\n</noparse>",
        "{0}<noparse>沉沦 </noparse>",
    ] {
        let bad = format!("[WhenUse] {body}");
        assert_eq!(
            highest(&check(&u, &bad, &d).issues),
            Some(Severity::Error),
            "{bad}"
        );
    }
    let (u, d) = fixture("[Sinking] {0}", "");
    for bad in [
        "<noparse>[Sinking]</noparse> {0}",
        "<noparse>沉沦</noparse> {0}",
        "[Sinking] <noparse>{0}</noparse>",
    ] {
        assert_eq!(highest(&validate(&u, bad, &d)), Some(Severity::Error));
    }
    let (u, d) = fixture(r#"<link="Sinking">침잠</link>"#, "");
    assert_eq!(
        highest(&validate(
            &u,
            r#"<link="Sinking"><noparse>沉沦</noparse></link>"#,
            &d
        )),
        Some(Severity::Error)
    );
}

#[test]
fn category_and_real_reference_share_a_name() {
    let (u, d) = fixture("가장 높은 공명 속성의 취약을 1 부여", "");
    let generic = check(&u, "对目标施加1层最大共鸣数罪孽属性的易损", &d);
    assert_eq!(
        generic.text,
        "对目标施加1层最大共鸣数罪孽属性的<noparse>易损</noparse>"
    );
    assert_eq!(generic.issues, [WRAPPED]);
    let (u, d) = fixture(
        "침잠 3 부여. 특수 침잠 포함",
        "Inflict 3 Sinking (including Unique Sinking)",
    );
    let c = check(&u, "使目标增加3级沉沦强度（包括特殊沉沦）", &d);
    assert_eq!(
        c.text,
        "使目标增加3级沉沦 强度（包括特殊<noparse>沉沦</noparse>）"
    );
    assert_eq!((c.stats.names, c.stats.spaces, c.stats.wraps), (1, 1, 1));
    assert_eq!(highest(&c.issues), Some(Severity::Info));
    let again = check(&u, &c.text, &d);
    assert_eq!(again.text, c.text);
    assert!(again.issues.is_empty(), "{:?}", again.issues);
    let (u, d) = fixture("진동 3 부여", "");
    let hidden = check(&u, "使目标增加3级<noparse>震颤</noparse>强度", &d);
    assert_eq!(highest(&hidden.issues), Some(Severity::Warning));
}

#[test]
fn auxiliary_evidence_and_review_decisions_are_occurrence_specific() {
    let (mut u, d) = fixture("침잠 및 침잠", "<noparse>Sinking</noparse> and Sinking");
    assert!(u.buffs[0].literal_hint);
    check(&u, "沉沦和沉沦", &d).apply(&mut u);
    assert_eq!(highest(&u.issues), Some(Severity::Warning));
    let decisions:Vec<Decision>=serde_json::from_str(r#"[{"index":0,"name":"沉沦","intent":"LITERAL"},{"index":1,"name":"沉沦","intent":"LINK"}]"#).unwrap();
    let text = resolve(&u, &d, &decisions).unwrap();
    assert_eq!(text, "<noparse>沉沦</noparse>和沉沦 ");
    assert!(check(&u, &text, &d).issues.is_empty());
    for invalid in [
        r#"[{"index":0,"name":"震颤","intent":"LITERAL"}]"#,
        r#"[{"index":2,"name":"沉沦","intent":"LINK"}]"#,
        r#"[{"index":0,"name":"沉沦","intent":"LINK"},{"index":0,"name":"沉沦","intent":"LITERAL"}]"#,
    ] {
        assert!(resolve(
            &u,
            &d,
            &serde_json::from_str::<Vec<Decision>>(invalid).unwrap()
        )
        .is_none());
    }
    let (u, d) = fixture(
        "[Charge]이 3 이상이면 [Charge] 횟수가 10 이상",
        "At 3+ [Charge], at 10+ [Charge] Count",
    );
    assert!(
        check(&u, "[Charge]强度不低于3级，[Charge]层数不低于10层", &d)
            .issues
            .is_empty()
    );
}

#[test]
fn formula_and_quantity_both_need_keyword_spaces() {
    let (u, d) = fixture(
        "K사 앰플 만큼 파열 횟수 증가. (K사 앰플 x 5)% 만큼 피해량이 증가함",
        "",
    );
    let c = check(
        &u,
        "使目标破裂 层数增加，增加量等同于K公司的安瓿数量。伤害量增加(K公司的安瓿×5)%",
        &d,
    );
    assert_eq!(
        c.text,
        "使目标破裂 层数增加，增加量等同于K公司的安瓿 数量。伤害量增加(K公司的安瓿 ×5)%"
    );
    assert_eq!(c.stats.spaces, 2);
    assert_eq!(c.issues, [FIXED]);
    assert!(check(&u, &c.text, &d).issues.is_empty());
}

#[test]
fn status_threshold_respects_rich_link_and_explicit_count() {
    let (charge, d) = fixture(
        "충전이 10 이상이면",
        "If Charge Count is at 10+, change behavior.",
    );
    let wrong = check(&charge, "若充能 强度不低于10级", &d);
    assert!(wrong.issues.iter().any(|s| s.contains("应对应层")));
    let (multiple, d) = fixture(
        "[Sinking] 횟수 또는 특수 침잠 5인 이상. [Sinking] 위력이 5 이상이면",
        "",
    );
    let correct = check(
        &multiple,
        "若拥有[Sinking]层数或特殊沉沦的人格不低于5名，且[Sinking]强度不低于5级",
        &d,
    );
    assert!(!correct.issues.iter().any(|s| s.contains("应对应强度")));
    let (u, d) = fixture("대상의 진동 이 5 이상이면", "If target has 5+ Tremor");
    let wrong = check(&u, "若目标带有5层以上震颤", &d);
    assert!(wrong.issues.iter().any(|s| s.contains("应对应强度")));
    assert!(check(&u, "若目标的震颤 强度不低于5级", &d)
        .issues
        .is_empty());
    let (two, d2) = fixture("진동 이 5 이상이면 진동 횟수 5 증가", "");
    let ok = check(&two, "若震颤 强度不低于5级，则施加5层震颤 ", &d2);
    assert!(ok.issues.is_empty(), "{:?}", ok.issues);
    let kr = r#"<sprite name="Burst"><color=#e30000><u><link="Burst">파열</color></link></u>"#;
    let cn = kr.replace("파열", "破裂");
    let (u, d) = fixture(&format!("대상에게 {kr}이 6 이상 있으면"), "");
    let bad = format!("若目标带有6层以上{cn}");
    let result = check(&u, &bad, &d);
    assert_eq!(result.text, bad);
    assert_eq!(highest(&result.issues), Some(Severity::Warning));
    assert!(result.issues.iter().any(|s| s.contains("应对应强度")));
    assert_eq!(result.stats.warnings, 1);
    let good = format!("若目标的{cn}强度不低于6级");
    assert!(check(&u, &good, &d).issues.is_empty());
    let (u, d) = fixture("[Burst] 횟수가 6 이상이면", "");
    assert!(check(&u, "若目标带有6层以上[Burst]", &d).issues.is_empty());
    assert_eq!(
        highest(&check(&u, "若目标的[Burst]强度不低于6级", &d).issues),
        Some(Severity::Warning)
    );
}

#[test]
fn mismatched_ammo_and_potency_are_reviewable() {
    let (u, d) = fixture(
        "탄환 1 소모. 진동 8 부여",
        "Spend 1 Ammo\nInflict 8 [Vibration]",
    );
    let c = check(&u, "消耗1弹药 \n对目标施加8级震颤 强度", &d);
    assert_eq!(highest(&c.issues), Some(Severity::Warning));
    assert!(c.issues.iter().any(|s| s.contains("量词")));
    assert!(c.issues.iter().any(|s| s.contains("使用增加")));
    assert!(check(&u, "消耗1发弹药\n使目标增加8级震颤 强度", &d)
        .issues
        .is_empty());
}

#[test]
fn alias_checks_follow_the_source_without_writing_an_id() {
    let (u, d) = fixture("출혈 3 부여", "After a clash, inflict 3 Bleed.");
    assert!(rule(&u).is_none());
    let c = check(&u, "拼点后使自身增加3级流血强度", &d);
    assert_eq!(c.text, "拼点后使自身增加3级流血 强度");
    assert!(c.issues.iter().any(|s| s.contains("作用对象")));
    let (u, d) = fixture("진동 3 부여", "");
    assert_eq!(
        highest(&check(&u, "对目标施加3层震颤", &d).issues),
        Some(Severity::Warning)
    );
}

#[test]
fn japanese_names_in_passive_text_are_checked() {
    let (mut u, d) = fixture("", "");
    u.jp = "振動 4を付与".into();
    let jp = Index::new(Glossary::from([("Vibration".into(), "振動".into())]));
    annotate(&mut u, &[None, None, jp]);
    let result = check(&u, "使目标增加4级震颤强度", &d);
    assert_eq!(result.text, "使目标增加4级震颤 强度");
    assert_eq!(result.issues, [FIXED]);
}

#[test]
fn ammo_counts_and_invalid_spaces() {
    let (u, d) = fixture("탄환 1 소모. 진동 4 부여", "Spend 1 Ammo\nInflict 4 Tremor");
    for ammo in ["消耗1发弹药", "消耗1发弹药 "] {
        let c = check(&u, &format!("{ammo}\n使目标增加4级震颤　强度"), &d);
        assert_eq!(c.text, format!("{ammo}\n使目标增加4级震颤 强度"));
        assert_eq!(c.issues, [FIXED]);
    }
    let (u, d) = fixture("탄환 횟수 1 증가", "Gain 1 Ammo Count");
    assert_eq!(
        check(&u, "使自身获得1层弹药", &d).text,
        "使自身获得1层弹药 "
    );
}

#[test]
fn multiple_names_and_tags_have_the_same_mechanics() {
    let (u, d) = fixture(
        "진동 4 부여, 진동 횟수 2 증가",
        "Inflict 4 Tremor and +2 Tremor Count",
    );
    assert_eq!(u.buffs.len(), 2);
    assert_eq!(mechanics::parse(&u).effects.len(), 2);
    let c = check(&u, "使目标增加4级震颤强度并对其施加2层震颤", &d);
    assert_eq!(c.text, "使目标增加4级震颤 强度并对其施加2层震颤 ");
    assert_eq!(c.issues, [FIXED]);
    assert_eq!(c.stats.spaces, 2);
    assert_eq!(c.stats.warnings, 0);
    for good in [
        c.text.as_str(),
        "使目标增加4级[Vibration]强度并对其施加2层震颤 ",
        "使目标增加4级[Vibration]强度并对其施加2层[Vibration]",
    ] {
        let checked = check(&u, good, &d);
        assert_eq!(checked.text, good);
        assert!(checked.issues.is_empty(), "{good}: {:?}", checked.issues);
    }
    for wrong in [
        "使目标增加4级流血强度并对其施加2层震颤",
        "使自身增加4级震颤强度并对其施加2层震颤",
        "使目标增加2级震颤强度并对其施加4层震颤",
        "使目标增加4级震颤强度并对其施加2层",
        "使目标增加4级震颤强度并使其获得2级震颤强度层数",
    ] {
        let c = check(&u, wrong, &d);
        assert_eq!(
            highest(&c.issues),
            Some(Severity::Warning),
            "{wrong}: {:?}",
            c.issues
        );
    }
}

#[test]
fn punctuation_repeated_names_and_same_display_aliases() {
    let (u, d) = fixture(
        "출혈이 있다면\n출혈 2 부여",
        "If target has Bleed\nInflict 2 Bleed",
    );
    assert_eq!(u.buffs[0].ids, ["Bleeding", "Laceration"]);
    let c = check(&u, "若目标带有流血，则\n使目标增加2级流血强度", &d);
    assert_eq!(c.text, "若目标带有流血 ，则\n使目标增加2级流血 强度");
    assert_eq!(c.issues, [FIXED]);
    let (u, d) = fixture(
        "진동 폭발 1 부여\n진동 2 부여",
        "Inflict 1 Tremor Burst\nInflict 2 Tremor",
    );
    assert_eq!(u.buffs[0].ids, ["VibrationExplosion"]);
    let result = check(&u, "施加1层震颤引爆\r\n使目标增加2级震颤强度", &d);
    assert_eq!(result.text, "施加1层震颤引爆 \r\n使目标增加2级震颤 强度");
    assert_eq!(result.stats.spaces, 2);
}

#[test]
fn source_ids_stay_literal_and_protected_regions_are_opaque() {
    let (u, d) = fixture(
        "[WhenUse] [Vibration] 출혈 3 부여",
        "[WhenUse] [Vibration] Inflict 3 Bleed",
    );
    let c = check(&u, "[WhenUse] [Vibration]使目标增加3级流血强度", &d);
    assert_eq!(c.stats.source_ids, 1);
    assert_eq!(c.issues, [FIXED]);
    for raw in ["震颤 ", "[Breath]", "[Vibration][Vibration]"] {
        let bad = c.text.replace("[Vibration]", raw);
        assert_eq!(highest(&validate(&u, &bad, &d)), Some(Severity::Error));
    }
    let (u, d) = fixture("진동 3 부여", "Inflict 3 Tremor");
    for text in [
        "[震颤]",
        "{震颤}",
        r#"<style="震颤">"#,
        "⟦震颤⟧",
        "震颤引爆",
    ] {
        assert_eq!(check(&u, text, &d).text, text);
    }
    let c = check(&u, "使目标增加3级[震颤]强度", &d);
    assert_eq!(highest(&c.issues), Some(Severity::Warning));
}

#[test]
fn ambiguity_needs_context_and_ordinary_text_is_untouched() {
    let (u, d) = fixture("잃음 2 부여", "");
    let c = check(&u, "施加2层迷失", &d);
    assert_eq!(c.text, "施加2层迷失");
    assert_eq!(c.stats.ambiguous, 1);
    assert_eq!(highest(&c.issues), Some(Severity::Warning));
    let (u, d) = fixture("잃음 2 부여", "Inflict 2 [A]");
    assert_eq!(u.buffs[0].ids, ["A"]);
    let c = check(&u, "施加2层迷失", &d);
    assert_eq!(c.text, "施加2层迷失 ");
    assert_eq!(c.issues, [FIXED]);
    let (mut u, d) = fixture("상처에서 출혈", "Bleeding wound");
    assert!(check(&u, "伤口还在流血。", &d).issues.is_empty());
    for (kind, label) in [
        ("剧情", "/content"),
        ("状态", "/name"),
        ("技能", "/title"),
        ("状态", "/flavorText"),
    ] {
        u.kind = kind.into();
        u.label = label.into();
        let c = check(&u, "使目标带有流血", &d);
        assert_eq!(c.text, "使目标带有流血");
        assert!(c.issues.is_empty());
    }
}
