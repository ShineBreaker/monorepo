//! 配置、版本迁移与 i18n：settings.json 的原子存储、inotify 热重载、
//! QML 迁移链的 Rust 移植，以及翻译包加载与插值。
//!
//! 三个子模块互相独立：
//! - [`migrations`]：纯 JSON 变换（`migrate_value`），不接触文件系统；
//! - [`store`]：原子写盘、外部改动监控、`config.state` 与 `config.*` RPC；
//! - [`i18n`]：翻译回退链、查找缓存、`i18n.state` 与 `i18n.*` RPC。

pub mod i18n;
pub mod migrations;
pub mod store;

use nosd_protocol::Value as ProtocolValue;
use serde_json::{Map as JsonMap, Number as JsonNumber, Value as JsonValue};

/// 把 `serde_json::Value` 转成协议 Value（对象键保持插入顺序）。
pub fn json_to_protocol(value: &JsonValue) -> ProtocolValue {
    match value {
        JsonValue::Null => ProtocolValue::Null,
        JsonValue::Bool(flag) => ProtocolValue::Bool(*flag),
        JsonValue::Number(number) => {
            if let Some(unsigned) = number.as_u64() {
                ProtocolValue::Unsigned(unsigned)
            } else if let Some(signed) = number.as_i64() {
                if signed >= 0 {
                    ProtocolValue::Unsigned(signed as u64)
                } else {
                    // CBOR 负整数编码：语义值 = -1 - n。
                    ProtocolValue::Negative((-1i128 - i128::from(signed)) as u64)
                }
            } else {
                ProtocolValue::Float(number.as_f64().unwrap_or(0.0))
            }
        }
        JsonValue::String(text) => ProtocolValue::Text(text.clone()),
        JsonValue::Array(items) => {
            ProtocolValue::Array(items.iter().map(json_to_protocol).collect())
        }
        JsonValue::Object(map) => ProtocolValue::Map(
            map.iter()
                .map(|(key, item)| {
                    (
                        ProtocolValue::Text(key.clone()),
                        json_to_protocol(item),
                    )
                })
                .collect(),
        ),
    }
}

/// 把协议 Value 转回 `serde_json::Value`。
///
/// 非有限浮点、Bytes 值与非文本对象键无法用标准 JSON 表达，返回错误。
pub fn protocol_to_json(value: &ProtocolValue) -> Result<JsonValue, String> {
    match value {
        ProtocolValue::Null => Ok(JsonValue::Null),
        ProtocolValue::Bool(flag) => Ok(JsonValue::Bool(*flag)),
        ProtocolValue::Unsigned(unsigned) => Ok(JsonValue::Number(JsonNumber::from(*unsigned))),
        ProtocolValue::Negative(n) => {
            // CBOR 语义值 = -1 - n。
            let signed = -1i128 - i128::from(*n);
            let signed =
                i64::try_from(signed).map_err(|_| "integer out of JSON range".to_owned())?;
            Ok(JsonValue::Number(JsonNumber::from(signed)))
        }
        ProtocolValue::Float(float) => {
            let number = JsonNumber::from_f64(*float)
                .ok_or_else(|| "non-finite float is not valid JSON".to_owned())?;
            Ok(JsonValue::Number(number))
        }
        ProtocolValue::Bytes(_) => Err("bytes value cannot be represented in JSON".to_owned()),
        ProtocolValue::Text(text) => Ok(JsonValue::String(text.clone())),
        ProtocolValue::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(protocol_to_json(item)?);
            }
            Ok(JsonValue::Array(out))
        }
        ProtocolValue::Map(entries) => {
            let mut map = JsonMap::new();
            for (key, item) in entries {
                let ProtocolValue::Text(key) = key else {
                    return Err("JSON object keys must be text".to_owned());
                };
                map.insert(key.clone(), protocol_to_json(item)?);
            }
            Ok(JsonValue::Object(map))
        }
    }
}
