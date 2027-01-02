//! In-process selection for the three fixed game download hosts.
//! Only an explicit CDN job (or an opted-in launcher) reaches this module.
use super::*;
use std::{future::Future, ops::Range};
use tokio::{net::TcpStream, task::JoinSet, time};

mod download;
#[cfg(test)]
mod tests;

const CONCURRENCY: usize = 200;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(1);
const ATTEMPTS: usize = 2;
const FINALISTS: usize = 25;
const JOB_TIMEOUT: Duration = Duration::from_secs(900);

// These are the IPv4 allocations previously accepted by the hosts helper.
// Keep its validation and the sampler on the same table, including the hole
// at 172.64.228.0/24 in the original address list.
const fn cidr([a, b, c]: [u8; 3], prefix: u32) -> Range<u32> {
    let start = u32::from_be_bytes([a, b, c, 0]);
    start..start + (1 << (32 - prefix))
}
const BLOCKS: &[Range<u32>] = &[
    cidr([173, 245, 48], 20),
    cidr([103, 21, 244], 22),
    cidr([103, 22, 200], 22),
    cidr([103, 31, 4], 22),
    cidr([141, 101, 64], 18),
    cidr([108, 162, 192], 18),
    cidr([190, 93, 240], 20),
    cidr([188, 114, 96], 20),
    cidr([197, 234, 240], 22),
    cidr([198, 41, 128], 17),
    cidr([162, 158, 0], 15),
    cidr([104, 16, 0], 12),
    cidr([172, 64, 0], 14),
    cidr([131, 0, 72], 22),
];
const EXCLUDED: Range<u32> = cidr([172, 64, 228], 24);

pub(super) fn cloudflare(ip: Ipv4Addr) -> bool {
    let addr = u32::from(ip);
    !EXCLUDED.contains(&addr) && BLOCKS.iter().any(|block| block.contains(&addr))
}

fn candidates() -> Vec<Ipv4Addr> {
    BLOCKS
        .iter()
        .cloned()
        .flat_map(|block| block.step_by(256))
        .filter(|base| !EXCLUDED.contains(base))
        .map(|base| Ipv4Addr::from(base + u32::from(fastrand::u8(..255))))
        .collect()
}

#[derive(Clone, Copy, Debug)]
struct Sample {
    ip: Ipv4Addr,
    missed: usize,
    mean: Duration,
}

impl Sample {
    fn from_attempts(ip: Ipv4Addr, times: [Option<Duration>; ATTEMPTS]) -> Option<Self> {
        let received = times.iter().flatten().count();
        let mean = times
            .into_iter()
            .flatten()
            .sum::<Duration>()
            .checked_div(received as u32)?;
        Some(Self {
            ip,
            missed: ATTEMPTS - received,
            mean,
        })
    }

    fn pick(self, speed: f64) -> Pick {
        let round = |v: f64| (v * 100.0).round() / 100.0;
        Pick {
            ip: self.ip,
            ms: round(self.mean.as_secs_f64() * 1000.0),
            speed: Some(round(speed)),
            loss: Some(self.missed as f64 / ATTEMPTS as f64),
            at: stamp() as u64,
        }
    }
}

async fn latency(ip: Ipv4Addr) -> Option<Sample> {
    let mut times = [None; ATTEMPTS];
    for dt in &mut times {
        let start = Instant::now();
        if let Ok(Ok(_connection)) =
            time::timeout(CONNECT_TIMEOUT, TcpStream::connect((ip, 443))).await
        {
            *dt = Some(start.elapsed());
        }
    }
    Sample::from_attempts(ip, times)
}

async fn shortlist(j: &Job) -> Result<Vec<Sample>> {
    let mut ips = candidates().into_iter();
    let total = ips.len();
    let mut tasks = JoinSet::new();
    let mut samples = Vec::new();
    for ip in ips.by_ref().take(CONCURRENCY) {
        tasks.spawn(latency(ip));
    }
    let mut done = 0;
    while let Some(result) = tasks.join_next().await {
        j.check()?;
        if let Some(sample) = result? {
            samples.push(sample);
        }
        if let Some(ip) = ips.next() {
            tasks.spawn(latency(ip));
        }
        done += 1;
        if done % 50 == 0 || done == total {
            j.set(
                &format!("Cloudflare 延迟测试 · {done}/{total}"),
                2 + (done * 32 / total) as u32,
            );
        }
    }
    Ok(samples)
}

async fn fastest<F, Fut>(mut samples: Vec<Sample>, j: &Job, mut measure: F) -> Result<Pick>
where
    F: FnMut(Ipv4Addr) -> Fut,
    Fut: Future<Output = Option<f64>>,
{
    samples.sort_unstable_by_key(|s| (s.missed, s.mean, s.ip));
    samples.truncate(FINALISTS);
    let count = samples.len();
    ensure!(count != 0, "没有可连接的 Cloudflare 节点");
    let mut best = None;
    let mut fastest = 0.0;
    // One transfer at a time so candidates never share the measured bandwidth.
    for (i, sample) in samples.into_iter().enumerate() {
        j.check()?;
        j.set(
            &format!("Cloudflare 下载测速 · {}/{count}", i + 1),
            35 + (i * 33 / count) as u32,
        );
        if let Some(speed) = measure(sample.ip).await {
            if speed.is_finite() && speed > fastest && speed >= 0.005 {
                fastest = speed;
                best = Some(sample);
            }
        }
    }
    j.check()?;
    best.map(|s| s.pick(fastest)).context("未测得可用下载节点")
}

async fn guarded(
    j: &Job,
    budget: Duration,
    work: impl Future<Output = Result<Pick>>,
) -> Result<Pick> {
    // Launcher window close can set the stop flag without sending a wakeup.
    // Dropping the future also drops the JoinSet and any active HTTP response.
    j.check()?;
    let work = time::timeout(budget, work);
    tokio::pin!(work);
    let mut tick = time::interval(Duration::from_millis(100));
    loop {
        tokio::select! {
            _ = tick.tick() => j.check()?,
            result = &mut work => {
                j.check()?;
                return result.context("Cloudflare 测速超时")?;
            }
        }
    }
}

pub(super) fn run(j: &Job) -> Result<Pick> {
    j.check()?;
    j.set("Cloudflare 延迟测试", 2);
    // Both desktop entry points run on blocking workers. The CLI launcher can
    // also call this without a Tauri runtime.
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(guarded(j, JOB_TIMEOUT, async {
            let samples = shortlist(j).await?;
            fastest(samples, j, download::measure).await
        }))
}
