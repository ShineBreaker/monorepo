//! 输入编辑与 CJK 宽度布局：弹层用单行 `InputState`，聊天输入用 `MultilineInput`。

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::text::Span;
use tui_input::{Input, InputRequest};

#[derive(Clone, Debug, Default)]
pub struct InputState {
    input: Input,
    undo: Vec<(String, usize)>,
    redo: Vec<(String, usize)>,
}

const HISTORY_LIMIT: usize = 50;

fn push_snapshot(stack: &mut Vec<(String, usize)>, snapshot: (String, usize)) {
    if stack.last() == Some(&snapshot) {
        return;
    }
    if stack.len() >= HISTORY_LIMIT {
        stack.remove(0);
    }
    stack.push(snapshot);
}

impl InputState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn from_value(value: impl Into<String>) -> Self {
        Self {
            input: Input::from(value.into()),
            ..Self::default()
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
        self.undo.clear();
        self.redo.clear();
    }

    pub fn clear(&mut self) {
        self.input.reset();
        self.undo.clear();
        self.redo.clear();
    }

    pub fn take(&mut self) -> String {
        self.undo.clear();
        self.redo.clear();
        self.input.value_and_reset()
    }

    fn snapshot(&self) -> (String, usize) {
        (self.input.value().to_owned(), self.input.cursor())
    }

    fn restore(&mut self, snapshot: (String, usize)) {
        let mut input = Input::from(snapshot.0);
        let _ = input.handle(InputRequest::SetCursor(snapshot.1));
        self.input = input;
    }

    pub fn handle_key(&mut self, key: &KeyEvent) -> bool {
        if !matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat) {
            return false;
        }
        let control = key.modifiers.contains(KeyModifiers::CONTROL);
        if control
            && key.modifiers.contains(KeyModifiers::SHIFT)
            && matches!(key.code, KeyCode::Char('z') | KeyCode::Char('Z'))
        {
            return self.redo();
        }
        if control && key.code == KeyCode::Char('z') {
            return self.undo();
        }
        if control && key.code == KeyCode::Char('y') {
            return self.redo();
        }
        let Some(request) = key_to_input_request(key) else {
            return false;
        };
        if is_edit_request(request) {
            let snapshot = self.snapshot();
            push_snapshot(&mut self.undo, snapshot);
            self.redo.clear();
        }
        self.input.handle(request).is_some()
    }

    pub fn handle_request(&mut self, request: InputRequest) -> bool {
        self.input.handle(request).is_some()
    }

    fn undo(&mut self) -> bool {
        let Some(previous) = self.undo.pop() else {
            return false;
        };
        let current = self.snapshot();
        self.restore(previous);
        push_snapshot(&mut self.redo, current);
        true
    }

    fn redo(&mut self) -> bool {
        let Some(next) = self.redo.pop() else {
            return false;
        };
        let current = self.snapshot();
        self.restore(next);
        push_snapshot(&mut self.undo, current);
        true
    }

    /// 单行粘贴/批量插入：逐字符走 tui-input，不把换行当作 Enter。
    pub fn insert_text(&mut self, text: &str) {
        let snapshot = self.snapshot();
        push_snapshot(&mut self.undo, snapshot);
        self.redo.clear();
        for character in text.chars() {
            let _ = self.input.handle(InputRequest::InsertChar(character));
        }
    }

    pub fn input(&self) -> &Input {
        &self.input
    }
}

