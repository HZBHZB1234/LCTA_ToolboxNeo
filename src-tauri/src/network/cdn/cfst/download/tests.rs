use super::*;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

#[test]
fn windowed_rate_uses_the_legacy_scale_and_decays_on_stalls() {
    let mut meter = Meter::default();
    meter.record(Duration::ZERO, 1024 * 1024);
    meter.record(WINDOW, 2 * 1024 * 1024);
    meter.record(WINDOW * 2, 0);
    let expected = 24.0 * (1.0 + 2.0 / 31.0) * (1.0 - 2.0 / 31.0);
    assert!((meter.finish(WINDOW * 3).unwrap() - expected).abs() < 1e-9);

    let mut short = Meter::default();
    short.record(Duration::ZERO, 256 * 1024);
    assert_eq!(short.finish(Duration::from_millis(25)), Some(12.0));
    let mut tiny = Meter::default();
    tiny.record(Duration::ZERO, 512);
    assert!(tiny.finish(WINDOW).is_none());
}

#[tokio::test]
async fn redirects_keep_tls_and_one_edge() {
    let addr: SocketAddr = "104.16.1.1:443".parse().unwrap();
    for source in SOURCES {
        let url = Url::parse(source).unwrap();
        assert!(allowed(&url));
        let mut addrs = Edge(addr)
            .resolve(url.domain().unwrap().parse().unwrap())
            .await
            .unwrap();
        assert_eq!(addrs.next(), Some(addr));
        assert_eq!(addrs.next(), None);
    }
    for forbidden in [
        "http://example.org/redirect",
        "https://example.org:8443/file",
        "https://127.0.0.1/",
        "https://[::1]/file",
        "https://user@example.org/",
    ] {
        assert!(!allowed(&Url::parse(forbidden).unwrap()));
    }
}

// Use fake host names and a loopback-only resolver. No public address, system
// proxy, local hosts file or external speed-test service is used.
#[tokio::test]
async fn rejected_primary_uses_the_same_peer_for_fallback() {
    let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = server.local_addr().unwrap();
    let http = Client::builder()
        .no_proxy()
        .dns_resolver(Arc::new(Edge(addr)))
        .build()
        .unwrap();
    let urls = ["http://primary.test/data", "http://fallback.test/data"];
    let fixture = async {
        for (host, status) in [
            ("primary.test", "403 Forbidden"),
            ("fallback.test", "200 OK"),
        ] {
            let (mut conn, _) = server.accept().await.unwrap();
            let mut request = Vec::new();
            while !request.ends_with(b"\r\n\r\n") {
                request.push(conn.read_u8().await.unwrap());
                assert!(request.len() < 4096);
            }
            let headers = String::from_utf8(request).unwrap().to_ascii_lowercase();
            assert!(headers.contains(&format!("host: {host}\r\n")));
            assert!(headers.contains("accept-encoding: identity"));
            let len = if status.starts_with("200") {
                128 * 1024
            } else {
                0
            };
            let reply = format!("HTTP/1.1 {status}\r\nConnection: close\r\nContent-Type: application/octet-stream\r\nContent-Length: {len}\r\n\r\n");
            conn.write_all(reply.as_bytes()).await.unwrap();
            conn.write_all(&vec![0; len]).await.unwrap();
        }
    };
    let deadline = Instant::now() + BUDGET;
    let speed = timeout_at(deadline, async {
        tokio::join!(transfer(&http, addr, urls, deadline), fixture).0
    })
    .await
    .unwrap();
    assert!(speed.is_some_and(|v| v > 0.0));
}

#[tokio::test]
async fn html_tiny_files_and_unexpected_peers_are_rejected() {
    let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = server.local_addr().unwrap();
    let http = Client::builder().no_proxy().build().unwrap();
    for (ty, len, expected) in [
        ("text/html; charset=UTF-8", MIN_BYTES, false),
        ("application/json", MIN_BYTES, false),
        ("application/octet-stream", 4096, false),
        ("application/octet-stream", MIN_BYTES, true),
    ] {
        let server_reply = async {
            let (mut conn, _) = server.accept().await.unwrap();
            let mut req = [0; 4096];
            conn.read(&mut req).await.unwrap();
            let head = format!("HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: {ty}\r\nContent-Length: {len}\r\n\r\n");
            conn.write_all(head.as_bytes()).await.unwrap();
        };
        let request = http.get(format!("http://{addr}/")).send();
        let (response, _) = tokio::join!(request, server_reply);
        let response = response.unwrap();
        assert_eq!(usable(&response, addr), expected);
        assert!(!usable(&response, "127.0.0.1:1".parse().unwrap()));
    }
}
