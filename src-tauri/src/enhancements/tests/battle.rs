use super::*;

fn decorate(file: &str, row: &mut Value, c: &Config, idx: &Index) -> usize {
    style::BattleText::for_file(&file.to_ascii_lowercase(), c)
        .map_or(0, |s| s.decorate(row, idx, &mut HashSet::new()))
}

#[test]
fn all_description_options_share_one_pass_and_one_count() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let d = tmp.path();
    let p = d.join("Skills_personality-01.json");
    let src = json!({"dataList":[{"id":42,"levelList":[{
        "name":"目标3", "desc":"自身不低于3层震颤（每回合1次）",
        "coinlist":[{"coindescs":[{"desc":"[Turn2] 正面命中 体力-2.5%"}]}]
    }]}]});
    save(&p, &src)?;
    let mut c = Config {
        highlight: true,
        spacing: true,
        ..Default::default()
    };
    c.style.details = true;
    c.style.replacements = true;
    assert_eq!(apply(d, d, &c, &Job::default())?["changed"], 2);
    let after = read(&p)?;
    let lv = &after["dataList"][0]["levelList"][0];
    assert_eq!(lv["name"], "目标3");
    let desc = text(lv, "desc");
    for s in [
        ">自身</color>",
        "≥<b><color=#ffffb2>3</color></b>",
        ">震颤</color>",
        "(",
        ")",
    ] {
        assert!(desc.contains(s), "{desc}");
    }
    assert_eq!(lv["coinlist"][0]["coindescs"][0]["desc"],
        "[Turn2] <u><color=#CAFE98>正面命中</color></u> <u><color=#61DA61>体力</color></u><b><color=#FF0000>-2.5%</color></b>");
    assert_eq!(apply(d, d, &c, &Job::default())?["changed"], 0);
    assert_eq!(read(&p)?, after);
    Ok(())
}

#[test]
fn original_engine_tokens_are_opaque_but_the_surrounding_text_is_styled() {
    let mut c = Config {
        highlight: true,
        spacing: true,
        ..Default::default()
    };
    c.style.details = true;
    c.style.replacements = true;
    let tokens = [
        "[目标2]",
        "{0:N2}",
        "{{目标3}}",
        "<0>",
        r#"<sprite name="目标3" index=2>"#,
        "<color=#A12BC3><b>目标2</b></color>",
        "<noparse>目标（3）</noparse>",
        "<noparse><color=#ffaa00>5</noparse>",
        r#"<link="x>3">"#,
        "<u>速度值+3</u>",
        "<b>1</b>",
    ];
    for token in tokens {
        let mut row = json!({"desc":format!("目标{token}（+4%）")});
        assert_eq!(
            decorate("Passives.json", &mut row, &c, &Index::default()),
            1
        );
        assert_eq!(
            row["desc"],
            format!("<u><color=#7C5738>目标</color></u>{token}(<b><color=#fffff4>+4%</color></b>)")
        );
    }
    let mut row = json!({"desc":"<style=\"highlight\">护盾不高于5</style> <3"});
    decorate("Passives.json", &mut row, &c, &Index::default());
    assert_eq!(row["desc"],"<style=\"highlight\"><u><color=#81BBE8>护盾</color></u>≤<b><color=#ffff7f>5</color></b></style> <<b><color=#ffffb2>3</color></b>");
    let mut partial = json!({"desc":"[Turn2","summary":"{0:0.0"});
    assert_eq!(
        decorate("Passives.json", &mut partial, &c, &Index::default()),
        0
    );
}

#[test]
fn independent_switches_work_without_a_keyword_style() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let d = tmp.path();
    let p = d.join("Passives.json");
    let mut c = Config::default();
    let src = json!({"dataList":[{"summary":"体力（+10）"}]});
    save(&p, &src)?;
    assert_eq!(apply(d, d, &c, &Job::default())?["changed"], 0);
    c.spacing = true;
    assert_eq!(apply(d, d, &c, &Job::default())?["changed"], 1);
    assert_eq!(read(&p)?["dataList"][0]["summary"], "体力(+10)");
    c.spacing = false;
    c.highlight = true;
    save(&p, &src)?;
    assert_eq!(apply(d, d, &c, &Job::default())?["changed"], 1);
    assert_eq!(
        read(&p)?["dataList"][0]["summary"],
        "体力（<b><color=#ffff00>+10</color></b>）"
    );
    c.highlight = false;
    c.style.replacements = true;
    let mut row =
        json!({"desc":"目标大于等于5，小于等于6，高于3，低于9，不低于4，不高于5，大于0，小于1"});
    decorate("EGOgift.json", &mut row, &c, &Index::default());
    assert_eq!(row["desc"], "目标≥5，≤6，>3，<9，≥4，≤5，>0，<1");
    Ok(())
}

