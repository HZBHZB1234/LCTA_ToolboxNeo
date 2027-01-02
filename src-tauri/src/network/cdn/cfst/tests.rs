use super::*;
use std::{collections::HashSet, future::pending};

#[test]
fn sampling_matches_the_legacy_ipv4_blocks_and_hosts_policy() {
    let ips = candidates();
    let prefixes = ips
        .iter()
        .map(|ip| u32::from(*ip) >> 8)
        .collect::<HashSet<_>>();
    assert_eq!(ips.len(), 5955);
    assert_eq!(prefixes.len(), ips.len());
    assert!(ips
        .iter()
        .all(|&ip| cloudflare(ip) && public(ip) && ip.octets()[3] != 255));
    for ip in [
        "172.64.227.255",
        "172.64.229.0",
        "172.67.255.255",
        "104.16.0.0",
        "104.31.255.255",
    ] {
        let addr = ip.parse::<Ipv4Addr>().unwrap();
        assert!(cloudflare(addr));
        assert!(prefixes.contains(&(u32::from(addr) >> 8)));
    }
    for ip in [
        "127.0.0.1",
        "1.1.1.1",
        "172.64.228.0",
        "172.64.228.255",
        "172.68.0.1",
        "104.32.0.0",
    ] {
        let addr = ip.parse::<Ipv4Addr>().unwrap();
        assert!(!cloudflare(addr));
        assert!(!prefixes.contains(&(u32::from(addr) >> 8)));
    }
}

fn sample(id: u8, ms: u64, missed: usize) -> Sample {
    Sample {
        ip: Ipv4Addr::new(104, 16, 0, id),
        mean: Duration::from_millis(ms),
        missed,
    }
}

#[test]
fn latency_uses_only_successful_connections() {
    let ip = sample(1, 0, 0).ip;
    let a = Some(Duration::from_millis(3));
    let b = Some(Duration::from_millis(4));
    assert!(Sample::from_attempts(ip, [None, None]).is_none());
    let partial = Sample::from_attempts(ip, [None, b]).unwrap().pick(1.0);
    assert_eq!((partial.loss, partial.ms), (Some(0.5), 4.0));
    let both = Sample::from_attempts(ip, [a, b]).unwrap().pick(3.456);
    assert_eq!(
        (both.loss, both.ms, both.speed),
        (Some(0.0), 3.5, Some(3.46))
    );
}

#[tokio::test]
async fn loss_then_latency_selects_finalists_but_speed_picks_the_winner() {
    let mut samples: Vec<_> = (1..=26).rev().map(|i| sample(i, i as u64, 0)).collect();
    samples.push(sample(27, 0, 1));
    let mut order = Vec::new();
    let chosen = fastest(samples, &Job::default(), |ip| {
        let id = ip.octets()[3];
        order.push(id);
        std::future::ready(match id {
            1 => None,
            2 => Some(f64::INFINITY),
            3 => Some(0.0),
            7 => Some(5.0),
            _ => Some(1.0),
        })
    })
    .await
    .unwrap();
    assert_eq!(order, (1..=25).collect::<Vec<_>>());
    assert_eq!(chosen.ip, sample(7, 7, 0).ip);
    assert_eq!(
        (chosen.speed, chosen.ms, chosen.loss),
        (Some(5.0), 7.0, Some(0.0))
    );
    assert!(chosen.at > 0);
}

#[tokio::test]
async fn empty_and_failed_downloads_cannot_create_a_pick() {
    for bad in [None, Some(0.0), Some(-1.0), Some(f64::NAN), Some(0.004)] {
        assert!(
            fastest(vec![sample(2, 3, 0)], &Job::default(), |_| async { bad })
                .await
                .is_err()
        );
    }
    assert!(fastest(vec![], &Job::default(), |_| async { panic!() })
        .await
        .is_err());
    assert!(download::measure(Ipv4Addr::LOCALHOST).await.is_none());
}

#[tokio::test]
async fn cancel_and_timeout_interrupt_in_flight_work() {
    let job = Job::default();
    let cancelled = guarded(&job, Duration::from_secs(2), async {
        job.stop.store(true, Ordering::Relaxed);
        pending().await
    })
    .await;
    assert!(cancelled.unwrap_err().to_string().contains("取消"));
    assert!(run(&job).unwrap_err().to_string().contains("取消"));
    let expired = guarded(&Job::default(), Duration::from_millis(10), pending()).await;
    assert!(expired.unwrap_err().to_string().contains("超时"));
}

#[test]
fn cancelled_selection_preserves_cached_picks_and_writes_no_tool_files() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let previous: Results = [Some(sample(1, 10, 0).pick(2.0)), None, None];
    save(&root.join(CACHE), &previous)?;
    let original = fs::read(root.join(CACHE))?;
    let j = Job::default();
    j.stop.store(true, Ordering::Relaxed);
    assert!(optimize(root, &Config::default(), &j, "cdn_cf").is_err());
    assert_eq!(fs::read(root.join(CACHE))?, original);
    assert_eq!(fs::read_dir(root.join("cache/cdn"))?.count(), 1);
    assert!(!root.join("temp").exists());
    Ok(())
}
