//! 单行输入编辑与 CJK 宽度布局（基于 tui-input）。

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::text::Span;
use tui_input::{Input, InputRequest};

#[derive(Clone, Debug, Default)]
pub struct InputState {
    input: Input,
}

impl InputState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn from_value(value: impl Into<String>) -> Self {
        Self {
            input: Input::from(value.into()),
        }
    }

    pub fn value(&self) -> &str {
        self.input.value()
    }

    pub fn is_blank(&self) -> bool {
        self.input.value().trim().is_empty()
    }

    pub fn set_value(&mut self, value: impl Into<String>) {
        self.input = Input::from(value.into());
    }

    pub fn clear(&mut self) {
        self.input.reset();
    }

    pub fn take(&mut self) -> String {
        self.input.value_and_reset()
    }

    pub fn handle_key(&mut self, key: &KeyEvent) -> bool {
        key_to_input_request(key).is_some_and(|request| self.input.handle(request).is_some())
    }

    pub fn handle_request(&mut self, request: InputRequest) -> bool {
        self.input.handle(request).is_some()
    }

    /// 单行粘贴/批量插入：逐字符走 tui-input，不把换行当作 Enter。
    pub fn insert_text(&mut self, text: &str) {
        for character in text.chars() {
            let _ = self.input.handle(InputRequest::InsertChar(character));
        }
    }

    pub fn input(&self) -> &Input {
        &self.input
    }
}