#[test]
fn groups_preserve_existing_effects_and_distinguish_keywords_and_scales() {
    let mut c = Config::default();
    c.style.buffs = true;
    let mut row =
        json!({"desc":"本回合内攻击技能的最终威力+{0}","summary":"无法解除 速度值 加算硬币 破裂"});
    let idx = Index::default();
    assert_eq!(decorate("EGOgift.json", &mut row, &c, &idx), 0);
    assert_eq!(decorate("Bufs.json", &mut row, &c, &idx), 2);
    assert!(text(&row, "desc").ends_with(">最终威力</color></u>+{0}"));
    for phrase in [
        "#FF2828>无法解除",
        "#FFA500>速度值",
        "#d1a261>加算硬币",
        "#92cf7f>破裂",
    ] {
        assert!(text(&row, "summary").contains(phrase));
    }
    c.highlight = true;
    let mut row = json!({"simpleDesc":"5 50% 100% 42","abilityDesc":"-1"});
    assert_eq!(decorate("BattleKeywords.json", &mut row, &c, &idx), 2);
    assert_eq!(text(&row, "simpleDesc").matches("#ffff7f").count(), 2);
    assert_eq!(text(&row, "simpleDesc").matches("#ffff00").count(), 2);
    assert!(text(&row, "abilityDesc").contains("#FF0000>-1"));
}

#[test]
fn empty_coin_labels_preserve_metadata_and_skip_long_runs() {
    let mut c = Config::default();
    let mut row = json!({"levelList":[{}, {"coinlist":[]},
        {"coinlist":[{},{"coindescs":[],"id":7},{"coindescs":[{"desc":"原说明"}]}]},
        {"coinlist":vec![json!({});8]}]});
    let idx = Index::default();
    let file = "Skills_Test.json";
    c.highlight = true;
    assert_eq!(decorate(file, &mut row, &c, &idx), 0);
    c.style.details = true;
    assert_eq!(decorate(file, &mut row, &c, &idx), 4);
    let levels = &row["levelList"];
    for i in 0..3 {
        assert!(levels[i]["coinlist"][0]["coindescs"][0]["desc"]
            .as_str()
            .unwrap()
            .contains("无效果的硬币"));
    }
    assert_eq!(levels[2]["coinlist"][1]["id"], 7);
    assert_eq!(levels[2]["coinlist"][2]["coindescs"][0]["desc"], "原说明");
    assert_eq!(levels[3]["coinlist"], json!(vec![json!({}); 8]));
    assert_eq!(decorate(file, &mut row, &c, &idx), 0);
}

#[test]
fn ego_only_uses_level_attributes_and_warns_on_both_names() {
    let mut c = Config::default();
    c.style.ego = true;
    assert!(needs_static_data(&c.style));
    let mut idx = Index::default();
    idx.ingest(
        "ego-skill-1",
        json!({"list":[{"id":100,"skillData":[
            {"gaksungLevel":1,"attributeType":"AMBER"},{"gaksungLevel":3,"attributeType":"AZURE"}
        ]}]}),
    );
    let mut row = json!({"id":100,"levelList":[
        {"level":2,"name":"甲乙","abName":"丙丁"},
        {"level":3,"name":"甲乙","abName":"丙丁"},
        {"level":4,"name":"甲乙","abName":"丙丁","desc":"[CantIdentify]\n随机指定目标"}
    ]});
    let file = "Skills_Ego_Personality-01.json";
    assert_eq!(decorate(file, &mut row, &c, &idx), 6);
    let levels = &row["levelList"];
    for k in ["name", "abName"] {
        assert!(text(&levels[0], k).contains("#F9CA49"));
        assert!(text(&levels[1], k).contains("#60C9EA"));
        let warning = text(&levels[2], k);
        assert!(warning.starts_with("<b><i><color=#ff0000>!</color> "));
        assert_eq!(warning.matches('!').count(), 2);
        assert!(warning.ends_with("</i></b>"));
    }
    assert_eq!(decorate(file, &mut row, &c, &idx), 0);
    let mut fallback =
        json!({"id":101,"levelList":[{"name":"甲乙"},{"name":"未知","desc":"指定"}]});
    decorate("Skills_Ego.json", &mut fallback, &c, &Index::default());
    assert!(text(&fallback["levelList"][0], "name").contains("#E7C18C"));
    assert!(text(&fallback["levelList"][1], "name").contains('!'));
    assert!(fallback["levelList"][0].get("abName").is_none());
}

#[test]
#[ignore = "requires the local game tables and a Chinese language package"]
fn real_ego_only() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let mut c = Config {
        game: find_game(),
        ..Default::default()
    };
    c.style.ego = true;
    let game = lang(&c)?;
    let source = std::env::var_os("NEO_TEST_LANGUAGE")
        .map(PathBuf::from)
        .unwrap_or_else(|| game.join("LLC_zh-CN"));
    let dir = tmp.path().join("language");
    fs::create_dir(&dir)?;
    for f in packages::files(&source)
        .filter(|f| f.file_name().to_string_lossy().starts_with("Skills_Ego"))
    {
        fs::copy(f.path(), dir.join(f.file_name()))?;
    }
    let report = apply(tmp.path(), &dir, &c, &Job::default())?;
    assert!(!text(&report, "source").is_empty(), "{report}");
    let (mut warned, mut colored) = (0, 0);
    for f in packages::files(&dir) {
        for r in rows(&read(f.path())?) {
            for lv in r["levelList"].as_array().into_iter().flatten() {
                if text(lv, "desc").contains("指定") {
                    for key in ["name", "abName"] {
                        if !text(lv, key).is_empty() {
                            assert!(text(lv, key).starts_with("<b><i><color=#ff0000>!</color>"));
                        }
                    }
                    warned += 1;
                } else if text(lv, "name").contains("<color=")
                    && !text(lv, "name").contains("#E7C18C")
                {
                    colored += 1;
                }
            }
        }
    }
    println!("{report} · {warned} warnings, {colored} normal gradients");
    assert!(warned > 0 && colored > 0);
    Ok(())
}
