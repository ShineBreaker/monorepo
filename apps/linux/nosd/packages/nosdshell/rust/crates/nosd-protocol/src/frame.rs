use std::io::{Read, Write};

use crate::cbor::{self, DecodeLimits};
use crate::error::{ProtocolError, Result};
use crate::value::Value;

/// 单帧 payload 上限（16 MiB）。
pub const MAX_FRAME_LEN: usize = 16 * 1024 * 1024;

/// 将 CBOR 值编码为长度前缀帧：`[u32_le payload_len][cbor_bytes]`。
pub fn encode_frame(value: &Value) -> Result<Vec<u8>> {
    let payload = cbor::encode(value);
    if payload.is_empty() {
        return Err(ProtocolError::InvalidFrame("encoded payload is empty"));
    }
    if payload.len() > MAX_FRAME_LEN {
        return Err(ProtocolError::FrameTooLarge {
            len: payload.len(),
            max: MAX_FRAME_LEN,
        });
    }
    let mut out = Vec::with_capacity(4 + payload.len());
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(&payload);
    Ok(out)
}

/// 将长度前缀帧写入 writer。
pub fn write_frame<W: Write>(writer: &mut W, value: &Value) -> Result<()> {
    let frame = encode_frame(value)?;
    writer.write_all(&frame)?;
    writer.flush()?;
    Ok(())
}

/// 从字节切片解码一个完整长度前缀帧，并要求输入恰好等于一帧。
pub fn decode_frame(bytes: &[u8]) -> Result<Value> {
    decode_frame_with_limits(bytes, DecodeLimits::default())
}

/// 从字节切片解码一个完整长度前缀帧，并使用指定 CBOR 限制。
pub fn decode_frame_with_limits(bytes: &[u8], limits: DecodeLimits) -> Result<Value> {
    if bytes.len() < 4 {
        return Err(ProtocolError::UnexpectedEof);
    }
    let len = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
    validate_frame_len(len)?;
    let expected = 4 + len;
    if bytes.len() != expected {
        return Err(ProtocolError::InvalidFrame(
            "input length does not match frame header",
        ));
    }
    let payload = &bytes[4..expected];
    let payload_limits = DecodeLimits {
        max_input: len.min(limits.max_input),
        ..limits
    };
    cbor::decode_with_limits(payload, payload_limits)
}

/// 从 reader 读取一个长度前缀帧。
pub fn read_frame<R: Read>(reader: &mut R) -> Result<Value> {
    read_frame_with_limits(reader, DecodeLimits::default())
}

/// 从 reader 读取一个长度前缀帧，并使用指定 CBOR 限制。
pub fn read_frame_with_limits<R: Read>(reader: &mut R, limits: DecodeLimits) -> Result<Value> {
    let mut header = [0u8; 4];
    reader.read_exact(&mut header)?;
    let len = u32::from_le_bytes(header) as usize;
    validate_frame_len(len)?;
    let mut payload = vec![0u8; len];
    reader.read_exact(&mut payload)?;
    let payload_limits = DecodeLimits {
        max_input: len.min(limits.max_input),
        ..limits
    };
    cbor::decode_with_limits(&payload, payload_limits)
}

fn validate_frame_len(len: usize) -> Result<()> {
    if len == 0 {
        return Err(ProtocolError::InvalidFrame("frame payload length is zero"));
    }
    if len > MAX_FRAME_LEN {
        return Err(ProtocolError::FrameTooLarge {
            len,
            max: MAX_FRAME_LEN,
        });
    }
    Ok(())
}
