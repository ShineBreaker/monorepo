//! evdev 低延迟输入后端（计划 §3.8 evdev.rs，M5 实现，feature-gated）。
//! EVIOCGRAB 独占 + 内核时间戳；`InputEvent::timestamp()` 已转 `SystemTime`
//! （CLOCK_REALTIME），需换算到 `Instant`（CLOCK_MONOTONIC）：启动差值 + 每 5s 校准
//! （REVIEW P1-3）。

#![cfg(feature = "evdev")]

use std::collections::VecDeque;
use std::io;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use evdev::{Device, Key};

use crossterm::event::KeyCode;

use super::{ControlEvent, InputBackend, KeyEdge};

/// udev 规则（权限失败时打印指引）
const UDEV_RULE: &str = r#"SUBSYSTEM=="input", KERNEL=="event*", ATTRS{name}=="*", MODE="0660", GROUP="input", TAG+="uaccess""#;

/// 打开 /dev/input 设备列表（key_map 为 crossterm 键码）。
/// `controls`：控制事件通道（q/Esc/r → 退出/暂停/重试），evdev 独占键盘后主线程无法读 stdin，
/// 故控制键必须在此后端内捕获并推入通道。
pub fn open_keyboard(
    key_map: &[(KeyCode, u8)],
    controls: Arc<Mutex<VecDeque<ControlEvent>>>,
) -> Result<EvdevBackend, EvdevOpenError> {
    let dir = std::path::Path::new("/dev/input");
    let entries = std::fs::read_dir(dir).map_err(|e| EvdevOpenError::Io {
        source: e,
        hint: UDEV_RULE.to_string(),
    })?;
    let needed: Vec<Key> = key_map
        .iter()
        .filter_map(|(code, _)| keycode_to_key(*code))
        .collect();
    if needed.len() < 3 {
        return Err(EvdevOpenError::NoDevice {
            hint: "键位映射无法转换为 evdev 键码（仅支持字母/数字/空格等标准键）".into(),
        });
    }

    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("event") {
            continue;
        }
        let mut device = match Device::open(&path) {
            Ok(d) => d,
            Err(e) => {
                tracing::debug!(path = %path.display(), err = %e, "打开 evdev 设备失败");
                continue;
            }
        };
        let name = device.name().unwrap_or("?").to_string();
        let supported = device
            .supported_keys()
            .map(|keys| needed.iter().filter(|k| keys.contains(**k)).count())
            .unwrap_or(0);
        tracing::info!(path = %path.display(), name = %name, matched = supported, "候选 evdev 设备");
        // 支持全部所需键 → 命中键盘
        if supported == needed.len() {
            if let Err(e) = device.grab() {
                tracing::warn!(path = %path.display(), err = %e, "grab 失败");
                return Err(EvdevOpenError::Io {
                    source: e,
                    hint: UDEV_RULE.to_string(),
                });
            }
            tracing::info!(path = %path.display(), name = %name, "evdev 键盘已独占（EVIOCGRAB）");
            return Ok(EvdevBackend::new(device, key_map.to_vec(), controls));
        }
    }
    Err(EvdevOpenError::NoDevice {
        hint: format!(
            "未找到支持所需键位的键盘设备。若权限不足，请安装 udev 规则：\n  {UDEV_RULE}\n并重新插拔键盘"
        ),
    })
}

