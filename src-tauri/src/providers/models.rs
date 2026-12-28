use super::*;
use std::{collections::BTreeSet, io::Read, time::Duration};
#[derive(Default, Clone, Serialize, Deserialize, Debug)]
#[serde(default)]
pub(super) struct Model {
    pub id: String,
    name: String,
    context: Option<u64>,
    pub price: Option<Price>,
    reasoning: Option<bool>,
    json: Option<bool>,
    other: bool,
}
fn decimal(x: &Value) -> Option<f64> {
    x.as_f64()
        .or_else(|| x.as_str()?.parse().ok())
        .filter(|n| n.is_finite() && *n >= 0.)
}
fn tokens(v: &Value) -> Option<u64> {
    v.as_u64().or_else(|| v.as_str()?.parse().ok())
}
pub(super) fn parse(data: &Value, kind: &str) -> Result<Vec<Model>> {
    let list = data
        .as_array()
        .or_else(|| {
            ["data", "models", "result", "items"]
                .iter()
                .find_map(|k| data[*k].as_array())
        })
        .or_else(|| data["data"]["models"].as_array())
        .context("未识别模型清单，请核对接口协议或手动输入 ID")?;
    let mut result = Vec::new();
    for v in list {
        let Some(raw) = v.as_str().or_else(|| {
            ["id", "model_id", "model", "name"]
                .iter()
                .find_map(|k| v[*k].as_str())
        }) else {
            continue;
        };
        let id = if kind == "gemini" {
            raw.trim_start_matches("models/")
        } else {
            raw
        };
        if !valid_id(id) {
            continue;
        }
        let name = ["display_name", "displayName", "name"]
            .iter()
            .filter_map(|k| v[*k].as_str())
            .find(|n| !n.is_empty() && *n != raw)
            .unwrap_or(id);
        let name: String = name.chars().take(180).collect();
        let params = v["supported_parameters"].as_array();
        let supports = |keys: &[&str]| {
            params.map(|p| {
                p.iter()
                    .any(|s| s.as_str().is_some_and(|t| keys.contains(&t)))
            })
        };
        let reasoning = v["capabilities"]["reasoning"]["supported"]
            .as_bool()
            .or_else(|| v["reasoning"].as_bool())
            .or_else(|| supports(&["reasoning", "reasoning_effort", "include_reasoning"]));
        let json = v["capabilities"]["structured_output"]
            .as_bool()
            .or_else(|| supports(&["response_format", "structured_outputs"]));
        let context = [
            "context_length",
            "context_window",
            "max_context_length",
            "inputTokenLimit",
        ]
        .iter()
        .find_map(|k| tokens(&v[*k]))
        .or_else(|| tokens(&v["limit"]["context"]));
        // OpenRouter reports USD per token, not per million. Never guess units on other platforms.
        let price = if kind == "openrouter" {
            decimal(&v["pricing"]["prompt"])
                .zip(decimal(&v["pricing"]["completion"]))
                .map(|(a, b)| Price {
                    input: a * 1e6,
                    output: b * 1e6,
                    currency: "USD".into(),
                })
        } else if kind == "zen" {
            decimal(&v["cost"]["text"]["input"]["price"])
                .zip(decimal(&v["cost"]["text"]["output"]["price"]))
                .map(|(input, output)| Price {
                    input,
                    output,
                    currency: "USD".into(),
                })
        } else if kind == "go" {
            Some(Price {
                currency: "quota".into(),
                ..Default::default()
            })
        } else {
            None
        };
        let lower = id.to_ascii_lowercase();
        let modalities = v["architecture"]["output_modalities"]
            .as_array()
            .or_else(|| v["modalities"]["output"].as_array());
        let other = modalities.is_some_and(|a| !a.is_empty() && !a.iter().any(|s| s == "text"))
            || matches!(
                v["type"].as_str(),
                Some("embedding" | "rerank" | "image" | "audio" | "video")
            )
            || [
                "embedding",
                "rerank",
                "bge-",
                "whisper",
                "text-to-speech",
                "tts-",
                "dall-e",
                "image-generation",
                "gpt-image",
                "stable-diffusion",
                "moderation",
                "flux.1",
                "transcribe",
                "speech-to-text",
                "imagen-",
                "veo-",
                "sora-",
                "-audio-",
                "realtime",
            ]
            .iter()
            .any(|k| lower.contains(k))
            || matches!(kind, "go" | "zen")
                && v["api"]
                    .as_object()
                    .is_some_and(|m| !m.is_empty() && !m.contains_key("chat-completions"));
        result.push(Model {
            id: id.to_owned(),
            name,
            context,
            price,
            reasoning,
            json,
            other,
        });
    }
    ensure!(
        list.is_empty() || !result.is_empty(),
        "模型列表中没有可用 ID，可手动添加"
    );
    Ok(result)
}
pub(super) fn discover(p: &Profile, secret: &str) -> Result<Vec<Model>> {
    let base = normalize(&p.endpoint)?;
    let local = base.starts_with("http://");
    let mut builder = reqwest::blocking::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(p.timeout.clamp(10, 25)))
        .default_headers(wire::headers(
            &p.protocol,
            &p.kind,
            &p.workspace,
            secret,
            false,
        )?);
    if local {
        builder = builder.no_proxy()
    }
    let client = builder.build().context("无法初始化连接")?;
    let mut seen = BTreeSet::new();
    let mut models = vec![];
    let mut after = String::new();
    for page in 0..20 {
        let mut url = reqwest::Url::parse(&format!("{base}/models"))?;
        if p.protocol == "anthropic" {
            url.query_pairs_mut().append_pair("limit", "100");
            if !after.is_empty() {
                url.query_pairs_mut().append_pair("after_id", &after);
            }
        }
        let res = client.get(url).send().map_err(wire::network_error)?;
        if !res.status().is_success() {
            return Err(wire::status(res.status().as_u16(), true));
        }
        let mut buf = vec![];
        res.take((12 << 20) + 1)
            .read_to_end(&mut buf)
            .context("读取模型列表失败")?;
        ensure!(buf.len() <= 12 << 20, "模型列表超过 12 MiB");
        let body: Value =
            serde_json::from_slice(&buf).context("模型接口未返回 JSON，请检查 API 基础地址")?;
        ensure!(
            body.get("error").is_none_or(|v| v.is_null()),
            "服务拒绝访问模型列表，请检查认证与权限"
        );
        let start = models.len();
        for m in parse(&body, &p.kind)? {
            ensure!(
                secret.is_empty() || (!m.id.contains(secret) && !m.name.contains(secret)),
                "模型响应中存在异常凭据回显"
            );
            if seen.insert(m.id.clone()) {
                models.push(m)
            }
        }
        ensure!(models.len() <= 12000, "模型过多，请手动填写 ID");
        if p.protocol != "anthropic" || body["has_more"] != true {
            break;
        }
        ensure!(
            page < 19 && start != models.len(),
            "模型分页异常，请手动填写 ID"
        );
        after = body["last_id"]
            .as_str()
            .context("响应缺少分页游标")?
            .to_owned();
    }
    models.sort_by_cached_key(|m| m.name.to_lowercase());
    Ok(models)
}
