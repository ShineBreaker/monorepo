//! Kitty 键盘协议后端（计划 §3.8 kitty.rs）：增强 flag + Press/Release/Repeat。
//! 依赖 crossterm KeyboardEnhancementFlags（REVIEW P1-4：同步 read()，不用 event-stream）。

use std::io;
use std::time::Instant;

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers, KeyboardEnhancementFlags};

use super::{InputBackend, KeyEdge};

/// 推送增强 flag；返回是否可用（白名单探测，计划 §3.8）。
/// 白名单终端（kitty/foot/wezterm/alacritty≥0.13/ghostty/windows terminal）假定支持；
/// 其它终端不 push（普通模式：无 Release，LN 尾判不可靠 → 上层 HUD 警告）。
pub fn probe_and_enable() -> bool {
    let mut haystack = String::new();
    if let Some(tp) = std::env::var_os("TERM_PROGRAM") {
        haystack.push_str(&tp.to_string_lossy().to_lowercase());
        haystack.push(' ');
    }
    if let Some(term) = std::env::var_os("TERM") {
        haystack.push_str(&term.to_string_lossy().to_lowercase());
    }
    let supported = [
        "kitty",
        "foot",
        "wezterm",
        "alacritty",
        "ghostty",
        "windows terminal",
        "tmux",
        "screen",
    ]
    .iter()
    .any(|k| haystack.contains(k));
    if !supported {
        tracing::warn!(
            term = %haystack.trim(),
            "终端不在 Kitty 协议白名单，降级普通模式（LN 尾判不可靠）"
        );
        return false;
    }
    // 推送增强 flag（不支持方会忽略；后续 Release 事件缺失时由超时扫描兜底）
    let flags = KeyboardEnhancementFlags::REPORT_EVENT_TYPES
        | KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES;
    if crossterm::execute!(
        std::io::stdout(),
        crossterm::event::PushKeyboardEnhancementFlags(flags)
    )
    .is_err()
    {
        tracing::warn!("推送 Kitty 增强 flag 失败，降级普通模式");
        return false;
    }
    tracing::info!("Kitty 键盘协议已启用（REPORT_EVENT_TYPES + DISAMBIGUATE_ESCAPE_CODES）");
    true
}

/// Kitty 后端：同步阻塞 `crossterm::event::read()`。
/// `key_map`：KeyCode → lane；Repeat 一律丢弃（计划 §3.4 第 3 条）。
/// 未映射的 q/Esc/F3 转为控制事件（退出/直方图切换），避免主线程与输入线程竞争 read。
pub struct KittyBackend {
    key_map: Vec<(KeyCode, u8)>,
    controls: std::sync::Arc<std::sync::Mutex<std::collections::VecDeque<super::ControlEvent>>>,
}

impl KittyBackend {
    pub fn new(
        key_map: Vec<(KeyCode, u8)>,
        controls: std::sync::Arc<std::sync::Mutex<std::collections::VecDeque<super::ControlEvent>>>,
    ) -> Self {
        Self { key_map, controls }
    }

    /// 普通模式（无 Release）下仍可读取 Press（LN 尾判靠超时 Miss）。
    fn map_key(&self, key: KeyEvent) -> Option<(u8, KeyEdge)> {
        match key.kind {
            KeyEventKind::Repeat => None, // 丢弃（计划 §3.4 第 3 条）
            KeyEventKind::Press => self
                .key_map
                .iter()
                .find(|(code, _)| *code == key.code)
                .map(|(_, lane)| (*lane, KeyEdge::Down)),
            KeyEventKind::Release => self
                .key_map
                .iter()
                .find(|(code, _)| *code == key.code)
                .map(|(_, lane)| (*lane, KeyEdge::Up)),
        }
    }
}

