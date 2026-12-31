//! 纯 Safe Rust 的 PulseAudio native socket 最小客户端。
//!
//! 仅实现采集 `@DEFAULT_MONITOR@` 所需的协议子集：
//! - `PA_COMMAND_AUTH` (8)
//! - `PA_COMMAND_SET_CLIENT_NAME` (9)
//! - `PA_COMMAND_CREATE_RECORD_STREAM` (5)
//! - `PA_COMMAND_DELETE_RECORD_STREAM` (6)
//!
//! 帧格式为 20 字节大端包头 `[len, channel, offset_hi, offset_lo, flags]` +
//! tagstruct 负载；控制命令 channel 为 `0xffff_ffff`，PCM 数据包 channel 为
//! 建流回复分配的流 channel。零外部 crate。

use std::env;
use std::fmt;
use std::fs;
use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// 客户端协议版本（与 libpulse 17 一致；不声明 SHM/MEMFD 标志，走 socket 内联 PCM）。
pub const PROTOCOL_VERSION: u32 = 35;
pub const SAMPLE_RATE: u32 = 44_100;
pub const CHANNELS: u8 = 1;
/// `PA_SAMPLE_FLOAT32LE` 枚举值。
pub const SAMPLE_FORMAT_FLOAT32LE: u8 = 5;
/// 约 20 ms @ 44.1 kHz 单声道 f32le（882 帧 × 4 字节）。
pub const FRAGSIZE_BYTES: u32 = 3_528;

pub const COMMAND_ERROR: u32 = 0;
pub const COMMAND_REPLY: u32 = 2;
pub const COMMAND_CREATE_RECORD_STREAM: u32 = 5;
pub const COMMAND_DELETE_RECORD_STREAM: u32 = 6;
pub const COMMAND_AUTH: u32 = 8;
pub const COMMAND_SET_CLIENT_NAME: u32 = 9;

const CHANNEL_CONTROL: u32 = u32::MAX;
const COOKIE_LENGTH: usize = 256;
const MAX_PACKET_LEN: u32 = 1024 * 1024;
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(3);
const DELETE_TIMEOUT: Duration = Duration::from_millis(200);

// tagstruct 类型字符（与 PulseAudio / PipeWire 的 wire 编码一致）。
const TAG_STRING: u8 = b't';
const TAG_STRING_NULL: u8 = b'N';
const TAG_U32: u8 = b'L';
const TAG_U8: u8 = b'B';
const TAG_SAMPLE_SPEC: u8 = b'a';
const TAG_ARBITRARY: u8 = b'x';
const TAG_BOOLEAN_TRUE: u8 = b'1';
const TAG_BOOLEAN_FALSE: u8 = b'0';
const TAG_CHANNEL_MAP: u8 = b'm';
const TAG_CVOLUME: u8 = b'v';
const TAG_PROPLIST: u8 = b'P';

/// Pulse 客户端错误。
#[derive(Debug)]
pub enum PulseError {
    Io(io::Error),
    Protocol(String),
    /// 服务端 `PA_COMMAND_ERROR` 回复，附带 PA 错误码。
    Server(u32),
    Timeout,
    Closed,
}

impl fmt::Display for PulseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(err) => write!(f, "io error: {err}"),
            Self::Protocol(msg) => write!(f, "protocol error: {msg}"),
            Self::Server(code) => write!(f, "server error code {code}"),
            Self::Timeout => write!(f, "timeout"),
            Self::Closed => write!(f, "stream closed"),
        }
    }
}

impl std::error::Error for PulseError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            _ => None,
        }
    }
}

impl From<io::Error> for PulseError {
    fn from(err: io::Error) -> Self {
        Self::Io(err)
    }
}

