use super::*;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use ring::rand::SecureRandom;
use std::{
    collections::HashMap,
    io::{Read, Write},
    net::{Ipv4Addr, Ipv6Addr, TcpListener, TcpStream},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    thread::{self, JoinHandle},
};

/// 本机浏览器回环页收到的事件。refresh token 只在事件通道里短暂存在，
/// 不进入状态快照、错误文本或磁盘。
pub(super) enum BridgeEvent {
    Token {
        provider: String,
        refresh_token: Zeroizing<String>,
    },
    Cancelled,
}

/// 仅监听 127.0.0.1 / ::1 的临时 HTTP 服务：提供内嵌 Firebase 授权页，
/// 接收页面提交的 refresh token（校验一次性 nonce），不暴露给外网。
pub(super) struct Bridge {
    url: String,
    events: mpsc::Receiver<BridgeEvent>,
    #[cfg(test)]
    tx: mpsc::Sender<BridgeEvent>,
    stop: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
}

impl Bridge {
    fn start(provider: &str, ttl: u64) -> Result<Self> {
        ensure!(matches!(provider, "google" | "apple"), "不支持的授权方式");
        let expires_at = stamp() + u128::from(ttl) * 1000;
        let v4 = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).context("无法启动本机授权页")?;
        let port = v4.local_addr().context("无法读取授权页端口")?.port();
        // 浏览器可能把 localhost 解析到 ::1；同一端口的 IPv6 回环能绑定就一并监听。
        let v6 = TcpListener::bind((Ipv6Addr::LOCALHOST, port)).ok();
        let rng = ring::rand::SystemRandom::new();
        let mut bytes = [0u8; 32];
        rng.fill(&mut bytes)
            .map_err(|_| anyhow!("无法生成授权随机数"))?;
        let nonce = Arc::new(URL_SAFE_NO_PAD.encode(bytes));
        let page = Arc::new(
            include_str!("browser_page.html")
                .replace("__CLIENT__", "LCTA Neo")
                .replace("__PROVIDER__", provider)
                .replace("__EXPIRES_AT__", &expires_at.to_string())
                .replace("__NONCE__", &nonce)
                .into_bytes(),
        );
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let submitted = Arc::new(AtomicBool::new(false));
        let mut threads = Vec::new();
        for listener in std::iter::once(v4).chain(v6) {
            listener.set_nonblocking(true)?;
            let nonce = nonce.clone();
            let page = page.clone();
            let tx = tx.clone();
            let stop = stop.clone();
            let submitted = submitted.clone();
            threads.push(
                thread::Builder::new()
                    .name("mirror-auth-bridge".into())
                    .spawn(move || {
                        accept_loop(listener, nonce, page, tx, submitted, stop);
                    })?,
            );
        }
        Ok(Self {
            url: format!("http://localhost:{port}/"),
            events: rx,
            #[cfg(test)]
            tx,
            stop,
            threads,
        })
    }

    pub(super) fn url(&self) -> &str {
        &self.url
    }

    pub(super) fn try_event(&self) -> Option<BridgeEvent> {
        self.events.try_recv().ok()
    }

    #[cfg(test)]
    pub(super) fn submit_for_test(&self, provider: &str, refresh: &str) {
        let _ = self.tx.send(BridgeEvent::Token {
            provider: provider.into(),
            refresh_token: Zeroizing::new(refresh.into()),
        });
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        for handle in self.threads.drain(..) {
            let _ = handle.join();
        }
    }
}

fn accept_loop(
    listener: TcpListener,
    nonce: Arc<String>,
    page: Arc<Vec<u8>>,
    tx: mpsc::Sender<BridgeEvent>,
    submitted: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
) {
    while !stop.load(Ordering::Acquire) {
        match listener.accept() {
            Ok((stream, _)) => {
                let nonce = nonce.clone();
                let page = page.clone();
                let tx = tx.clone();
                let submitted = submitted.clone();
                let _ = thread::Builder::new()
                    .name("mirror-auth-http".into())
                    .spawn(move || handle_connection(stream, &nonce, &page, &tx, &submitted));
            }
            Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(15));
            }
            Err(_) => break,
        }
    }
}

