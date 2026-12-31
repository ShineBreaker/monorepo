use crate::error::{ProtocolError, Result};
use crate::value::Value;

/// 默认最大嵌套深度，防止恶意深层嵌套耗尽栈。
pub const DEFAULT_MAX_DEPTH: usize = 64;
/// 默认最大输入字节数（与帧上限一致）。
pub const DEFAULT_MAX_INPUT: usize = 16 * 1024 * 1024;
/// 默认单个集合最大元素数（数组元素 / map 键值对）。
pub const DEFAULT_MAX_ITEMS: usize = 256 * 1024;

/// CBOR 解码限制。
#[derive(Clone, Copy, Debug)]
pub struct DecodeLimits {
    pub max_depth: usize,
    pub max_input: usize,
    pub max_items: usize,
    /// 是否拒绝非最短整数编码（canonical / deterministic 约束）。
    pub reject_non_canonical_int: bool,
}

impl Default for DecodeLimits {
    fn default() -> Self {
        Self {
            max_depth: DEFAULT_MAX_DEPTH,
            max_input: DEFAULT_MAX_INPUT,
            max_items: DEFAULT_MAX_ITEMS,
            reject_non_canonical_int: true,
        }
    }
}

/// 将值编码为 RFC 8949 CBOR 字节（definite length，最短整数编码）。
pub fn encode(value: &Value) -> Vec<u8> {
    let mut out = Vec::new();
    encode_into(value, &mut out);
    out
}

/// 将值编码追加到输出缓冲区。
pub fn encode_into(value: &Value, out: &mut Vec<u8>) {
    match value {
        Value::Null => out.push(0xf6),
        Value::Bool(false) => out.push(0xf4),
        Value::Bool(true) => out.push(0xf5),
        Value::Unsigned(n) => encode_head(out, 0, *n),
        Value::Negative(n) => encode_head(out, 1, *n),
        Value::Float(f) => {
            out.push(0xfb);
            out.extend_from_slice(&f.to_bits().to_be_bytes());
        }
        Value::Bytes(bytes) => {
            encode_head(out, 2, bytes.len() as u64);
            out.extend_from_slice(bytes);
        }
        Value::Text(text) => {
            let bytes = text.as_bytes();
            encode_head(out, 3, bytes.len() as u64);
            out.extend_from_slice(bytes);
        }
        Value::Array(items) => {
            encode_head(out, 4, items.len() as u64);
            for item in items {
                encode_into(item, out);
            }
        }
        Value::Map(entries) => {
            encode_head(out, 5, entries.len() as u64);
            for (k, v) in entries {
                encode_into(k, out);
                encode_into(v, out);
            }
        }
    }
}

fn encode_head(out: &mut Vec<u8>, major: u8, value: u64) {
    let mt = major << 5;
    match value {
        0..=23 => out.push(mt | (value as u8)),
        24..=0xff => {
            out.push(mt | 24);
            out.push(value as u8);
        }
        0x100..=0xffff => {
            out.push(mt | 25);
            out.extend_from_slice(&(value as u16).to_be_bytes());
        }
        0x1_0000..=0xffff_ffff => {
            out.push(mt | 26);
            out.extend_from_slice(&(value as u32).to_be_bytes());
        }
        _ => {
            out.push(mt | 27);
            out.extend_from_slice(&value.to_be_bytes());
        }
    }
}

/// 使用默认限制解码单个 CBOR 值，并要求输入恰好被完整消费。
pub fn decode(input: &[u8]) -> Result<Value> {
    decode_with_limits(input, DecodeLimits::default())
}

/// 使用指定限制解码单个 CBOR 值，并要求输入恰好被完整消费。
pub fn decode_with_limits(input: &[u8], limits: DecodeLimits) -> Result<Value> {
    if input.len() > limits.max_input {
        return Err(ProtocolError::FrameTooLarge {
            len: input.len(),
            max: limits.max_input,
        });
    }
    let mut r = Reader {
        input,
        pos: 0,
        limits,
    };
    let value = r.read_value(0)?;
    if r.pos != r.input.len() {
        return Err(ProtocolError::InvalidCbor(
            "trailing bytes after CBOR value",
        ));
    }
    Ok(value)
}

struct Reader<'a> {
    input: &'a [u8],
    pos: usize,
    limits: DecodeLimits,
}

struct Head {
    major: u8,
    arg: u64,
    indefinite: bool,
    ai: u8,
}

impl<'a> Reader<'a> {
    fn read_u8(&mut self) -> Result<u8> {
        let b = *self
            .input
            .get(self.pos)
            .ok_or(ProtocolError::UnexpectedEof)?;
        self.pos += 1;
        Ok(b)
    }

