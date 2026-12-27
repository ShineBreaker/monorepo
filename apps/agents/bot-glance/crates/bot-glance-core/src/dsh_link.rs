//! `dsh://` 深链协议：上游定义 `dsh://open`，dsh-glance 插件扩展 `dsh://session/<id>`。

use url::Url;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DshLink {
    /// 显示并聚焦主窗口（上游 `dsh://open`）。
    Open,
    /// 显示主窗口并切换到指定会话（dsh-glance 插件扩展 `dsh://session/<id>`）。
    Session(String),
}

pub fn parse(input: &str) -> Result<DshLink, String> {
    let url = Url::parse(input.trim()).map_err(|_| format!("invalid dsh:// URL: {input}"))?;
    if url.scheme() != "dsh" {
        return Err(format!("not a dsh:// URL: {input}"));
    }
    let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
    match host.as_str() {
        "open" => {
            if url.path().trim_matches('/').is_empty() && url.query().is_none() {
                Ok(DshLink::Open)
            } else if let Some(session) = url
                .query_pairs()
                .find(|(key, _)| key == "session")
                .map(|(_, value)| value.into_owned())
                .filter(|value| !value.is_empty())
            {
                Ok(DshLink::Session(session))
            } else {
                Err(format!("unsupported dsh://open URL: {input}"))
            }
        }
        "session" => {
            let encoded = url.path().trim_start_matches('/').trim_end_matches('/');
            if encoded.is_empty() {
                return Err(format!("dsh://session URL has no session id: {input}"));
            }
            let id = decode_component(encoded);
            if id.is_empty() {
                return Err(format!("dsh://session URL has no session id: {input}"));
            }
            Ok(DshLink::Session(id))
        }
        _ => Err(format!("unsupported dsh:// route: {input}")),
    }
}

pub fn open_uri() -> String {
    "dsh://open".to_owned()
}

pub fn session_uri(session_id: &str) -> String {
    format!("dsh://session/{}", encode_component(session_id))
}

pub fn encode_component(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(*byte, b'-' | b'_' | b'.' | b'~') {
            out.push(*byte as char);
        } else {
            out.push('%');
            out.push_str(&format!("{byte:02X}"));
        }
    }
    out
}

pub fn decode_component(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).ok();
            if let Some(byte) = hex.and_then(|hex| u8::from_str_radix(hex, 16).ok()) {
                out.push(byte);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::{decode_component, encode_component, parse, session_uri, DshLink};

    #[test]
    fn upstream_open_and_session_extension_round_trip() {
        assert_eq!(parse("dsh://open"), Ok(DshLink::Open));
        assert_eq!(parse("dsh://open/"), Ok(DshLink::Open));
        assert_eq!(
            parse("dsh://session/session-8226b108"),
            Ok(DshLink::Session("session-8226b108".to_owned()))
        );
        let hostile = "a/b?c#d 中";
        assert_eq!(
            parse(&session_uri(hostile)),
            Ok(DshLink::Session(hostile.to_owned()))
        );
        assert_eq!(decode_component(&encode_component(hostile)), hostile);
        assert!(parse("dsh://market/install/x").is_err());
        assert!(parse("https://example.com/").is_err());
    }
}