struct Request {
    method: String,
    path: String,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn read_request(stream: &mut TcpStream) -> Result<Request> {
    let mut buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];
    let header_end = loop {
        ensure!(buf.len() <= 16 * 1024, "请求头过大");
        let n = stream.read(&mut chunk).context("读取授权页请求失败")?;
        ensure!(n > 0, "请求不完整");
        buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = find_bytes(&buf, b"\r\n\r\n") {
            break pos;
        }
    };
    let head = String::from_utf8_lossy(&buf[..header_end]).into_owned();
    let mut lines = head.split("\r\n");
    let mut request_line = lines.next().unwrap_or_default().split_whitespace();
    let method = request_line
        .next()
        .context("请求行缺失")?
        .to_ascii_uppercase();
    let target = request_line.next().context("请求路径缺失")?;
    let path = target.split('?').next().unwrap_or(target).to_owned();
    let mut headers = HashMap::new();
    for line in lines {
        if let Some((key, value)) = line.split_once(':') {
            headers.insert(key.trim().to_ascii_lowercase(), value.trim().to_owned());
        }
    }
    let len = match headers.get("content-length") {
        Some(raw) => raw.parse::<usize>().context("请求长度无效")?,
        None if headers.contains_key("transfer-encoding") => bail!("不支持分块请求"),
        None => 0,
    };
    ensure!(len <= 64 * 1024, "请求体过大");
    let mut body = buf[header_end + 4..].to_vec();
    ensure!(body.len() <= len, "请求体长度不一致");
    while body.len() < len {
        let take = (len - body.len()).min(chunk.len());
        let n = stream
            .read(&mut chunk[..take])
            .context("读取请求体失败")?;
        ensure!(n > 0, "请求体不完整");
        body.extend_from_slice(&chunk[..n]);
    }
    Ok(Request {
        method,
        path,
        headers,
        body,
    })
}

fn same(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let mut diff = a.len() ^ b.len();
    for i in 0..a.len().max(b.len()) {
        diff |= usize::from(a.get(i).copied().unwrap_or(0) ^ b.get(i).copied().unwrap_or(0));
    }
    diff == 0
}

fn respond(stream: &mut TcpStream, status: u16, content_type: &str, body: &[u8]) {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        409 => "Conflict",
        503 => "Service Unavailable",
        _ => "Error",
    };
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream
        .write_all(head.as_bytes())
        .and_then(|_| stream.write_all(body))
        .and_then(|_| stream.flush());
}

fn json_response(stream: &mut TcpStream, status: u16, body: &str) {
    respond(stream, status, "application/json; charset=utf-8", body.as_bytes());
}

