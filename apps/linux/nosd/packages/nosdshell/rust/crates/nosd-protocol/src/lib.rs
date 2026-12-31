#![forbid(unsafe_code)]

//! nosd-protocol：nosDshell 的零依赖 RPC/状态同步协议。
//!
//! wire profile：
//! - 传输：长度前缀帧 `[u32_le payload_len][cbor_bytes]`
//! - 编码：RFC 8949 CBOR 子集（definite length、最短整数编码）
//! - 值类型：Null / Bool / Unsigned / Negative / Float(f64) / Bytes / Text / Array / Map
//! - 限制：默认最大帧 16 MiB、最大嵌套深度 64、拒绝 indefinite length

pub mod cbor;
pub mod error;
pub mod frame;
pub mod message;
pub mod value;

pub use cbor::{decode as decode_cbor, encode as encode_cbor, DecodeLimits};
pub use error::{ProtocolError, Result};
pub use frame::{
    decode_frame, decode_frame_with_limits, encode_frame, read_frame, read_frame_with_limits,
    write_frame, MAX_FRAME_LEN,
};
pub use message::{
    Call, Event, Hello, ListDeltaMsg, ListOp, Message, PatchMsg, Reply, Snapshot, Topics, Welcome,
    PROTOCOL_VERSION,
};
pub use value::Value;

/// 将协议消息编码为长度前缀帧。
pub fn encode_message(message: &Message) -> Result<Vec<u8>> {
    encode_frame(&message.to_value())
}

/// 从长度前缀帧解码协议消息。
pub fn decode_message(bytes: &[u8]) -> Result<Message> {
    let value = decode_frame(bytes)?;
    Message::from_value(&value)
}

/// 从 reader 读取并解码一条协议消息。
pub fn read_message<R: std::io::Read>(reader: &mut R) -> Result<Message> {
    let value = read_frame(reader)?;
    Message::from_value(&value)
}

/// 将协议消息写入 writer。
pub fn write_message<W: std::io::Write>(writer: &mut W, message: &Message) -> Result<()> {
    write_frame(writer, &message.to_value())
}
