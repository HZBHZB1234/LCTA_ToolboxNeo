//! Direct, serial HTTPS throughput measurements. DNS overrides only live on
//! the client for one candidate. The URL still supplies Host, SNI and TLS name.
use super::cloudflare;
use reqwest::{
    dns::{Addrs, Name, Resolve, Resolving},
    header::{ACCEPT_ENCODING, CONTENT_TYPE},
    redirect::Policy,
    Client, Response, StatusCode, Url,
};
use std::{
    net::{Ipv4Addr, SocketAddr},
    sync::Arc,
    time::Duration,
};
use tokio::time::{timeout_at, Instant};

#[cfg(test)]
mod tests;

const SOURCES: [&str; 2] = [
    "https://cf.xiu2.xyz/url",
    "https://speed.cloudflare.com/__down?bytes=100000000",
];
const BUDGET: Duration = Duration::from_secs(5);
const WINDOW: Duration = Duration::from_millis(50);
const MIN_BYTES: u64 = 64 * 1024;

struct Edge(SocketAddr);

impl Resolve for Edge {
    fn resolve(&self, _: Name) -> Resolving {
        let addr = self.0;
        Box::pin(async move { Ok(Box::new(std::iter::once(addr)) as Addrs) })
    }
}

// Literal addresses would bypass the resolver, allowing a redirect to change
// the measured peer. Keep every hop on HTTPS and the same port.
fn allowed(url: &Url) -> bool {
    url.scheme() == "https"
        && url.port_or_known_default() == Some(443)
        && url.domain().is_some()
        && url.username().is_empty()
        && url.password().is_none()
}

fn client(addr: SocketAddr) -> reqwest::Result<Client> {
    Client::builder()
        .no_proxy()
        .https_only(true)
        .no_gzip()
        .no_brotli()
        .referer(false)
        .user_agent("LCTA-CDN/1.0")
        .dns_resolver(Arc::new(Edge(addr)))
        .redirect(Policy::custom(|attempt| {
            if attempt.previous().len() <= 10 && allowed(attempt.url()) {
                attempt.follow()
            } else {
                attempt.stop()
            }
        }))
        .build()
}

fn usable(response: &Response, addr: SocketAddr) -> bool {
    response.status() == StatusCode::OK
        && response.remote_addr() == Some(addr)
        && response.content_length().is_none_or(|len| len >= MIN_BYTES)
        && !response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|ty| {
                let mime = ty.split(';').next().unwrap_or("").trim();
                mime.eq_ignore_ascii_case("text/html")
                    || mime.eq_ignore_ascii_case("application/json")
            })
}

#[derive(Default)]
struct Meter {
    total: u64,
    pending: u64,
    elapsed: Duration,
    average: f64,
}

impl Meter {
    fn record(&mut self, elapsed: Duration, bytes: usize) {
        while elapsed >= self.elapsed + WINDOW {
            // The legacy speed column uses an EWMA with a 30-sample span.
            let current = self.pending as f64;
            self.average = if self.average == 0.0 {
                current
            } else {
                self.average + (current - self.average) * (2.0 / 31.0)
            };
            self.pending = 0;
            self.elapsed += WINDOW;
        }
        self.total += bytes as u64;
        self.pending += bytes as u64;
    }

    fn finish(mut self, elapsed: Duration) -> Option<f64> {
        self.record(elapsed, 0);
        if self.total < MIN_BYTES || elapsed.is_zero() {
            return None;
        }
        // Preserve the previous 120/100 scale and binary MB unit so new
        // scores are comparable to the cached CSV results. A short transfer
        // can finish before the first full window.
        let rate = if self.elapsed.is_zero() {
            self.total as f64 / elapsed.as_secs_f64()
        } else {
            self.average / WINDOW.as_secs_f64()
        };
        let speed = rate * 1.2 / 1_048_576.0;
        (speed.is_finite() && speed > 0.0).then_some(speed)
    }
}

async fn read(mut response: Response, deadline: Instant) -> Option<f64> {
    let start = Instant::now();
    let mut meter = Meter::default();
    while Instant::now() < deadline {
        match timeout_at(deadline, response.chunk()).await {
            Ok(Ok(Some(chunk))) => meter.record(start.elapsed(), chunk.len()),
            Ok(Ok(None)) | Err(_) => break,
            Ok(Err(_)) => return None,
        }
    }
    meter.finish(start.elapsed())
}

pub(super) async fn measure(ip: Ipv4Addr) -> Option<f64> {
    if !cloudflare(ip) {
        return None;
    }
    let addr = SocketAddr::from((ip, 443));
    let http = client(addr).ok()?;
    transfer(&http, addr, SOURCES, Instant::now() + BUDGET).await
}

async fn transfer(
    http: &Client,
    addr: SocketAddr,
    sources: [&str; 2],
    deadline: Instant,
) -> Option<f64> {
    for url in sources {
        if Instant::now() >= deadline {
            break;
        }
        let request = http.get(url).header(ACCEPT_ENCODING, "identity").send();
        let Ok(Ok(response)) = timeout_at(deadline, request).await else {
            continue;
        };
        if !usable(&response, addr) {
            continue;
        }
        if let Some(speed) = read(response, deadline).await {
            return Some(speed);
        }
    }
    None
}