fn is_edit_request(request: InputRequest) -> bool {
    matches!(
        request,
        InputRequest::InsertChar(_)
            | InputRequest::DeletePrevChar
            | InputRequest::DeleteNextChar
            | InputRequest::DeletePrevWord
            | InputRequest::DeleteNextWord
            | InputRequest::DeleteLine
            | InputRequest::DeleteTillEnd
            | InputRequest::DeleteFromStart
            | InputRequest::Yank
    )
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
        (KeyCode::Backspace, KeyModifiers::CONTROL)
        | (KeyCode::Backspace, KeyModifiers::ALT)
        | (KeyCode::Char('w'), KeyModifiers::CONTROL) => Some(InputRequest::DeletePrevWord),
        (KeyCode::Delete, KeyModifiers::CONTROL) | (KeyCode::Char('d'), KeyModifiers::ALT) => {
            Some(InputRequest::DeleteNextWord)
        }
        (KeyCode::Delete, KeyModifiers::NONE) => Some(InputRequest::DeleteNextChar),
        (KeyCode::Left, KeyModifiers::NONE) => Some(InputRequest::GoToPrevChar),
        (KeyCode::Right, KeyModifiers::NONE) => Some(InputRequest::GoToNextChar),
        (KeyCode::Left, KeyModifiers::CONTROL) | (KeyCode::Char('b'), KeyModifiers::ALT) => {
            Some(InputRequest::GoToPrevWord)
        }
        (KeyCode::Right, KeyModifiers::CONTROL) | (KeyCode::Char('f'), KeyModifiers::ALT) => {
            Some(InputRequest::GoToNextWord)
        }
        (KeyCode::Home, KeyModifiers::NONE) | (KeyCode::Char('a'), KeyModifiers::CONTROL) => {
            Some(InputRequest::GoToStart)
        }
        (KeyCode::End, KeyModifiers::NONE) | (KeyCode::Char('e'), KeyModifiers::CONTROL) => {
            Some(InputRequest::GoToEnd)
        }
        (KeyCode::Char('u'), KeyModifiers::CONTROL) => Some(InputRequest::DeleteFromStart),
        (KeyCode::Char('k'), KeyModifiers::CONTROL) => Some(InputRequest::DeleteTillEnd),
        _ => None,
    }
}

/// 聊天输入的多行编辑器：保存原始文本与光标字节偏移，支持词级/行级编辑、
/// 有界撤销重做与输入历史；换行由 Shift/Ctrl/Alt+Enter 或 Ctrl+J 插入。
#[derive(Clone, Debug, Default)]
pub struct MultilineInput {
    text: String,
    cursor: usize,
    undo: Vec<(String, usize)>,
    redo: Vec<(String, usize)>,
    history: Vec<String>,
    history_index: Option<usize>,
    history_draft: String,
}

fn is_word_char(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}

impl MultilineInput {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn from_value(value: impl Into<String>) -> Self {
        let text = value.into();
        let cursor = text.len();
        Self {
            text,
            cursor,
            ..Self::default()
        }
    }

    pub fn value(&self) -> &str {
        &self.text
    }

    pub fn is_blank(&self) -> bool {
        self.text.trim().is_empty()
    }

    pub fn set_value(&mut self, value: impl Into<String>) {
        let text = value.into();
        self.cursor = text.len();
        self.text = text;
        self.undo.clear();
        self.redo.clear();
        self.history_index = None;
        self.history_draft.clear();
    }

    pub fn set_value_with_cursor(&mut self, value: impl Into<String>, cursor: usize) {
        let text = value.into();
        self.cursor = cursor.min(text.len());
        self.text = text;
        self.undo.clear();
        self.redo.clear();
        self.history_index = None;
        self.history_draft.clear();
    }

    pub fn clear(&mut self) {
        self.text.clear();
        self.cursor = 0;
        self.undo.clear();
        self.redo.clear();
        self.history_index = None;
        self.history_draft.clear();
    }

    pub fn take(&mut self) -> String {
        self.cursor = 0;
        self.undo.clear();
        self.redo.clear();
        self.history_index = None;
        self.history_draft.clear();
        std::mem::take(&mut self.text)
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// 记住已发送的提示词，供 ↑/↓ 回翻；保留未发送草稿。
    pub fn push_history(&mut self, text: &str) {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return;
        }
        if self.history.last().map(String::as_str) != Some(trimmed) {
            if self.history.len() >= HISTORY_LIMIT {
                self.history.remove(0);
            }
            self.history.push(trimmed.to_owned());
        }
        self.history_index = None;
        self.history_draft.clear();
    }

    fn stop_history(&mut self) {
        self.history_index = None;
        self.history_draft.clear();
    }

    fn snapshot(&self) -> (String, usize) {
        (self.text.clone(), self.cursor)
    }

    fn record_undo(&mut self) {
        let snapshot = self.snapshot();
        push_snapshot(&mut self.undo, snapshot);
        self.redo.clear();
        self.stop_history();
    }

