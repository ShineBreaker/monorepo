//! 输出后端（计划 §3.9 backend.rs，M2 实现）：
//! 自研 `BufferedBackend` 实现 ratatui `Backend`，所有绘制进 `Vec<u8>`，
//! 每帧 `\x1b[?2026h`(BSU) … diff … `\x1b[?2026l`(ESU) 包裹后**单次 write(2)**。

/// 2026 同步输出支持探测：白名单 + 可选 DECRQM；失败当不支持。
pub fn probe_2026() -> bool {
    todo!("M2: TERM/TERM_PROGRAM 白名单 + DECRQM")
}

/// 帧缓冲后端：draw 期间累积，`flush_frame` 一次性写出。
#[derive(Debug, Default)]
pub struct BufferedBackend {
    buf: Vec<u8>,
}

impl BufferedBackend {
    pub fn new() -> Self {
        Self::default()
    }

    /// 帧结束：包裹 2026（若支持）并单次 write(2) 到 stdout。
    pub fn flush_frame(&mut self, _support_2026: bool) -> std::io::Result<()> {
        todo!("M2: BSU/ESU 包裹 + libc::write 单次写出")
    }
}