    fn read_bytes(&mut self, len: usize) -> Result<&'a [u8]> {
        let end = self
            .pos
            .checked_add(len)
            .ok_or(ProtocolError::UnexpectedEof)?;
        let slice = self
            .input
            .get(self.pos..end)
            .ok_or(ProtocolError::UnexpectedEof)?;
        self.pos = end;
        Ok(slice)
    }

    fn read_head(&mut self) -> Result<Head> {
        let initial = self.read_u8()?;
        let major = initial >> 5;
        let ai = initial & 0x1f;
        if ai == 31 {
            return Ok(Head {
                major,
                arg: 0,
                indefinite: true,
                ai,
            });
        }
        let (arg, width) = match ai {
            0..=23 => (u64::from(ai), 0u8),
            24 => {
                let b = self.read_u8()?;
                (u64::from(b), 1)
            }
            25 => {
                let bytes = self.read_bytes(2)?;
                (u16::from_be_bytes([bytes[0], bytes[1]]) as u64, 2)
            }
            26 => {
                let bytes = self.read_bytes(4)?;
                (
                    u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as u64,
                    4,
                )
            }
            27 => {
                let bytes = self.read_bytes(8)?;
                (
                    u64::from_be_bytes([
                        bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6],
                        bytes[7],
                    ]),
                    8,
                )
            }
            _ => return Err(ProtocolError::InvalidCbor("invalid additional info")),
        };

        if self.limits.reject_non_canonical_int && width > 0 && is_integer_arg(major) {
            let canonical_width = canonical_width_for(arg);
            if width != canonical_width {
                return Err(ProtocolError::InvalidCbor("non-canonical integer encoding"));
            }
            if width == 1 && arg < 24 {
                return Err(ProtocolError::InvalidCbor("non-canonical integer encoding"));
            }
        }
        Ok(Head {
            major,
            arg,
            indefinite: false,
            ai,
        })
    }

    fn read_value(&mut self, depth: usize) -> Result<Value> {
        if depth > self.limits.max_depth {
            return Err(ProtocolError::NestingTooDeep {
                depth,
                max: self.limits.max_depth,
            });
        }
        let head = self.read_head()?;
        if head.indefinite {
            return Err(ProtocolError::InvalidCbor(
                "indefinite length is not supported",
            ));
        }
        match head.major {
            0 => Ok(Value::Unsigned(head.arg)),
            1 => Ok(Value::Negative(head.arg)),
            2 => {
                let len = self.checked_len(head.arg)?;
                let bytes = self.read_bytes(len)?.to_vec();
                Ok(Value::Bytes(bytes))
            }
            3 => {
                let len = self.checked_len(head.arg)?;
                let bytes = self.read_bytes(len)?;
                let text = std::str::from_utf8(bytes).map_err(|_| ProtocolError::InvalidUtf8)?;
                Ok(Value::Text(text.to_owned()))
            }
            4 => {
                let len = self.checked_len(head.arg)?;
                if len > self.limits.max_items {
                    return Err(ProtocolError::InvalidCbor("array has too many items"));
                }
                let mut items = Vec::with_capacity(len);
                for _ in 0..len {
                    items.push(self.read_value(depth + 1)?);
                }
                Ok(Value::Array(items))
            }
            5 => {
                let len = self.checked_len(head.arg)?;
                if len > self.limits.max_items {
                    return Err(ProtocolError::InvalidCbor("map has too many entries"));
                }
                let mut entries = Vec::with_capacity(len);
                for _ in 0..len {
                    let k = self.read_value(depth + 1)?;
                    let v = self.read_value(depth + 1)?;
                    entries.push((k, v));
                }
                Ok(Value::Map(entries))
            }
            7 => self.read_simple_or_float(head.ai, head.arg),
            _ => Err(ProtocolError::InvalidCbor("unsupported major type")),
        }
    }

    fn checked_len(&self, arg: u64) -> Result<usize> {
        let len =
            usize::try_from(arg).map_err(|_| ProtocolError::InvalidCbor("length overflow"))?;
        if len > self.limits.max_input {
            return Err(ProtocolError::InvalidCbor(
                "declared length exceeds input limit",
            ));
        }
        Ok(len)
    }

    fn read_simple_or_float(&self, ai: u8, arg: u64) -> Result<Value> {
        match ai {
            20 => Ok(Value::Bool(false)),
            21 => Ok(Value::Bool(true)),
            22 => Ok(Value::Null),
            25 => Ok(Value::Float(f64::from(f16_to_f32(arg as u16)))),
            26 => Ok(Value::Float(f64::from(f32::from_bits(arg as u32)))),
            27 => Ok(Value::Float(f64::from_bits(arg))),
            _ => Err(ProtocolError::InvalidCbor(
                "unsupported simple or float value",
            )),
        }
    }
}

fn is_integer_arg(major: u8) -> bool {
    // major 0/1/2/3/4/5 的 arg 是整数或长度；major 7 的 ai 25/26/27 是浮点位模式。
    matches!(major, 0..=5)
}

fn canonical_width_for(value: u64) -> u8 {
    match value {
        0..=23 => 0,
        24..=0xff => 1,
        0x100..=0xffff => 2,
        0x1_0000..=0xffff_ffff => 4,
        _ => 8,
    }
}

fn f16_to_f32(bits: u16) -> f32 {
    let sign = ((bits >> 15) & 0x1) as u32;
    let exp = ((bits >> 10) & 0x1f) as u32;
    let frac = (bits & 0x03ff) as u32;

    let f32_bits = if exp == 0 {
        if frac == 0 {
            sign << 31
        } else {
            // 次正规数：归一化后放入 f32
            let mut e = 127 - 15 + 1;
            let mut f = frac;
            while (f & 0x0400) == 0 {
                f <<= 1;
                e -= 1;
            }
            f &= 0x03ff;
            (sign << 31) | (e << 23) | (f << 13)
        }
    } else if exp == 0x1f {
        // Inf / NaN
        let mantissa = if frac == 0 {
            0
        } else {
            (frac << 13) | 0x4000_0000
        };
        (sign << 31) | (0xff << 23) | mantissa
    } else {
        let e = exp + (127 - 15);
        (sign << 31) | (e << 23) | (frac << 13)
    };
    f32::from_bits(f32_bits)
}