    fn restore(&mut self, snapshot: (String, usize)) {
        self.text = snapshot.0;
        self.cursor = snapshot.1.min(self.text.len());
    }

    fn undo(&mut self) -> bool {
        let Some(previous) = self.undo.pop() else {
            return false;
        };
        let current = self.snapshot();
        self.restore(previous);
        push_snapshot(&mut self.redo, current);
        self.stop_history();
        true
    }

    fn redo(&mut self) -> bool {
        let Some(next) = self.redo.pop() else {
            return false;
        };
        let current = self.snapshot();
        self.restore(next);
        push_snapshot(&mut self.undo, current);
        self.stop_history();
        true
    }

    fn history_prev(&mut self) -> bool {
        if self.history.is_empty() {
            return false;
        }
        let next_index = match self.history_index {
            None => {
                self.history_draft = self.text.clone();
                self.history.len() - 1
            }
            Some(0) => 0,
            Some(index) => index - 1,
        };
        let snapshot = self.snapshot();
        push_snapshot(&mut self.undo, snapshot);
        self.redo.clear();
        self.history_index = Some(next_index);
        self.text = self.history[next_index].clone();
        self.cursor = self.text.len();
        true
    }

    fn history_next(&mut self) -> bool {
        let Some(index) = self.history_index else {
            return false;
        };
        let snapshot = self.snapshot();
        push_snapshot(&mut self.undo, snapshot);
        self.redo.clear();
        if index + 1 < self.history.len() {
            self.history_index = Some(index + 1);
            self.text = self.history[index + 1].clone();
        } else {
            self.history_index = None;
            self.text = std::mem::take(&mut self.history_draft);
        }
        self.cursor = self.text.len();
        true
    }

    /// 粘贴/批量插入：保留换行，不当作 Enter 提交。
    pub fn insert_text(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        self.record_undo();
        self.text.insert_str(self.cursor, text);
        self.cursor += text.len();
    }

    fn prev_boundary(&self) -> Option<usize> {
        self.text[..self.cursor]
            .char_indices()
            .next_back()
            .map(|(index, _)| index)
    }

    fn next_boundary(&self) -> Option<usize> {
        self.text[self.cursor..]
            .chars()
            .next()
            .map(|character| self.cursor + character.len_utf8())
    }

    fn word_left(&self) -> usize {
        let indices: Vec<(usize, char)> = self.text[..self.cursor].char_indices().collect();
        let mut index = indices.len();
        while index > 0 && !is_word_char(indices[index - 1].1) {
            index -= 1;
        }
        while index > 0 && is_word_char(indices[index - 1].1) {
            index -= 1;
        }
        indices.get(index).map(|(offset, _)| *offset).unwrap_or(0)
    }

    fn word_right(&self) -> usize {
        let rest = &self.text[self.cursor..];
        let mut chars = rest.char_indices().peekable();
        while let Some(&(_, character)) = chars.peek() {
            if is_word_char(character) {
                break;
            }
            chars.next();
        }
        let mut end = self.cursor;
        while let Some(&(offset, character)) = chars.peek() {
            if !is_word_char(character) {
                break;
            }
            end = self.cursor + offset + character.len_utf8();
            chars.next();
        }
        end
    }

    fn line_bounds(&self) -> (usize, usize) {
        let start = self.text[..self.cursor]
            .rfind('\n')
            .map(|index| index + 1)
            .unwrap_or(0);
        let end = self.text[self.cursor..]
            .find('\n')
            .map(|index| self.cursor + index)
            .unwrap_or(self.text.len());
        (start, end)
    }

    fn delete_range(&mut self, start: usize, end: usize) -> bool {
        if start >= end || end > self.text.len() {
            return false;
        }
        self.record_undo();
        self.text.drain(start..end);
        self.cursor = start;
        true
    }

    fn insert_char(&mut self, character: char) -> bool {
        self.record_undo();
        self.text.insert(self.cursor, character);
        self.cursor += character.len_utf8();
        true
    }