/// crossterm 0.29 键事件到输入请求；Up/Down/Tab/Enter/PageUp/PageDown 等不进输入。
pub fn key_to_input_request(key: &KeyEvent) -> Option<InputRequest> {
    if !matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat) {
        return None;
    }
    match (key.code, key.modifiers) {
        (KeyCode::Char(character), KeyModifiers::NONE | KeyModifiers::SHIFT) => {
            Some(InputRequest::InsertChar(character))
        }
        (KeyCode::Backspace, KeyModifiers::NONE) => Some(InputRequest::DeletePrevChar),
        (KeyCode::Delete, KeyModifiers::NONE) => Some(InputRequest::DeleteNextChar),
        (KeyCode::Left, KeyModifiers::NONE) => Some(InputRequest::GoToPrevChar),
        (KeyCode::Right, KeyModifiers::NONE) => Some(InputRequest::GoToNextChar),
        (KeyCode::Home, KeyModifiers::NONE) => Some(InputRequest::GoToStart),
        (KeyCode::End, KeyModifiers::NONE) => Some(InputRequest::GoToEnd),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VisibleInput {
    pub before: String,
    pub cursor: String,
    pub after: String,
    pub pad: usize,
}

/// 终端显示宽度（经 ratatui 文本 API，避免直接依赖 unicode-width）。
pub fn display_width(text: &str) -> usize {
    Span::raw(text).width()
}

fn char_width(character: char) -> usize {
    if character.is_ascii() {
        usize::from(!character.is_ascii_control())
    } else {
        let mut buffer = [0u8; 4];
        display_width(character.encode_utf8(&mut buffer))
    }
}

/// 把单行输入按显示列宽裁剪，保证光标字符可见且不切宽字符；语义贴近 tui-input 的布局。
pub fn visible_input(input: &Input, width: usize) -> VisibleInput {
    let width = width.max(1);
    let value = input.value();
    let cursor = input.cursor();
    let split = value
        .char_indices()
        .nth(cursor)
        .map(|(index, _)| index)
        .unwrap_or(value.len());
    let head = &value[..split];
    let tail = &value[split..];
    let tail_width = display_width(tail);
    let room_head = width.saturating_sub(1).saturating_sub(tail_width);

    let mut head_chars: Vec<char> = Vec::new();
    let mut head_used = 0;
    for character in head.chars().rev() {
        let character_width = char_width(character);
        if head_used + character_width > room_head {
            break;
        }
        head_used += character_width;
        head_chars.push(character);
    }
    head_chars.reverse();
    let before: String = head_chars.into_iter().collect();

    let mut tail_chars = tail.chars();
    let cursor_char = tail_chars.next();
    let cursor_text = cursor_char
        .map(|character| character.to_string())
        .unwrap_or_else(|| " ".to_owned());
    let cursor_width = display_width(&cursor_text);
    let room_tail = width.saturating_sub(head_used + cursor_width);

    let mut after = String::new();
    let mut tail_used = 0;
    for character in tail_chars {
        let character_width = char_width(character);
        if tail_used + character_width > room_tail {
            break;
        }
        tail_used += character_width;
        after.push(character);
    }
    VisibleInput {
        before,
        cursor: cursor_text,
        after,
        pad: room_tail.saturating_sub(tail_used),
    }
}

#[cfg(test)]
mod tests {
    use super::{key_to_input_request, visible_input, InputState};
    use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
    use tui_input::InputRequest;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn key_with(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, modifiers)
    }

    #[test]
    fn typing_plain_cjk_q_and_editing_moves() {
        let mut input = InputState::new();
        assert!(input.handle_key(&key(KeyCode::Char('q'))));
        assert!(input.handle_key(&key(KeyCode::Char('中'))));
        assert!(input.handle_key(&key(KeyCode::Char('文'))));
        assert_eq!(input.value(), "q中文");
        assert!(!input.is_blank());

        assert!(input.handle_key(&key(KeyCode::Left)));
        assert!(input.handle_key(&key(KeyCode::Left)));
        assert!(input.handle_key(&key(KeyCode::Delete)));
        assert_eq!(input.value(), "q文");
        assert!(input.handle_key(&key(KeyCode::Home)));
        assert!(input.handle_key(&key(KeyCode::Char('A'))));
        assert_eq!(input.value(), "Aq文");
        assert!(input.handle_key(&key(KeyCode::End)));
        assert!(input.handle_key(&key(KeyCode::Backspace)));
        assert_eq!(input.value(), "Aq");
        assert!(!input.handle_key(&key(KeyCode::Right)));
        assert_eq!(input.value(), "Aq");
        assert!(!input.handle_key(&key(KeyCode::Delete)));

        let cleared = input.take();
        assert_eq!(cleared, "Aq");
        assert_eq!(input.value(), "");
        assert!(input.is_blank());
    }

    #[test]
    fn non_editing_keys_and_release_events_are_not_inserted() {
        for code in [
            KeyCode::Tab,
            KeyCode::BackTab,
            KeyCode::Enter,
            KeyCode::Up,
            KeyCode::Down,
            KeyCode::PageUp,
            KeyCode::PageDown,
            KeyCode::Esc,
            KeyCode::F(1),
            KeyCode::F(5),
        ] {
            assert_eq!(key_to_input_request(&key(code)), None, "{code:?}");
        }
        assert_eq!(
            key_to_input_request(&key_with(KeyCode::Char('a'), KeyModifiers::CONTROL)),
            None
        );
        assert_eq!(
            key_to_input_request(&key_with(KeyCode::Char('a'), KeyModifiers::ALT)),
            None
        );
        let release = KeyEvent::new_with_kind(
            KeyCode::Char('x'),
            KeyModifiers::NONE,
            KeyEventKind::Release,
        );
        assert_eq!(key_to_input_request(&release), None);
        let repeat =
            KeyEvent::new_with_kind(KeyCode::Backspace, KeyModifiers::NONE, KeyEventKind::Repeat);
        assert_eq!(
            key_to_input_request(&repeat),
            Some(InputRequest::DeletePrevChar)
        );
    }

    #[test]
    fn shifted_characters_and_ctrl_letters_map_correctly() {
        let shifted = key_with(KeyCode::Char('Q'), KeyModifiers::SHIFT);
        assert_eq!(
            key_to_input_request(&shifted),
            Some(InputRequest::InsertChar('Q'))
        );
        for (code, request) in [
            (KeyCode::Backspace, InputRequest::DeletePrevChar),
            (KeyCode::Delete, InputRequest::DeleteNextChar),
            (KeyCode::Left, InputRequest::GoToPrevChar),
            (KeyCode::Right, InputRequest::GoToNextChar),
            (KeyCode::Home, InputRequest::GoToStart),
            (KeyCode::End, InputRequest::GoToEnd),
        ] {
            assert_eq!(key_to_input_request(&key(code)), Some(request));
        }
    }

    #[test]
    fn cjk_visual_layout_keeps_cursor_visible_and_scrolls() {
        let input = InputState::from_value("你好世界");
        let visible = visible_input(input.input(), 5);
        assert_eq!(visible.before, "世界");
        assert_eq!(visible.cursor, " ");
        assert_eq!(visible.after, "");
        assert_eq!(visible.pad, 0);

        let mut small = InputState::from_value("你好世界");
        let visible_small = visible_input(small.input(), 4);
        assert_eq!(visible_small.before, "界");
        assert_eq!(visible_small.cursor, " ");
        assert_eq!(visible_small.after, "");
        assert_eq!(visible_small.pad, 1);

        small.handle_request(InputRequest::GoToStart);
        let visible_start = visible_input(small.input(), 5);
        assert_eq!(visible_start.before, "");
        assert_eq!(visible_start.cursor, "你");
        assert_eq!(visible_start.after, "好");
        assert_eq!(visible_start.pad, 1);
    }

    #[test]
    fn narrow_and_empty_widths_do_not_panic() {
        let input = InputState::new();
        for width in 0..=3 {
            let visible = visible_input(input.input(), width);
            assert_eq!(visible.cursor, " ");
            assert_eq!(visible.before, "");
            assert_eq!(visible.after, "");
        }
        let wide = InputState::from_value("ab");
        let visible = visible_input(wide.input(), 0);
        assert_eq!(visible.cursor, " ");
    }

    #[test]
    fn cursor_edits_inside_cjk_text_are_utf8_safe() {
        let mut input = InputState::from_value("中文");
        assert!(input.handle_request(InputRequest::GoToPrevChar));
        assert!(input.handle_key(&key(KeyCode::Char('X'))));
        assert_eq!(input.value(), "中X文");
        assert!(input.handle_key(&key(KeyCode::Backspace)));
        assert_eq!(input.value(), "中文");
        assert!(input.handle_key(&key(KeyCode::Home)));
        assert!(input.handle_key(&key(KeyCode::Delete)));
        assert_eq!(input.value(), "文");
    }
}
