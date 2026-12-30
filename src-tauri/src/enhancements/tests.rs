use super::*;
mod battle;

#[test]
fn staged_files_share_one_index_and_merge_counts() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let d = tmp.path();
    let j = Job::default();
    let mut c = Config {
        highlight: true,
        ..Default::default()
    };
    c.style.skills = true;
    c.style.voices = true;
    c.style.events = true;
    for i in 0..12 {
        save(
            &d.join(format!("Skills_personality-{i}.json")),
            &json!({"dataList":[{"id":42,"levelList":[{"name":"甲","desc":"体力+3"}]}]}),
        )?;
        save(
            &d.join(format!("ActionEvents-{i}.json")),
            &json!({"dataList":[{"id":i,"options":[{"message":"选择"}]}]}),
        )?;
    }
    save(
        &d.join("PersonalityVoiceDlg/Voice.json"),
        &json!({"dataList":[{"id":"battle_a","dlg":"已有"},{"id":"battle_b","dlg":"补充"}]}),
    )?;
    save(
        &d.join("BattleSpeechBubbleDlg-chapter.json"),
        &json!({"dataList":[{"id":"battle_a","dlg":"原文"}]}),
    )?;
    let main = d.join("BattleSpeechBubbleDlg.json");
    save(&main, &json!({"dataList":[]}))?;
    let report = apply(d, d, &c, &j)?;
    assert_eq!(report["changed"], 13);
    assert_eq!(report["missingSkills"], 1);
    assert_eq!(report["skipped"], 12);
    assert_eq!(report["voices"], 1);
    assert_eq!(
        read(&main)?["dataList"],
        json!([{"id":"battle_b","dlg":"补充"}])
    );
    assert_eq!(apply(d, d, &c, &j)?["changed"], 0);
    Ok(())
}

#[test]
fn voice_style_and_tips() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let d = tmp.path();
    save(
        &d.join("BattleHint.json"),
        &json!({"dataList":[{"id":"1","content":"原提示"}]}),
    )?;
    save(
        &d.join("PersonalityVoiceDlg/Voice.json"),
        &json!({"dataList":[{"id":"battle_test_10101_1","dlg":"台词"},{"id":"lobby_x","dlg":"大厅"}]}),
    )?;
    let mut c = Config::default();
    c.style.voices = true;
    c.style.tips = true;
    apply(d, d, &c, &Job::default())?;
    assert_eq!(
        read(&d.join("BattleSpeechBubbleDlg.json"))?["dataList"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert!(read(&d.join("BattleHint.json"))?["dataList"][0]["content"]
        .as_str()
        .unwrap()
        .starts_with("原提示\n"));
    Ok(())
}
#[test]
fn tiered() {
    let mut idx = Index::default();
    idx.ingest("personality-skill-01",json!({"list":[{"id":101,"skillData":[{"gaksungLevel":1,"attributeType":"NEUTRAL"},{"gaksungLevel":4,"attributeType":"AZURE"}]}]}));
    let mut row = json!({"id":101,"levelList":[{"level":3,"name":"甲"},{"level":4,"name":"乙"}]});
    let mut c = Config::default();
    c.style.skills = true;
    style::BattleText::for_file("skills_personality-01.json", &c)
        .unwrap()
        .decorate(&mut row, &idx, &mut HashSet::new());
    assert_eq!(row["levelList"][0]["name"], "甲");
    assert!(row["levelList"][1]["name"]
        .as_str()
        .unwrap()
        .contains("color"));
}
#[test]
#[ignore = "uses local static data and a temporary copy of installed translations"]
fn real_local_copy() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let j = Job::default();
    let mut c = Config {
        game: find_game(),
        highlight: true,
        spacing: true,
        ..Default::default()
    };
    let game = lang(&c)?;
    let source = std::env::var_os("NEO_TEST_LANGUAGE")
        .map(PathBuf::from)
        .unwrap_or_else(|| game.join("LLC_zh-CN"));
    ensure!(source.is_dir(), "missing sample");
    let d = root.join("language");
    packages::copy_tree(&source, &d, &j)?;
    c.style = LocalStyle {
        replacements: true,
        skills: true,
        details: true,
        buffs: true,
        ego: true,
        gifts: true,
        tips: true,
        events: true,
        voices: true,
        bubble: "gradient".into(),
        ..Default::default()
    };
    let report = apply(root, &d, &c, &j)?;
    println!("{report}");
    ensure!(
        report["options"].as_u64().unwrap_or(0) > 200
            && report["voices"].as_u64().unwrap_or(0) > 900,
        "coverage"
    );
    for f in packages::files(&d).filter(|f| f.path().extension().is_some_and(|v| v == "json")) {
        read(f.path())?;
    }
    let mut observed = events::Counts::default();
    for f in packages::files(&source)
        .filter(|f| f.file_name().to_string_lossy().starts_with("ActionEvents"))
    {
        let before = read(f.path())?;
        let after = read(&d.join(f.path().strip_prefix(&source)?))?;
        for (row, updated) in rows(&before).iter().zip(rows(&after)) {
            for (i, opt) in row["options"].as_array().into_iter().flatten().enumerate() {
                let new = &updated["options"][i];
                if new["messageDesc"] != opt["messageDesc"] {
                    let extra = text(new, "messageDesc")
                        .strip_prefix(text(opt, "messageDesc"))
                        .unwrap();
                    assert!(!extra.contains(['{', '}']), "{extra}");
                    observed.descriptions += 1;
                } else if new["message"] != opt["message"] {
                    observed.labels_only += 1;
                } else {
                    observed.skipped += 1;
                }
            }
        }
    }
    assert_eq!(report["options"], observed.descriptions);
    assert_eq!(report["labelsOnly"], observed.labels_only);
    assert_eq!(report["skipped"], observed.skipped);
    Ok(())
}

