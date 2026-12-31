use super::*;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::os::windows::process::CommandExt;

/// Use a child so that setting a proxy cannot affect other tests. A CONNECT to
/// this loopback fixture must keep the hostname and never trigger a CDN probe.
#[test]
fn resource_clients_follow_proxy() -> Result<()> {
    const FLAG: &str = "NEO_TEST_LOCAL_PROXY";
    if std::env::var_os(FLAG).is_some() {
        for (bundles, domain) in [
            (true, "download.limbuscompanycdn.org"),
            (false, "downloadcommon.limbuscompanycdn.org"),
        ] {
            let result = resource_client(bundles)?
                .get(format!("https://{domain}/test"))
                .timeout(Duration::from_secs(3))
                .send();
            ensure!(result.is_err(), "fixture should reject CONNECT");
        }
        return Ok(());
    }
    let server = TcpListener::bind("127.0.0.1:0")?;
    server.set_nonblocking(true)?;
    let proxy = format!("http://{}", server.local_addr()?);
    let mut child = Command::new(std::env::current_exe()?)
        .args([
            "--exact",
            "network::resource_tests::resource_clients_follow_proxy",
        ])
        .env(FLAG, "1")
        .env("HTTPS_PROXY", proxy)
        .env_remove("NO_PROXY")
        .env_remove("ALL_PROXY")
        .creation_flags(0x08000000)
        .spawn()?;
    let mut requests = vec![];
    let start = std::time::Instant::now();
    let status = loop {
        if let Some(exit) = child.try_wait()? {
            break exit;
        }
        if start.elapsed() > Duration::from_secs(30) {
            let _ = child.kill();
            let _ = child.wait();
            bail!("代理测试超时")
        }
        if let Ok((mut stream, _)) = server.accept() {
            stream.set_read_timeout(Some(Duration::from_secs(3)))?;
            let mut buf = [0; 2048];
            let len = stream.read(&mut buf)?;
            requests.push(
                String::from_utf8_lossy(&buf[..len])
                    .lines()
                    .next()
                    .unwrap_or("")
                    .to_owned(),
            );
            let _ = stream.write_all(
                b"HTTP/1.1 502 Bad Gateway\r\nConnection: close\r\nContent-Length: 0\r\n\r\n",
            );
        } else {
            std::thread::sleep(Duration::from_millis(10))
        }
    };
    ensure!(status.success(), "代理测试子进程退出异常");
    assert_eq!(
        requests,
        [
            "CONNECT download.limbuscompanycdn.org:443 HTTP/1.1",
            "CONNECT downloadcommon.limbuscompanycdn.org:443 HTTP/1.1"
        ]
    );
    Ok(())
}
