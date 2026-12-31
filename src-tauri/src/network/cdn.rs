//! Per-process routing for the two official download hosts. Always retain the normal
//! client (including the user's proxy). A cached IP never authorizes a connection.
use super::*;
use reqwest::header;
use std::{
    io::Read,
    net::{IpAddr, SocketAddr, ToSocketAddrs},
    time::Instant,
};

pub(crate) const BUNDLES: &str = "download.limbuscompanycdn.org";
pub(crate) const TEXT: &str = "downloadcommon.limbuscompanycdn.org";
const SAMPLE: u64 = 512 * 1024;
const TTL: u64 = 3600_000;

fn public(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(a) => {
            !a.is_private()
                && !a.is_loopback()
                && !a.is_link_local()
                && !a.is_multicast()
                && !a.is_documentation()
                && !a.is_broadcast()
                && !matches!(
                    a.octets(),
                    [0 | 224..=255, ..]
                        | [100, 64..=127, ..]
                        | [198, 18 | 19, ..]
                        | [192, 0, 0, ..]
                )
        }
        IpAddr::V6(a) => {
            a.segments()[0] & 0xe000 == 0x2000 && !matches!(a.segments(), [0x2001, 0xdb8, ..])
        }
    }
}

// Only supplement a mapping left by the legacy launcher. Respect unrelated hosts overrides.
fn managed(hosts: &str, host: &str) -> Option<IpAddr> {
    let mut inside = false;
    let mut result = None;
    for line in hosts.lines().map(str::trim) {
        match line {
            "# START-OF-LLC-BABEL-CF" => inside = true,
            "# END-OF-LLC-BABEL-CF" => inside = false,
            _ => {
                let mut fields = line.split('#').next()?.split_whitespace();
                let addr = fields.next();
                if fields.any(|n| n.eq_ignore_ascii_case(host)) {
                    if !inside || result.is_some() {
                        return None;
                    }
                    result = Some(addr?.parse().ok()?);
                }
            }
        }
    }
    (!inside).then_some(result).flatten()
}

#[cfg(windows)]
fn system_answers(host: &str) -> Vec<IpAddr> {
    use std::{net::Ipv4Addr, ptr::null_mut};
    use windows_sys::Win32::NetworkManagement::Dns::*;
    let name: Vec<_> = host.encode_utf16().chain([0]).collect();
    let mut head = null_mut();
    let mut result = Vec::new();
    // SAFETY: name is NUL-terminated. Only inspect IPv4 answer records while the
    // system-owned linked list is live, then free the list once through DnsFree.
    unsafe {
        if DnsQuery_W(
            name.as_ptr(),
            DNS_TYPE_A,
            DNS_QUERY_NO_HOSTS_FILE
                | DNS_QUERY_WIRE_ONLY
                | DNS_QUERY_NO_MULTICAST
                | DNS_QUERY_TREAT_AS_FQDN,
            null_mut(),
            &mut head,
            null_mut(),
        ) == 0
        {
            let mut next = head;
            while let Some(record) = next.as_ref() {
                if record.wType == DNS_TYPE_A && record.wDataLength == 4 && record.Flags.DW & 3 == 1
                {
                    result.push(Ipv4Addr::from(record.Data.A.IpAddress.to_ne_bytes()).into());
                }
                next = record.pNext;
            }
        }
        if !head.is_null() {
            DnsFree(head.cast(), DnsFreeRecordList)
        }
    }
    result
}

fn alternatives(host: &'static str) -> Vec<SocketAddr> {
    let (tx, rx) = std::sync::mpsc::channel();
    // DNS may block for longer than a launch. Never hold the game lock for a resolver timeout.
    std::thread::spawn(move || {
        let Ok(mut answers) = (host, 443).to_socket_addrs() else {
            return;
        };
        let Some(first) = answers.next() else { return };
        if !public(first.ip()) {
            return;
        }
        let mut ips = answers.map(|a| a.ip()).collect::<Vec<_>>();
        #[cfg(windows)]
        if let Some(path) = std::env::var_os("SystemRoot")
            .map(|r| PathBuf::from(r).join("System32/drivers/etc/hosts"))
        {
            if fs::read(path)
                .is_ok_and(|h| managed(&String::from_utf8_lossy(&h), host) == Some(first.ip()))
            {
                ips.extend(system_answers(host));
            }
        }
        let mut addrs = Vec::new();
        for ip in ips {
            let addr = SocketAddr::new(ip, 443);
            if public(ip) && addr != first && !addrs.contains(&addr) {
                addrs.push(addr)
            }
            if addrs.len() == 3 {
                break;
            }
        }
        let _ = tx.send(addrs);
    });
    rx.recv_timeout(Duration::from_millis(1500))
        .unwrap_or_default()
}