    fn move_up(&mut self, width: usize) -> bool {
        let lines = wrapped_lines(&self.text, width);
        let current = cursor_line(&self.text, self.cursor, &lines);
        if current == 0 {
            return false;
        }
        let column = display_width(&self.text[lines[current].0..self.cursor]);
        self.cursor = offset_at_width(
            &self.text[lines[current - 1].0..lines[current - 1].1],
            column,
        ) + lines[current - 1].0;
        true
    }

    fn move_down(&mut self, width: usize) -> bool {
        let lines = wrapped_lines(&self.text, width);
        let current = cursor_line(&self.text, self.cursor, &lines);
        if current + 1 >= lines.len() {
            return false;
        }
        let column = display_width(&self.text[lines[current].0..self.cursor]);
        self.cursor = offset_at_width(
            &self.text[lines[current + 1].0..lines[current + 1].1],
            column,
        ) + lines[current + 1].0;
        true
    }

    /// 把光标放到第 `line` 条视觉行的显示列 `column`（鼠标点击提示框时用）。
    pub fn cursor_to_visual_line(&mut self, line_index: usize, column: usize, width: usize) {
        let ranges = wrapped_lines(&self.text, width.max(1));
        let Some(&(start, end)) = ranges.get(line_index) else {
            return;
        };
        let offset = offset_at_width(&self.text[start..end], column);
        self.cursor = start + offset;
        self.stop_history();
    }

    pub fn handle_key(&mut self, key: &KeyEvent, width: usize) -> bool {
        if !matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat) {
            return false;
        }
        let control = key.modifiers.contains(KeyModifiers::CONTROL);
        let modified_enter = key.code == KeyCode::Enter
            && key
                .modifiers
                .intersects(KeyModifiers::SHIFT | KeyModifiers::CONTROL | KeyModifiers::ALT);
        if modified_enter || (key.code == KeyCode::Char('j') && control) {
            return self.insert_char('\n');
        }
        match (key.code, key.modifiers) {
            (KeyCode::Char(character), KeyModifiers::NONE | KeyModifiers::SHIFT) => {
                if character.is_control() {
                    false
                } else {
                    self.insert_char(character)
                }
            }
            (KeyCode::Backspace, KeyModifiers::NONE) => match self.prev_boundary() {
                Some(previous) => {
                    let cursor = self.cursor;
                    self.delete_range(previous, cursor)
                }
                None => false,
            },
            (KeyCode::Delete, KeyModifiers::NONE) => match self.next_boundary() {
                Some(next) => {
                    let cursor = self.cursor;
                    if cursor >= next {
                        return false;
                    }
                    self.record_undo();
                    self.text.drain(cursor..next);
                    true
                }
                None => false,
            },
            (KeyCode::Left, KeyModifiers::NONE) => match self.prev_boundary() {
                Some(previous) => {
                    self.cursor = previous;
                    true
                }
                None => false,
            },
            (KeyCode::Right, KeyModifiers::NONE) => match self.next_boundary() {
                Some(next) => {
                    self.cursor = next;
                    true
                }
                None => false,
            },
            (KeyCode::Home, KeyModifiers::NONE) => {
                let lines = wrapped_lines(&self.text, width);
                let current = cursor_line(&self.text, self.cursor, &lines);
                let start = lines[current].0;
                let handled = self.cursor != start;
                self.cursor = start;
                handled
            }
            (KeyCode::End, KeyModifiers::NONE) => {
                let lines = wrapped_lines(&self.text, width);
                let current = cursor_line(&self.text, self.cursor, &lines);
                let end = lines[current].1;
                let handled = self.cursor != end;
                self.cursor = end;
                handled
            }
            (KeyCode::Up, KeyModifiers::NONE) => {
                let lines = wrapped_lines(&self.text, width);
                let first_line = cursor_line(&self.text, self.cursor, &lines) == 0;
                if first_line && !self.history.is_empty() {
                    self.history_prev()
                } else {
                    self.move_up(width)
                }
            }
            (KeyCode::Down, KeyModifiers::NONE) => {
                let lines = wrapped_lines(&self.text, width);
                let last_line = cursor_line(&self.text, self.cursor, &lines) + 1 >= lines.len();
                if self.history_index.is_some() && last_line {
                    self.history_next()
                } else {
                    self.move_down(width)
                }
            }
            (KeyCode::Left, KeyModifiers::CONTROL) | (KeyCode::Char('b'), KeyModifiers::ALT) => {
                let target = self.word_left();
                let handled = self.cursor != target;
                self.cursor = target;
                handled
            }
            (KeyCode::Right, KeyModifiers::CONTROL) | (KeyCode::Char('f'), KeyModifiers::ALT) => {
                let target = self.word_right();
                let handled = self.cursor != target;
                self.cursor = target;
                handled
            }
            (KeyCode::Char('w'), KeyModifiers::CONTROL)
            | (KeyCode::Backspace, KeyModifiers::ALT) => {
                let target = self.word_left();
                let cursor = self.cursor;
                self.delete_range(target, cursor)
            }
            (KeyCode::Char('d'), KeyModifiers::ALT) | (KeyCode::Delete, KeyModifiers::CONTROL) => {
                let target = self.word_right();
                let cursor = self.cursor;
                self.delete_range(cursor, target)
            }
            (KeyCode::Char('a'), KeyModifiers::CONTROL) => {
                let (start, _) = self.line_bounds();
                let handled = self.cursor != start;
                self.cursor = start;
                handled
            }
            (KeyCode::Char('e'), KeyModifiers::CONTROL) => {
                let (_, end) = self.line_bounds();
                let handled = self.cursor != end;
                self.cursor = end;
                handled
            }
            (KeyCode::Char('u'), KeyModifiers::CONTROL) => {
                let (start, _) = self.line_bounds();
                let cursor = self.cursor;
                self.delete_range(start, cursor)
            }
            (KeyCode::Char('k'), KeyModifiers::CONTROL) => {
                let (_, end) = self.line_bounds();
                let cursor = self.cursor;
                self.delete_range(cursor, end)
            }
            (KeyCode::Char('z') | KeyCode::Char('Z'), modifiers)
                if modifiers.contains(KeyModifiers::CONTROL)
                    && modifiers.contains(KeyModifiers::SHIFT) =>
            {
                self.redo()
            }
            (KeyCode::Char('z'), KeyModifiers::CONTROL) => self.undo(),
            (KeyCode::Char('y'), KeyModifiers::CONTROL) => self.redo(),
            _ => false,
        }
    }
}

