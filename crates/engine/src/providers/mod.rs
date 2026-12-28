use super::*;
use std::sync::LazyLock;
pub mod wire;
pub static CATALOG: LazyLock<Vec<Value>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("catalog.json")).expect("built-in provider catalog")
});
pub fn preset(id: &str) -> Option<&'static Value> {
    CATALOG.iter().find(|e| e["id"] == id)
}
pub fn normalize(endpoint: &str) -> Result<String> {
    let trimmed = endpoint.trim();
    ensure!(
        !trimmed.contains(['\\', '?', '#', '@'])
            && !trimmed.chars().any(char::is_whitespace)
            && trimmed.len() < 1024,
        "服务地址不能包含凭据、空格、查询参数或片段"
    );
    let url = reqwest::Url::parse(trimmed).context("请填写完整的 API 地址")?;
    let host = url.host_str().context("服务地址缺少域名")?;
    ensure!(
        (url.scheme() == "https"
            || url.scheme() == "http" && matches!(host, "127.0.0.1" | "localhost" | "[::1]"))
            && url.username().is_empty()
            && url.password().is_none(),
        "仅本机服务允许 HTTP，远程服务请使用 HTTPS"
    );
    let mut s = url.as_str().trim_end_matches('/').to_string();
    for tail in ["/chat/completions", "/messages", "/models"] {
        if let Some(base) = s.strip_suffix(tail) {
            s = base.trim_end_matches('/').to_owned();
            break;
        }
    }
    while s.ends_with("/v1/v1") {
        s.truncate(s.len() - 3)
    }
    Ok(s)
}
pub fn valid_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 320 && !s.chars().any(|c| c.is_control() || c.is_whitespace())
}