fn client(host: &str, addr: Option<SocketAddr>) -> Result<Client> {
    let mut headers = header::HeaderMap::new();
    if host == BUNDLES {
        headers.insert("X-Requested-With", "this_is_header_value".parse()?);
    }
    let mut b = Client::builder()
        .default_headers(headers)
        .user_agent("UnityPlayer/6000.3.12f1 (UnityWebRequest/1.0, libcurl/8.5.0-DEV)")
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(600));
    if let Some(a) = addr {
        b = b.resolve(host, a);
    }
    Ok(b.build()?)
}

#[derive(Default, Clone, Serialize, Deserialize, Debug)]
struct Sample {
    addr: Option<SocketAddr>,
    bps: u64,
    first_ms: u64,
    failures: u32,
}
impl Sample {
    fn score(&self) -> f64 {
        self.bps as f64 / (1.0 + self.first_ms as f64 / 2000.0 + self.failures as f64 * 0.5)
    }
}

fn probe(
    http: &Client,
    addr: Option<SocketAddr>,
    url: &str,
    magic: &[u8],
    j: &Job,
) -> Result<Sample> {
    j.check()?;
    let start = Instant::now();
    let mut r = http
        .get(url)
        .header(header::ACCEPT_ENCODING, "identity")
        .header(header::RANGE, format!("bytes=0-{}", SAMPLE - 1))
        .timeout(Duration::from_secs(6))
        .send()?
        .error_for_status()?;
    if let Some(a) = addr {
        ensure!(r.remote_addr() == Some(a), "节点未生效")
    }
    ensure!(matches!(r.status().as_u16(), 200 | 206), "测速响应无效");
    let mut buf = [0; 16384];
    r.read_exact(&mut buf[..magic.len()])?;
    ensure!(buf.starts_with(magic), "测速资源无效");
    let first_ms = start.elapsed().as_millis() as u64;
    let body = Instant::now();
    let mut bytes = magic.len() as u64;
    let mut limited = r.take(SAMPLE - bytes);
    while bytes < SAMPLE {
        j.check()?;
        let n = limited.read(&mut buf)?;
        if n == 0 {
            break;
        }
        bytes += n as u64;
    }
    ensure!(bytes >= 64 * 1024, "测速样本过小");
    Ok(Sample {
        addr,
        first_ms,
        bps: (bytes as f64 / body.elapsed().as_secs_f64().max(0.001)) as u64,
        failures: 0,
    })
}

#[derive(Serialize, Deserialize)]
struct History {
    at: u64,
    chosen: Option<SocketAddr>,
    samples: Vec<Sample>,
}
struct State {
    active: usize,
    samples: Vec<Sample>,
    switches: usize,
    since: Instant,
    bytes: u64,
    peak: u64,
    slow: u8,
}
impl State {
    fn switch(&mut self, failed: bool) {
        let current = self.active;
        let s = &mut self.samples[current];
        s.failures = s.failures.saturating_add(u32::from(failed));
        if self.switches >= self.samples.len() || self.samples.len() < 2 {
            self.active = 0;
            return;
        }
        let next = self
            .samples
            .iter()
            .enumerate()
            .filter(|(i, s)| *i != current && (*i == 0 || s.bps > 0))
            .max_by(|(_, a), (_, b)| a.score().total_cmp(&b.score()))
            .map_or(0, |(i, _)| i);
        self.active = next;
        self.switches += 1;
        self.bytes = 0;
        self.since = Instant::now();
        self.slow = 0;
        self.peak = 0;
    }
}

