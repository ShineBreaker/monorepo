use crate::error::{ProtocolError, Result};
use crate::value::Value;

/// 协议版本（wire protocol v1）。
pub const PROTOCOL_VERSION: u64 = 1;

/// UDS 握手/控制/数据消息。
#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    Hello(Hello),
    Welcome(Welcome),
    Sub(Topics),
    Unsub(Topics),
    Snapshot(Snapshot),
    Patch(PatchMsg),
    ListDelta(ListDeltaMsg),
    Call(Call),
    Reply(Reply),
    Event(Event),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hello {
    pub proto: u64,
    pub client: String,
    pub pid: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Welcome {
    pub proto: u64,
    pub version: String,
    pub capabilities: Value,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Topics {
    pub topics: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub topic: String,
    pub rev: u64,
    pub state: Value,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PatchMsg {
    pub topic: String,
    pub rev: u64,
    pub fields: Value,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ListDeltaMsg {
    pub topic: String,
    pub rev: u64,
    pub ops: Vec<ListOp>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ListOp {
    Reset {
        rows: Vec<Value>,
    },
    Upsert {
        key: String,
        index: Option<u64>,
        row: Value,
    },
    Remove {
        key: String,
    },
    Move {
        key: String,
        index: u64,
    },
    Patch {
        key: String,
        fields: Value,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Call {
    pub id: u64,
    pub method: String,
    pub args: Value,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Reply {
    pub id: u64,
    pub ok: bool,
    pub result: Option<Value>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub topic: String,
    pub name: String,
    pub payload: Value,
}

impl Message {
    pub fn to_value(&self) -> Value {
        match self {
            Self::Hello(m) => Value::object([
                ("type", Value::from("hello")),
                ("proto", Value::Unsigned(m.proto)),
                ("client", Value::from(m.client.clone())),
                ("pid", Value::Unsigned(m.pid)),
            ]),
            Self::Welcome(m) => Value::object([
                ("type", Value::from("welcome")),
                ("proto", Value::Unsigned(m.proto)),
                ("version", Value::from(m.version.clone())),
                ("capabilities", m.capabilities.clone()),
            ]),
            Self::Sub(m) => Value::object([
                ("type", Value::from("sub")),
                (
                    "topics",
                    Value::Array(m.topics.iter().cloned().map(Value::from).collect()),
                ),
            ]),
            Self::Unsub(m) => Value::object([
                ("type", Value::from("unsub")),
                (
                    "topics",
                    Value::Array(m.topics.iter().cloned().map(Value::from).collect()),
                ),
            ]),
            Self::Snapshot(m) => Value::object([
                ("type", Value::from("snapshot")),
                ("topic", Value::from(m.topic.clone())),
                ("rev", Value::Unsigned(m.rev)),
                ("state", m.state.clone()),
            ]),
            Self::Patch(m) => Value::object([
                ("type", Value::from("patch")),
                ("topic", Value::from(m.topic.clone())),
                ("rev", Value::Unsigned(m.rev)),
                ("fields", m.fields.clone()),
            ]),
            Self::ListDelta(m) => Value::object([
                ("type", Value::from("list_delta")),
                ("topic", Value::from(m.topic.clone())),
                ("rev", Value::Unsigned(m.rev)),
                (
                    "ops",
                    Value::Array(m.ops.iter().map(ListOp::to_value).collect()),
                ),
            ]),
            Self::Call(m) => Value::object([
                ("type", Value::from("call")),
                ("id", Value::Unsigned(m.id)),
                ("method", Value::from(m.method.clone())),
                ("args", m.args.clone()),
            ]),
            Self::Reply(m) => {
                let mut entries = vec![
                    (Value::from("type"), Value::from("reply")),
                    (Value::from("id"), Value::Unsigned(m.id)),
                    (Value::from("ok"), Value::Bool(m.ok)),
                ];
                if let Some(result) = &m.result {
                    entries.push((Value::from("result"), result.clone()));
                }
                if let Some(error) = &m.error {
                    entries.push((Value::from("error"), Value::from(error.clone())));
                }
                Value::Map(entries)
            }
            Self::Event(m) => Value::object([
                ("type", Value::from("event")),
                ("topic", Value::from(m.topic.clone())),
                ("name", Value::from(m.name.clone())),
                ("payload", m.payload.clone()),
            ]),
        }
    }

    pub fn from_value(value: &Value) -> Result<Self> {
        let msg_type = required_str(value, "type")?;
        match msg_type {
            "hello" => Ok(Self::Hello(Hello {
                proto: required_u64(value, "proto")?,
                client: required_str(value, "client")?.to_owned(),
                pid: required_u64(value, "pid")?,
            })),
            "welcome" => Ok(Self::Welcome(Welcome {
                proto: required_u64(value, "proto")?,
                version: required_str(value, "version")?.to_owned(),
                capabilities: required_value(value, "capabilities")?.clone(),
            })),
            "sub" => Ok(Self::Sub(Topics {
                topics: required_string_array(value, "topics")?,
            })),
            "unsub" => Ok(Self::Unsub(Topics {
                topics: required_string_array(value, "topics")?,
            })),
            "snapshot" => Ok(Self::Snapshot(Snapshot {
                topic: required_str(value, "topic")?.to_owned(),
                rev: required_u64(value, "rev")?,
                state: required_value(value, "state")?.clone(),
            })),
            "patch" => Ok(Self::Patch(PatchMsg {
                topic: required_str(value, "topic")?.to_owned(),
                rev: required_u64(value, "rev")?,
                fields: required_value(value, "fields")?.clone(),
            })),
            "list_delta" => {
                let ops_value = required_array(value, "ops")?;
                let mut ops = Vec::with_capacity(ops_value.len());
                for op in ops_value {
                    ops.push(ListOp::from_value(op)?);
                }
                Ok(Self::ListDelta(ListDeltaMsg {
                    topic: required_str(value, "topic")?.to_owned(),
                    rev: required_u64(value, "rev")?,
                    ops,
                }))
            }
            "call" => Ok(Self::Call(Call {
                id: required_u64(value, "id")?,
                method: required_str(value, "method")?.to_owned(),
                args: required_value(value, "args")?.clone(),
            })),
            "reply" => Ok(Self::Reply(Reply {
                id: required_u64(value, "id")?,
                ok: required_bool(value, "ok")?,
                result: value.get("result").cloned(),
                error: optional_str(value, "error")?.map(ToOwned::to_owned),
            })),
            "event" => Ok(Self::Event(Event {
                topic: required_str(value, "topic")?.to_owned(),
                name: required_str(value, "name")?.to_owned(),
                payload: required_value(value, "payload")?.clone(),
            })),
            _ => Err(ProtocolError::InvalidMessage("unknown message type")),
        }
    }
}

impl ListOp {
    pub fn to_value(&self) -> Value {
        match self {
            Self::Reset { rows } => Value::object([
                ("op", Value::from("reset")),
                ("rows", Value::Array(rows.clone())),
            ]),
            Self::Upsert { key, index, row } => {
                let mut entries = vec![
                    (Value::from("op"), Value::from("upsert")),
                    (Value::from("key"), Value::from(key.clone())),
                ];
                if let Some(index) = index {
                    entries.push((Value::from("index"), Value::Unsigned(*index)));
                }
                entries.push((Value::from("row"), row.clone()));
                Value::Map(entries)
            }
            Self::Remove { key } => Value::object([
                ("op", Value::from("remove")),
                ("key", Value::from(key.clone())),
            ]),
            Self::Move { key, index } => Value::object([
                ("op", Value::from("move")),
                ("key", Value::from(key.clone())),
                ("index", Value::Unsigned(*index)),
            ]),
            Self::Patch { key, fields } => Value::object([
                ("op", Value::from("patch")),
                ("key", Value::from(key.clone())),
                ("fields", fields.clone()),
            ]),
        }
    }

    pub fn from_value(value: &Value) -> Result<Self> {
        let op = required_str(value, "op")?;
        match op {
            "reset" => {
                let rows = match value.get("rows") {
                    Some(Value::Array(items)) => items.clone(),
                    Some(_) => {
                        return Err(ProtocolError::InvalidMessage("reset.rows must be an array"))
                    }
                    None => Vec::new(),
                };
                Ok(Self::Reset { rows })
            }
            "upsert" => Ok(Self::Upsert {
                key: required_str(value, "key")?.to_owned(),
                index: optional_u64(value, "index")?,
                row: required_value(value, "row")?.clone(),
            }),
            "remove" => Ok(Self::Remove {
                key: required_str(value, "key")?.to_owned(),
            }),
            "move" => Ok(Self::Move {
                key: required_str(value, "key")?.to_owned(),
                index: required_u64(value, "index")?,
            }),
            "patch" => {
                let fields = value
                    .get("fields")
                    .or_else(|| value.get("row"))
                    .ok_or(ProtocolError::InvalidMessage("missing field: fields"))?
                    .clone();
                Ok(Self::Patch {
                    key: required_str(value, "key")?.to_owned(),
                    fields,
                })
            }
            _ => Err(ProtocolError::InvalidMessage("unknown list op")),
        }
    }
}

fn required_value<'a>(value: &'a Value, key: &str) -> Result<&'a Value> {
    value
        .get(key)
        .ok_or(ProtocolError::InvalidMessage("missing required field"))
}

fn required_str<'a>(value: &'a Value, key: &str) -> Result<&'a str> {
    match required_value(value, key)? {
        Value::Text(s) => Ok(s.as_str()),
        _ => Err(ProtocolError::InvalidMessage("field must be text")),
    }
}

fn optional_str<'a>(value: &'a Value, key: &str) -> Result<Option<&'a str>> {
    match value.get(key) {
        None => Ok(None),
        Some(Value::Text(s)) => Ok(Some(s.as_str())),
        Some(_) => Err(ProtocolError::InvalidMessage("field must be text")),
    }
}

fn required_u64(value: &Value, key: &str) -> Result<u64> {
    match required_value(value, key)? {
        Value::Unsigned(n) => Ok(*n),
        _ => Err(ProtocolError::InvalidMessage(
            "field must be unsigned integer",
        )),
    }
}

fn optional_u64(value: &Value, key: &str) -> Result<Option<u64>> {
    match value.get(key) {
        None => Ok(None),
        Some(Value::Unsigned(n)) => Ok(Some(*n)),
        Some(_) => Err(ProtocolError::InvalidMessage(
            "field must be unsigned integer",
        )),
    }
}

fn required_bool(value: &Value, key: &str) -> Result<bool> {
    match required_value(value, key)? {
        Value::Bool(v) => Ok(*v),
        _ => Err(ProtocolError::InvalidMessage("field must be bool")),
    }
}

fn required_array<'a>(value: &'a Value, key: &str) -> Result<&'a [Value]> {
    match required_value(value, key)? {
        Value::Array(items) => Ok(items.as_slice()),
        _ => Err(ProtocolError::InvalidMessage("field must be array")),
    }
}

fn required_string_array(value: &Value, key: &str) -> Result<Vec<String>> {
    let items = required_array(value, key)?;
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        match item {
            Value::Text(s) => out.push(s.clone()),
            _ => return Err(ProtocolError::InvalidMessage("array item must be text")),
        }
    }
    Ok(out)
}