impl InputBackend for KittyBackend {
    fn next_event(
        &mut self,
        deadline: Option<Instant>,
    ) -> io::Result<Option<(Instant, u8, KeyEdge)>> {
        loop {
            // 有 deadline 时轮询（超时返回 None 让输入线程检查停止标志）；
            // 无 deadline 时也轮询（防御：任何路径都不无限阻塞 read）
            let poll_timeout = match deadline {
                Some(d) => d.saturating_duration_since(Instant::now()),
                None => std::time::Duration::from_millis(100),
            };
            if poll_timeout.is_zero() {
                return Ok(None);
            }
            if !crossterm::event::poll(poll_timeout)? {
                if deadline.is_some() {
                    return Ok(None);
                }
                continue;
            }
            let event = crossterm::event::read()?;
            if let crossterm::event::Event::Key(key) = event {
                // 控制键：q/Ctrl+C 退出、Esc 暂停、F3 直方图（仅 Press，防重复）
                if key.kind == KeyEventKind::Press {
                    let shift = key.modifiers.contains(KeyModifiers::SHIFT);
                    let control = match key.code {
                        KeyCode::Char('q') => Some(super::ControlEvent::Quit),
                        // Ctrl+C：raw mode 下 ISIG 被禁用（不产生 SIGINT），必须在输入层退出
                        KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                            Some(super::ControlEvent::Quit)
                        }
                        KeyCode::Esc => Some(super::ControlEvent::Pause),
                        KeyCode::Char('r') => Some(super::ControlEvent::Retry),
                        KeyCode::Char('1') => Some(super::ControlEvent::Digit(1)),
                        KeyCode::Char('2') => Some(super::ControlEvent::Digit(2)),
                        KeyCode::Char('3') => Some(super::ControlEvent::Digit(3)),
                        KeyCode::F(3) => Some(super::ControlEvent::ToggleStats),
                        // offset 微调：- = -1ms，= = +1ms；_（Shift+-）= -10ms，+（Shift+=）= +10ms
                        KeyCode::Char('-') if !shift => Some(super::ControlEvent::OffsetDelta(-1)),
                        KeyCode::Char('_') | KeyCode::Char('-') if shift => {
                            Some(super::ControlEvent::OffsetDelta(-10))
                        }
                        KeyCode::Char('=') if !shift => Some(super::ControlEvent::OffsetDelta(1)),
                        KeyCode::Char('+') | KeyCode::Char('=') if shift => {
                            Some(super::ControlEvent::OffsetDelta(10))
                        }
                        _ => None,
                    };
                    if let Some(ctl) = control {
                        self.controls.lock().unwrap().push_back(ctl);
                        continue;
                    }
                }
                // 带修饰符的普通字符键（如 Ctrl+其它）不映射为 lane
                if key.modifiers.contains(KeyModifiers::CONTROL)
                    || key.modifiers.contains(KeyModifiers::ALT)
                {
                    continue;
                }
                if let Some((lane, edge)) = self.map_key(key) {
                    return Ok(Some((Instant::now(), lane, edge)));
                }
                // 未映射的普通按键（Press）：作为「任意键」上报（结算屏任意键退出；
                // 游玩/暂停中由主线程忽略）。Repeat 已在 map_key 丢弃。
                if key.kind == KeyEventKind::Press {
                    self.controls
                        .lock()
                        .unwrap()
                        .push_back(super::ControlEvent::AnyKey);
                }
            }
        }
    }

    fn name(&self) -> &'static str {
        "kitty"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode, kind: KeyEventKind) -> KeyEvent {
        KeyEvent::new_with_kind(code, KeyModifiers::NONE, kind)
    }

    fn backend_with(entries: Vec<(KeyCode, u8)>) -> KittyBackend {
        KittyBackend::new(
            entries,
            std::sync::Arc::new(std::sync::Mutex::new(std::collections::VecDeque::new())),
        )
    }

    #[test]
    fn maps_press_and_release() {
        let b = backend_with(vec![
            (KeyCode::Char('d'), 0),
            (KeyCode::Char('f'), 1),
            (KeyCode::Char(' '), 3),
        ]);
        assert_eq!(
            b.map_key(key(KeyCode::Char('d'), KeyEventKind::Press)),
            Some((0, KeyEdge::Down))
        );
        assert_eq!(
            b.map_key(key(KeyCode::Char('d'), KeyEventKind::Release)),
            Some((0, KeyEdge::Up))
        );
        assert_eq!(
            b.map_key(key(KeyCode::Char(' '), KeyEventKind::Press)),
            Some((3, KeyEdge::Down))
        );
    }

    #[test]
    fn repeat_dropped_and_unmapped_ignored() {
        let b = backend_with(vec![(KeyCode::Char('d'), 0)]);
        assert_eq!(
            b.map_key(key(KeyCode::Char('d'), KeyEventKind::Repeat)),
            None
        );
        assert_eq!(
            b.map_key(key(KeyCode::Char('x'), KeyEventKind::Press)),
            None
        );
        assert_eq!(
            b.map_key(key(KeyCode::Char('q'), KeyEventKind::Press)),
            None // 退出键由主循环处理，不映射
        );
    }
}
