use super::*;
use crate::{
    save,
    workbench::{from_path, load, review as manual, translate},
};
use serde_json::json;
use std::sync::atomic::Ordering;

fn fixture() -> Result<(tempfile::TempDir, Config)> {
    let temp = tempfile::tempdir()?;
    std::fs::create_dir(temp.path().join("database"))?;
    Ok((
        temp,
        Config {
            game: String::new(),
            model: "test".into(),
            ..Default::default()
        },
    ))
}

#[test]
fn edit_in_other_record_still_hits_manual_memory() -> Result<()> {
    let (t, c) = fixture()?;
    let root = t.path();
    let path = root.join("EN_UI.json");
    save(
        &path,
        &json!({"dataList":[{"id":1,"text":"Open"},{"id":2,"text":"Old"}]}),
    )?;
    from_path(root, &path, &c)?;
    manual(root, &c, 0, "打开")?;
    manual(root, &c, 1, "旧")?;
    // Insert, reorder, and edit a different unit. No source-array position in the key.
    save(
        &path,
        &json!({"dataList":[{"id":2,"text":"New"},{"id":3,"text":"Close"},{"id":1,"text":"Open"}]}),
    )?;
    from_path(root, &path, &c)?;
    let result = translate(root, &c, &Job::default(), false, None)?;
    assert_eq!(result["rows"][2]["cn"], "打开");
    assert_eq!(result["rows"][2]["method"], "记忆");
    assert_eq!(result["rows"][0]["cn"], "");
    assert_eq!(result["rows"][1]["cn"], "");
    Ok(())
}

#[test]
fn skill_terms_and_cross_language_changes_stay_in_group() -> Result<()> {
    let (t, c) = fixture()?;
    let path = t.path().join("EN_Skills.json");
    save(
        &path,
        &json!({"dataList":[{"id":11,"name":"A","desc":"[Charge]"},
        {"id":12,"name":"B","desc":"[ChargeExtra]"}]}),
    )?;
    let mut p = from_path(t.path(), &path, &c)?;
    p.dict.insert("Charge".into(), "充能".into());
    let initial = contexts(&p.rows, &p.dict);
    p.dict.insert("Unused".into(), "未使用".into());
    p.rows[0].cn = "已有译文".into();
    assert_eq!(initial, contexts(&p.rows, &p.dict));
    let changed = |p: &Project| {
        let after = contexts(&p.rows, &p.dict);
        assert_ne!(initial["/dataList/=11"], after["/dataList/=11"]);
        assert_eq!(initial["/dataList/=12"], after["/dataList/=12"]);
    };
    p.dict.insert("Charge".into(), "新充能".into());
    changed(&p);
    p.dict.remove("Charge");
    changed(&p);
    p.dict.insert("Charge".into(), "充能".into());
    p.rows[0].jp = "別名".into();
    changed(&p);
    p.rows[0].jp.clear();
    p.rows[0].speaker = "Faust".into();
    changed(&p);
    Ok(())
}

#[test]
fn story_window_and_service_boundaries() -> Result<()> {
    let (t, mut c) = fixture()?;
    let path = t.path().join("KR_Story.json");
    let story = (0..9)
        .map(|i| json!({"id":i,"model":"A","content":"그래"}))
        .collect::<Vec<_>>();
    save(&path, &json!({"dataList":story}))?;
    let mut p = from_path(t.path(), &path, &c)?;
    let before: Vec<_> = p.rows.iter().map(|r| key(&p, &c, r).unwrap()).collect();
    p.rows[4].speaker = "B".into();
    p.contexts = contexts(&p.rows, &p.dict);
    for (i, row) in p.rows.iter().enumerate() {
        assert_eq!(key(&p, &c, row)? != before[i], i.abs_diff(4) <= 2);
    }
    c.model = "new".into();
    assert_ne!(key(&p, &c, &p.rows[0])?, before[0]);
    c.model = "test".into();
    c.endpoint = "https://other.example/v1".into();
    assert_ne!(key(&p, &c, &p.rows[0])?, before[0]);
    Ok(())
}