pub(crate) struct Routes {
    clients: Vec<Client>,
    state: Mutex<State>,
    cache: Option<PathBuf>,
    fresh: bool,
}
impl Routes {
    pub fn single(http: Client) -> Self {
        Self {
            clients: vec![http],
            cache: None,
            fresh: false,
            state: Mutex::new(State {
                active: 0,
                samples: vec![Sample::default()],
                switches: 0,
                since: Instant::now(),
                bytes: 0,
                peak: 0,
                slow: 0,
            }),
        }
    }
    pub fn new(root: &Path, host: &'static str, enabled: bool) -> Result<Self> {
        ensure!(matches!(host, BUNDLES | TEXT), "未知资源域名");
        let mut routes = Self::single(client(host, None)?);
        if !enabled {
            return Ok(routes);
        }
        let path = root.join(format!("cache/routes-{host}.json"));
        let history = fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice::<History>(&b).ok())
            .filter(|h| (stamp() as u64).checked_sub(h.at).is_some_and(|t| t < TTL));
        let state = routes.state.get_mut().unwrap();
        for a in alternatives(host) {
            if let Ok(c) = client(host, Some(a)) {
                routes.clients.push(c);
                state.samples.push(Sample {
                    addr: Some(a),
                    ..Default::default()
                });
            }
        }
        if routes.clients.len() > 1 {
            routes.cache = Some(path);
            if let Some(h) = history {
                if state.samples.len() == h.samples.len()
                    && state
                        .samples
                        .iter()
                        .zip(&h.samples)
                        .all(|(a, b)| a.addr == b.addr)
                {
                    if let Some(i) = h
                        .samples
                        .iter()
                        .position(|s| s.addr == h.chosen && s.bps > 0)
                    {
                        routes.fresh = true;
                        state.active = i;
                        state.samples = h.samples;
                    }
                }
            }
        }
        Ok(routes)
    }

    /// Delay the real sample until there is work. No probe on a cache hit.
    pub fn select(&mut self, url: &str, magic: &[u8], j: &Job) -> Result<()> {
        if self.fresh || self.clients.len() == 1 {
            return j.check();
        }
        j.set("比较资源节点的实际下载速度", 2);
        let state = self.state.get_mut().unwrap();
        std::thread::scope(|scope| {
            for (http, slot) in self.clients.iter().zip(&mut state.samples) {
                scope.spawn(move || match probe(http, slot.addr, url, magic, j) {
                    Ok(sample) => *slot = sample,
                    Err(_) => slot.failures = slot.failures.saturating_add(1),
                });
            }
        });
        j.check()?;
        state.active = 0;
        for (i, s) in state.samples.iter().enumerate().skip(1) {
            if s.score() > state.samples[state.active].score() * 1.1 {
                state.active = i
            }
        }
        state.since = Instant::now();
        self.save();
        Ok(())
    }
    fn save(&self) {
        if let Some(path) = &self.cache {
            let s = self.state.lock().unwrap();
            let _ = save(
                path,
                &History {
                    at: stamp() as u64,
                    chosen: s.samples[s.active].addr,
                    samples: s.samples.clone(),
                },
            );
        }
    }
    pub fn current(&self) -> (usize, &Client) {
        let i = self.state.lock().unwrap().active;
        (i, &self.clients[i])
    }
    pub fn default_client(&self) -> &Client {
        &self.clients[0]
    }
    pub fn failed(&self, index: usize) {
        if self.clients.len() < 2 {
            return;
        }
        let mut s = self.state.lock().unwrap();
        if index == s.active {
            s.switch(true);
            drop(s);
            self.save();
        }
    }
    pub fn received(&self, index: usize, n: usize) {
        if self.clients.len() < 2 {
            return;
        }
        let mut s = self.state.lock().unwrap();
        if s.active != index {
            return;
        }
        s.bytes += n as u64;
        let dt = s.since.elapsed().as_secs_f64();
        if dt >= 5.0 {
            let speed = (s.bytes as f64 / dt) as u64;
            s.bytes = 0;
            s.since = Instant::now();
            s.peak = s.peak.max(speed);
            s.slow = if speed < s.peak / 2 { s.slow + 1 } else { 0 };
            if s.slow >= 2 && s.switches < self.clients.len() {
                s.switch(false);
                drop(s);
                self.save();
            }
        }
    }
    pub fn summary(&self) -> Value {
        let s = self.state.lock().unwrap();
        json!({"address":s.samples[s.active].addr,"switches":s.switches,"cached":self.fresh,
            "candidates":s.samples})
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_legacy_download_mappings_get_extra_candidates() {
        let tagged=format!("127.0.0.1 localhost\n# START-OF-LLC-BABEL-CF\n1.1.1.1 {BUNDLES}\n# END-OF-LLC-BABEL-CF");
        assert_eq!(managed(&tagged, BUNDLES), Some("1.1.1.1".parse().unwrap()));
        assert_eq!(managed(&tagged, TEXT), None);
        assert_eq!(
            managed(&format!("{tagged}\n2.2.2.2 {BUNDLES}"), BUNDLES),
            None
        );
        assert_eq!(managed(&format!("1.1.1.1 {BUNDLES}"), BUNDLES), None);
        for s in [
            "::1",
            "127.0.0.1",
            "192.168.0.2",
            "::ffff:10.0.0.1",
            "169.254.1.1",
            "224.0.0.1",
            "fc00::1",
        ] {
            assert!(!public(s.parse().unwrap()));
        }
    }
    #[test]
    fn slow_or_failed_route_returns_to_default() {
        let client = Client::builder().no_proxy().build().unwrap();
        let mut r = Routes::single(client.clone());
        r.clients.push(client);
        let s = r.state.get_mut().unwrap();
        s.samples[0].bps = 100;
        s.samples.push(Sample {
            addr: Some("1.1.1.1:443".parse().unwrap()),
            bps: 200,
            ..Default::default()
        });
        s.active = 1;
        s.peak = 1000;
        for _ in 0..2 {
            r.state.get_mut().unwrap().since = Instant::now() - Duration::from_secs(6);
            r.received(1, 32);
        }
        assert_eq!(r.current().0, 0);
        r.failed(0);
        assert_eq!(r.current().0, 1);
        r.failed(1);
        assert_eq!(r.current().0, 0);
    }
}
