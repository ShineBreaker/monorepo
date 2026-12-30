use std::fmt;
use std::io;

/// 协议层统一错误。
#[derive(Debug)]
pub enum ProtocolError {
    /// 底层 I/O 错误。
    Io(io::Error),
    /// 帧长度超过上限或声明长度非法。
    FrameTooLarge { len: usize, max: usize },
    /// 帧长度为 0 或不足以构成合法 CBOR。
    InvalidFrame(&'static str),
    /// CBOR 输入提前结束。
    UnexpectedEof,
    /// CBOR 主类型/附加信息非法。
    InvalidCbor(&'static str),
    /// CBOR 文本不是合法 UTF-8。
    InvalidUtf8,
    /// 嵌套深度超过上限。
    NestingTooDeep { depth: usize, max: usize },
    /// 消息结构不符合 nosd-protocol 约定。
    InvalidMessage(&'static str),
    /// 不支持的协议版本。
    UnsupportedVersion(u64),
}

impl fmt::Display for ProtocolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "io error: {e}"),
            Self::FrameTooLarge { len, max } => {
                write!(f, "frame too large: {len} bytes (max {max})")
            }
            Self::InvalidFrame(msg) => write!(f, "invalid frame: {msg}"),
            Self::UnexpectedEof => write!(f, "unexpected end of CBOR input"),
            Self::InvalidCbor(msg) => write!(f, "invalid CBOR: {msg}"),
            Self::InvalidUtf8 => write!(f, "invalid UTF-8 in CBOR text string"),
            Self::NestingTooDeep { depth, max } => {
                write!(f, "CBOR nesting too deep: {depth} (max {max})")
            }
            Self::InvalidMessage(msg) => write!(f, "invalid protocol message: {msg}"),
            Self::UnsupportedVersion(v) => write!(f, "unsupported protocol version: {v}"),
        }
    }
}

impl std::error::Error for ProtocolError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(e) => Some(e),
            _ => None,
        }
    }
}

impl From<io::Error> for ProtocolError {
    fn from(value: io::Error) -> Self {
        Self::Io(value)
    }
}

pub type Result<T> = std::result::Result<T, ProtocolError>;