#[test]
fn identical_model_accounts_do_not_share_memory() -> Result<()> {
    let (t, mut c) = fixture()?;
    let input = t.path().join("EN_UI.json");
    save(&input, &json!({"dataList":[{"id":1,"text":"Open"}]}))?;
    c.provider_id = "alpha".into();
    from_path(t.path(), &input, &c)?;
    manual(t.path(), &c, 0, "打开")?;
    c.provider_id = "beta".into();
    from_path(t.path(), &input, &c)?;
    assert_eq!(
        translate(t.path(), &c, &Job::default(), false, None)?["rows"][0]["cn"],
        ""
    );
    c.provider_id = "alpha".into();
    assert_eq!(
        translate(t.path(), &c, &Job::default(), false, None)?["rows"][0]["cn"],
        "打开"
    );
    Ok(())
}
#[test]
fn legacy_manual_only_migrates_on_exact_match() -> Result<()> {
    let (t, c) = fixture()?;
    let root = t.path();
    let conn = storage::db(root)?;
    let path = root.join("EN_UI.json");
    let doc = json!({"dataList":[{"id":1,"text":"Start"}]});
    save(&path, &doc)?;
    let p = from_path(root, &path, &c)?;
    let v = format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(&(
            &doc,
            Vec::<(String, serde_json::Value)>::new(),
            &p.dict
        ))?)
    );
    let old = p.rows[0].memory_key(&format!(
        "{}|{}|{}|{}|{}|{}|{}|2",
        p.relative, v, c.model, c.mode, c.endpoint, c.spacing, c.short
    ));
    conn.execute("INSERT INTO memory VALUES(?1,'开始',1)", [&old])?;
    save(
        &path,
        &json!({"dataList":[{"id":1,"text":"Start"}],"revision":1}),
    )?;
    from_path(root, &path, &c)?;
    let miss = translate(root, &c, &Job::default(), false, None)?;
    assert_eq!(miss["rows"][0]["cn"], "");
    save(&path, &doc)?;
    from_path(root, &path, &c)?;
    let new_key = key(&p, &c, &p.rows[0])?;
    conn.execute("INSERT INTO memory VALUES(?1,'自动',0)", [&new_key])?;
    let hit = translate(root, &c, &Job::default(), false, None)?;
    assert_eq!(hit["rows"][0]["cn"], "开始");
    assert!(lookup(&conn, &old)?.is_none());
    let project = load(root)?;
    let new = key(&project, &c, &project.rows[0])?;
    let flag: i64 = conn.query_row("SELECT manual FROM memory WHERE k=?1", [new], |r| r.get(0))?;
    assert_eq!(flag, 1);
    Ok(())
}

fn translated(s: &str) -> Unit {
    Unit {
        cn: s.to_owned(),
        ..Default::default()
    }
}

#[test]
fn batch_rollback_filter_and_manual_protection() -> Result<()> {
    let (t, _) = fixture()?;
    let mut conn = storage::db(t.path())?;
    conn.execute_batch(
        "INSERT INTO memory VALUES ('manual','人工',1);
        CREATE TRIGGER stop_batch BEFORE INSERT ON memory WHEN NEW.k='second'
        BEGIN SELECT RAISE(ABORT,'test failure'); END;",
    )?;
    let keys = ["first", "second", "manual", "invalid", "empty"].map(String::from);
    let rows = [
        translated("甲"),
        translated("乙"),
        translated("自动"),
        Unit {
            issues: vec!["错误".into()],
            ..translated("坏")
        },
        translated(" "),
    ];
    let j = Job::default();
    let ids = [0, 1, 2, 3, 4];
    assert!(commit_batch(&mut conn, &keys, &rows, &ids, &j).is_err());
    assert!(conn.is_autocommit());
    assert_eq!(lookup(&conn, "first")?, None);
    conn.execute_batch("DROP TRIGGER stop_batch")?;
    commit_batch(&mut conn, &keys, &rows, &ids, &j)?;
    assert_eq!(lookup(&conn, "first")?.as_deref(), Some("甲"));
    assert_eq!(lookup(&conn, "second")?.as_deref(), Some("乙"));
    assert_eq!(lookup(&conn, "manual")?.as_deref(), Some("人工"));
    assert_eq!(lookup(&conn, "invalid")?, None);
    assert_eq!(lookup(&conn, "empty")?, None);
    j.stop.store(true, Ordering::Relaxed);
    assert!(commit_batch(&mut conn, &keys, &[translated("替换")], &[0], &j).is_err());
    assert_eq!(lookup(&conn, "first")?.as_deref(), Some("甲"));
    Ok(())
}

#[test]
fn read_errors_are_not_cache_misses() -> Result<()> {
    let conn = Connection::open_in_memory()?;
    assert!(lookup(&conn, "example").is_err());
    Ok(())
}

#[test]
#[ignore = "Local disk timing comparison, no fixed performance threshold"]
fn compare_commits() -> Result<()> {
    let (t, _) = fixture()?;
    let mut db = storage::db(t.path())?;
    let rows = vec![translated("示例语句，不包含任何用户文本。"); 120];
    let job = Job::default();
    let mut times = [vec![], vec![]];
    for round in 0..6 {
        for batched in if round % 2 == 0 { [0, 1] } else { [1, 0] } {
            let keys = (0..120)
                .map(|i| format!("v3:{:064x}", round * 240 + batched * 120 + i))
                .collect::<Vec<_>>();
            let start = std::time::Instant::now();
            if batched == 0 {
                for (i, u) in rows.iter().enumerate() {
                    db.execute("INSERT INTO memory(k,cn) VALUES(?1,?2) ON CONFLICT(k) DO UPDATE SET cn=excluded.cn WHERE memory.manual=0",params![keys[i],u.cn])?;
                }
            } else {
                for ids in (0..120).collect::<Vec<_>>().chunks(12) {
                    commit_batch(&mut db, &keys, &rows, ids, &job)?;
                }
            }
            if round > 0 {
                times[batched].push(start.elapsed().as_micros())
            }
        }
    }
    assert_eq!(
        db.query_row("SELECT count(*) FROM memory", [], |r| r.get::<_, i64>(0))?,
        1440
    );
    for (label, mut measurements) in ["per row", "per 12"].into_iter().zip(times) {
        measurements.sort();
        println!("{label}: median {} us {measurements:?}", measurements[2]);
    }
    Ok(())
}