/// evdev 键码转换（字母/数字/空格/方向键；Linux 键码非连续，显式映射）。
fn keycode_to_key(code: KeyCode) -> Option<Key> {
    use evdev::Key as K;
    let k = match code {
        crossterm::event::KeyCode::Char(c) => {
            let upper = c.to_ascii_uppercase();
            match upper {
                'A' => K::KEY_A,
                'B' => K::KEY_B,
                'C' => K::KEY_C,
                'D' => K::KEY_D,
                'E' => K::KEY_E,
                'F' => K::KEY_F,
                'G' => K::KEY_G,
                'H' => K::KEY_H,
                'I' => K::KEY_I,
                'J' => K::KEY_J,
                'K' => K::KEY_K,
                'L' => K::KEY_L,
                'M' => K::KEY_M,
                'N' => K::KEY_N,
                'O' => K::KEY_O,
                'P' => K::KEY_P,
                'Q' => K::KEY_Q,
                'R' => K::KEY_R,
                'S' => K::KEY_S,
                'T' => K::KEY_T,
                'U' => K::KEY_U,
                'V' => K::KEY_V,
                'W' => K::KEY_W,
                'X' => K::KEY_X,
                'Y' => K::KEY_Y,
                'Z' => K::KEY_Z,
                '0' => K::KEY_0,
                '1' => K::KEY_1,
                '2' => K::KEY_2,
                '3' => K::KEY_3,
                '4' => K::KEY_4,
                '5' => K::KEY_5,
                '6' => K::KEY_6,
                '7' => K::KEY_7,
                '8' => K::KEY_8,
                '9' => K::KEY_9,
                ' ' => K::KEY_SPACE,
                _ => return None,
            }
        }
        crossterm::event::KeyCode::Enter => K::KEY_ENTER,
        crossterm::event::KeyCode::Tab => K::KEY_TAB,
        crossterm::event::KeyCode::Backspace => K::KEY_BACKSPACE,
        crossterm::event::KeyCode::Esc => K::KEY_ESC,
        crossterm::event::KeyCode::Left => K::KEY_LEFT,
        crossterm::event::KeyCode::Right => K::KEY_RIGHT,
        crossterm::event::KeyCode::Up => K::KEY_UP,
        crossterm::event::KeyCode::Down => K::KEY_DOWN,
        crossterm::event::KeyCode::Home => K::KEY_HOME,
        crossterm::event::KeyCode::End => K::KEY_END,
        crossterm::event::KeyCode::PageUp => K::KEY_PAGEUP,
        crossterm::event::KeyCode::PageDown => K::KEY_PAGEDOWN,
        crossterm::event::KeyCode::Delete => K::KEY_DELETE,
        crossterm::event::KeyCode::Insert => K::KEY_INSERT,
        _ => return None,
    };
    Some(k)
}

/// 键码 → lane（自由函数，避免与 fetch_events 的可变借用冲突）。
fn map_key_code(key_map: &[(Key, u8)], code: u16) -> Option<u8> {
    let key = Key(code);
    key_map
        .iter()
        .find(|(k, _)| *k == key)
        .map(|(_, lane)| *lane)
}

/// evdev 原始键码 → 控制事件（q/Esc/r/Ctrl+C/offset 微调；
/// F3 在 evdev 键码表无映射，故不支持切换直方图）。
/// `ctrl_held`/`shift_held`：修饰键状态（Ctrl+C 退出、Shift+`-`/`=` 大步微调）。
fn code_to_control(code: u16, ctrl_held: bool, shift_held: bool) -> Option<ControlEvent> {
    use evdev::Key as K;
    match Key(code) {
        K::KEY_Q => Some(ControlEvent::Quit),
        K::KEY_ESC => Some(ControlEvent::Pause),
        K::KEY_R => Some(ControlEvent::Retry),
        K::KEY_1 => Some(ControlEvent::Digit(1)),
        K::KEY_2 => Some(ControlEvent::Digit(2)),
        K::KEY_3 => Some(ControlEvent::Digit(3)),
        // raw mode 下 ISIG 被禁用：Ctrl+C 必须在输入层退出（evdev 独占时终端收不到）
        K::KEY_C if ctrl_held => Some(ControlEvent::Quit),
        K::KEY_MINUS if shift_held => Some(ControlEvent::OffsetDelta(-10)),
        K::KEY_MINUS => Some(ControlEvent::OffsetDelta(-1)),
        K::KEY_EQUAL if shift_held => Some(ControlEvent::OffsetDelta(10)),
        K::KEY_EQUAL => Some(ControlEvent::OffsetDelta(1)),
        _ => None,
    }
}

/// 打开失败（含 udev 指引；调用方据此回落 Kitty）。
pub enum EvdevOpenError {
    Io { source: io::Error, hint: String },
    NoDevice { hint: String },
}

impl std::fmt::Display for EvdevOpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EvdevOpenError::Io { source, hint } => write!(f, "{source}。{hint}"),
            EvdevOpenError::NoDevice { hint } => write!(f, "{hint}"),
        }
    }
}

impl std::fmt::Debug for EvdevOpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, f)
    }
}

impl std::error::Error for EvdevOpenError {}

