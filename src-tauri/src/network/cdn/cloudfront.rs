//! Fixed game endpoints only. Keep HTTPS name and certificate verification
//! while comparing DNS answers. These connections are never used for preload.
use super::*;
use std::{io::Read, net::SocketAddr};
use windows_sys::Win32::NetworkManagement::Dns::*;

fn system(host: &str) -> Vec<Ipv4Addr> {
    use std::ptr::null_mut;
    let name: Vec<_> = host.encode_utf16().chain([0]).collect();
    let mut head = null_mut();
    let mut result = Vec::new();
    // SAFETY: the string is NUL-terminated and the DNS record list is freed once.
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
            while let Some(r) = next.as_ref() {
                if r.wType == DNS_TYPE_A && r.wDataLength == 4 && r.Flags.DW & 3 == 1 {
                    result.push(Ipv4Addr::from(r.Data.A.IpAddress.to_ne_bytes()));
                }
                next = r.pNext;
            }
        }
        if !head.is_null() {
            DnsFree(head.cast(), DnsFreeRecordList)
        }
    }
    result
}
fn doh(service: &str, host: &str) -> Result<Vec<Ipv4Addr>> {
    let mut data = Vec::new();
    Client::builder()
        .timeout(Duration::from_secs(3))
        .build()?
        .get(format!("{service}?name={host}&type=A"))
        .header("Accept", "application/dns-json")
        .send()?
        .error_for_status()?
        .take(65536)
        .read_to_end(&mut data)?;
    let v: Value = serde_json::from_slice(&data)?;
    Ok(v["Answer"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|a| a["type"] == 1)
        .filter_map(|a| a["data"].as_str()?.parse().ok())
        .collect())
}
fn candidates(host: &'static str, deadline: Instant, j: &Job) -> Result<Vec<Ipv4Addr>> {
    let (tx, rx) = std::sync::mpsc::channel();
    for service in [
        "",
        "https://dns.alidns.com/resolve",
        "https://doh.pub/dns-query",
    ] {
        let tx = tx.clone();
        std::thread::spawn(move || {
            let answers = if service.is_empty() {
                system(host)
            } else {
                doh(service, host).unwrap_or_default()
            };
            let _ = tx.send(answers);
        });
    }
    drop(tx);
    let until = deadline.min(Instant::now() + Duration::from_secs(3));
    let mut ips = Vec::new();
    while Instant::now() < until {
        j.check()?;
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(batch) => {
                for ip in batch {
                    if public(ip) && !ips.contains(&ip) {
                        ips.push(ip)
                    }
                    if ips.len() == 24 {
                        return Ok(ips);
                    }
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            Err(_) => {}
        }
    }
    Ok(ips)
}

fn valid(host: &str, status: u16, gateway: bool, body: &[u8]) -> bool {
    if host == APIS[0] {
        return (200..500).contains(&status) && gateway;
    }
    host == APIS[1]
        && status == 200
        && body.len() <= 32768
        && std::str::from_utf8(body)
            .is_ok_and(|s| s.contains("latestUpdateDate") && s.contains("noticeDetailList"))
}
fn measure(host: &str, ip: Ipv4Addr, deadline: Instant) -> Result<u64> {
    ensure!(APIS.contains(&host) && public(ip), "域名或地址无效");
    let addr = SocketAddr::from((ip, 443));
    let start = Instant::now();
    ensure!(start < deadline, "测速超时");
    let r = Client::builder()
        .no_proxy()
        .resolve(host, addr)
        .timeout((deadline - start).min(Duration::from_secs(4)))
        .redirect(reqwest::redirect::Policy::none())
        .user_agent("LCTA_CDN/1.0")
        .build()?
        .get(format!("https://{host}/"))
        .send()?;
    ensure!(r.remote_addr() == Some(addr), "连接地址异常");
    let status = r.status().as_u16();
    let gateway = r.headers().contains_key("x-amz-apigw-id");
    let mut body = Vec::new();
    if host == APIS[1] {
        r.take(32769).read_to_end(&mut body)?;
    }
    ensure!(
        valid(host, status, gateway, &body),
        "响应未通过游戏接口检查"
    );
    Ok(start.elapsed().as_micros() as u64)
}
fn rounds(
    host: &str,
    ips: &[Ipv4Addr],
    count: usize,
    deadline: Instant,
    j: &Job,
) -> Result<Vec<Vec<u64>>> {
    let mut times = vec![Vec::new(); ips.len()];
    let tasks: Vec<_> = (0..count).flat_map(|_| 0..ips.len()).collect();
    for batch in tasks.chunks(6) {
        j.check()?;
        if Instant::now() >= deadline {
            break;
        }
        std::thread::scope(|scope| {
            let jobs: Vec<_> = batch
                .iter()
                .map(|&i| (i, scope.spawn(move || measure(host, ips[i], deadline))))
                .collect();
            for (i, job) in jobs {
                if let Ok(Ok(v)) = job.join() {
                    times[i].push(v)
                }
            }
        });
    }
    j.check()?;
    Ok(times)
}
fn rank(mut samples: Vec<u64>) -> Option<(u64, u64, std::cmp::Reverse<usize>)> {
    samples.sort_unstable();
    let median = match samples.as_slice() {
        [left, right] => (left + right) / 2,
        [_, mid, _] => *mid,
        _ => return None,
    };
    Some((median, *samples.last()?, std::cmp::Reverse(samples.len())))
}
pub(super) fn best(host: &'static str, deadline: Instant, j: &Job) -> Result<Pick> {
    let ips = candidates(host, deadline, j)?;
    ensure!(!ips.is_empty(), "DNS 无可用地址");
    let first = rounds(host, &ips, 1, deadline, j)?;
    let mut sorted: Vec<_> = ips
        .into_iter()
        .zip(first)
        .filter_map(|(ip, t)| Some((*t.first()?, ip)))
        .collect();
    sorted.sort_unstable();
    let finalists: Vec<_> = sorted.iter().take(5).map(|(_, ip)| *ip).collect();
    let times = rounds(host, &finalists, 3, deadline, j)?;
    let ((median, _, _), ip) = finalists
        .into_iter()
        .zip(times)
        .filter_map(|(ip, t)| Some((rank(t)?, ip)))
        .min()
        .context("无节点通过多轮验证")?;
    Ok(Pick {
        ip,
        ms: median as f64 / 1000.,
        speed: None,
        loss: None,
        at: stamp() as u64,
    })
}

#[test]
fn qualification_and_business_checks() {
    assert!(rank(vec![10]).is_none());
    assert_eq!(rank(vec![8, 5]).unwrap().0, 6);
    assert!(rank(vec![3, 2, 1]) < rank(vec![1, 2, 9]));
    assert!(valid(APIS[0], 403, true, b""));
    assert!(!valid(APIS[0], 200, false, b""));
    assert!(!valid(
        APIS[1],
        403,
        true,
        b"latestUpdateDate noticeDetailList"
    ));
    assert!(valid(
        APIS[1],
        200,
        false,
        b"latestUpdateDate noticeDetailList"
    ));
}
