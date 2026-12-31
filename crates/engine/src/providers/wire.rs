//! Model-specific HTTP details. Credentials are bound before this module is called.
use super::*;
use reqwest::header::{HeaderMap, HeaderValue, AUTHORIZATION, USER_AGENT};

pub fn headers(
    protocol: &str,
    kind: &str,
    workspace: &str,
    secret: &str,
    session: bool,
) -> Result<HeaderMap> {
    let mut out = HeaderMap::new();
    out.insert(
        USER_AGENT,
        HeaderValue::from_static(concat!("LCTA-ToolboxNeo/", env!("CARGO_PKG_VERSION"))),
    );
    if session || kind == "go" {
        out.insert(
            "x-opencode-session",
            format!("neo-{}-{}", std::process::id(), stamp()).parse()?,
        );
    }
    if protocol == "anthropic" {
        out.insert("anthropic-version", HeaderValue::from_static("2023-06-01"));
    }
    if kind == "bailian" && !workspace.is_empty() {
        out.insert("x-dashscope-workspace", workspace.parse()?);
    }
    if !secret.is_empty() {
        let mut h: HeaderValue = if protocol == "anthropic" {
            secret.parse()?
        } else {
            format!("Bearer {secret}").parse()?
        };
        h.set_sensitive(true);
        if protocol == "anthropic" {
            out.insert("x-api-key", h);
        } else {
            out.insert(AUTHORIZATION, h);
        }
    }
    Ok(out)
}
pub fn url(c: &Config) -> Result<reqwest::Url> {
    ensure!(valid_id(&c.model), "请先在模型服务中选择供应商和模型");
    let base = normalize(&c.endpoint)?;
    let suffix = if c.protocol == "anthropic" {
        "messages"
    } else {
        "chat/completions"
    };
    Ok(reqwest::Url::parse(&format!("{base}/{suffix}"))?)
}
pub(crate) fn adaptive_reasoning(c: &Config, go: bool) -> bool {
    let model = c.model.to_ascii_lowercase();
    (go && model == "deepseek-v4.1-flash") || c.provider_kind == "deepseek" && model.contains("v4")
}
pub fn adapt(c: &Config, mut request: Value, review: bool, go: bool) -> Value {
    if c.protocol == "anthropic" {
        let mut body = json!({"model":c.model,"max_tokens":8192,"system":request["messages"][0]["content"],"messages":[request["messages"][1]]});
        if matches!(c.reasoning.as_str(), "low" | "high") {
            body["thinking"] =
                json!({"type":"enabled","budget_tokens":if c.reasoning=="low"{1024}else{4096}})
        } else if c.reasoning == "off" {
            body["thinking"] = json!({"type":"disabled"})
        }
        return body;
    }
    let model = c.model.to_ascii_lowercase();
    let effort = match c.reasoning.as_str() {
        "default" => return request,
        "auto" if adaptive_reasoning(c, go) => {
            if review {
                "low"
            } else {
                "off"
            }
        }
        "auto" => return request,
        other => other,
    };
    match c.provider_kind.as_str() {
        "openrouter" => {
            request["reasoning"] = json!({"effort":if effort=="off"{"none"}else{effort}})
        }
        "bailian" if model.contains("qwen") => request["enable_thinking"] = json!(effort != "off"),
        "zhipu" | "moonshot" | "volc" | "deepseek" => {
            request["thinking"] = json!({"type":if effort=="off"{"disabled"}else{"enabled"}});
            if effort != "off" && c.provider_kind == "deepseek" {
                request["reasoning_effort"] = json!(effort)
            }
        }
        "silicon" | "modelscope" if model.contains("qwen") => {
            request["enable_thinking"] = json!(effort != "off")
        }
        _ if go && effort == "off" => request["thinking"] = json!({"type":"disabled"}),
        _ => request["reasoning_effort"] = json!(if effort == "off" { "none" } else { effort }),
    }
    request
}
pub fn unpack(mut reply: Value) -> Result<Value> {
    ensure!(
        reply.get("error").is_none_or(|e| e.is_null()),
        "服务商返回错误，请检查模型权限、余额和请求格式"
    );
    if reply["type"] == "message" || reply["content"].is_array() && reply["choices"].is_null() {
        let content = reply["content"]
            .as_array()
            .context("Messages 响应缺少内容")?
            .iter()
            .filter(|v| v["type"] == "text")
            .filter_map(|v| v["text"].as_str())
            .collect::<String>();
        let u = &reply["usage"];
        let input = u["input_tokens"].as_u64().map(|n| {
            n.saturating_add(u["cache_read_input_tokens"].as_u64().unwrap_or(0))
                .saturating_add(u["cache_creation_input_tokens"].as_u64().unwrap_or(0))
        });
        let output = u["output_tokens"].as_u64();
        reply = json!({"model":reply["model"],"choices":[{"message":{"content":content},"finish_reason":reply["stop_reason"]}],"usage":{"prompt_tokens":input,"completion_tokens":output,"total_tokens":input.zip(output).map(|(a,b)|a.saturating_add(b)),"cached_tokens":u["cache_read_input_tokens"]}});
    }
    Ok(reply)
}
pub fn status(code: u16, listing: bool) -> anyhow::Error {
    let note = match code {
        301..=399 => "拒绝转发凭据，请检查最终 API 地址",
        400 | 422 => "请求格式不兼容，请检查协议、模型 ID 和推理选项",
        401 => "认证失败，请检查密钥及其所属地域",
        402 => "余额或订阅额度不足",
        403 => "没有访问权限，请检查模型授权、业务空间与地域",
        404 | 405 if listing => "此地址没有模型列表接口，请检查地址或手动输入模型 ID",
        404 => "模型或接口不存在，请刷新列表并检查接入点 ID",
        408 | 504 => "服务响应超时",
        413 => "请求体过大，请减少输入长度",
        429 => "请求过于频繁或配额已用尽，请检查并发、RPM、TPM 和账户额度",
        451 => "服务在当前地域不可用",
        500..=599 => "服务暂时不可用，请稍后再试",
        _ => "服务响应异常，请检查协议与 API 地址",
    };
    anyhow!("HTTP {code} · {note}")
}
pub fn network_error(e: reqwest::Error) -> anyhow::Error {
    if e.is_timeout() {
        anyhow!("服务响应超时，请检查网络或调整请求超时")
    } else if e.is_connect() {
        anyhow!("连接失败，请检查服务地址、网络和 TLS 证书")
    } else {
        anyhow!("网络请求失败，请检查协议或服务状态")
    }
}