/// evdev 后端：内核时间戳 → Instant（REVIEW P1-3 换算）。
pub struct EvdevBackend {
    device: Device,
    key_map: Vec<(Key, u8)>,
    /// 控制事件通道（q/Esc/r；evdev 独占后主线程读不到 stdin，故在此捕获）
    controls: Arc<Mutex<VecDeque<ControlEvent>>>,
    /// CLOCK_REALTIME 基准（SystemTime）与 CLOCK_MONOTONIC 基准（Instant）
    realtime_epoch: SystemTime,
    instant_epoch: Instant,
    last_calib: Instant,
    /// 修饰键状态（Ctrl+C 退出 / Shift+微调大步）
    ctrl_held: bool,
    shift_held: bool,
}

impl EvdevBackend {
    fn new(
        device: Device,
        key_map: Vec<(KeyCode, u8)>,
        controls: Arc<Mutex<VecDeque<ControlEvent>>>,
    ) -> Self {
        let key_map = key_map
            .into_iter()
            .filter_map(|(code, lane)| keycode_to_key(code).map(|k| (k, lane)))
            .collect();
        let now_realtime = SystemTime::now();
        let now_instant = Instant::now();
        Self {
            device,
            key_map,
            controls,
            realtime_epoch: now_realtime,
            instant_epoch: now_instant,
            last_calib: now_instant,
            ctrl_held: false,
            shift_held: false,
        }
    }

    /// 每 5s 校准基准；墙钟推进与单调钟推进差 >1s → NTP 大跳，丢弃本次校准（REVIEW P1-3）。
    fn recalibrate(&mut self) {
        if self.last_calib.elapsed() < Duration::from_secs(5) {
            return;
        }
        let now_realtime = SystemTime::now();
        let now_instant = Instant::now();
        let wall_delta = now_realtime
            .duration_since(self.realtime_epoch)
            .unwrap_or(Duration::ZERO);
        let mono_delta = now_instant.duration_since(self.instant_epoch);
        let drift = wall_delta.abs_diff(mono_delta);
        if drift > Duration::from_secs(1) {
            tracing::warn!(
                drift_ms = drift.as_millis(),
                "evdev 时钟跳变（NTP 调整？），丢弃本次校准"
            );
            self.last_calib = now_instant;
            return;
        }
        self.realtime_epoch = now_realtime;
        self.instant_epoch = now_instant;
        self.last_calib = now_instant;
        tracing::debug!("evdev 时钟基准已校准");
    }

    fn map_key(&self, code: u16) -> Option<u8> {
        map_key_code(&self.key_map, code)
    }
}

impl InputBackend for EvdevBackend {
    fn next_event(
        &mut self,
        deadline: Option<Instant>,
    ) -> io::Result<Option<(Instant, u8, KeyEdge)>> {
        loop {
            self.recalibrate();
            if let Ok(events) = self.device.fetch_events() {
                for ev in events {
                    if ev.event_type() != evdev::EventType::KEY {
                        continue;
                    }
                    // 修饰键状态跟踪（Ctrl+C 退出 / Shift+微调键）
                    match Key(ev.code()) {
                        K::KEY_LEFTCTRL | K::KEY_RIGHTCTRL => {
                            self.ctrl_held = ev.value() == 1;
                            continue;
                        }
                        K::KEY_LEFTSHIFT | K::KEY_RIGHTSHIFT => {
                            self.shift_held = ev.value() == 1;
                            continue;
                        }
                        _ => {}
                    }
                    // value: 1=press, 0=release, 2=repeat（计划 §3.4 第 3 条：repeat 丢弃）
                    let edge = match ev.value() {
                        1 => KeyEdge::Down,
                        0 => KeyEdge::Up,
                        _ => continue,
                    };
                    // 控制键（仅 press）：q/Ctrl+C/微调 → 推入通道（不入 lane 流）
                    if edge == KeyEdge::Down {
                        if let Some(ctl) =
                            code_to_control(ev.code(), self.ctrl_held, self.shift_held)
                        {
                            self.controls.lock().unwrap().push_back(ctl);
                            continue;
                        }
                    }
                    // 字段级借用（self.device 可变 + self.key_map 等不可变，无冲突）
                    if let Some(lane) = map_key_code(&self.key_map, ev.code()) {
                        let instant = convert_ev_time(
                            ev.timestamp(),
                            self.realtime_epoch,
                            self.instant_epoch,
                        );
                        return Ok(Some((instant, lane, edge)));
                    }
                    // 未映射键（Down）：作为「任意键」上报（结算屏任意键退出）
                    if edge == KeyEdge::Down {
                        self.controls
                            .lock()
                            .unwrap()
                            .push_back(ControlEvent::AnyKey);
                    }
                }
            }
            // 等待可读：最多到 deadline（输入线程停止标志检查需要超时醒来）
            let timeout_ms = match deadline {
                Some(d) => d
                    .saturating_duration_since(Instant::now())
                    .as_millis()
                    .min(100) as i32,
                None => 100,
            };
            poll_fd(&self.device, timeout_ms)?;
            if deadline.is_some_and(|d| Instant::now() >= d) {
                return Ok(None);
            }
        }
    }

