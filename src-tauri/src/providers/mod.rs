//! Resolve the ordered, explicitly enabled accounts into a job snapshot.
use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};
use std::collections::BTreeMap;
mod models;
use models::Model;
pub use neo_engine::providers::*;
#[cfg(test)]
mod tests;

#[derive(Clone, Serialize, Deserialize, Default, Debug)]
#[serde(default)]
pub struct Price {
    pub input: f64,
    pub output: f64,
    pub currency: String,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
struct Profile {
    id: String,
    kind: String,
    name: String,
    endpoint: String,
    protocol: String,
    workspace: String,
    model: String,
    concurrency: usize,
    rpm: u64,
    tpm: u64,
    timeout: u64,
    reasoning: String,
    prices: BTreeMap<String, Price>,
    favorites: Vec<String>,
    recent: Vec<String>,
    models: Vec<Model>,
    updated: u64,
}
impl Default for Profile {
    fn default() -> Self {
        Self {
            id: String::new(),
            kind: "custom".into(),
            name: String::new(),
            endpoint: String::new(),
            protocol: "openai".into(),
            workspace: String::new(),
            model: String::new(),
            concurrency: 6,
            rpm: 0,
            tpm: 0,
            timeout: 90,
            reasoning: "auto".into(),
            prices: BTreeMap::new(),
            favorites: vec![],
            recent: vec![],
            models: vec![],
            updated: 0,
        }
    }
}
#[derive(Serialize, Deserialize)]
struct Account {
    profile: Profile,
    sealed: String,
}
#[derive(Default, Serialize, Deserialize)]
struct Registry {
    #[serde(default)]
    parallel: bool,
    #[serde(default)]
    fallback: bool,
    #[serde(default)]
    backups: Vec<String>,
    active: String,
    accounts: Vec<Account>,
}
fn path(root: &Path) -> PathBuf {
    root.join("database/providers.json")
}
fn load(root: &Path) -> Result<Registry> {
    let file = path(root);
    if !file.try_exists()? {
        return Ok(Registry::default());
    }
    serde_json::from_slice(&fs::read(file)?)
        .context("供应商配置损坏，请检查 database/providers.json")
}
fn generate_id() -> Result<String> {
    let mut bytes = [0u8; 16];
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut bytes)
        .map_err(|_| anyhow!("无法创建供应商编号"))?;
    Ok(bytes.iter().map(|x| format!("{x:02x}")).collect())
}
fn validate(p: &mut Profile, saving: bool) -> Result<()> {
    p.endpoint = normalize(&p.endpoint)?;
    p.name = p.name.trim().to_owned();
    p.model = p.model.trim().to_owned();
    p.workspace = p.workspace.trim().to_owned();
    ensure!(
        p.name.len() <= 180
            && !p.name.chars().any(char::is_control)
            && (!saving || !p.name.is_empty()),
        "请填写显示名称"
    );
    ensure!(
        matches!(p.protocol.as_str(), "openai" | "anthropic"),
        "接口协议不支持"
    );
    if p.kind != "custom" {
        let entry = preset(&p.kind).context("内置供应商不存在")?;
        ensure!(
            (entry["endpoint"] == p.endpoint
                || entry["regions"]
                    .as_object()
                    .is_some_and(|v| v.values().any(|u| u == &p.endpoint)))
                && entry["protocol"] == p.protocol,
            "内置服务地址不匹配，请改用自定义供应商"
        );
    }
    ensure!(
        p.workspace.is_empty()
            || p.kind == "bailian"
                && p.workspace.len() < 128
                && p.workspace
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'),
        "业务空间 ID 不正确"
    );
    ensure!(!saving || valid_id(&p.model), "请选择模型或手动输入模型 ID");
    ensure!(
        (1..=4096).contains(&p.concurrency)
            && (p.kind != "go" || p.concurrency <= 20)
            && (p.kind != "deepseek" || p.concurrency <= 2000)
            && p.rpm <= 1_000_000
            && p.tpm <= 10_000_000_000
            && (10..=600).contains(&p.timeout),
        "请检查并发、限流和超时。DeepSeek 上限 2000，OpenCode Go 上限 20"
    );
    ensure!(
        matches!(
            p.reasoning.as_str(),
            "auto" | "default" | "off" | "low" | "high"
        ),
        "推理策略无效"
    );
    for (id, r) in &p.prices {
        ensure!(
            valid_id(id)
                && matches!(r.currency.as_str(), "USD" | "CNY" | "quota")
                && (0.0..1e6).contains(&r.input)
                && (0.0..1e6).contains(&r.output),
            "请检查币种和每百万 Token 单价"
        )
    }
    ensure!(
        p.models.len() <= 12000
            && p.models.iter().all(|m| valid_id(&m.id))
            && p.recent.iter().chain(&p.favorites).all(|s| valid_id(s)),
        "模型清单格式错误"
    );
    Ok(())
}
impl Profile {
    fn binding(&self) -> Value {
        json!([
            self.id,
            self.kind,
            self.endpoint,
            self.protocol,
            self.workspace
        ])
    }
    fn seal(&self, secret: &str) -> Result<String> {
        if secret.is_empty() {
            return Ok(String::new());
        }
        ensure!(
            secret.len() <= 16384 && secret.bytes().all(|b| b.is_ascii_graphic()),
            "密钥包含空格或非法字符"
        );
        Ok(STANDARD.encode(crypt(
            &serde_json::to_vec(&json!({"key":secret,"binding":self.binding()}))?,
            true,
        )?))
    }
    fn remember(&mut self) {
        self.recent.retain(|v| *v != self.model);
        self.recent.insert(0, self.model.clone());
        self.recent.truncate(8)
    }
    fn apply(&self, c: &mut Config) {
        c.provider_id = self.id.clone();
        c.account_name = self.name.clone();
        c.provider_kind = self.kind.clone();
        c.protocol = self.protocol.clone();
        c.reasoning = self.reasoning.clone();
        c.workspace = self.workspace.clone();
        c.endpoint = self.endpoint.clone();
        c.model = self.model.clone();
        c.rpm = self.rpm;
        c.tpm = self.tpm;
        c.concurrency = self.concurrency;
        c.timeout = self.timeout;
        let price = self
            .prices
            .get(&self.model)
            .cloned()
            .or_else(|| {
                self.models
                    .iter()
                    .find(|m| m.id == self.model)
                    .and_then(|m| m.price.clone())
            })
            .unwrap_or_default();
        c.currency = if price.currency.is_empty() {
            preset(&self.kind)
                .and_then(|p| p["currency"].as_str())
                .unwrap_or("USD")
                .into()
        } else {
            price.currency
        };
        c.input_rate = price.input;
        c.output_rate = price.output;
    }
}
impl Account {
    fn secret(&self, profile: &Profile) -> Result<String> {
        ensure!(
            self.profile.binding() == profile.binding(),
            "地址、业务空间或协议已变化，请重新填写密钥"
        );
        if self.sealed.is_empty() {
            return Ok(String::new());
        }
        let data: Value = serde_json::from_slice(&crypt(&STANDARD.decode(&self.sealed)?, false)?)?;
        ensure!(
            data["binding"] == profile.binding(),
            "密钥与供应商不匹配，请重新填写"
        );
        Ok(data["key"].as_str().context("密钥数据无效")?.into())
    }
}
impl Registry {
    fn find(&self, id: &str) -> Result<&Account> {
        self.accounts
            .iter()
            .find(|a| a.profile.id == id)
            .context("未找到已添加的供应商")
    }
    fn find_mut(&mut self, id: &str) -> Result<&mut Account> {
        self.accounts
            .iter_mut()
            .find(|a| a.profile.id == id)
            .context("未找到已添加的供应商")
    }
}
pub fn credential(root: &Path, c: &Config) -> Result<String> {
    let book = load(root)?;
    let a = book.find(&c.provider_id)?;
    ensure!(
        a.profile.endpoint == c.endpoint
            && a.profile.protocol == c.protocol
            && a.profile.workspace == c.workspace
            && a.profile.kind == c.provider_kind,
        "服务已变化，请重新选择"
    );
    let key = a.secret(&a.profile)?;
    ensure!(
        a.profile.kind == "custom" || !key.is_empty(),
        "请编辑该供应商，重新填写密钥"
    );
    Ok(key)
}
/// The registry is written atomically before detaching the previous DPAPI envelope.
pub fn effective(root: &Path, c: Config) -> Result<Config> {
    Ok(resolve(root, c)?.0)
}
pub fn snapshot(root: &Path, c: Config) -> Result<(Config, Value)> {
    let (c, book) = resolve(root, c)?;
    Ok((c, public_view(&book)))
}
fn resolve(root: &Path, mut c: Config) -> Result<(Config, Registry)> {
    let file = path(root);
    let legacy = root.join("database/key.bin");
    if !file.exists()
        && (!c.model.trim().is_empty()
            || legacy.is_file()
            || (!c.endpoint.is_empty() && c.endpoint != "https://api.openai.com/v1"))
    {
        let _guard = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(root.join("database/migrate-providers.lock"))?;
        _guard.lock()?;
        if !file.exists() {
            let normalized = normalize(&c.endpoint).unwrap_or_default();
            let template = CATALOG.iter().find(|p| {
                p["endpoint"] == normalized
                    || p["regions"]
                        .as_object()
                        .is_some_and(|v| v.values().any(|u| u == &normalized))
            });
            let mut p = Profile {
                id: "legacy".into(),
                name: template
                    .and_then(|v| v["name"].as_str())
                    .unwrap_or("原有配置")
                    .into(),
                kind: template
                    .and_then(|v| v["id"].as_str())
                    .unwrap_or("custom")
                    .into(),
                endpoint: normalized,
                model: c.model.clone(),
                concurrency: c.concurrency,
                timeout: c.timeout,
                rpm: c.rpm,
                tpm: c.tpm,
                ..Default::default()
            };
            if let Some(t) = template {
                p.protocol = t["protocol"].as_str().unwrap_or("openai").into()
            }
            if !p.model.is_empty() {
                p.remember();
                if c.input_rate > 0. || c.output_rate > 0. {
                    p.prices.insert(
                        p.model.clone(),
                        Price {
                            input: c.input_rate,
                            output: c.output_rate,
                            currency: template
                                .and_then(|v| v["currency"].as_str())
                                .unwrap_or("USD")
                                .into(),
                        },
                    );
                }
            }
            let old = storage::legacy_key(root, &c);
            let sealed = if !p.endpoint.is_empty() {
                old.as_ref()
                    .ok()
                    .and_then(|s| p.seal(s).ok())
                    .unwrap_or_default()
            } else {
                String::new()
            };
            let copied = !sealed.is_empty();
            let book = Registry {
                parallel: false,
                active: p.id.clone(),
                fallback: false,
                backups: vec![],
                accounts: vec![Account { profile: p, sealed }],
            };
            save(&file, &book)?;
            if legacy.exists() && copied {
                fs::create_dir_all(root.join("backups"))?;
                fs::rename(legacy, root.join(format!("backups/key-{}.bin", stamp())))?
            }
        }
    }
    if file.exists() {
        let book = load(root)?;
        if !book.active.is_empty() {
            book.find(&book.active)?.profile.apply(&mut c);
            if book.fallback {
                c.parallel = book.parallel;
                let primary = c.clone();
                for id in &book.backups {
                    if id == &book.active {
                        continue;
                    }
                    let mut alt = primary.clone();
                    book.find(id)?.profile.apply(&mut alt);
                    c.routes.push(alt);
                }
            }
        } else {
            c.model.clear();
            c.endpoint.clear();
            c.input_rate = 0.;
            c.output_rate = 0.;
        }
        return Ok((c, book));
    }
    Ok((c, Registry::default()))
}
#[cfg(test)]
fn view(root: &Path) -> Result<Value> {
    Ok(public_view(&load(root)?))
}
fn public_view(book: &Registry) -> Value {
    let accounts = book
        .accounts
        .iter()
        .map(|a| {
            let mut p = json!(&a.profile);
            p["hasKey"] = json!(!a.sealed.is_empty());
            p
        })
        .collect::<Vec<_>>();
    json!({"parallel":book.parallel,"fallback":book.fallback,"backups":book.backups,"active":book.active,"accounts":accounts,"catalog":&*CATALOG})
}
pub fn execute(root: &Path, c: &Config, args: &Value) -> Result<Value> {
    let op = args["op"].as_str().unwrap_or("");
    let id = args["id"].as_str().unwrap_or("");
    let mut book = load(root)?;
    match op {
        "link" => {
            let site = preset(id).context("无此供应商")?;
            let field = match args["field"].as_str() {
                Some("key") => "key",
                Some("pricing") => "pricing",
                Some("home") => "home",
                _ => bail!("未知链接"),
            };
            let url = site[field].as_str().context("没有可用链接")?;
            ensure!(reqwest::Url::parse(url)?.scheme() == "https", "链接无效");
            Command::new("explorer.exe").arg(url).spawn()?;
            return Ok(json!({}));
        }
        "routing" | "fallback" => {
            // A routing edit is one validated, atomic registry update. Do not
            // activate the primary first and leave stale fallbacks on failure.
            if op == "routing" {
                let p = &book.find(id)?.profile;
                ensure!(valid_id(&p.model), "请先为主线路选择模型");
                book.active = id.to_owned();
            }
            let ids: Vec<String> = serde_json::from_value(args["backups"].clone())?;
            let mut seen = std::collections::HashSet::new();
            for id in &ids {
                ensure!(
                    op != "routing" || id != &book.active,
                    "主线路和备用线路不能使用同一账号"
                );
                let p = &book.find(id)?.profile;
                ensure!(
                    valid_id(&p.model) && seen.insert(id),
                    "备用账号重复或未选择模型"
                );
            }
            if op == "routing" {
                if let Some(updates) = args["settings"].as_array() {
                    for update in updates {
                        let account = update["id"].as_str().context("缺少账号")?;
                        ensure!(
                            account == book.active || ids.iter().any(|v| v == account),
                            "账号未连接"
                        );
                        let p = &mut book.find_mut(account)?.profile;
                        p.model = update["model"]
                            .as_str()
                            .context("请选择模型")?
                            .trim()
                            .to_owned();
                        p.concurrency = usize::try_from(
                            update["concurrency"].as_u64().context("并发必须为正整数")?,
                        )?;
                        validate(p, true)?;
                        p.remember();
                    }
                }
                book.parallel = args["parallel"] == true;
                ensure!(
                    !book.parallel || (args["enabled"] == true && !ids.is_empty()),
                    "并行分流需要至少两个账号"
                );
            }
            book.fallback = args["enabled"] == true;
            if !book.fallback || ids.is_empty() {
                book.parallel = false;
            }
            book.backups = ids;
        }
        "delete" => {
            book.backups.retain(|v| v != id);
            if book.backups.is_empty() {
                book.parallel = false;
            }
            book.find(id)?;
            book.accounts.retain(|a| a.profile.id != id);
            if book.active == id {
                book.active.clear()
            }
        }
        "activate" | "favorite" => {
            let p = &mut book.find_mut(id)?.profile;
            let model = args["model"]
                .as_str()
                .unwrap_or(&p.model)
                .trim()
                .to_string();
            ensure!(valid_id(&model), "请填写模型 ID");
            if op == "favorite" {
                if p.favorites.contains(&model) {
                    p.favorites.retain(|m| *m != model)
                } else {
                    p.favorites.push(model)
                }
            } else {
                p.model = model;
                validate(p, true)?;
                p.remember();
                if book.parallel {
                    // Swapping a worker into the first slot keeps the other
                    // explicitly connected accounts in the same working set.
                    if let Some(pos) = book.backups.iter().position(|v| v == id) {
                        if !book.active.is_empty() {
                            book.backups[pos] = book.active.clone();
                        } else {
                            book.backups.remove(pos);
                        }
                    }
                }
                book.active = id.into()
            }
        }
        "refresh" | "test" => {
            let a = book.find_mut(id)?;
            let p = &a.profile;
            let secret = a.secret(p)?;
            if p.kind != "custom" {
                ensure!(!secret.is_empty(), "请编辑该供应商，重新填写密钥")
            }
            if op == "test" {
                ensure!(args["confirmed"] == true, "翻译测试需要确认用量");
                let mut chosen = c.clone();
                p.apply(&mut chosen);
                return workbench::sample_request(root, &chosen, &secret);
            }
            a.profile.models = models::discover(p, &secret)?;
            a.profile.updated = stamp() as u64;
            let v = json!({"models":a.profile.models,"updated":a.profile.updated});
            save(&path(root), &book)?;
            return Ok(v);
        }
        "save" | "probe" => {
            let mut p: Profile =
                serde_json::from_value(args["profile"].clone()).context("请检查名称及数字设置")?;
            let fresh = p.id.is_empty();
            if fresh {
                p.id = generate_id()?
            }
            validate(&mut p, op == "save")?;
            let supplied = args["secret"].as_str().unwrap_or("").trim();
            let clear = args["clear"] == true;
            let secret = if !supplied.is_empty() {
                supplied.into()
            } else if fresh || clear {
                String::new()
            } else {
                book.find(&p.id)?.secret(&p)?
            };
            if p.kind != "custom" {
                ensure!(!secret.is_empty(), "请填写 API Key")
            }
            let sealed = p.seal(&secret)?;
            if op == "probe" {
                let start = std::time::Instant::now();
                let models = models::discover(&p, &secret)?;
                return Ok(
                    json!({"models":models,"updated":stamp() as u64,"endpoint":p.endpoint,"latency":start.elapsed().as_millis()as u64}),
                );
            }
            if !fresh {
                book.find(&p.id)?;
            }
            p.remember();
            let id = p.id.clone();
            let account = Account { profile: p, sealed };
            if fresh {
                book.accounts.push(account)
            } else {
                *book.find_mut(&id)? = account
            }
            if book.accounts.len() == 1 || args["activate"] == true {
                book.active = id
            }
        }
        _ => bail!("未知供应商操作"),
    }
    save(&path(root), &book)?;
    Ok(json!({"message":"模型服务已更新"}))
}