fn handle_connection(
    mut stream: TcpStream,
    nonce: &str,
    page: &[u8],
    events: &mpsc::Sender<BridgeEvent>,
    submitted: &AtomicBool,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let Ok(req) = read_request(&mut stream) else {
        json_response(&mut stream, 400, r#"{"ok":false,"error":"invalid_request"}"#);
        return;
    };
    if req.method == "GET" && (req.path == "/" || req.path == "/index.html") {
        respond(&mut stream, 200, "text/html; charset=utf-8", page);
        return;
    }
    if req.method != "POST" || (req.path != "/token" && req.path != "/cancel") {
        json_response(&mut stream, 404, r#"{"ok":false,"error":"not_found"}"#);
        return;
    }
    let header_ok = req
        .headers
        .get("x-bridge-nonce")
        .is_some_and(|value| same(value, nonce));
    if !header_ok {
        json_response(&mut stream, 403, r#"{"ok":false,"error":"bad_nonce"}"#);
        return;
    }
    if req.path == "/cancel" {
        if submitted.swap(true, Ordering::AcqRel) {
            json_response(&mut stream, 409, r#"{"ok":false,"error":"already_submitted"}"#);
            return;
        }
        if events.send(BridgeEvent::Cancelled).is_err() {
            json_response(&mut stream, 503, r#"{"ok":false,"error":"bridge_closed"}"#);
            return;
        }
        json_response(&mut stream, 200, r#"{"ok":true}"#);
        return;
    }
    let Ok(value) = serde_json::from_slice::<Value>(&req.body) else {
        json_response(&mut stream, 400, r#"{"ok":false,"error":"invalid_request"}"#);
        return;
    };
    let body_nonce = value["nonce"].as_str().unwrap_or_default();
    let provider = value["provider"].as_str().unwrap_or_default();
    let refresh = value["refresh_token"].as_str().unwrap_or_default();
    if !same(body_nonce, nonce)
        || !matches!(provider, "google" | "apple")
        || refresh.is_empty()
        || refresh.len() > 4096
    {
        json_response(&mut stream, 400, r#"{"ok":false,"error":"invalid_request"}"#);
        return;
    }
    if submitted.swap(true, Ordering::AcqRel) {
        json_response(&mut stream, 409, r#"{"ok":false,"error":"already_submitted"}"#);
        return;
    }
    let event = BridgeEvent::Token {
        provider: provider.into(),
        refresh_token: Zeroizing::new(refresh.into()),
    };
    if events.send(event).is_err() {
        json_response(&mut stream, 503, r#"{"ok":false,"error":"bridge_closed"}"#);
        return;
    }
    json_response(&mut stream, 200, r#"{"ok":true}"#);
}

pub(super) struct BrowserWait {
    provider: String,
    handle: Zeroizing<String>,
    expires: Instant,
    reauth: bool,
    bridge: Bridge,
}
impl BrowserWait {
    pub(super) fn public_state(&self) -> Value {
        json!({"provider": self.provider})
    }
    pub(super) fn bridge_url(&self) -> &str {
        self.bridge.url()
    }
    #[cfg(test)]
    pub(super) fn submit_for_test(&self, refresh: &str) {
        self.bridge.submit_for_test(&self.provider, refresh);
    }
}

#[cfg(not(test))]
fn open_browser(url: &str) -> Result<()> {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    let target: Vec<u16> = url.encode_utf16().chain([0]).collect();
    let code = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            std::ptr::null(),
            target.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1,
        )
    };
    ensure!(code as isize > 32, "无法打开系统浏览器");
    Ok(())
}

#[cfg(test)]
fn open_browser(_: &str) -> Result<()> {
    Ok(())
}

impl Client {
    pub(super) fn start_browser(&mut self, provider: &str, interrupt: bool) -> Result<()> {
        ensure!(
            matches!(provider, "google" | "apple")
                && self.pending.is_none()
                && self.browser.is_none(),
            "不支持的授权方式或已有授权正在进行"
        );
        if !self.compatible {
            self.capabilities()?;
        }
        ensure!(
            self.api.providers.iter().any(|x| x == provider),
            "当前服务暂未开放此登录方式"
        );
        let reauth = self.signed();
        if reauth {
            ensure!(self.game.provider() == provider, "请使用首次绑定的登录方式");
            self.auth()?;
        }
        if !(reauth && interrupt) {
            ensure!(!steam::processes()?.0, "请退出游戏后再授权");
        }
        let data = self.api.send(
            "/auth/game/start",
            Some(json!({"provider":provider,
            "intent":if reauth{"reauth"}else{"login"}})),
            None,
        )?;
        ensure!(
            required(&data, "provider")? == provider,
            "授权服务响应不一致"
        );
        let ttl = data["expires_in"]
            .as_u64()
            .filter(|n| (1..=600).contains(n))
            .context("授权有效期无效")?;
        data["interval"]
            .as_u64()
            .filter(|n| (1..=60).contains(n))
            .context("授权轮询间隔无效")?;
        let handle = Zeroizing::new(required(&data, "operation")?.to_owned());
        let bridge = Bridge::start(provider, ttl)?;
        let wait = BrowserWait {
            provider: provider.into(),
            handle,
            expires: Instant::now() + Duration::from_secs(ttl),
            reauth,
            bridge,
        };
        let url = wait.bridge_url().to_owned();
        self.browser = Some(wait);
        if let Err(err) = open_browser(&url) {
            let _ = self.cancel_browser();
            return Err(err);
        }
        self.note.clear();
        Ok(())
    }

    pub(super) fn cancel_browser(&mut self) -> Result<()> {
        if let Some(wait) = self.browser.take() {
            let result = self
                .api
                .send(
                    "/auth/game/cancel",
                    Some(json!({"operation":wait.handle.as_str()})),
                    None,
                )
                .context("取消结果未确认，请刷新状态")?;
            ensure!(
                result["status"] == "cancelled",
                "授权结果未确认，请刷新状态"
            );
        }
        Ok(())
    }

    /// 轮询本机回环页收到的事件；只有收到 refresh token 时才向服务端提交一次 complete。
    pub(super) fn poll_browser(&mut self) -> Result<()> {
        let Some(wait) = self.browser.take() else {
            return Ok(());
        };
        if Instant::now() >= wait.expires {
            let _ = self.api.send(
                "/auth/game/cancel",
                Some(json!({"operation":wait.handle.as_str()})),
                None,
            );
            bail!("授权已过期，请重新发起");
        }
        let event = match wait.bridge.try_event() {
            Some(event) => event,
            None => {
                self.browser = Some(wait);
                return Ok(());
            }
        };
        match event {
            BridgeEvent::Cancelled => {
                let _ = self.api.send(
                    "/auth/game/cancel",
                    Some(json!({"operation":wait.handle.as_str()})),
                    None,
                );
                self.note = "已取消授权".into();
                return Ok(());
            }
            BridgeEvent::Token {
                provider,
                refresh_token,
            } => {
                ensure!(
                    provider == wait.provider,
                    "授权结果与本次操作不一致，请刷新状态"
                );
                if wait.reauth {
                    ensure!(
                        self.signed() && self.game.provider() == wait.provider,
                        "登录状态已改变"
                    );
                    self.auth()?;
                }
                let result = self
                    .api
                    .send(
                        "/auth/game/complete",
                        Some(json!({
                            "operation": wait.handle.as_str(),
                            "provider": wait.provider,
                            "refresh_token": refresh_token.as_str()
                        })),
                        None,
                    )
                    .map_err(|e| {
                        if api::code(&e).is_empty() {
                            anyhow!("授权结果未确认，请先刷新账号状态")
                        } else {
                            e
                        }
                    })?;
                match required(&result, "status")? {
                    "register" if !wait.reauth => {
                        self.pending = Some((
                            Zeroizing::new(required(&result, "binding_token")?.to_owned()),
                            required(&result, "masked_game_uid")?.to_owned(),
                        ));
                        self.pending_provider = Some(wait.provider);
                    }
                    "signed_in" if !wait.reauth => self.login(&result)?,
                    "renewed" if wait.reauth => {
                        self.sync()?;
                        self.recovered()?;
                    }
                    "cancelled" => self.note = "已取消授权".into(),
                    "expired" => bail!("授权已过期，请重新发起"),
                    _ => bail!("授权结果与本次操作不一致，请刷新状态"),
                }
            }
        }
        Ok(())
    }

    pub(super) fn renew_game(&mut self, interrupt: bool) -> Result<()> {
        ensure!(self.game.can_renew_now(), "请用原绑定账号重新授权");
        let expected = self.game.auth_provider.clone();
        let expected_uid = self.game.masked_game_uid.clone();
        self.auth()?;
        let proof = self.api.send("/auth/session-proofs", None, None)?;
        ensure!(interrupt || !steam::processes()?.0, "请退出游戏后再续期");
        let result = match self.api.send(
            "/me/game-session/renew",
            None,
            Some(required(&proof["session_proof"], "proof")?),
        ) {
            Err(e) if matches!(api::code(&e), "SESSION_REQUIRED" | "BINDING_CONFLICT") => {
                // A revoked grant should switch the next action to browser sign-in.
                self.game.can_auto_renew = false;
                let _ = self.sync();
                return Err(e.context("游戏授权已失效，请使用原账号重新授权。"));
            }
            other => other?,
        };
        ensure!(result["status"] == "renewed", "更新结果未确认，请刷新状态");
        self.sync()?;
        ensure!(
            self.game.has_binding
                && self.game.status() == "ACTIVE"
                && self.game.auth_provider == expected
                && self.game.masked_game_uid == expected_uid,
            "尚未确认续期结果，请刷新账号状态。"
        );
        self.recovered()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn http(port: u16, raw: &str) -> String {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        stream.write_all(raw.as_bytes()).unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        response
    }

    #[test]
    fn bridge_serves_page_and_accepts_one_token() {
        let bridge = Bridge::start("google", 60).unwrap();
        let url = reqwest::Url::parse(bridge.url()).unwrap();
        let port = url.port().unwrap();
        let page = http(
            port,
            "GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
        );
        assert!(page.starts_with("HTTP/1.1 200 OK"));
        assert!(!page.contains("__NONCE__"));
        assert!(page.contains(r#"data-provider="google""#));
        assert!(page.contains("LCTA Neo"));
        assert!(!page.contains("__EXPIRES_AT__"));
        let marker = "const bridgeNonce = \"";
        let start = page.find(marker).unwrap() + marker.len();
        let end = start + page[start..].find('"').unwrap();
        let nonce = &page[start..end];
        assert!((16..=128).contains(&nonce.len()));
        let body = format!(
            r#"{{"nonce":"{nonce}","provider":"google","refresh_token":"test-refresh"}}"#
        );
        let response = http(
            port,
            &format!(
                "POST /token HTTP/1.1\r\nHost: localhost\r\nX-Bridge-Nonce: {nonce}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            ),
        );
        assert!(response.starts_with("HTTP/1.1 200 OK"));
        match bridge.try_event().unwrap() {
            BridgeEvent::Token {
                provider,
                refresh_token,
            } => {
                assert_eq!(provider, "google");
                assert_eq!(refresh_token.as_str(), "test-refresh");
            }
            BridgeEvent::Cancelled => panic!("unexpected cancel"),
        }
        let duplicate = http(
            port,
            &format!(
                "POST /token HTTP/1.1\r\nHost: localhost\r\nX-Bridge-Nonce: {nonce}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            ),
        );
        assert!(duplicate.starts_with("HTTP/1.1 409"));
        let bad = http(
            port,
            &format!(
                "POST /cancel HTTP/1.1\r\nHost: localhost\r\nX-Bridge-Nonce: wrong\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            ),
        );
        assert!(bad.starts_with("HTTP/1.1 403"));
    }
}
