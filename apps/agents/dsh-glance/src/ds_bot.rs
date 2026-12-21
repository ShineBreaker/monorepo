//! DS-Bot 插件对接：当 DS-Bot 装在 DSH 上且用户把桌宠绑定到某个 bot 时，
//! 快捷输入改走它的本地 API（`POST /v1/bots/{id}/messages`），上下文/会话/压缩全部交给插件管理。
//!
//! 端点发现顺序与 DS-Bot CLI 一致：显式配置 → `DS_BOT_API_ENDPOINT` → 候选 DSH home 的 `bot/api-endpoint.json`。
//! token 取显式配置，否则环境变量 [`TOKEN_ENV`]。

use serde::Deserialize;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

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

/// 从单个 DSH home 的 `bot/api-endpoint.json` 里找端点；文件缺失或损坏返回 None。
pub fn discover_base_url(dsh_home: &Path) -> Option<String> {
    match discover_base_url_in(&[dsh_home.to_path_buf()]) {
        Discovery::Found(base_url) => Some(base_url),
        Discovery::Invalid | Discovery::Missing => None,
    }
}

enum Discovery {
    Found(String),
    Invalid,
    Missing,
}

fn discover_base_url_in(homes: &[PathBuf]) -> Discovery {
    let mut invalid = false;
    for home in homes {
        let file = home.join("bot").join("api-endpoint.json");
        let Ok(text) = std::fs::read_to_string(file) else {
            continue;
        };
        let Ok(parsed) = serde_json::from_str::<EndpointFile>(&text) else {
            continue;
        };
        let Some(base) = parsed.base_url else {
            continue;
        };
        if is_loopback_http(&base) {
            return Discovery::Found(base.trim_end_matches('/').to_owned());
        }
        invalid = true;
    }
    if invalid {
        Discovery::Invalid
    } else {
        Discovery::Missing
    }
}

/// 绑定配置无法使用时向用户解释的原因。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DsBotBindingError {
    EndpointMissing,
    EndpointInvalid,
    TokenMissing,
}

fn normalize_local_http(value: &str) -> Result<String, DsBotBindingError> {
    let trimmed = value.trim().trim_end_matches('/');
    if trimmed.is_empty() || !is_loopback_http(trimmed) {
        return Err(DsBotBindingError::EndpointInvalid);
    }
    Ok(trimmed.to_owned())
}

/// 解析绑定所需的端点与 token；失败时区分端点缺失、端点非法与 token 缺失。
pub fn resolve_binding(
    configured_endpoint: &str,
    configured_token: &str,
    homes: &[PathBuf],
    env_endpoint: Option<&str>,
    env_token: Option<&str>,
) -> Result<DsBotEndpoint, DsBotBindingError> {
    let base_url = if !configured_endpoint.trim().is_empty() {
        normalize_local_http(configured_endpoint)?
    } else if let Some(endpoint) = env_endpoint
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        normalize_local_http(endpoint)?
    } else {
        match discover_base_url_in(homes) {
            Discovery::Found(base) => base,
            Discovery::Invalid => return Err(DsBotBindingError::EndpointInvalid),
            Discovery::Missing => return Err(DsBotBindingError::EndpointMissing),
        }
    };
    let token = if !configured_token.trim().is_empty() {
        configured_token.trim().to_owned()
    } else if let Some(token) = env_token.map(str::trim).filter(|value| !value.is_empty()) {
        token.to_owned()
    } else {
        return Err(DsBotBindingError::TokenMissing);
    };
    Ok(DsBotEndpoint { base_url, token })
}

/// 组合配置与环境变量得到最终端点；缺 token 或缺 base url 返回 None。
pub fn resolve(
    configured_endpoint: &str,
    configured_token: &str,
    dsh_home: &Path,
    env_token: Option<String>,
) -> Option<DsBotEndpoint> {
    let homes = [dsh_home.to_path_buf()];
    resolve_binding(
        configured_endpoint,
        configured_token,
        &homes,
        None,
        env_token.as_deref(),
    )
    .ok()
}

