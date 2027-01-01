use super::*;

fn fixture() -> Result<(tempfile::TempDir, Request)> {
    let dir = tempfile::tempdir()?;
    let p = dir.path();
    for f in ["raw/kr", "raw/en", "raw/jp", "ref", "state"] {
        fs::create_dir_all(p.join(f))?;
    }
    let r = serde_json::from_value(
        json!({"raw":p.join("raw"),"cooked":p.join("ref"),"output":p.join("output"),
        "state":p.join("state"),"report":p.join("report.json"),"mode":"standard",
        "providers":[{"kind":"custom","id":"offline","model":"test","concurrency":1,"endpoint":"http://127.0.0.1:1/v1"}]}),
    )?;
    Ok((dir, r))
}
#[test]
fn copy_current_text_at_any_depth_no_provider_and_report_conflicts() -> Result<()> {
    let (_d, r) = fixture()?;
    let raw = json!({"dataList":[{"id":41101,"model":"남자","name":"이름","skinItemTitle":"외형 투영","skinItemDesc":"투영 설명","futureLabel":"화면","usage":"사용","custom":"금지","colorCode":"#000000","steps":[{"message":"다음","result":["첫","둘"]}]}]});
    let reference = json!({"dataList":[{"id":41101,"model":"男子","name":"名称","skinItemTitle":"外观投影","skinItemDesc":"说明","futureLabel":"界面","usage":"使用","custom":"禁止","steps":[{"message":"下一个","result":["甲","乙"]}]}]});
    save(
        &r.state.join("translation-exclusions.json"),
        &json!({"fields":["custom"],"files":["Metadata/**"]}),
    )?;
    save(&r.raw.join("kr/KR_Personalities.json"), &raw)?;
    save(&r.cooked.join("Personalities.json"), &reference)?;
    save(
        &r.raw.join("kr/Metadata/KR_Internal.json"),
        &json!({"record":"문서"}),
    )?;
    save(
        &r.cooked.join("Metadata/Internal.json"),
        &json!({"record":"文档"}),
    )?;
    let guides = "AbnormalityGuides-a1c10p3.json";
    save(
        &r.raw.join("kr").join(format!("KR_{guides}")),
        &json!({"dataList":[{"id":1524,"storyList":[{"level":0,"story":"기록"},{"level":1,"story":"다음"}],"clue":"단서","codeName":"IR-14-42"}]}),
    )?;
    save(
        &r.cooked.join(guides),
        &json!({"dataList":[{"id":1524,"storyList":[{"level":1,"story":"后篇"},{"level":0,"story":"观察记录"}],"clue":"线索","codeName":"do not use"}]}),
    )?;
    let mut report = json!({});
    execute(&r, &Job::default(), &mut report)?;
    assert_eq!(report["pending"], 0);
    assert_eq!(report["coverage"]["conflicts"], 4);
    assert_eq!(report["coverage"]["unclassified"]["futureLabel"], 1);
    assert_eq!(
        report["coverage"]["skipped_files"],
        json!(["Metadata/Internal.json"])
    );
    let result = read(&r.output.join("Personalities.json"))?;
    let row = &result["dataList"][0];
    for k in ["model", "usage", "custom", "id", "colorCode"] {
        assert_eq!(row[k], raw["dataList"][0][k]);
    }
    for k in ["skinItemTitle", "skinItemDesc", "futureLabel", "steps"] {
        assert_eq!(row[k], reference["dataList"][0][k]);
    }
    let doc = read(&r.output.join(guides))?;
    assert_eq!(doc["dataList"][0]["storyList"][0]["story"], "观察记录");
    assert_eq!(doc["dataList"][0]["codeName"], "IR-14-42");
    assert_eq!(
        read(&r.output.join("Metadata/Internal.json"))?["record"],
        "문서"
    );
    Ok(())
}

#[test]
fn independent_audit_repairs_known_text_and_rejects_structural_drift() -> Result<()> {
    let (_d, r) = fixture()?;
    let raw = json!({"dataList":[{"id":2,"newField":"문장"}]});
    let file = r.raw.join("kr/KR_A.json");
    let out = r.output.join("A.json");
    save(&file, &raw)?;
    save(&out, &raw)?;
    save(
        &r.cooked.join("A.json"),
        &json!({"dataList":[{"id":2,"newField":"句子"}]}),
    )?;
    let files = BTreeMap::from([(PathBuf::from("A.json"), file)]);
    let old = Snapshot::new();
    let next = BTreeMap::from([(
        hash("A.json\n/dataList/=2/newField"),
        (hash("문장"), hash("句子")),
    )]);
    let mut report = json!({"authority":1});
    let run = |rep: &mut Value| {
        audit::run(
            &r,
            &files,
            &old,
            &next,
            &scope::DEFAULT,
            rep,
            &Job::default(),
        )
    };
    run(&mut report)?;
    assert_eq!(report["coverage"]["recovered"], 1);
    assert_eq!(read(&out)?["dataList"][0]["newField"], "句子");
    save(&out, &json!({"dataList":[{"id":3,"newField":"句子"}]}))?;
    assert!(run(&mut report).is_err());
    save(&out, &json!({"dataList":[]}))?;
    assert!(run(&mut report).is_err());
    Ok(())
}

#[test]
fn identifier_changes_and_unknown_fields_do_not_silently_reuse_korean() -> Result<()> {
    let (_d, mut r) = fixture()?;
    r.scan = true;
    let file = r.raw.join("kr/KR_A.json");
    save(
        &file,
        &json!({"dataList":[{"id":3,"simpleDesc":[{"simpleDesc":"설명"}],"teller":"늑대","unknownText":"새글"}]}),
    )?;
    save(
        &r.cooked.join("A.json"),
        &json!({"dataList":[{"id":3,"simpleDesc":[{"simpleDesc":"旧文"}],"teller":"늑대"}]}),
    )?;
    save(
        &r.state.join("baseline.json"),
        &json!({(hash("A.json\n/dataList/=3/simpleDesc/0/simpleDesc")):[hash("old"),hash("旧文")]}),
    )?;
    let mut report = json!({});
    execute(&r, &Job::default(), &mut report)?;
    assert_eq!(report["pending"], 3);
    assert_eq!(report["coverage"]["stale"], 1);
    assert_eq!(report["coverage"]["missing"], 2);
    assert_eq!(report["incremental"].as_array().unwrap().len(), 3);
    assert!(!r.output.exists());
    Ok(())
}
