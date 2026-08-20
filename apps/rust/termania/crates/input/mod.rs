//! 输入（计划 §2.3 / §3.8）：`InputEvent` 是判定管线唯一输入（autoplay/回放/真人共用）。
//!
//! 线程模型：输入线程（阻塞读后端）→ ringbuf SPSC → 主线程 drain。
//! 输入线程用 `AudioClock::wall_to_song_ms` 把墙钟戳换算为歌曲时间（计划 §2.2 映射表）。

pub mod evdev;
pub mod kitty;
pub mod sim;

use std::sync::Arc;
use std::time::Instant;

use ringbuf::{traits::*, HeapCons, HeapRb};

use serde::{Deserialize, Serialize};

/// 按键边沿。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum KeyEdge {
    Down,
    Up,
}

/// 输入事件：已换算为歌曲时间（尚未加 audio_offset；offset 在 Judge 侧加，便于回放）。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct InputEvent {
    pub song_time_ms: f64,
    pub lane: u8,
    pub kind: KeyEdge,
}

impl InputEvent {
    pub fn new(song_time_ms: f64, lane: u8, kind: KeyEdge) -> Self {
        Self {
            song_time_ms,
            lane,
            kind,
        }
    }
}

/// 输入后端抽象：输入线程循环 + 墙钟戳。
pub trait InputBackend {
    /// 阻塞读取下一个原始事件（含墙钟戳）。
    /// `deadline`：最晚返回时刻（`None` = 无限等待）；超时返回 `Ok(None)`。
    /// 超时用于输入线程检查停止标志 → `stop()` 的 join 有界，退出/重试不卡死。
    fn next_event(
        &mut self,
        deadline: Option<Instant>,
    ) -> std::io::Result<Option<(Instant, u8, KeyEdge)>>;
    /// 后端名（日志/诊断用）。
    fn name(&self) -> &'static str;
}

/// 配置字符串键位 → crossterm KeyCode（"d"/"space"/"left" 等）。
pub fn parse_key(s: &str) -> Option<crossterm::event::KeyCode> {
    Some(match s.to_ascii_lowercase().as_str() {
        "space" => crossterm::event::KeyCode::Char(' '),
        "enter" | "return" => crossterm::event::KeyCode::Enter,
        "esc" | "escape" => crossterm::event::KeyCode::Esc,
        "tab" => crossterm::event::KeyCode::Tab,
        "backspace" => crossterm::event::KeyCode::Backspace,
        "left" => crossterm::event::KeyCode::Left,
        "right" => crossterm::event::KeyCode::Right,
        "up" => crossterm::event::KeyCode::Up,
        "down" => crossterm::event::KeyCode::Down,
        "home" => crossterm::event::KeyCode::Home,
        "end" => crossterm::event::KeyCode::End,
        "pageup" => crossterm::event::KeyCode::PageUp,
        "pagedown" => crossterm::event::KeyCode::PageDown,
        "delete" | "del" => crossterm::event::KeyCode::Delete,
        "insert" => crossterm::event::KeyCode::Insert,
        other => {
            let c = other.chars().next()?;
            crossterm::event::KeyCode::Char(c)
        }
    })
}

/// 歌曲时钟抽象：输入线程用它做墙钟→歌曲时间换算。
/// 音频路径用 `AudioClock`（权威）；无声卡降级用墙钟模拟（1:1 换算）。
pub trait SongClock: Send + Sync {
    fn song_pos_ms(&self) -> f64;
    fn wall_to_song_ms(&self, wall: Instant) -> f64;
    /// 暂停冻结（Sim 时钟实现；Audio 时钟由 Playback 停流处理，空实现）
    fn pause(&self) {}
    fn resume(&self) {}
}

/// 输入线程控制事件（退出/调试切换等；不与 lane 事件混流）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlEvent {
    Quit,
    ToggleStats,
    /// Esc：暂停/恢复（M4）
    Pause,
    /// R：暂停菜单「重试」（重开本谱）
    Retry,
    /// 数字键 1/2/3：暂停菜单快捷选择（1 继续 / 2 重试 / 3 退出）。
    /// 与 q/Esc/F3 同属「保留键」，从 lane 映射中扣除（默认键位不含数字键）。
    Digit(u8),
    /// offset 实时微调（ms）：`-`/`=` 调 ±1；`_`/`+`（Shift）调 ±10。
    OffsetDelta(i32),
    /// 未映射的普通按键（游玩/暂停中忽略；结算屏作为「任意键退出」）。
    AnyKey,
}