/// 解析 Pulse 服务器地址（纯函数，便于测试）。
///
/// 优先使用 `PULSE_SERVER` 中的 `unix:` 项（多个空格分隔项取第一个 `unix:`）；
/// 若设置了 `PULSE_SERVER` 但没有任何 `unix:` 项，返回 `None`。
/// 否则使用 `$XDG_RUNTIME_DIR/pulse/native`。
pub fn resolve_socket_path_from(
    pulse_server: Option<&str>,
    xdg_runtime_dir: Option<&str>,
) -> Option<PathBuf> {
    if let Some(server) = pulse_server {
        let trimmed = server.trim();
        if !trimmed.is_empty() {
            for item in trimmed.split_whitespace() {
                if let Some(rest) = item.strip_prefix("unix:") {
                    if !rest.is_empty() {
                        return Some(PathBuf::from(rest));
                    }
                }
            }
            return None;
        }
    }
    let runtime = xdg_runtime_dir?.trim();
    if runtime.is_empty() {
        return None;
    }
    Some(PathBuf::from(runtime).join("pulse").join("native"))
}

/// 解析当前环境的 Pulse native socket 路径。
pub fn resolve_socket_path() -> Option<PathBuf> {
    let pulse_server = env::var("PULSE_SERVER").ok();
    let runtime = env::var("XDG_RUNTIME_DIR").ok();
    resolve_socket_path_from(pulse_server.as_deref(), runtime.as_deref())
}

/// 读取 256 字节认证 cookie；文件缺失或长度不符时返回全零。
pub fn read_cookie() -> [u8; COOKIE_LENGTH] {
    let mut cookie = [0u8; COOKIE_LENGTH];
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(path) = env::var_os("PULSE_COOKIE") {
        if !path.is_empty() {
            candidates.push(PathBuf::from(path));
        }
    }
    if let Some(dir) = env::var_os("XDG_CONFIG_HOME") {
        if !dir.is_empty() {
            candidates.push(PathBuf::from(dir).join("pulse").join("cookie"));
        }
    }
    if let Some(home) = env::var_os("HOME") {
        if !home.is_empty() {
            candidates.push(
                PathBuf::from(home)
                    .join(".config")
                    .join("pulse")
                    .join("cookie"),
            );
        }
    }
    for path in candidates {
        if let Ok(bytes) = fs::read(&path) {
            if bytes.len() == COOKIE_LENGTH {
                cookie.copy_from_slice(&bytes);
                return cookie;
            }
        }
    }
    cookie
}

struct TagWriter {
    buf: Vec<u8>,
}

impl TagWriter {
    fn new() -> Self {
        Self { buf: Vec::new() }
    }

    fn u8(&mut self, value: u8) {
        self.buf.push(TAG_U8);
        self.buf.push(value);
    }

    fn u32(&mut self, value: u32) {
        self.buf.push(TAG_U32);
        self.buf.extend_from_slice(&value.to_be_bytes());
    }

    fn boolean(&mut self, value: bool) {
        self.buf.push(if value {
            TAG_BOOLEAN_TRUE
        } else {
            TAG_BOOLEAN_FALSE
        });
    }

    fn string(&mut self, value: &str) {
        self.buf.push(TAG_STRING);
        self.buf.extend_from_slice(value.as_bytes());
        self.buf.push(0);
    }

    fn arbitrary(&mut self, data: &[u8]) {
        self.buf.push(TAG_ARBITRARY);
        self.buf
            .extend_from_slice(&(data.len() as u32).to_be_bytes());
        self.buf.extend_from_slice(data);
    }

    fn sample_spec(&mut self, format: u8, channels: u8, rate: u32) {
        self.buf.push(TAG_SAMPLE_SPEC);
        self.buf.push(format);
        self.buf.push(channels);
        self.buf.extend_from_slice(&rate.to_be_bytes());
    }

    fn channel_map(&mut self, positions: &[u8]) {
        self.buf.push(TAG_CHANNEL_MAP);
        self.buf.push(positions.len() as u8);
        self.buf.extend_from_slice(positions);
    }

    fn cvolume(&mut self, values: &[u32]) {
        self.buf.push(TAG_CVOLUME);
        self.buf.push(values.len() as u8);
        for value in values {
            self.buf.extend_from_slice(&value.to_be_bytes());
        }
    }