fn localized_index() -> Result<Index> {
    let tmp = tempfile::tempdir()?;
    let d = tmp.path();
    for (name, entries) in [
        (
            "AttributeText",
            json!([{"id":"INDIGO","name":"属性甲"},{"id":"AMBER","name":"属性乙"}]),
        ),
        ("Characters", json!([{"id":4,"name":"罪人甲"}])),
        (
            "UnitKeyword-chapter",
            json!([{"id":"UnitKeyword_GROUP","content":"组织甲"}]),
        ),
        (
            "Personalities",
            json!([{"id":101,"name":"人格甲"},{"id":102,"name":"人格乙"}]),
        ),
        ("EGOgift_Mirror", json!([{"id":101,"name":"道具甲"}])),
        (
            "BattleUIText",
            json!([
                {"id":"choice_result_success","content":"通过"},
                {"id":"choice_result_fail","content":"未通过"},
                {"id":"crime_state_judgment","content":"检定 {0}"}
            ]),
        ),
        (
            "ChoiceEventEffect",
            json!([
                {"id":"Nothing","content":"无事发生"},
                {"id":"GetConfirmedEgogift","content":"取得{reward}"},
                {"id":"LoseHpOnly","content":"{conditions}{targets}损失{amount}点"},
                {"id":"StartBattle_Normal","content":"常规遭遇战"}
            ]),
        ),
        (
            "ChoiceEventEffect-extra",
            json!([
                {"id":"GetConfirmedCoin","content":"<color=#ffffff>得到{stack}枚{reward}</color>"},
                {"id":"LoseConfirmedCoin","content":"扣除{stack}枚{reward}"},
                {"id":"Choice_1","content":"提升两级"},
                {"id":"Choice_2","content":"损失16点"},
                {"id":"Choice_3","content":"{missing}"}
            ]),
        ),
        (
            "ChoiceEventKeyword",
            json!([{"id":"IncludeSkillAttribute","content":"拥有[ATTRIBUTES]的"}]),
        ),
        (
            "ChoiceEventTarget",
            json!([{"id":"RandomAlly","content":"随机队友"}]),
        ),
    ] {
        save(
            &d.join(format!("{name}.json")),
            &json!({"dataList":entries}),
        )?;
    }
    let mut idx = Index::default();
    idx.language(
        d,
        &Job::default(),
        &LocalStyle {
            events: true,
            ..Default::default()
        },
    )?;
    idx.gift_keys.insert(9200, 101);
    Ok(idx)
}

