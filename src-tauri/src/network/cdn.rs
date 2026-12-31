//! Explicit CDN jobs. Resource downloads never call this module.
use super::*;
use std::{collections::BTreeMap, net::Ipv4Addr, time::Instant};

mod cfst;
mod cloudfront;
mod hosts;
pub(crate) use hosts::helper;

const DOWNLOADS: [&str; 3] = [
    "download.limbuscompanycdn.org",
    "downloadcommon.limbuscompanycdn.org",
    "downloadfmod.limbuscompanycdn.org",
];
const APIS: [&str; 2] = ["www.limbuscompanyapi.com", "notice.limbuscompanyapi.com"];
const CACHE: &str = "cache/cdn/results.json";

fn public(a: Ipv4Addr) -> bool {
    !a.is_private()
        && !a.is_loopback()
        && !a.is_link_local()
        && !a.is_documentation()
        && !matches!(
            a.octets(),
            [0 | 224..=255, ..] | [100, 64..=127, ..] | [198, 18 | 19, ..] | [192, 0, 0, ..]
        )
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
struct Pick {
    ip: Ipv4Addr,
    ms: f64,
    speed: Option<f64>,
    loss: Option<f64>,
    at: u64,
}
type Results = [Option<Pick>; 3];
type Addresses = [Option<Ipv4Addr>; 3];
fn cache(root: &Path) -> Results {
    read(&root.join(CACHE))
        .ok()
        .and_then(|v| serde_json::from_value::<Results>(v).ok())
        .unwrap_or_default()
        .map(|r| r.filter(|s| public(s.ip)))
}
fn fresh(result: Option<Pick>, hours: f64, now: u64) -> bool {
    result.is_some_and(|r| {
        now.checked_sub(r.at)
            .is_some_and(|age| (age as f64) < hours * 3600000.)
    })
}
pub(crate) fn snapshot(root: &Path) -> Value {
    let mut value = json!({"results":cache(root),"current":{}});
    match hosts::current() {
        Ok(current) => value["current"] = json!(current),
        Err(e) => value["error"] = json!(e.to_string()),
    }
    value
}

fn apply(picks: Results, j: &Job) -> Result<String> {
    let ips = picks.map(|p| p.map(|s| s.ip));
    ensure!(ips.iter().any(Option::is_some), "没有可用的优选结果");
    j.check()?;
    j.set("写入 CDN 优选结果", 98);
    Ok(if hosts::change(Some(ips))? {
        "已写入 hosts"
    } else {
        "hosts 已是优选结果"
    }
    .to_owned())
}

fn optimize(root: &Path, c: &Config, j: &Job, action: &str) -> Result<String> {
    let launch = action == "launcher";
    let mut previous = cache(root);
    let now = stamp() as u64;
    let mut wanted = [
        action != "cdn_front",
        action != "cdn_cf",
        action != "cdn_cf",
    ];
    let mut selected = [None; 3];
    if launch {
        for (i, w) in wanted.iter_mut().enumerate() {
            if fresh(previous[i], c.cdn_cache_hours, now) {
                *w = false;
                selected[i] = previous[i];
            }
        }
    }
    let mut notes = Vec::new();
    let mut tested = false;
    if wanted[0] {
        j.check()?;
        j.set("准备 Cloudflare 优选", 1);
        match cfst::run(root, j) {
            Ok(p) => selected[0] = Some(p),
            Err(e) => notes.push(format!("Cloudflare · {e}")),
        }
        tested = true;
    }
    let deadline = Instant::now() + Duration::from_secs(45);
    for (i, host) in APIS.iter().enumerate() {
        if !wanted[i + 1] {
            continue;
        }
        j.check()?;
        j.set(&format!("优选 {host}"), if i == 0 { 70 } else { 84 });
        match cloudfront::best(host, deadline, j) {
            Ok(p) => selected[i + 1] = Some(p),
            Err(e) => notes.push(format!("{host} · {e}")),
        }
        tested = true;
    }
    j.check()?;
    if tested {
        // Keep the active hosts block on partial failure. Do not promote a failed
        // selection to a new result or overwrite an unrelated group's result.
        for i in 0..3 {
            if wanted[i] {
                previous[i] = selected[i]
            }
        }
        save(&root.join(CACHE), &previous)?;
    }
    let count = selected.iter().flatten().count();
    ensure!(count > 0, "未找到可用节点。{}", notes.join("，"));
    let mut msg = if tested {
        format!("已取得 {count} 组优选结果")
    } else {
        "已复用有效的 CDN 优选结果".to_owned()
    };
    if c.cdn_auto_apply {
        msg += &format!("，{}", apply(selected, j)?);
    }
    if !notes.is_empty() {
        msg += &format!("。{}", notes.join("，"))
    }
    Ok(msg)
}

pub(crate) fn run(root: &Path, c: &Config, j: &Job, action: &str) -> Result<Value> {
    let msg = match action {
        "cdn_cf" | "cdn_front" | "cdn_all" => optimize(root, c, j, action)?,
        "cdn_apply" => apply(cache(root), j)?,
        "cdn_remove" => {
            j.check()?;
            let changed = hosts::change(None)?;
            save(&root.join(CACHE), &Results::default())?;
            if changed {
                "已移除 CDN 优选记录"
            } else {
                "没有受管 hosts 记录"
            }
            .into()
        }
        _ => bail!("未知 CDN 操作"),
    };
    Ok(json!({"message":msg}))
}

pub(crate) fn before_launch(root: &Path, c: &Config, j: &Job) -> Result<()> {
    if !c.cdn_on_launch {
        return Ok(());
    }
    let message = match optimize(root, c, j, "launcher") {
        Ok(m) => m,
        Err(e) => {
            j.check()?;
            format!("CDN 优选未完成，保留当前网络设置。{e}")
        }
    };
    let _ = write(&root.join("logs/launcher-cdn.log"), message.as_bytes());
    j.check()
}

#[test]
fn cache_ttl_and_migration() {
    let old: Config = serde_json::from_value(json!({"optimize_cdn":true})).unwrap();
    assert!(!old.cdn_on_launch && !old.cdn_auto_apply);
    assert_eq!(old.cdn_cache_hours, 12.);
    let p = Some(Pick {
        ip: Ipv4Addr::new(1, 1, 1, 1),
        ms: 10.,
        speed: None,
        loss: None,
        at: 1000,
    });
    assert!(fresh(p, 0.5, 1_800_999));
    assert!(!fresh(p, 0.5, 1_801_000));
    assert!(!fresh(p, 0., 1000));
    assert!(!fresh(p, 12., 999));
    assert!(!fresh(None, 12., 1000));
}
