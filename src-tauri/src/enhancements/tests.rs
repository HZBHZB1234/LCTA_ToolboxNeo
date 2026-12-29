use super::*;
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
    let a = LocalStyle {
        skills: true,
        ..Default::default()
    };
    style::decorate(
        "Skills_personality-01.json",
        &mut row,
        &a,
        &idx,
        &mut HashSet::new(),
    );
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
        ..Default::default()
    };
    let game = lang(&c)?;
    let source = game.join("LLC_zh-CN");
    ensure!(source.is_dir(), "missing sample");
    let d = root.join("language");
    packages::copy_tree(&source, &d, &j)?;
    c.style = LocalStyle {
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
    Ok(())
}

#[test]
fn event_chain_preserves_unknowns() {
    let mut idx = Index::default();
    idx.ingest("mirror-dungeon-action-choice-event",json!({"list":[
 {"id":5,"eventType":"EVENT","actionEvent":{"eachOptionList":[
 {"index":1,"resultList":[{"nextEventID":-1,"eventResultDataList":[{"resultForm":{"resultEffect":"NotImplemented"}}]}]},
 {"index":0,"resultList":[{"nextEventID":501,"resultCondition":"Prob_1"}]}]}},
 {"id":501,"eventType":"COIN_EVENT","personalityEvent":{"judgement":{"inclusiveValue":16,"exclusiveValue":32,"judgementDataList":[{"attributeType":"INDIGO"}]},"adderInfo":[{"correctionCase":"SpecificUnit_Ryosyu","adder":3}],"eventResults":[{"eventResult":"SUCCESS","eventResultDataList":[{"eventResultDataList":[{"resultForm":{"resultEffect":"GetConfirmedEgogift","itemReward":{"rewardId":9200}}}]}]}]}}]}));
    idx.gift_keys.insert(9200, (101, "INDIGO".into()));
    idx.gifts.insert(101, "样例".into());
    let mut r =
        json!({"id":5,"options":[{"message":"选择","messageDesc":"原文"},{"messageDesc":"不动"}]});
    assert_eq!(events::annotate(&mut r, &idx), (1, 1));
    let line = r["options"][0]["messageDesc"].as_str().unwrap();
    for key in ["原文", "傲慢", "16/32", "良秀 +3", "样例"] {
        assert!(line.contains(key), "{line}");
    }
    assert_eq!(r["options"][1]["messageDesc"], "不动");
}