/// 按终端显示列宽把文本切成视觉行，返回每行的字节范围（不含换行符本身）；
/// 空行/末尾空行保留为零长度范围，换行之间互不重叠。
pub fn wrapped_lines(text: &str, width: usize) -> Vec<(usize, usize)> {
    let width = width.max(1);
    let mut lines = Vec::new();
    let mut logical_start = 0usize;
    loop {
        let line_end = match text[logical_start..].find('\n') {
            Some(relative) => logical_start + relative,
            None => text.len(),
        };
        let mut segment_start = logical_start;
        let mut used = 0usize;
        for (offset, character) in text[logical_start..line_end].char_indices() {
            let index = logical_start + offset;
            let step = char_width(character);
            if used > 0 && used + step > width {
                lines.push((segment_start, index));
                segment_start = index;
                used = 0;
            }
            used += step;
        }
        lines.push((segment_start, line_end));
        if line_end >= text.len() {
            break;
        }
        logical_start = line_end + 1;
    }
    lines
}

/// 光标字节偏移落在哪一条视觉行；换行符偏移归属其前的行。
pub fn cursor_line(text: &str, cursor: usize, lines: &[(usize, usize)]) -> usize {
    let _ = text;
    lines
        .iter()
        .position(|(start, end)| cursor >= *start && cursor <= *end)
        .unwrap_or_else(|| lines.len().saturating_sub(1))
}