#[test]
fn gap_filter_keeps_original_neighborhood() -> Result<()> {
    let (t, c) = fixture()?;
    let path = t.path().join("EN_Story.json");
    let story = (0..10)
        .map(|id| json!({"id":id,"content":format!("Line {id}")}))
        .collect::<Vec<_>>();
    save(&path, &json!({"dataList":story}))?;
    let mut p = from_path(t.path(), &path, &c)?;
    let before = key(&p, &c, &p.rows[0])?;
    p.rows
        .retain(|u| matches!(u.en.as_str(), "Line 0" | "Line 2" | "Line 9"));
    assert_eq!(before, key(&p, &c, &p.rows[0])?);
    assert_eq!(
        neighbors(&p, &[0])
            .iter()
            .map(|u| u.en.as_str())
            .collect::<Vec<_>>(),
        vec!["Line 2"]
    );
    assert!(!nearby(&p, 1, 2));
    Ok(())
}

#[test]
fn same_skill_reuses_identical_coin_text_across_levels() -> Result<()> {
    let (t, c) = fixture()?;
    let path = t.path().join("EN_Skills.json");
    let levels = |last: &str| {
        json!({"dataList":[{"id":1,"levelList":[
       {"level":1,"desc":"Repeat"},{"level":2,"desc":"Repeat"},{"level":4,"desc":last}
    ]},{"id":2,"desc":"Other"}]})
    };
    save(&path, &levels("A"))?;
    let p = from_path(t.path(), &path, &c)?;
    let k = key(&p, &c, &p.rows[0])?;
    assert_eq!(key(&p, &c, &p.rows[1])?, k);
    assert_eq!(neighbors(&p, &[0]).len(), 2);
    save(&path, &levels("B"))?;
    let next = from_path(t.path(), &path, &c)?;
    assert_ne!(key(&next, &c, &next.rows[0])?, k);
    assert_eq!(key(&p, &c, &p.rows[3])?, key(&next, &c, &next.rows[3])?);
    Ok(())
}

#[test]
fn reader_refreshes_between_documents() -> Result<()> {
    let (temp, _) = fixture()?;
    let mut db = storage::db(temp.path())?;
    db.execute("DELETE FROM memory", [])?;
    let other = storage::db(temp.path())?;
    {
        let tx = db.transaction()?;
        let mut reader = Reader::new(&tx)?;
        assert!(reader.empty());
        other.execute("INSERT INTO memory VALUES('one','甲',0)", [])?;
        assert_eq!(reader.lookup("one")?, None);
    }
    let mut reader = Reader::new(&db)?;
    assert_eq!(reader.lookup("one")?.as_deref(), Some("甲"));
    assert_eq!(reader.lookup("missing")?, None);
    Ok(())
}

#[test]
#[ignore = "synthetic document read comparison, no fixed timing threshold"]
fn compare_memory_readers() -> Result<()> {
    let (temp, _) = fixture()?;
    let mut conn = storage::db(temp.path())?;
    let inputs: Vec<_> = (0..10_000).map(|i| format!("key-{i}")).collect();
    let tx = conn.transaction()?;
    for key in inputs.iter().step_by(2) {
        tx.execute("INSERT INTO memory VALUES(?1,'打开',0)", [key])?;
    }
    tx.commit()?;
    let (mut previous, mut snapshot) = (vec![], vec![]);
    for round in 0..8 {
        for reuse in [round % 2 == 0, round % 2 != 0] {
            let start = std::time::Instant::now();
            let mut hits = 0;
            if reuse {
                let tx = conn.transaction()?;
                let mut reader = Reader::new(&tx)?;
                for key in &inputs {
                    hits += usize::from(reader.lookup(key)?.is_some())
                }
                drop(reader);
                tx.commit()?;
            } else {
                for key in &inputs {
                    let value: Option<String> = conn
                        .prepare_cached("SELECT cn FROM memory WHERE k=?1")?
                        .query_row([key], |r| r.get(0))
                        .optional()?;
                    hits += usize::from(value.is_some())
                }
            }
            assert_eq!(hits, 5000);
            if round > 0 {
                let timings = if reuse { &mut snapshot } else { &mut previous };
                timings.push(start.elapsed())
            }
        }
    }
    previous.sort();
    snapshot.sort();
    println!(
        "10k memory lookups / 50% hits, median: per-row {:?}, document {:?}",
        previous[3], snapshot[3]
    );
    Ok(())
}