    fn proplist(&mut self, entries: &[(&str, &str)]) {
        self.buf.push(TAG_PROPLIST);
        for (key, value) in entries {
            self.string(key);
            let mut bytes = Vec::with_capacity(value.len() + 1);
            bytes.extend_from_slice(value.as_bytes());
            bytes.push(0);
            self.u32(bytes.len() as u32);
            self.arbitrary(&bytes);
        }
        self.buf.push(TAG_STRING_NULL);
    }

    fn into_bytes(self) -> Vec<u8> {
        self.buf
    }
}

struct TagReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> TagReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn rest(&self) -> &'a [u8] {
        &self.data[self.pos.min(self.data.len())..]
    }

    fn take_u8(&mut self) -> Result<u8, PulseError> {
        let byte = *self
            .data
            .get(self.pos)
            .ok_or_else(|| PulseError::Protocol("truncated tagstruct".to_owned()))?;
        self.pos += 1;
        Ok(byte)
    }

    fn expect_tag(&mut self, expected: u8) -> Result<(), PulseError> {
        let tag = self.take_u8()?;
        if tag != expected {
            return Err(PulseError::Protocol(format!(
                "unexpected tag {:?}, expected {:?}",
                tag as char, expected as char
            )));
        }
        Ok(())
    }

    fn u32(&mut self) -> Result<u32, PulseError> {
        self.expect_tag(TAG_U32)?;
        let bytes = self
            .data
            .get(self.pos..self.pos + 4)
            .ok_or_else(|| PulseError::Protocol("truncated u32".to_owned()))?;
        self.pos += 4;
        Ok(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    #[cfg(test)]
    fn boolean(&mut self) -> Result<bool, PulseError> {
        let tag = self.take_u8()?;
        match tag {
            TAG_BOOLEAN_TRUE => Ok(true),
            TAG_BOOLEAN_FALSE => Ok(false),
            _ => Err(PulseError::Protocol("expected boolean tag".to_owned())),
        }
    }
}

fn is_timeout(err: &io::Error) -> bool {
    matches!(
        err.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
    )
}

fn write_packet(stream: &mut UnixStream, channel: u32, payload: &[u8]) -> Result<(), PulseError> {
    let mut header = [0u8; 20];
    header[0..4].copy_from_slice(&(payload.len() as u32).to_be_bytes());
    header[4..8].copy_from_slice(&channel.to_be_bytes());
    stream.write_all(&header)?;
    stream.write_all(payload)?;
    Ok(())
}

fn read_exact_with_timeout(
    stream: &mut UnixStream,
    buf: &mut [u8],
    timeout: Duration,
) -> Result<(), PulseError> {
    stream.set_read_timeout(Some(timeout))?;
    match stream.read_exact(buf) {
        Ok(()) => Ok(()),
        Err(err) if is_timeout(&err) => Err(PulseError::Timeout),
        Err(err) => Err(PulseError::Io(err)),
    }
}

/// 读取一个完整数据包；若在包头首字节前超时返回 [`None`]（不消耗任何字节）。
fn read_packet(
    stream: &mut UnixStream,
    timeout: Duration,
) -> Result<Option<(u32, Vec<u8>)>, PulseError> {
    stream.set_read_timeout(Some(timeout))?;
    let mut header = [0u8; 20];
    loop {
        match stream.read(&mut header[..1]) {
            Ok(0) => return Err(PulseError::Closed),
            Ok(_) => break,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) if is_timeout(&err) => return Ok(None),
            Err(err) => return Err(PulseError::Io(err)),
        }
    }
    read_exact_with_timeout(stream, &mut header[1..], timeout)?;
    let length = u32::from_be_bytes([header[0], header[1], header[2], header[3]]);
    let channel = u32::from_be_bytes([header[4], header[5], header[6], header[7]]);
    if length > MAX_PACKET_LEN {
        return Err(PulseError::Protocol(format!(
            "packet too large: {length} bytes"
        )));
    }
    let mut payload = vec![0u8; length as usize];
    if length > 0 {
        read_exact_with_timeout(stream, &mut payload, timeout)?;
    }
    Ok(Some((channel, payload)))
}

