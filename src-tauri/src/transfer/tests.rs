use super::*;
use std::net::TcpListener;

#[test]
fn resumes() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let server = std::net::TcpListener::bind("127.0.0.1:0")?;
    let url = format!("http://{}/bundle", server.local_addr()?);
    let worker = std::thread::spawn(move || {
        for i in 0..2 {
            let (mut s, _) = server.accept().unwrap();
            let mut b = [0; 4096];
            let n = s.read(&mut b).unwrap();
            if i == 0 {
                write!(s,"HTTP/1.1 200 OK\r\nContent-Length: 8\r\nETag: \"v1\"\r\nConnection: close\r\n\r\nabcd").unwrap()
            } else {
                assert!(String::from_utf8_lossy(&b[..n]).contains("bytes=4-"));
                write!(s,"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 4-7/8\r\nETag: \"v1\"\r\nContent-Length: 4\r\nConnection: close\r\n\r\nefgh").unwrap()
            }
        }
    });
    let f = temp.path().join("out");
    get(
        temp.path(),
        &Client::builder().no_proxy().build()?,
        &url,
        &f,
        &Job::default(),
        true,
    )?;
    worker.join().unwrap();
    assert_eq!(fs::read(f)?, b"abcdefgh");
    Ok(())
}

#[test]
fn split_validates_and_reassembles_or_resumes() -> Result<()> {
    for changed in [false, true] {
        let server = TcpListener::bind("127.0.0.1:0")?;
        let url = format!("http://{}/bundle", server.local_addr()?);
        let cut = SPLIT_AT / 2 + 2048;
        // Catalog estimate deliberately differs from the authoritative total.
        let total = 2 * cut + 9;
        let worker = std::thread::spawn(move || -> Result<()> {
            for attempt in 0..if changed { 3 } else { 2 } {
                let (mut s, _) = server.accept()?;
                let mut buf = [0; 4096];
                let n = s.read(&mut buf)?;
                let headers = String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase();
                if attempt == 0 {
                    assert!(headers.contains(&format!("range: bytes=0-{}\r\n", cut - 1)));
                    write!(s,"HTTP/1.1 206 Partial Content\r\nETag: \"v1\"\r\nContent-Range: bytes 0-{}/{total}\r\nContent-Length: {cut}\r\nConnection: close\r\n\r\n",cut-1)?;
                    std::io::copy(&mut std::io::repeat(b'a').take(cut), &mut s)?;
                } else {
                    assert!(headers.contains(&format!("range: bytes={cut}-\r\n")));
                    assert!(headers.contains("if-range: \"v1\""));
                    if attempt == 2 {
                        write!(s,"HTTP/1.1 200 OK\r\nETag: \"v2\"\r\nContent-Length: 3\r\nConnection: close\r\n\r\nnew")?;
                    } else {
                        let tag = if changed { "v2" } else { "v1" };
                        write!(s,"HTTP/1.1 206 Partial Content\r\nETag: \"{tag}\"\r\nContent-Range: bytes {cut}-{}/{total}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",total-1,total-cut)?;
                        if !changed {
                            std::io::copy(&mut std::io::repeat(b'b').take(total - cut), &mut s)?;
                        }
                    }
                }
            }
            Ok(())
        });
        let tmp = tempfile::tempdir()?;
        let limit = Limit::new();
        let routes = Routes::single(
            Client::builder()
                .no_proxy()
                .timeout(Duration::from_secs(6))
                .build()?,
        );
        let out = tmp.path().join("out");
        resource(
            tmp.path(),
            &routes,
            &url,
            &out,
            &Job::default(),
            Some(&limit),
            Some(2 * cut),
        )?;
        worker.join().unwrap()?;
        let data = fs::read(out)?;
        assert_eq!(limit.summary()["peak"], 2);
        if changed {
            assert_eq!(data, b"new");
            assert_eq!(limit.summary()["retries"], 1);
        } else {
            assert_eq!(data.len() as u64, total);
            assert!(data[..cut as usize].iter().all(|&v| v == b'a'));
            assert!(data[cut as usize..].iter().all(|&v| v == b'b'));
            assert_eq!(limit.summary()["splits"], 1);
        }
        assert_eq!(fs::read_dir(tmp.path().join("cache/partial"))?.count(), 0);
    }
    Ok(())
}

#[test]
fn ignored_range_is_a_single_full_response() -> Result<()> {
    let server = TcpListener::bind("127.0.0.1:0")?;
    let url = format!("http://{}/bundle", server.local_addr()?);
    let worker = std::thread::spawn(move || {
        let (mut s, _) = server.accept().unwrap();
        let mut buf = [0; 4096];
        let n = s.read(&mut buf).unwrap();
        assert!(String::from_utf8_lossy(&buf[..n])
            .to_ascii_lowercase()
            .contains("range: bytes=0-"));
        write!(
            s,
            "HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nwhole"
        )
        .unwrap();
    });
    let tmp = tempfile::tempdir()?;
    let routes = Routes::single(Client::builder().no_proxy().build()?);
    let out = tmp.path().join("bundle");
    let limit = Limit::new();
    resource(
        tmp.path(),
        &routes,
        &url,
        &out,
        &Job::default(),
        Some(&limit),
        Some(50 << 20),
    )?;
    worker.join().unwrap();
    assert_eq!(&fs::read(out)?, b"whole");
    assert_eq!(limit.summary()["splits"], 0);
    Ok(())
}