#[test]
fn event_chain_preserves_unknowns() -> Result<()> {
    let mut idx = localized_index()?;
    idx.ingest("mirror-dungeon-action-choice-event",json!({"list":[
 {"id":5,"eventType":"EVENT","actionEvent":{"eachOptionList":[
 {"index":1,"resultList":[{"nextEventID":-1,"eventResultDataList":[{"resultForm":{"resultEffect":"NotImplemented"}}]}]},
 {"index":0,"resultList":[{"nextEventID":501,"resultCondition":"Prob_1"}]}]}},
 {"id":501,"eventType":"COIN_EVENT","personalityEvent":{"judgement":{"inclusiveValue":16,"exclusiveValue":32,"judgementDataList":[{"attributeType":"INDIGO"}]},"adderInfo":[{"correctionCase":"SpecificUnit_Ryosyu","adder":3}],"eventResults":[{"eventResult":"SUCCESS","eventResultDataList":[{"eventResultDataList":[{"resultForm":{"resultEffect":"GetConfirmedEgogift","itemReward":{"rewardId":9200}}}]}]}]}}]}));
    let mut r =
        json!({"id":5,"options":[{"message":"选择","messageDesc":"原文"},{"messageDesc":"不动"}]});
    let mut counts = events::Counts::default();
    assert_eq!(events::annotate(&mut r, &idx, &mut counts), 1);
    assert_eq!((counts.descriptions, counts.skipped), (1, 1));
    let line = r["options"][0]["messageDesc"].as_str().unwrap();
    for key in [
        "原文",
        "检定 属性甲",
        "16/32",
        "罪人甲 +3",
        "通过",
        "道具甲",
    ] {
        assert!(line.contains(key), "{line}");
    }
    assert_eq!(r["options"][1]["messageDesc"], "不动");
    Ok(())
}

#[test]
fn event_templates_validate_amounts_and_require_resolved_fields() -> Result<()> {
    let idx = localized_index()?;
    let render = |v: Value| event_text::effect(&v, &idx);
    let mut hp = json!({
        "resultEffect":"LoseHpOnly_10","resultEffectTarget":"RandomAlly_3",
        "resultEffectCondition1":"IncludeSkillAttribute_AMBER","resultDescId":"Choice_2"
    });
    // The dedicated text says 16. Rebuild from the numeric effect and the package's words.
    assert_eq!(
        render(hp.clone()).as_deref(),
        Some("拥有属性乙的随机队友 ×3损失10点")
    );
    hp["resultEffect"] = json!("LoseHpOnly_16");
    assert_eq!(render(hp).as_deref(), Some("损失16点"));
    assert_eq!(
        render(json!({"resultEffect":"StartBattle_Normal"})).as_deref(),
        Some("常规遭遇战")
    );
    let mut special = json!({"resultEffect":"GetConfirmedEgogift","resultDescId":"Choice_1",
        "itemReward":{"rewardId":9999,"num":1}});
    assert_eq!(render(special.clone()).as_deref(), Some("提升两级"));
    for key in ["Choice_3", "Unknown", ""] {
        special["resultDescId"] = json!(key);
        assert_eq!(render(special.clone()), None);
    }
    assert_eq!(
        render(json!({"resultEffect":"LoseHpOnly_10","resultEffectTarget":"Missing"})),
        None
    );
    Ok(())
}

#[test]
fn event_coin_loss_is_not_a_gain_and_needs_a_matching_template() -> Result<()> {
    let mut idx = localized_index()?;
    let mut bet = json!({
        "resultEffect":"GetConfirmedEgogift","resultDescId":"LoseConfirmedCoin",
        "itemReward":{"rewardId":9200,"num":-3}
    });
    assert_eq!(
        event_text::effect(&bet, &idx).as_deref(),
        Some("扣除3枚「道具甲」")
    );
    bet["resultDescId"] = json!("GetConfirmedCoin");
    assert!(event_text::effect(&bet, &idx).is_none());
    bet["itemReward"]["num"] = json!(4);
    assert_eq!(
        event_text::effect(&bet, &idx).as_deref(),
        Some("得到4枚「道具甲」")
    );
    let tmp = tempfile::tempdir()?;
    save(
        &tmp.path().join("ChoiceEventEffect-duplicate.json"),
        &json!({"dataList":[{"id":"GetConfirmedCoin","content":"不同译文"}]}),
    )?;
    idx.language(
        tmp.path(),
        &Job::default(),
        &LocalStyle {
            events: true,
            ..Default::default()
        },
    )?;
    assert!(event_text::effect(&bet, &idx).is_none());
    Ok(())
}