/// 按优先级构造 `api-endpoint.json` 的候选 DSH home 目录，并去重。
pub fn candidate_homes(
    configured_home: &Path,
    env_home: Option<&Path>,
    home_directory: Option<&Path>,
) -> Vec<PathBuf> {
    let mut homes = Vec::new();
    let mut push = |path: PathBuf| {
        if !path.as_os_str().is_empty() && !homes.iter().any(|existing| existing == &path) {
            homes.push(path);
        }
    };
    push(configured_home.to_path_buf());
    if let Some(home) = env_home {
        push(home.to_path_buf());
    }
    if let Some(home) = home_directory {
        push(home.join(".local").join("share").join("dsh"));
        push(home.join(".dsh"));
        push(home.join(".ds-bot"));
    }
    homes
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

    #[test]
    fn resolve_binding_prefers_explicit_and_env_values_with_reasons() {
        let home = temp_home(r#"{"baseUrl":"http://127.0.0.1:17830"}"#);
        let homes = [home.clone()];
        let explicit = resolve_binding(
            "http://127.0.0.1:9000/",
            "tok",
            &homes,
            Some("http://127.0.0.1:9001"),
            Some("envtok"),
        )
        .unwrap();
        assert_eq!(explicit.base_url, "http://127.0.0.1:9000");
        assert_eq!(explicit.token, "tok");

        let from_env = resolve_binding(
            "",
            "",
            &homes,
            Some("http://127.0.0.1:9001/"),
            Some("envtok"),
        )
        .unwrap();
        assert_eq!(from_env.base_url, "http://127.0.0.1:9001");
        assert_eq!(from_env.token, "envtok");

        assert_eq!(
            resolve_binding("", "", &homes, None, None),
            Err(DsBotBindingError::TokenMissing)
        );
        assert_eq!(
            resolve_binding("", "tok", &[], None, None),
            Err(DsBotBindingError::EndpointMissing)
        );
        assert_eq!(
            resolve_binding("http://example.com", "tok", &homes, None, None),
            Err(DsBotBindingError::EndpointInvalid)
        );
        assert_eq!(
            resolve_binding("", "tok", &homes, Some("http://example.com"), None),
            Err(DsBotBindingError::EndpointInvalid)
        );
    }

    #[test]
    fn resolve_binding_searches_candidate_homes_and_reports_invalid_endpoint_files() {
        let empty = temp_home("not json");
        let valid = temp_home(r#"{"baseUrl":"http://127.0.0.1:17831/"}"#);
        let homes = [empty.clone(), valid.clone()];
        let resolved = resolve_binding("", "tok", &homes, None, None).unwrap();
        assert_eq!(resolved.base_url, "http://127.0.0.1:17831");

        let invalid = temp_home(r#"{"baseUrl":"http://example.com"}"#);
        assert_eq!(
            resolve_binding("", "tok", std::slice::from_ref(&invalid), None, None),
            Err(DsBotBindingError::EndpointInvalid)
        );
        // 更靠前的候选文件损坏或地址非法时继续找后面的有效端点。
        let homes = [invalid, valid];
        let resolved = resolve_binding("", "tok", &homes, None, None).unwrap();
        assert_eq!(resolved.base_url, "http://127.0.0.1:17831");
    }

    #[test]
    fn candidate_homes_keep_order_and_dedupe() {
        let configured = PathBuf::from("/tmp/dsh-home");
        let user = PathBuf::from("/home/tester");
        let homes = candidate_homes(&configured, Some(&configured), Some(&user));
        assert_eq!(
            homes,
            vec![
                configured,
                user.join(".local").join("share").join("dsh"),
                user.join(".dsh"),
                user.join(".ds-bot"),
            ]
        );
        assert!(candidate_homes(Path::new(""), None, None).is_empty());
    }
}