/// Keep aggregates separate by instance, model, and currency even for duplicate names.
pub fn usage(conn: &rusqlite::Connection, c: &Config) -> Result<(Value, Vec<Value>)> {
    let mut q=conn.prepare("SELECT provider,model,currency,count(*),sum(prompt),sum(completion),sum(estimate),count(estimate),count(prompt),sum(cached),sum(reasoning),sum(allowance) FROM usage_log GROUP BY provider,model,currency ORDER BY max(at) DESC")?;
    let rows=q.query_map([],|r|Ok(json!({"provider":r.get::<_,String>(0)?,"model":r.get::<_,String>(1)?,"currency":r.get::<_,String>(2)?,"calls":r.get::<_,u64>(3)?,"input":r.get::<_,Option<u64>>(4)?,"output":r.get::<_,Option<u64>>(5)?,"cost":r.get::<_,Option<f64>>(6)?,"priced":r.get::<_,u64>(7)?,"reported":r.get::<_,u64>(8)?,"cached":r.get::<_,Option<u64>>(9)?,"reasoning":r.get::<_,Option<u64>>(10)?,"allowance":r.get::<_,Option<f64>>(11)?})))?.collect::<rusqlite::Result<Vec<_>>>()?;
    let current = rows
        .iter()
        .find(|r| {
            r["provider"] == c.provider_id && r["model"] == c.model && r["currency"] == c.currency
        })
        .cloned()
        .unwrap_or(Value::Null);
    Ok((current, rows))
}
