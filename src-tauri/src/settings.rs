//! Only merge editable preferences into the current backend snapshot.
use super::*;

fn intent(c: &Config, active: &str) -> Value {
    json!({"game":c.game, "active":active, "style":c.style,
           "spacing":c.spacing, "highlight":c.highlight})
}

const QUEUED: &str = "database/pending-style.json";

pub fn pending(root: &Path, c: &Config) -> bool {
    read(&root.join(QUEUED)).is_ok_and(|v| v == intent(c, &packages::active(c)))
}

pub fn patch(root: &Path, current: &Config, patch: &Value) -> Result<Value> {
    let mut next = serde_json::to_value(current)?;
    for (key, value) in patch.as_object().context("设置格式不正确")? {
        ensure!(
            matches!(
                key.as_str(),
                "game"
                    | "theme"
                    | "mode"
                    | "lang"
                    | "short"
                    | "cdn_on_launch"
                    | "cdn_auto_apply"
                    | "cdn_cache_hours"
                    | "preload"
                    | "bundles"
                    | "auto_update"
                    | "notice"
                    | "progress_window"
                    | "crash_logs"
                    | "style"
                    | "highlight"
                    | "spacing"
            ),
            "不可修改此设置"
        );
        next[key] = value.clone();
    }
    let mut next: Config = serde_json::from_value(next)?;
    ensure!(
        next.cdn_cache_hours.is_finite() && next.cdn_cache_hours >= 0.0,
        "缓存小时数不能为负数"
    );
    if next.game != current.game {
        lang(&next)?;
    }
    ensure!(
        matches!(next.theme.as_str(), "dark" | "light" | "system"),
        "外观无效"
    );
    ensure!(
        matches!(next.mode.as_str(), "quick" | "standard" | "quality"),
        "翻译模式无效"
    );
    ensure!(
        matches!(next.lang.as_str(), "kr" | "en" | "jp"),
        "默认语言无效"
    );
    if next.source == "local" {
        next.auto_update = false;
    }
    enhancements::validate(&next)?;
    let changed = intent(current, "") != intent(&next, "")
        && ["style", "highlight", "spacing"]
            .iter()
            .any(|k| patch.get(k).is_some());
    let active = packages::active(&next);
    // A marker only matches after config.json was written, and only for this installation.
    if changed && !active.is_empty() {
        save(&root.join(QUEUED), &intent(&next, &active))?;
    }
    save(&root.join("config.json"), &next)?;
    Ok(json!({"config":next, "stylePending":pending(root, &next)}))
}

// The main window and Steam launcher both hold the game lock while deploying.
pub fn apply(root: &Path, c: &Config, j: &Job) -> Result<Value> {
    let path = root.join(QUEUED);
    let target = intent(c, &packages::active(c));
    ensure!(read(&path)? == target, "当前汉化或增强设置已变更");
    let result = packages::install(root, c, "@enhance", j)?;
    if read(&path).is_ok_and(|v| v == target) {
        fs::remove_file(path)?;
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn settings_are_scoped_and_survive_restart() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let c = Config {
            source: "local".into(),
            model: "kept".into(),
            ..Default::default()
        };
        let result = patch(
            root,
            &c,
            &json!({"theme":"light","auto_update":true,"highlight":true}),
        )?;
        assert_eq!(result["stylePending"], false);
        let config = root.join("config.json");
        let saved: Config = serde_json::from_value(read(&config)?)?;
        assert_eq!(saved.model, "kept");
        assert!(saved.highlight && !saved.auto_update);
        assert_eq!(saved.theme, "light");
        for bad in [
            json!({"game":"missing"}),
            json!({"model":"stale"}),
            json!({"style":{"skill_rate":0}}),
        ] {
            assert!(patch(root, &saved, &bad).is_err());
        }
        assert_eq!(read(&config)?, serde_json::to_value(saved)?);
        Ok(())
    }
}