#[test]
fn event_counts_distinguish_descriptions_labels_and_unchanged_options() -> Result<()> {
    let mut idx = localized_index()?;
    let nothing = json!([{"eventResultDataList":[{"resultForm":{"resultEffect":"Nothing"}}]}]);
    idx.ingest("battle-action-choice-event",json!({"list":[
        {"id":8,"eventType":"EVENT","actionEvent":{"eachOptionList":[
            {"index":0,"resultList":nothing},
            {"index":1,"resultList":[{"nextEventID":8}]},
            {"index":2,"resultList":[{"nextEventID":9}]},
            {"index":3,"resultList":nothing},
            {"index":4,"resultList":[{"nextEventID":8}]},
            {"index":5,"resultList":[{"nextEventID":404}]}
        ]}},
        {"id":9,"personalityEvent":{
            "judgement":{"inclusiveValue":7,"exclusiveValue":12,"judgementDataList":[{"attributeType":"AMBER"}]},
            "adderInfo":[{"correctionCase":"SpecificAssociation_GROUP","adder":2},
                {"correctionCase":"SpecificPersonality_101,102","adder":-3}]
        }}
    ]}));
    let mut r = json!({"id":8,"options":[
        {"message":"已有","messageDesc":"特殊奖励"},
        {"message":"下一步"},
        {"message":"判定"},
        {"message":"离开"},
        {"message":"<b>保留</b>"},
        {"message":"未知"}
    ]});
    let mut counts = events::Counts::default();
    assert_eq!(events::annotate(&mut r, &idx, &mut counts), 4);
    assert_eq!(
        counts,
        events::Counts {
            descriptions: 2,
            labels_only: 2,
            skipped: 2
        }
    );
    assert_eq!(r["options"][0]["messageDesc"], "特殊奖励");
    assert!(r["options"][1].get("messageDesc").is_none());
    let roll = text(&r["options"][2], "messageDesc");
    for s in ["属性乙", "7/12", "组织甲 +2", "人格甲、人格乙 -3"] {
        assert!(roll.contains(s), "{roll}");
    }
    assert!(!roll.contains("通过"));
    assert_eq!(r["options"][3]["messageDesc"], "无事发生");
    assert_eq!(r["options"][5]["message"], "未知");
    assert_eq!(
        events::annotate(&mut r, &idx, &mut events::Counts::default()),
        0
    );
    Ok(())
}

#[test]
fn event_pre_roll_effect_and_repeat_keep_their_order() -> Result<()> {
    let mut idx = localized_index()?;
    idx.ingest("mirror-dungeon-action-choice-event",json!({"list":[
        {"id":1,"eventType":"EVENT","actionEvent":{"eachOptionList":[
            {"index":0,"cantSelectInThisCase":"HasNotEnoughEgoGift_9200_2","resultList":[
                {"nextEventID":2,"eventResultDataList":[{"resultForm":{
                    "resultEffect":"GetConfirmedEgogift","resultDescId":"Choice_1"
                }}]}
            ]}
        ]}},
        {"id":2,"eventType":"COIN_EVENT","personalityEvent":{
            "judgement":{"inclusiveValue":10,"exclusiveValue":20,"judgementDataList":[{"attributeType":"AMBER"}]},
            "eventResults":[{"eventResult":"FAILURE","eventResultDataList":[{"nextEventID":2}]}]
        }}
    ]}));
    let mut r = json!({"id":1,"options":[{"message":"测试"}]});
    assert_eq!(
        events::annotate(&mut r, &idx, &mut events::Counts::default()),
        1
    );
    let s = text(&r["options"][0], "messageDesc");
    assert!(s.starts_with("【需持有「道具甲」 ×3】提升两级，检定 属性乙"));
    assert_eq!(s.matches("10/20").count(), 2);
    assert!(s.contains("未通过　→ 检定 属性乙"));
    Ok(())
}
