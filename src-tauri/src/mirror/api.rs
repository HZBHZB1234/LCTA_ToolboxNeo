use super::*;
use reqwest::blocking::{Client, Response};
use std::io::Read;

#[derive(Debug)]
pub struct Fault {
    pub code: String,
    pub id: String,
}
impl std::fmt::Display for Fault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = match self.code.as_str() {
            "UNAUTHENTICATED" | "INVALID_CREDENTIALS" => "登录状态已失效，请用原绑定方式重新登录",
            "ACCOUNT_NAME_TAKEN" | "ACCOUNT_NAME_EXISTS" => "账号名已被使用",
            "BINDING_TOKEN_EXPIRED" | "CHALLENGE_EXPIRED" => "验证已过期，请重新验证游戏身份",
            "VALIDATION_FAILED" => "请检查输入内容后重试",
            "SESSION_EXPIRED" | "SESSION_REQUIRED" => "请更新游戏认证",
            "BINDING_REQUIRED" => "需要先绑定游戏账号",
            "BINDING_CONFLICT" => "请使用首次绑定的游戏账号和登录方式",
            "SESSION_PROOF_REQUIRED" => "需要重新验证操作",
            "UID_PROOF_UNAVAILABLE" | "FEATURE_NOT_AVAILABLE" => "服务暂未开放此功能",
            "RATE_LIMITED" => "请求过于频繁，请稍后重试",
            "FORBIDDEN" => "当前账号无权执行此操作",
            _ => "镜之种请求失败",
        };
        write!(f, "{s}（{} · {}）", self.code, self.id)
    }
}
impl std::error::Error for Fault {}
pub fn code(err: &anyhow::Error) -> &str {
    err.downcast_ref::<Fault>().map_or("", |v| &v.code)
}
pub fn http() -> Result<Client> {
    Ok(Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(25))
        .user_agent(concat!("LCTA-Neo/", env!("CARGO_PKG_VERSION")))
        .build()?)
}
pub fn bounded(r: Response) -> Result<Zeroizing<Vec<u8>>> {
    let mut buf = Zeroizing::new(vec![]);
    r.take(4_194_305)
        .read_to_end(&mut buf)
        .context("无法读取服务响应")?;
    ensure!(buf.len() <= 4_194_304, "服务响应过大");
    Ok(buf)
}
pub struct Api {
    pub client: Client,
    base: String,
    pub access: Zeroizing<String>,
    pub expiry: u64,
    pub latency: Option<u128>,
    pub invalidate: bool,
    pub providers: Vec<String>,
}
impl Api {
    #[cfg(test)]
    pub fn mock(&mut self, addr: std::net::SocketAddr) {
        assert!(addr.ip().is_loopback());
        self.base = format!("http://{addr}");
        self.client = Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(3))
            .build()
            .unwrap();
    }
    pub fn new() -> Result<Self> {
        Ok(Self {
            client: http()?,
            base: "https://mirror.lcta.top/api/v1".into(),
            access: Zeroizing::default(),
            expiry: 0,
            latency: None,
            invalidate: false,
            providers: vec!["steam".into()],
        })
    }
    pub fn send(&mut self, path: &str, body: Option<Value>, proof: Option<&str>) -> Result<Value> {
        let url = format!("{}{path}", self.base);
        let mut req = if path == "/me" || path == "/capabilities" || path.starts_with("/protocol/")
        {
            self.client.get(url)
        } else {
            self.client.post(url)
        };
        if !self.access.is_empty() && path != "/auth/refresh" {
            req = req.bearer_auth(self.access.as_str())
        }
        if let Some(data) = body {
            req = req.json(&data)
        }
        if let Some(token) = proof {
            req = req.header("X-Session-Proof", token)
        }
        let start = Instant::now();
        self.latency = None;
        let response = req.send().map_err(|e| {
            if e.is_timeout() {
                anyhow!("镜之种请求超时")
            } else {
                anyhow!("无法连接镜之种，请检查网络")
            }
        })?;
        let id = response
            .headers()
            .get("x-request-id")
            .and_then(|s| s.to_str().ok())
            .filter(|s| !s.is_empty() && s.len() <= 160)
            .context("服务缺少请求编号")?
            .to_owned();
        let status = response.status();
        let data: Value =
            serde_json::from_slice(&bounded(response)?).context("服务响应不是有效 JSON")?;
        ensure!(
            data.is_object() && data.get("request_id").is_none_or(|s| s == &id),
            "服务响应编号不一致"
        );
        self.latency = Some(start.elapsed().as_millis());
        if !status.is_success() {
            let code = data["error"]["code"]
                .as_str()
                .filter(|s| {
                    s.len() <= 80
                        && s.bytes()
                            .all(|b| b.is_ascii_uppercase() || b == b'_' || b.is_ascii_digit())
                })
                .map(str::to_owned)
                .unwrap_or_else(|| status.as_u16().to_string());
            return Err(Fault { code, id }.into());
        }
        Ok(data)
    }
    pub fn capabilities(&mut self) -> Result<()> {
        let caps = self.send("/capabilities", None, None)?;
        ensure!(
            required(&caps, "api_contract_version")?.split('.').next() == Some("2"),
            "服务协议不兼容，请更新工具箱"
        );
        let min = required(&caps, "min_client_version")?;
        let required = semver::Version::parse(min)
            .or_else(|_| semver::Version::parse(&format!("{min}.0")))
            .context("服务版本异常")?;
        ensure!(
            semver::Version::parse(env!("CARGO_PKG_VERSION"))? >= required,
            "需要更新工具箱，服务要求客户端 {min} 或更高版本"
        );
        self.providers = vec!["steam".into()];
        for id in ["google", "apple"] {
            if caps["game_auth_providers"]
                .as_array()
                .is_some_and(|list| list.iter().any(|v| v == id))
            {
                self.providers.push(id.into());
            }
        }
        self.invalidate = caps["enabled_routes"]
            .as_array()
            .context("服务能力列表无效")?
            .iter()
            .any(|x| x == "/me/game-session/invalidate");
        Ok(())
    }
    pub fn install(&mut self, store: &store::Store, data: &Value) -> Result<()> {
        let pair = &data["tokens"];
        let access = required(pair, "access_token")?;
        let expiry = pair["expires_in"]
            .as_u64()
            .filter(|n| *n > 0)
            .context("登录有效期缺失")?;
        store.rotate(required(pair, "refresh_token")?)?;
        self.access = Zeroizing::new(access.to_owned());
        self.expiry = now().saturating_add(expiry);
        Ok(())
    }
    pub fn renew(&mut self, store: &store::Store) -> Result<()> {
        let token = store.refresh()?.context("请先登录镜之种")?;
        let data = self.send(
            "/auth/refresh",
            Some(json!({"refresh_token":token.as_str()})),
            None,
        )?;
        self.install(store, &data)
    }
    pub fn forget(&mut self) {
        self.access = Zeroizing::default();
        self.expiry = 0;
    }
}