fn wait_reply(
    stream: &mut UnixStream,
    expected_tag: u32,
    timeout: Duration,
    ignore_channel: Option<u32>,
) -> Result<Vec<u8>, PulseError> {
    let deadline = Instant::now() + timeout;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(PulseError::Timeout);
        }
        let Some((channel, payload)) = read_packet(stream, remaining)? else {
            return Err(PulseError::Timeout);
        };
        if ignore_channel == Some(channel) {
            // 录音流仍在推送的 PCM 数据包：等待回复期间丢弃。
            continue;
        }
        let mut reader = TagReader::new(&payload);
        let Ok(command) = reader.u32() else {
            continue;
        };
        let Ok(tag) = reader.u32() else {
            continue;
        };
        if tag != expected_tag {
            continue;
        }
        match command {
            COMMAND_REPLY => return Ok(reader.rest().to_vec()),
            COMMAND_ERROR => {
                let code = reader.u32().unwrap_or(u32::MAX);
                return Err(PulseError::Server(code));
            }
            _ => continue,
        }
    }
}

fn send_command(
    stream: &mut UnixStream,
    command: u32,
    tag: u32,
    args: Vec<u8>,
) -> Result<(), PulseError> {
    let mut writer = TagWriter::new();
    writer.u32(command);
    writer.u32(tag);
    let mut bytes = writer.into_bytes();
    bytes.extend_from_slice(&args);
    write_packet(stream, CHANNEL_CONTROL, &bytes)
}

/// 已建立的 Pulse 录音流。
#[derive(Debug)]
pub struct PulseRecordStream {
    stream: Option<UnixStream>,
    stream_channel: u32,
    next_tag: u32,
    closed: bool,
}

impl PulseRecordStream {
    /// 连接 `path` 上的 Pulse native socket，完成 AUTH、SET_CLIENT_NAME 与
    /// CREATE_RECORD_STREAM（f32le/1ch/44.1kHz，源 `@DEFAULT_MONITOR@`）。
    pub fn open(path: &Path) -> Result<Self, PulseError> {
        let mut stream = UnixStream::connect(path)?;

        // AUTH
        let cookie = read_cookie();
        let mut args = TagWriter::new();
        args.u32(PROTOCOL_VERSION);
        args.arbitrary(&cookie);
        send_command(&mut stream, COMMAND_AUTH, 1, args.into_bytes())?;
        let reply = wait_reply(&mut stream, 1, HANDSHAKE_TIMEOUT, None)?;
        let mut reader = TagReader::new(&reply);
        let _server_version = reader.u32()?;

        // SET_CLIENT_NAME：协议 v13+ 接收 proplist
        let mut args = TagWriter::new();
        args.proplist(&[("application.name", "nosd-daemon")]);
        send_command(&mut stream, COMMAND_SET_CLIENT_NAME, 2, args.into_bytes())?;
        let reply = wait_reply(&mut stream, 2, HANDSHAKE_TIMEOUT, None)?;
        if !reply.is_empty() {
            let mut reader = TagReader::new(&reply);
            // v13+ 回复带 client index
            let _ = reader.u32();
        }

        // CREATE_RECORD_STREAM（协议 v35 所需全部字段）
        let mut args = TagWriter::new();
        args.sample_spec(SAMPLE_FORMAT_FLOAT32LE, CHANNELS, SAMPLE_RATE);
        args.channel_map(&[0]); // PA_CHANNEL_POSITION_MONO
        args.u32(u32::MAX); // source_index = PA_INVALID_INDEX
        args.string("@DEFAULT_MONITOR@");
        args.u32(u32::MAX); // maxlength：由服务端决定
        args.boolean(false); // corked
        args.u32(FRAGSIZE_BYTES); // fragsize
        // v12+ 附加标志
        args.boolean(false); // no_remap
        args.boolean(false); // no_remix
        args.boolean(false); // fix_format
        args.boolean(false); // fix_rate
        args.boolean(false); // fix_channels
        args.boolean(false); // no_move
        args.boolean(false); // variable_rate
        // v13+ 字段
        args.boolean(false); // peak_detect
        args.boolean(true); // adjust_latency
        args.proplist(&[
            ("application.name", "nosd-daemon"),
            ("media.name", "nosd-spectrum"),
        ]);
        args.u32(u32::MAX); // direct_on_input_idx
        // v14+
        args.boolean(false); // early_requests
        // v15+
        // dont_inhibit_auto_suspend 必须为 false：PipeWire-Pulse 在
        // stream_param_changed 中把被动流（PW_KEY_NODE_PASSIVE，对应此标志为
        // true）的创建回复延迟到 link 建立之后；默认 sink 空闲/挂起时被动流
        // 不会驱动 monitor 源建链，CREATE_RECORD_STREAM 将永远等不到回复
        // （3s 握手超时）。主动采集流可立即连接并回复；空闲省电由上层严格
        // 双重门控 + 500 ms 静音释放流保证。
        args.boolean(false); // dont_inhibit_auto_suspend
        args.boolean(false); // fail_on_suspend
        // v22+
        args.u8(0); // n_formats
        args.cvolume(&[0x0001_0000]); // PA_VOLUME_NORM
        args.boolean(false); // muted
        args.boolean(false); // volume_set
        args.boolean(false); // muted_set
        args.boolean(false); // relative_volume
        args.boolean(false); // passthrough

        send_command(&mut stream, COMMAND_CREATE_RECORD_STREAM, 3, args.into_bytes())?;
        let reply = wait_reply(&mut stream, 3, HANDSHAKE_TIMEOUT, None)?;
        let mut reader = TagReader::new(&reply);
        let stream_channel = reader.u32()?;

        Ok(Self {
            stream: Some(stream),
            stream_channel,
            next_tag: 4,
            closed: false,
        })
    }

