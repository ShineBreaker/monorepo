#![forbid(unsafe_code)]

//! Linux `/dev/rfkill` 的纯 Safe Rust 读取与蓝牙软解锁。
//!
//! 内核 UAPI 事件固定 8 字节：`[u32 idx, u8 type, u8 op, u8 soft, u8 hard]`。
//! 这里只做普通字节读写，不引入 `unsafe`，也不调用 `rfkill` 子进程。

use std::fs::File;
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};

use rustix::fs::{open, Mode, OFlags};

pub const DEFAULT_RFKILL_PATH: &str = "/dev/rfkill";
pub const RFKILL_EVENT_SIZE: usize = 8;

pub const RFKILL_TYPE_BLUETOOTH: u8 = 2;
pub const RFKILL_OP_CHANGE: u8 = 2;

/// 内核 `struct rfkill_event` 的 Rust 映射。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RfkillEvent {
    pub idx: u32,
    pub kind: u8,
    pub op: u8,
    pub soft: u8,
    pub hard: u8,
}

impl RfkillEvent {
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != RFKILL_EVENT_SIZE {
            return None;
        }
        Some(Self {
            idx: u32::from_ne_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
            kind: bytes[4],
            op: bytes[5],
            soft: bytes[6],
            hard: bytes[7],
        })
    }

    pub fn encode(&self) -> [u8; RFKILL_EVENT_SIZE] {
        let idx = self.idx.to_ne_bytes();
        [idx[0], idx[1], idx[2], idx[3], self.kind, self.op, self.soft, self.hard]
    }
}

/// 解析连续事件字节流，尾部不完整的片段直接忽略。
pub fn decode_events(bytes: &[u8]) -> Vec<RfkillEvent> {
    bytes
        .as_chunks::<RFKILL_EVENT_SIZE>()
        .0
        .iter()
        .filter_map(|chunk| RfkillEvent::decode(chunk))
        .collect()
}

/// 计算需要写回的蓝牙软解锁事件：仅针对当前 soft-blocked 的蓝牙条目。
pub fn soft_unblock_events(events: &[RfkillEvent]) -> Vec<RfkillEvent> {
    events
        .iter()
        .filter(|event| event.kind == RFKILL_TYPE_BLUETOOTH && event.soft != 0)
        .map(|event| RfkillEvent {
            idx: event.idx,
            kind: RFKILL_TYPE_BLUETOOTH,
            op: RFKILL_OP_CHANGE,
            soft: 0,
            hard: 0,
        })
        .collect()
}

/// 事件列表中是否存在被 rfkill 阻塞的蓝牙设备。
pub fn bluetooth_blocked(events: &[RfkillEvent]) -> bool {
    events
        .iter()
        .any(|event| event.kind == RFKILL_TYPE_BLUETOOTH && (event.soft != 0 || event.hard != 0))
}

/// 以 `O_NONBLOCK` 打开设备或文件。`/dev/rfkill` 是字符设备，阻塞打开后的
/// `read_to_end` 在读完初始事件后不会返回 EOF，而是永久挂起。
fn open_nonblocking(path: &Path, read_write: bool) -> io::Result<File> {
    let access = if read_write { OFlags::RDWR } else { OFlags::RDONLY };
    let fd = open(
        path,
        access | OFlags::NONBLOCK | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(io::Error::from)?;
    Ok(File::from(fd))
}

/// 读取当前已就绪的 rfkill 事件，读到 `WouldBlock` / EOF 即停止。
fn read_available_events(file: &mut File) -> io::Result<Vec<RfkillEvent>> {
    let mut bytes = Vec::new();
    let mut buf = [0u8; 256];
    loop {
        match file.read(&mut buf) {
            Ok(0) => break,
            Ok(read) => bytes.extend_from_slice(&buf[..read]),
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            Err(err) if err.kind() == ErrorKind::WouldBlock => break,
            Err(err) => return Err(err),
        }
    }
    Ok(decode_events(&bytes))
}

pub fn read_events_at(path: &Path) -> io::Result<Vec<RfkillEvent>> {
    let mut file = open_nonblocking(path, false)?;
    read_available_events(&mut file)
}

/// 只读探测路径；缺失/无权限/非 rfkill 设备统一视为未阻塞。
pub fn bluetooth_blocked_at(path: &Path) -> bool {
    read_events_at(path)
        .map(|events| bluetooth_blocked(&events))
        .unwrap_or(false)
}

/// 软解锁蓝牙。路径缺失或无权限时返回 `Ok(false)`，不崩溃、不抛错。
///
/// 返回 `Ok(true)` 表示至少写入了一条蓝牙软解锁事件。
pub fn soft_unblock_bluetooth_at(path: &Path) -> io::Result<bool> {
    let mut file = match open_nonblocking(path, true) {
        Ok(file) => file,
        Err(err) if matches!(err.kind(), ErrorKind::NotFound | ErrorKind::PermissionDenied) => {
            return Ok(false);
        }
        Err(err) => return Err(err),
    };

    let events = read_available_events(&mut file)?;
    let changes = soft_unblock_events(&events);
    if changes.is_empty() {
        return Ok(false);
    }
    for change in changes {
        file.write_all(&change.encode())?;
    }
    let _ = file.flush();
    Ok(true)
}

/// 默认 `/dev/rfkill` 的软解锁入口。
pub fn soft_unblock_bluetooth() -> io::Result<bool> {
    soft_unblock_bluetooth_at(&PathBuf::from(DEFAULT_RFKILL_PATH))
}