/// 输入线程：持有消费者端 + 线程句柄；`stop`/`drop` 时设置停止标志后 join（有界）。
pub struct InputThread {
    consumer: HeapCons<InputEvent>,
    handle: Option<std::thread::JoinHandle<()>>,
    /// ringbuf 溢出计数（主线程读）
    pub overflows: Arc<std::sync::atomic::AtomicU64>,
    /// 控制事件通道（q/Esc/F3 等；主线程 poll）
    pub controls: Arc<std::sync::Mutex<std::collections::VecDeque<ControlEvent>>>,
    /// 停止标志：`stop()` 置位，输入线程超时醒来后退出（join 有界 ≤ ~100ms）
    stop_flag: Arc<std::sync::atomic::AtomicBool>,
}

impl InputThread {
    /// 启动输入线程。`clock` 用于墙钟→歌曲时间换算；后端已配置键位映射与控制通道。
    /// 后端 `next_event` 带超时阻塞读；事件换算后入队（无锁 SPSC）。
    pub fn start(
        mut backend: Box<dyn InputBackend + Send>,
        clock: Arc<dyn SongClock>,
        controls: Arc<std::sync::Mutex<std::collections::VecDeque<ControlEvent>>>,
    ) -> Self {
        let (producer, consumer) = HeapRb::<InputEvent>::new(1024).split();
        let overflows = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let overflows_t = Arc::clone(&overflows);
        let stop_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop_t = Arc::clone(&stop_flag);
        let handle = std::thread::spawn(move || {
            tracing::info!(backend = backend.name(), "输入线程启动");
            let mut producer = producer;
            loop {
                if stop_t.load(std::sync::atomic::Ordering::Relaxed) {
                    break;
                }
                // 每 100ms 至少醒来一次检查停止标志（join 有界）
                let deadline = Instant::now() + std::time::Duration::from_millis(100);
                match backend.next_event(Some(deadline)) {
                    Ok(Some(raw)) => {
                        let (wall, lane, edge) = raw;
                        let song_time = clock.wall_to_song_ms(wall);
                        let event = InputEvent::new(song_time, lane, edge);
                        if producer.try_push(event).is_err() {
                            overflows_t.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        }
                    }
                    Ok(None) => { /* 超时：回到循环开头检查停止标志 */ }
                    Err(e) => {
                        // 设备暂时不可读（拔插/权限抖动）：不退出线程，稍后重试
                        // （输入线程退出会让结算屏/暂停菜单永久卡死——REVIEW 修复）
                        tracing::warn!(err = %e, "输入后端读取失败，500ms 后重试");
                        std::thread::sleep(std::time::Duration::from_millis(500));
                    }
                }
            }
            tracing::info!(backend = backend.name(), "输入线程退出");
        });
        Self {
            consumer,
            handle: Some(handle),
            overflows,
            controls,
            stop_flag,
        }
    }

    /// 主线程取回待处理控制事件（非阻塞）。
    pub fn poll_controls(&self, out: &mut Vec<ControlEvent>) {
        let mut guard = crate::util::lock_recover(&*self.controls);
        while let Some(ev) = guard.pop_front() {
            out.push(ev);
        }
    }

    /// 主线程非阻塞取回全部待处理事件。
    pub fn drain(&mut self, out: &mut Vec<InputEvent>) {
        while let Some(ev) = self.consumer.try_pop() {
            out.push(ev);
        }
    }

    /// 停止输入线程：置位标志 → join（有界，≤ ~100ms + 后端处理）。
    pub fn stop(&mut self) {
        if let Some(h) = self.handle.take() {
            self.stop_flag
                .store(true, std::sync::atomic::Ordering::Relaxed);
            let _ = h.join();
        }
    }
}

impl Drop for InputThread {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::clock::AudioClock;

    #[test]
    fn parse_key_names() {
        assert_eq!(parse_key("d"), Some(crossterm::event::KeyCode::Char('d')));
        assert_eq!(parse_key("D"), Some(crossterm::event::KeyCode::Char('d')));
        assert_eq!(
            parse_key("space"),
            Some(crossterm::event::KeyCode::Char(' '))
        );
        assert_eq!(parse_key("left"), Some(crossterm::event::KeyCode::Left));
        assert_eq!(parse_key("esc"), Some(crossterm::event::KeyCode::Esc));
        assert_eq!(parse_key(""), None);
    }