    /// 录音流所在 channel（create 回复的第一个 u32）。
    pub fn channel(&self) -> u32 {
        self.stream_channel
    }

    /// 读取一个 PCM 数据包（f32le 样本）。
    ///
    /// - 超时无包返回 `Ok(None)`；
    /// - 控制 channel 上的 STARTED / REQUEST / SUSPENDED 等事件被忽略；
    /// - 收到针对流的错误或连接断开返回 `Err`。
    pub fn read_pcm(&mut self, timeout: Duration) -> Result<Option<Vec<f32>>, PulseError> {
        let timeout = timeout.max(Duration::from_millis(1));
        let stream = self.stream.as_mut().ok_or(PulseError::Closed)?;
        loop {
            let Some((channel, payload)) = read_packet(stream, timeout)? else {
                return Ok(None);
            };
            if channel == self.stream_channel {
                let count = payload.len() / 4;
                let mut samples = Vec::with_capacity(count);
                for chunk in payload.as_chunks::<4>().0.iter() {
                    samples.push(f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
                }
                return Ok(Some(samples));
            }
            // 控制包：错误则上报，其余事件（REQUEST/STARTED/SUSPENDED 等）忽略。
            if payload.len() >= 10 {
                let mut reader = TagReader::new(&payload);
                if let (Ok(command), Ok(_tag)) = (reader.u32(), reader.u32()) {
                    if command == COMMAND_ERROR {
                        let code = reader.u32().unwrap_or(u32::MAX);
                        return Err(PulseError::Server(code));
                    }
                }
            }
        }
    }

    /// 发送 `DELETE_RECORD_STREAM` 释放录音流并关闭 socket（幂等）。
    pub fn close(&mut self) -> Result<(), PulseError> {
        if self.closed {
            return Ok(());
        }
        self.closed = true;
        let Some(mut stream) = self.stream.take() else {
            return Ok(());
        };
        let tag = self.next_tag;
        self.next_tag = self.next_tag.wrapping_add(1);
        let mut args = TagWriter::new();
        args.u32(self.stream_channel);
        let result = match send_command(
            &mut stream,
            COMMAND_DELETE_RECORD_STREAM,
            tag,
            args.into_bytes(),
        ) {
            Ok(()) => {
                wait_reply(&mut stream, tag, DELETE_TIMEOUT, Some(self.stream_channel))
                    .map(|_| ())
            }
            Err(err) => Err(err),
        };
        let _ = stream.shutdown(Shutdown::Both);
        drop(stream);
        result
    }
}

impl Drop for PulseRecordStream {
    fn drop(&mut self) {
        let _ = self.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tag_writer_encodes_primitive_types() {
        let mut w = TagWriter::new();
        w.u32(0x0102_0304);
        assert_eq!(w.into_bytes(), [b'L', 1, 2, 3, 4]);

        let mut w = TagWriter::new();
        w.u8(7);
        assert_eq!(w.into_bytes(), [b'B', 7]);

        let mut w = TagWriter::new();
        w.boolean(true);
        w.boolean(false);
        assert_eq!(w.into_bytes(), [b'1', b'0']);

        let mut w = TagWriter::new();
        w.string("ab");
        assert_eq!(w.into_bytes(), [b't', b'a', b'b', 0]);

        let mut w = TagWriter::new();
        w.arbitrary(&[9, 8]);
        assert_eq!(
            w.into_bytes(),
            [b'x', 0, 0, 0, 2, 9, 8]
        );
    }

    #[test]
    fn tag_writer_encodes_composite_types() {
        let mut w = TagWriter::new();
        w.sample_spec(SAMPLE_FORMAT_FLOAT32LE, CHANNELS, SAMPLE_RATE);
        assert_eq!(
            w.into_bytes(),
            [b'a', 5, 1, 0, 0, 0xac, 0x44]
        );

        let mut w = TagWriter::new();
        w.channel_map(&[0]);
        assert_eq!(w.into_bytes(), [b'm', 1, 0]);

        let mut w = TagWriter::new();
        w.cvolume(&[0x0001_0000]);
        assert_eq!(w.into_bytes(), [b'v', 1, 0, 1, 0, 0]);

        let mut w = TagWriter::new();
        w.proplist(&[("k", "v")]);
        assert_eq!(
            w.into_bytes(),
            [
                b'P', b't', b'k', 0, b'L', 0, 0, 0, 2, b'x', 0, 0, 0, 2, b'v', 0, b'N'
            ]
        );
    }

    #[test]
    fn tag_reader_roundtrips_and_rejects_bad_tags() {
        let mut w = TagWriter::new();
        w.u32(42);
        w.boolean(true);
        w.boolean(false);
        let bytes = w.into_bytes();
        let mut reader = TagReader::new(&bytes);
        assert_eq!(reader.u32().unwrap(), 42);
        assert!(reader.boolean().unwrap());
        assert!(!reader.boolean().unwrap());

        let mut bad = TagReader::new(&[b'B', 1]);
        assert!(matches!(bad.u32(), Err(PulseError::Protocol(_))));

        let mut truncated = TagReader::new(&[b'L', 1, 2]);
        assert!(matches!(truncated.u32(), Err(PulseError::Protocol(_))));
    }

    #[test]
    fn socket_path_resolution_prefers_pulse_server_unix() {
        assert_eq!(
            resolve_socket_path_from(Some("unix:/tmp/a.sock"), Some("/run/user/7")),
            Some(PathBuf::from("/tmp/a.sock"))
        );
        assert_eq!(
            resolve_socket_path_from(
                Some("tcp:localhost unix:/tmp/b.sock unix:/tmp/c.sock"),
                Some("/run/user/7")
            ),
            Some(PathBuf::from("/tmp/b.sock"))
        );
        assert_eq!(
            resolve_socket_path_from(Some("tcp:localhost"), Some("/run/user/7")),
            None
        );
        assert_eq!(
            resolve_socket_path_from(None, Some("/run/user/7")),
            Some(PathBuf::from("/run/user/7/pulse/native"))
        );
        assert_eq!(resolve_socket_path_from(None, None), None);
    }
}
