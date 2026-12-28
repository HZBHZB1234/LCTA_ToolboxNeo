//! Opt-in only. A fixture contains an isolated fake game and a field manifest.
//! No reference translation is loaded by the engine.
use super::*;
#[test]
#[ignore = "requires an isolated fixture and explicit online choice"]
fn replay() -> Result<()> {
    let base = PathBuf::from(std::env::var_os("NEO_REPLAY").context("NEO_REPLAY")?);
    let game = base.join("game");
    ensure!(
        game.join("LimbusCompany.exe").metadata()?.len() == 0,
        "仅限测试快照"
    );
    let root = base.join("state");
    for d in ["temp", "database", "translations", "trace"] {
        fs::create_dir_all(root.join(d))?
    }
    let c = Config {
        credential: Some(key),
        game: game.display().to_string(),
        model: "deepseek-v4.1-flash".into(),
        endpoint: "https://opencode.ai/inference/go/openai/v1".into(),
        ..Default::default()
    };
    let j = Job::default();
    let plan = read(&base.join("plan.json"))?;
    let report = gaps::scan(&root, &c, &j)?;
    let mut details = read(&root.join("translations/details.json"))?;
    let mut ids = vec![];
    let mut selected = 0;
    for file in details["files"].as_array_mut().unwrap() {
        let n = file["name"].as_str().unwrap().replace('\\', "/");
        if let Some(allow) = plan["selection"].get(n.as_str()) {
            let labels = file["labels"].as_array_mut().unwrap();
            labels.retain(|x| allow.as_array().unwrap().contains(x));
            ensure!(
                labels.len() == allow.as_array().unwrap().len(),
                "历史字段不一致 {n}"
            );
            selected += labels.len();
            ids.push(file["name"].clone());
        }
    }
    ensure!(
        selected > 0 && selected == plan["count"].as_u64().unwrap() as usize,
        "样本范围不一致"
    );
    println!(
        "SCOPE {selected} selected of {} gaps in {} selected files",
        report["count"],
        ids.len()
    );
    save(&root.join("translations/details.json"), &details)?;
    if std::env::var("NEO_REPLAY_ONLINE").unwrap_or_default() != "1" {
        return Ok(());
    }
    let keyfile = std::env::var_os("NEO_REPLAY_KEYFILE").context("key file")?;
    let secret = fs::read_to_string(keyfile)?;
    ensure!(!secret.trim().is_empty(), "空密钥");
    let path = root.join("database/key.bin");
    write(
        &path,
        &crypt(
            &serde_json::to_vec(&json!({"key":secret.trim(),"endpoint":c.endpoint}))?,
            true,
        )?,
    )?;
    let start = std::time::Instant::now();
    let result = gaps::batch(&root, &c, &json!({"files":ids,"online":true}), &j);
    fs::remove_file(path)?;
    let elapsed = start.elapsed().as_secs_f64();
    let rows = packages::files(&root.join("trace"))
        .map(|p| read(p.path()).map(|v| v["rows"].as_array().unwrap().len()))
        .collect::<Result<Vec<_>>>()?
        .into_iter()
        .sum::<usize>();
    let summary=db(&root)?.query_row("SELECT COUNT(*),SUM(prompt),SUM(completion) FROM usage_log",[],|r|Ok(json!({"calls":r.get::<_,u64>(0)?,"input":r.get::<_,Option<u64>>(1)?,"output":r.get::<_,Option<u64>>(2)?,"elapsed":elapsed,"rows":rows})))?;
    save(&root.join("metrics.json"), &summary)?;
    println!("USAGE {summary}");
    println!("FINISH {}", result?["message"]);
    ensure!(rows == selected, "所选范围之外的条目");
    Ok(())
}