    fn name(&self) -> &'static str {
        "evdev"
    }
}

/// 换算：事件时刻 = instant_epoch - (realtime_epoch - ev_time)。
fn convert_ev_time(
    ev_time: SystemTime,
    realtime_epoch: SystemTime,
    instant_epoch: Instant,
) -> Instant {
    let delta = realtime_epoch
        .duration_since(ev_time)
        .unwrap_or(Duration::ZERO);
    instant_epoch.checked_sub(delta).unwrap_or(instant_epoch)
}

/// libc::poll 阻塞等待设备可读（100ms 超时，兼顾校准）。
fn poll_fd(device: &Device, timeout_ms: i32) -> io::Result<()> {
    use std::os::fd::AsRawFd;
    let mut fds = libc::pollfd {
        fd: device.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    loop {
        let ret = unsafe { libc::poll(&mut fds, 1, timeout_ms) };
        if ret < 0 {
            let e = io::Error::last_os_error();
            if e.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(e);
        }
        return Ok(());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keycode_conversion() {
        assert_eq!(
            keycode_to_key(crossterm::event::KeyCode::Char('d')),
            Some(Key::KEY_D)
        );
        assert_eq!(
            keycode_to_key(crossterm::event::KeyCode::Char('D')),
            Some(Key::KEY_D)
        );
        assert_eq!(
            keycode_to_key(crossterm::event::KeyCode::Char(' ')),
            Some(Key::KEY_SPACE)
        );
        assert_eq!(
            keycode_to_key(crossterm::event::KeyCode::Char('0')),
            Some(Key::KEY_0)
        );
        assert_eq!(
            keycode_to_key(crossterm::event::KeyCode::Left),
            Some(Key::KEY_LEFT)
        );
        // 不支持的键（如 F 键）→ None（回落 Kitty 或报错）
        assert_eq!(keycode_to_key(crossterm::event::KeyCode::F(3)), None);
    }

    #[test]
    fn ev_time_to_instant_past_event() {
        let realtime_epoch = SystemTime::now();
        let instant_epoch = Instant::now();
        // 事件发生在基准前 100ms → Instant 也应早 100ms
        let ev_time = SystemTime::now() - Duration::from_millis(100);
        let inst = convert_ev_time(ev_time, realtime_epoch, instant_epoch);
        assert!(instant_epoch.duration_since(inst) >= Duration::from_millis(95));
    }

    #[test]
    fn open_fails_with_udev_hint_when_no_keyboard() {
        // 无 /dev/input 设备的环境：open_keyboard 应返回带 udev 指引的错误
        let has_devices = std::path::Path::new("/dev/input").is_dir()
            && std::fs::read_dir("/dev/input")
                .map(|mut d| d.next().is_some())
                .unwrap_or(false);
        if has_devices {
            return; // 有设备的环境设备形态不定，跳过
        }
        let key_map = [
            (KeyCode::Char('d'), 0),
            (KeyCode::Char('f'), 1),
            (KeyCode::Char('j'), 2),
            (KeyCode::Char('k'), 3),
        ];
        let err = match open_keyboard(&key_map) {
            Err(e) => e,
            Ok(_) => panic!("无键盘设备环境 open_keyboard 应失败"),
        };
        let msg = format!("{err}");
        assert!(
            msg.contains("SUBSYSTEM") || msg.contains("未找到"),
            "应包含 udev 指引或未找到设备提示: {msg}"
        );
    }
}
