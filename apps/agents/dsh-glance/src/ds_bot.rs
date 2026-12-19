//! DS-Bot 插件对接：当 DS-Bot 装在 DSH 上且用户把桌宠绑定到某个 bot 时，
//! 快捷输入改走它的本地 API（`POST /v1/bots/{id}/messages`），上下文/会话/压缩全部交给插件管理。
//!
//! 端点发现顺序与 DS-Bot CLI 一致：显式配置 → `DS_BOT_API_ENDPOINT` → `$DSH_HOME/bot/api-endpoint.json`。
//! token 取显式配置，否则环境变量 [`TOKEN_ENV`]。

use serde::Deserialize;
use serde_json::{json, Value};
use std::path::Path;

/// DS-Bot API 默认监听端口（仅用于文档与默认值提示）。
pub const DEFAULT_PORT: u16 = 17830;
/// token 环境变量名。
pub const TOKEN_ENV: &str = "DS_BOT_API_TOKEN";

/// 已解析的 DS-Bot 连接信息。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DsBotEndpoint {
    pub base_url: String,
    pub token: String,
}

/// 从 `api-endpoint.json` 里读出的字段。
#[derive(Deserialize)]
struct EndpointFile {
    #[serde(rename = "baseUrl")]
    base_url: Option<String>,
}

/// 判断 URL 是否是本机 http 地址（与配置校验一致）。
pub fn is_loopback_http(value: &str) -> bool {
    match url::Url::parse(value) {
        Ok(url) => {
            url.scheme() == "http"
                && url.host_str().is_some_and(|host| {
                    host == "127.0.0.1" || host == "localhost" || host == "[::1]"
                })
        }
        Err(_) => false,
    }
}

/// 在 `$DSH_HOME/bot/api-endpoint.json` 里找端点；文件缺失或损坏返回 None。
pub fn discover_base_url(dsh_home: &Path) -> Option<String> {
    let file = dsh_home.join("bot").join("api-endpoint.json");
    let text = std::fs::read_to_string(file).ok()?;
    let parsed: EndpointFile = serde_json::from_str(&text).ok()?;
    let base = parsed.base_url?;
    is_loopback_http(&base).then_some(base.trim_end_matches('/').to_owned())
}

/// 组合配置与环境变量得到最终端点；缺 token 或缺 base url 返回 None。
pub fn resolve(
    configured_endpoint: &str,
    configured_token: &str,
    dsh_home: &Path,
    env_token: Option<String>,
) -> Option<DsBotEndpoint> {
    let base_url = if configured_endpoint.trim().is_empty() {
        discover_base_url(dsh_home)?
    } else {
        let trimmed = configured_endpoint.trim().trim_end_matches('/');
        if !is_loopback_http(trimmed) {
            return None;
        }
        trimmed.to_owned()
    };
    let token = if configured_token.trim().is_empty() {
        env_token.unwrap_or_default()
    } else {
        configured_token.trim().to_owned()
    };
    if token.is_empty() {
        return None;
    }
    Some(DsBotEndpoint { base_url, token })
}

/// `GET /v1/bots` 的单个 bot。
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct BotSummary {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub busy: bool,
}

#[derive(Deserialize)]
struct BotsResponse {
    #[serde(default)]
    bots: Vec<BotSummary>,
}

/// 列出可用 bot。网络/鉴权失败返回错误文本。
pub async fn list_bots(
    http: &reqwest::Client,
    endpoint: &DsBotEndpoint,
) -> Result<Vec<BotSummary>, String> {
    let response = http
        .get(format!("{}/v1/bots", endpoint.base_url))
        .bearer_auth(&endpoint.token)
        .send()
        .await
        .map_err(|error| error.to_string())?;
    if !response.status().is_success() {
        return Err(format!("HTTP {}", response.status().as_u16()));
    }
    let parsed: BotsResponse = response.json().await.map_err(|error| error.to_string())?;
    Ok(parsed.bots)
}

/// 向绑定的 bot 发一条消息（可选等待/流式）。返回原始 JSON 响应。
pub async fn send_message(
    http: &reqwest::Client,
    endpoint: &DsBotEndpoint,
    bot_id: &str,
    text: &str,
) -> Result<Value, String> {
    let response = http
        .post(format!(
            "{}/v1/bots/{}/messages",
            endpoint.base_url,
            urlencode(bot_id)
        ))
        .bearer_auth(&endpoint.token)
        .json(&json!({ "text": text }))
        .send()
        .await
        .map_err(|error| error.to_string())?;
    if !response.status().is_success() {
        return Err(format!("HTTP {}", response.status().as_u16()));
    }
    response.json().await.map_err(|error| error.to_string())
}

/// 最小百分号编码，只处理路径段里可能出现的保留字符。
fn urlencode(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len());
    for byte in segment.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp_home(text: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "dsbot-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(dir.join("bot")).unwrap();
        std::fs::write(dir.join("bot").join("api-endpoint.json"), text).unwrap();
        dir
    }

    #[test]
    fn loopback_http_accepts_only_local_http() {
        assert!(is_loopback_http("http://127.0.0.1:17830"));
        assert!(is_loopback_http("http://localhost:17830"));
        assert!(!is_loopback_http("https://127.0.0.1:17830"));
        assert!(!is_loopback_http("http://example.com"));
    }

    #[test]
    fn discovers_endpoint_from_dsh_home() {
        let home = temp_home(r#"{"baseUrl":"http://127.0.0.1:17830/"}"#);
        assert_eq!(
            discover_base_url(&home).as_deref(),
            Some("http://127.0.0.1:17830")
        );
    }

    #[test]
    fn missing_or_invalid_endpoint_file_yields_none() {
        let home = temp_home("not json");
        assert_eq!(discover_base_url(&home), None);
        assert_eq!(discover_base_url(Path::new("/nonexistent")), None);
    }

    #[test]
    fn resolve_prefers_configured_values_and_requires_token() {
        let home = temp_home(r#"{"baseUrl":"http://127.0.0.1:17830"}"#);
        let resolved = resolve(
            "http://127.0.0.1:9000/",
            "tok",
            &home,
            Some("envtok".to_owned()),
        )
        .unwrap();
        assert_eq!(resolved.base_url, "http://127.0.0.1:9000");
        assert_eq!(resolved.token, "tok");
        // 未配置 token 时用环境变量。
        let from_env = resolve("", "", &home, Some("envtok".to_owned())).unwrap();
        assert_eq!(from_env.token, "envtok");
        // 都没有 token 则 None。
        assert_eq!(resolve("", "", &home, None), None);
        // 非 loopback 显式端点直接拒绝。
        assert_eq!(resolve("http://example.com", "tok", &home, None), None);
    }

    #[test]
    fn urlencode_escapes_reserved_characters() {
        assert_eq!(urlencode("bot-1"), "bot-1");
        assert_eq!(urlencode("a b/c"), "a%20b%2Fc");
    }
}