    /// 模拟后端：一次性给出预置事件。
    struct MockBackend {
        events: Vec<(Instant, u8, KeyEdge)>,
        /// 事件耗尽后 sleep 后返回 Err（模拟设备不可用）
        fail: bool,
    }
    impl InputBackend for MockBackend {
        fn next_event(
            &mut self,
            _deadline: Option<Instant>,
        ) -> std::io::Result<Option<(Instant, u8, KeyEdge)>> {
            if let Some(ev) = self.events.pop() {
                Ok(Some(ev))
            } else if self.fail {
                std::thread::sleep(std::time::Duration::from_millis(10));
                Err(std::io::Error::new(std::io::ErrorKind::WouldBlock, "done"))
            } else {
                Ok(None)
            }
        }
        fn name(&self) -> &'static str {
            "mock"
        }
    }

    #[test]
    fn thread_pumps_events_to_ringbuf() {
        let clock = Arc::new(AudioClock::new(48_000));
        let backend = Box::new(MockBackend {
            events: vec![
                (Instant::now(), 2, KeyEdge::Down),
                (Instant::now(), 3, KeyEdge::Up),
            ],
            fail: false,
        });
        let controls = Arc::new(std::sync::Mutex::new(std::collections::VecDeque::new()));
        let mut it = InputThread::start(backend, clock, controls);
        std::thread::sleep(std::time::Duration::from_millis(200));
        let mut out = Vec::new();
        it.drain(&mut out);
        assert_eq!(out.len(), 2, "两个事件应被泵入 ringbuf: {out:?}");
        // MockBackend pop 从尾部：先 (3,Up) 后 (2,Down)
        assert_eq!(out[0].lane, 3);
        assert_eq!(out[0].kind, KeyEdge::Up);
        assert_eq!(out[1].lane, 2);
        assert_eq!(out[1].kind, KeyEdge::Down);
        assert_eq!(it.overflows.load(std::sync::atomic::Ordering::Relaxed), 0);
        // stop 应有界返回（不卡死）：设事件耗尽 + 后端持续 Err 也应在 ~1s 内 join
        let t0 = std::time::Instant::now();
        it.stop();
        assert!(
            t0.elapsed() < std::time::Duration::from_secs(2),
            "stop 应有界返回"
        );
    }

    #[test]
    fn stop_returns_when_backend_blocks_forever() {
        // 后端永不返回（deadline 被忽略）：stop 置标志后线程应被唤醒并退出
        struct BlockingBackend;
        impl InputBackend for BlockingBackend {
            fn next_event(
                &mut self,
                _deadline: Option<Instant>,
            ) -> std::io::Result<Option<(Instant, u8, KeyEdge)>> {
                std::thread::sleep(std::time::Duration::from_millis(200));
                Ok(None)
            }
            fn name(&self) -> &'static str {
                "blocking"
            }
        }
        let clock = Arc::new(AudioClock::new(48_000));
        let controls = Arc::new(std::sync::Mutex::new(std::collections::VecDeque::new()));
        let mut it = InputThread::start(Box::new(BlockingBackend), clock, controls);
        let t0 = std::time::Instant::now();
        it.stop();
        assert!(
            t0.elapsed() < std::time::Duration::from_millis(1500),
            "stop 应 ≤1.5s 返回（实际 {}ms）",
            t0.elapsed().as_millis()
        );
    }

    #[test]
    fn backend_error_keeps_thread_alive() {
        // 后端持续 Err：线程应重试而非退出（结算屏/暂停菜单依赖其存活）
        let clock = Arc::new(AudioClock::new(48_000));
        let controls = Arc::new(std::sync::Mutex::new(std::collections::VecDeque::new()));
        let mut it = InputThread::start(
            Box::new(MockBackend {
                events: vec![],
                fail: true,
            }),
            clock,
            controls,
        );
        std::thread::sleep(std::time::Duration::from_millis(200));
        // 线程仍活着（stop 能正常 join 而非 already-joined）
        let t0 = std::time::Instant::now();
        it.stop();
        assert!(t0.elapsed() < std::time::Duration::from_secs(2));
    }
}