fn offset_at_width(line: &str, target: usize) -> usize {
    let mut used = 0usize;
    for (offset, character) in line.char_indices() {
        let step = char_width(character);
        if used + step > target {
            return offset;
        }
        used += step;
    }
    line.len()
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
    use super::{
        cursor_line, key_to_input_request, visible_input, wrapped_lines, InputState, MultilineInput,
    };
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
            Some(InputRequest::GoToStart)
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

    #[test]
    fn multiline_input_inserts_and_navigates_newlines() {
        let mut input = MultilineInput::new();
        assert!(input.handle_key(&key(KeyCode::Char('a')), 10));
        assert!(input.handle_key(&KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT), 10));
        assert!(input.handle_key(&key(KeyCode::Char('b')), 10));
        assert_eq!(input.value(), "a\nb");
        assert_eq!(input.cursor(), 3);

        assert!(input.handle_key(&key(KeyCode::Up), 10));
        assert_eq!(input.cursor(), 1);
        assert!(input.handle_key(&key(KeyCode::Home), 10));
        assert_eq!(input.cursor(), 0);
        assert!(input.handle_key(&key(KeyCode::End), 10));
        assert_eq!(input.cursor(), 1);
        assert!(input.handle_key(&key(KeyCode::Down), 10));
        assert_eq!(input.cursor(), 3);

        assert!(input.handle_key(
            &KeyEvent::new(KeyCode::Char('j'), KeyModifiers::CONTROL),
            10
        ));
        assert_eq!(input.value(), "a\nb\n");
        assert!(input.handle_key(&key(KeyCode::Up), 10));
        assert_eq!(input.cursor(), 2);
        assert!(input.handle_key(&key(KeyCode::Backspace), 10));
        assert_eq!(input.value(), "ab\n");
        assert_eq!(input.cursor(), 1);
    }

    #[test]
    fn wrapped_lines_break_cjk_and_ascii_by_width_and_keep_trailing_empty_line() {
        let text = "中文测试abc def";
        let ranges = wrapped_lines(text, 4);
        let previews: Vec<&str> = ranges
            .iter()
            .map(|&(start, end)| &text[start..end])
            .collect();
        assert_eq!(previews, vec!["中文", "测试", "abc ", "def"]);

        let trailing = "a\n";
        let ranges = wrapped_lines(trailing, 4);
        assert_eq!(ranges, vec![(0, 1), (2, 2)]);
        assert_eq!(cursor_line(trailing, 1, &ranges), 0);
        assert_eq!(cursor_line(trailing, 2, &ranges), 1);
        assert_eq!(wrapped_lines("", 4), vec![(0, 0)]);
    }

    #[test]
    fn multiline_input_wraps_and_moves_across_visual_lines() {
        let mut input = MultilineInput::from_value("abcd");
        assert!(input.handle_key(&key(KeyCode::Up), 2));
        assert_eq!(input.cursor(), 2);
        assert!(input.handle_key(&key(KeyCode::Home), 2));
        assert_eq!(input.cursor(), 0);
        assert!(input.handle_key(&key(KeyCode::Down), 2));
        assert_eq!(input.cursor(), 2);
        input.set_value("abcd");
        input.insert_text("\n中");
        assert_eq!(input.value(), "abcd\n中");
        assert!(!input.handle_key(&KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE), 10));
    }

    #[test]
    fn word_level_movement_deletion_and_line_editing_work() {
        let mut input = MultilineInput::from_value("alpha beta gamma");
        assert!(input.handle_key(&key_with(KeyCode::Left, KeyModifiers::CONTROL), 40));
        assert_eq!(input.cursor(), 11);
        assert!(input.handle_key(&key_with(KeyCode::Char('b'), KeyModifiers::ALT), 40));
        assert_eq!(input.cursor(), 6);
        assert!(input.handle_key(&key_with(KeyCode::Right, KeyModifiers::CONTROL), 40));
        assert_eq!(input.cursor(), 10);
        assert!(input.handle_key(&key_with(KeyCode::Char('f'), KeyModifiers::ALT), 40));
        assert_eq!(input.cursor(), 16);

        input.set_value("alpha beta");
        input.cursor_to_visual_line(0, 100, 40);
        assert!(input.handle_key(&key_with(KeyCode::Char('w'), KeyModifiers::CONTROL), 40));
        assert_eq!(input.value(), "alpha ");

        input.set_value("alpha beta");
        input.cursor_to_visual_line(0, 0, 40);
        assert!(input.handle_key(&key_with(KeyCode::Char('d'), KeyModifiers::ALT), 40));
        assert_eq!(input.value(), " beta");

        input.set_value("line one\nline two");
        assert!(input.handle_key(&key_with(KeyCode::Char('a'), KeyModifiers::CONTROL), 40));
        assert_eq!(input.cursor(), 9);
        assert!(input.handle_key(&key_with(KeyCode::Char('e'), KeyModifiers::CONTROL), 40));
        assert_eq!(input.cursor(), 17);
        assert!(input.handle_key(&key_with(KeyCode::Char('u'), KeyModifiers::CONTROL), 40));
        assert_eq!(input.value(), "line one\n");
        input.set_value("abc def");
        input.cursor_to_visual_line(0, 3, 40);
        assert!(input.handle_key(&key_with(KeyCode::Char('k'), KeyModifiers::CONTROL), 40));
        assert_eq!(input.value(), "abc");
    }

    #[test]
    fn undo_redo_and_history_preserve_draft() {
        let mut input = MultilineInput::new();
        assert!(input.handle_key(&key(KeyCode::Char('a')), 20));
        assert!(input.handle_key(&key(KeyCode::Char('b')), 20));
        assert!(input.handle_key(&key_with(KeyCode::Char('z'), KeyModifiers::CONTROL), 20));
        assert_eq!(input.value(), "a");
        assert!(input.handle_key(&key_with(KeyCode::Char('y'), KeyModifiers::CONTROL), 20));
        assert_eq!(input.value(), "ab");
        assert!(input.handle_key(&key_with(KeyCode::Char('z'), KeyModifiers::CONTROL), 20));
        assert_eq!(input.value(), "a");
        assert!(input.handle_key(
            &key_with(
                KeyCode::Char('z'),
                KeyModifiers::CONTROL | KeyModifiers::SHIFT,
            ),
            20,
        ));
        assert_eq!(input.value(), "ab");

        let mut input = MultilineInput::new();
        input.push_history("first prompt");
        input.push_history("second prompt");
        assert!(!input.handle_key(&key_with(KeyCode::Char('z'), KeyModifiers::CONTROL), 20));
        // 未发送草稿在翻历史时保留，按 ↓ 可恢复。
        input.set_value("draft");
        assert!(input.handle_key(&key(KeyCode::Up), 20));
        assert_eq!(input.value(), "second prompt");
        assert!(input.handle_key(&key(KeyCode::Up), 20));
        assert_eq!(input.value(), "first prompt");
        assert!(input.handle_key(&key(KeyCode::Down), 20));
        assert_eq!(input.value(), "second prompt");
        assert!(input.handle_key(&key(KeyCode::Down), 20));
        assert_eq!(input.value(), "draft");
    }

    #[test]
    fn single_line_undo_redo_and_word_request_mapping() {
        let mut input = InputState::new();
        assert!(input.handle_key(&key(KeyCode::Char('h'))));
        assert!(input.handle_key(&key(KeyCode::Char('i'))));
        assert!(input.handle_key(&key_with(KeyCode::Char('z'), KeyModifiers::CONTROL)));
        assert_eq!(input.value(), "h");
        assert!(input.handle_key(&key_with(KeyCode::Char('y'), KeyModifiers::CONTROL)));
        assert_eq!(input.value(), "hi");
        assert!(input.handle_key(&key_with(KeyCode::Char('z'), KeyModifiers::CONTROL)));
        assert_eq!(input.value(), "h");
        assert!(input.handle_key(&key_with(
            KeyCode::Char('z'),
            KeyModifiers::CONTROL | KeyModifiers::SHIFT,
        )));
        assert_eq!(input.value(), "hi");
        assert_eq!(
            key_to_input_request(&key_with(KeyCode::Left, KeyModifiers::CONTROL)),
            Some(InputRequest::GoToPrevWord)
        );
        assert_eq!(
            key_to_input_request(&key_with(KeyCode::Char('w'), KeyModifiers::CONTROL)),
            Some(InputRequest::DeletePrevWord)
        );
        assert_eq!(
            key_to_input_request(&key_with(KeyCode::Backspace, KeyModifiers::ALT)),
            Some(InputRequest::DeletePrevWord)
        );
    }
}
