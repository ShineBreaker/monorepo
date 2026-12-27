//! ratatui 绘制层：opencode 风格会话流、侧栏、提示框、页脚与弹层。

use super::app::{
    sanitize_display_text, sanitize_endpoint_display, sanitize_single_line, App, BotRowStatus,
    ChatEntry, ChatMode, ChatRole, ClickAction, ConnectionState, EntryId, HitRegion, ModalState,
    Notice, ScrollState, UnavailableReason,
};
use super::commands::PickerRow;
use super::error::UiError;
use super::input::{cursor_line, display_width, visible_input, wrapped_lines, InputState};
use super::markdown;
use super::native::{
    NativeApprovalChoice, NativeConnection, NativeDiff, NativeEntryMeta, NativeModal,
};
use super::theme::{self, Palette, ThemeMode};
use crate::i18n;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, Borders, Clear, List, ListItem, ListState, Paragraph, Wrap};
use ratatui::Frame;
use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::convert::TryFrom;
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::rc::Rc;

/// 一次绘制内的色板视图：`no_color` 时所有前景/背景统一退回终端默认色。
#[derive(Clone, Copy, Debug)]
struct Look {
    palette: Palette,
    no_color: bool,
}

impl Look {
    fn new(app: &App) -> Self {
        let palette = theme::palette(app.theme_setting.resolve());
        let palette = if app.no_color {
            palette.without_color()
        } else {
            palette
        };
        Self {
            palette,
            no_color: app.no_color,
        }
    }

    fn status_color(&self, status: BotRowStatus) -> Color {
        match status {
            BotRowStatus::Unknown | BotRowStatus::Idle => self.palette.text_muted,
            BotRowStatus::Working => self.palette.accent,
            BotRowStatus::WaitingApproval
            | BotRowStatus::WaitingQuestion
            | BotRowStatus::WaitingExternal => self.palette.warning,
            BotRowStatus::Done => self.palette.success,
            BotRowStatus::Error => self.palette.error,
            BotRowStatus::Interrupted => self.palette.warning,
        }
    }

    fn connection_color(&self, app: &App) -> Color {
        match &app.connection {
            ConnectionState::Connecting { .. }
            | ConnectionState::Retrying { .. }
            | ConnectionState::Connected => self.palette.accent,
            ConnectionState::Failed(_) | ConnectionState::ConfigError(_) => self.palette.error,
        }
    }
}

/// 会话条目的全量零拷贝渲染缓存（Markdown 与工作区元信息共用）。
///
/// 值类型为共享 `Rc<[Line<'static>]>`，每帧只克隆指针；缓存键只取条目修订号、
/// 元信息修订号、展开态、流式标记与 diff 数量，不再在命中前哈希全文或元信息原文。
/// 宽度、明暗或 `NO_COLOR` 变化时整表失效。
#[derive(Default)]
pub struct EntryRenderCache {
    key: Option<CacheKey>,
    entries: HashMap<EntryId, CachedEntry>,
    hits: usize,
    misses: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CacheKey {
    width: u16,
    mode: ThemeMode,
    no_color: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct RenderKey {
    entry_id: EntryId,
    revision: u64,
    meta_revision: u64,
    expanded: bool,
    streaming: bool,
    diff_count: usize,
}

struct CachedEntry {
    key: RenderKey,
    lines: Rc<[Line<'static>]>,
}

fn hash_value(value: &impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

fn markdown_key(entry: &ChatEntry, model: &str, provider: &str) -> RenderKey {
    RenderKey {
        entry_id: entry.id,
        revision: entry.revision,
        meta_revision: hash_value(&(model, provider)),
        expanded: false,
        streaming: entry.streaming,
        diff_count: 0,
    }
}

fn native_meta_key(
    entry: &ChatEntry,
    meta: &NativeEntryMeta,
    meta_revision: u64,
    expanded: bool,
) -> RenderKey {
    let diff_count = match meta {
        NativeEntryMeta::CodeEdit { diffs, .. } => diffs.len(),
        _ => 0,
    };
    RenderKey {
        entry_id: entry.id,
        revision: entry.revision,
        meta_revision,
        expanded,
        streaming: entry.streaming,
        diff_count,
    }
}

impl EntryRenderCache {
    /// 上一帧命中的条目数（测试与诊断用）。
    #[cfg(test)]
    pub fn hits(&self) -> usize {
        self.hits
    }

    /// 上一帧重新渲染的条目数（测试与诊断用）。
    #[cfg(test)]
    pub fn misses(&self) -> usize {
        self.misses
    }

    fn prepare(&mut self, key: CacheKey) {
        if self.key != Some(key) {
            self.key = Some(key);
            self.entries.clear();
        }
        self.hits = 0;
        self.misses = 0;
    }

    fn get(&mut self, key: &RenderKey) -> Option<Rc<[Line<'static>]>> {
        let cached = self
            .entries
            .get(&key.entry_id)
            .filter(|cached| &cached.key == key)?;
        self.hits += 1;
        Some(Rc::clone(&cached.lines))
    }

    fn insert(&mut self, key: RenderKey, lines: Vec<Line<'static>>) -> Rc<[Line<'static>]> {
        self.misses += 1;
        let lines: Rc<[Line<'static>]> = Rc::from(lines.into_boxed_slice());
        self.entries.insert(
            key.entry_id,
            CachedEntry {
                key,
                lines: Rc::clone(&lines),
            },
        );
        lines
    }

    /// 丢弃已不在时间线里的条目，避免历史重载后无限增长。
    fn retain_timeline(&mut self, timeline: &[ChatEntry]) {
        let live: std::collections::HashSet<EntryId> =
            timeline.iter().map(|entry| entry.id).collect();
        self.entries.retain(|id, _| live.contains(id));
    }
}

/// 会话布局：无顶栏，主区左右留白；右侧栏在宽终端停靠（同 opencode 的 >120 列阈值），
/// 窄终端用 Ctrl+B 打开右侧浮层。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Layout {
    sidebar: Rect,
    overlay_sidebar: Rect,
    overlay_scrim: Rect,
    conversation: Rect,
    status: Rect,
    prompt: Rect,
    footer: Rect,
}

fn horizontal_margin(width: u16) -> u16 {
    if width < 20 {
        0
    } else if width < 44 {
        1
    } else {
        2
    }
}

fn compute_layout(area: Rect, app: &App) -> Layout {
    // 完整填满终端全部行高；页脚占最底整行（左右统一为页面底色，既免截断又让终端边缘延展色不露白边），
    // 停靠侧栏落在页脚上方，与主对话区齐底。
    let total_height = area.height;
    let footer_margin = horizontal_margin(area.width);
    let footer_width = area.width.saturating_sub(footer_margin.saturating_mul(2));
    let footer_height = u16::from(total_height >= 7 && footer_width > 0);
    let available = total_height.saturating_sub(footer_height);
    let (sidebar, pane_x, pane_width, overlay_open) = match app.mode {
        ChatMode::Workspace => {
            let sidebar_docked = app.sidebar_docked() && area.width > 120;
            let sidebar_width = if sidebar_docked {
                42.min(area.width)
            } else {
                0
            };
            let pane_width = area.width.saturating_sub(sidebar_width);
            let sidebar = if sidebar_docked {
                Rect::new(area.x + pane_width, area.y, sidebar_width, available)
            } else {
                Rect::new(area.x, area.y, 0, available)
            };
            let overlay_open = app.sidebar_overlay_open() && !sidebar_docked && area.width > 0;
            (sidebar, area.x, pane_width, overlay_open)
        }
        ChatMode::Bot => {
            let sidebar_docked = app.sidebar_docked() && area.width >= 48;
            let sidebar_width = if sidebar_docked {
                24.min(area.width)
            } else {
                0
            };
            let sidebar = Rect::new(area.x, area.y, sidebar_width, available);
            let pane_x = area.x + sidebar_width;
            let pane_width = area.width.saturating_sub(sidebar_width);
            let overlay_open = app.sidebar_overlay_open() && !sidebar_docked && area.width > 0;
            (sidebar, pane_x, pane_width, overlay_open)
        }
    };
    let margin = horizontal_margin(pane_width);
    let content_x = pane_x + margin;
    let content_width = pane_width.saturating_sub(margin.saturating_mul(2));
    let padding: u16 = if pane_width < 44 { 1 } else { 2 };
    let text_width = content_width
        .saturating_sub(1)
        .saturating_sub(padding.saturating_mul(2))
        .max(1) as usize;
    let active_input = match app.mode {
        ChatMode::Workspace => app.native.input.value(),
        ChatMode::Bot => app.input.value(),
    };
    let textarea_lines = wrapped_lines(active_input, text_width).len().max(1);
    let max_textarea = ((total_height / 3) as usize).max(6);
    let textarea_rows = textarea_lines.min(max_textarea) as u16;
    let desired_prompt = textarea_rows.saturating_add(4);
    let prompt_height = if total_height >= 6 {
        desired_prompt.min(available.saturating_sub(1).max(1))
    } else {
        desired_prompt.min(available.max(1))
    }
    .max(1)
    .min(available.max(1));
    let status_height =
        u16::from(available >= prompt_height.saturating_add(3) && content_width > 0);
    let conversation_height = available.saturating_sub(prompt_height.saturating_add(status_height));
    let conversation = Rect::new(content_x, area.y, content_width, conversation_height);
    let status = Rect::new(
        content_x,
        area.y + conversation_height,
        content_width,
        status_height,
    );
    let prompt = Rect::new(
        content_x,
        area.y + conversation_height + status_height,
        content_width,
        prompt_height,
    );
    let footer = Rect::new(
        area.x + footer_margin,
        area.y + available,
        footer_width,
        footer_height,
    );
    let (overlay_sidebar, overlay_scrim) = if overlay_open {
        match app.mode {
            ChatMode::Workspace => {
                let overlay_width = 42.min(area.width);
                (
                    Rect::new(
                        area.x + area.width - overlay_width,
                        area.y,
                        overlay_width,
                        area.height,
                    ),
                    Rect::new(
                        area.x,
                        area.y,
                        area.width.saturating_sub(overlay_width),
                        area.height,
                    ),
                )
            }
            ChatMode::Bot => {
                let overlay_width = 24.min(area.width);
                (
                    Rect::new(area.x, area.y, overlay_width, area.height),
                    Rect::new(
                        area.x + overlay_width,
                        area.y,
                        area.width.saturating_sub(overlay_width),
                        area.height,
                    ),
                )
            }
        }
    } else {
        (
            Rect::new(area.x, area.y, 0, area.height),
            Rect::new(area.x, area.y, 0, area.height),
        )
    };
    Layout {
        sidebar,
        overlay_sidebar,
        overlay_scrim,
        conversation,
        status,
        prompt,
        footer,
    }
}

pub fn draw(frame: &mut Frame, app: &mut App) {
    let area = frame.area();
    if area.width == 0 || area.height == 0 {
        return;
    }
    app.set_viewport(area.width, area.height);
    app.hit_regions.clear();
    app.sidebar_rect = Rect::default();
    let look = Look::new(app);
    app.sync_terminal_background(look.palette.background);
    if app.mode == ChatMode::Workspace {
        draw_workspace(frame, app, &look);
        if !app.in_config_error() {
            draw_toast_overlay(frame, area, app, &look);
            if app.command_palette.is_some() {
                draw_command_palette(frame, area, app, &look);
            }
        }
        return;
    }
    if let ConnectionState::ConfigError(error) = &app.connection {
        let error = error.clone();
        draw_config_error(frame, area, app, &look, &error);
        return;
    }
    // 整屏先铺页面底色，再逐区分层覆盖表面。
    frame
        .buffer_mut()
        .set_style(area, Style::default().bg(look.palette.background));
    let layout = compute_layout(area, app);

    if !layout.sidebar.is_empty() {
        app.sidebar_rect = layout.sidebar;
        draw_sidebar(frame, layout.sidebar, app, &look);
    }
    if !layout.conversation.is_empty() {
        draw_conversation(frame, layout.conversation, app, &look);
    }
    if !layout.status.is_empty() {
        draw_composer_status(frame, layout.status, app, &look);
    }
    if !layout.prompt.is_empty() {
        draw_prompt(frame, layout.prompt, app, &look);
        draw_completion_popup(frame, layout.prompt, app, &look);
    }
    if !layout.footer.is_empty() {
        draw_footer(frame, layout.footer, app, &look);
    }
    if !layout.overlay_sidebar.is_empty() && app.modal.is_none() && !app.help_open {
        app.sidebar_rect = layout.overlay_sidebar;
        if !layout.overlay_scrim.is_empty() {
            draw_scrim(frame, layout.overlay_scrim, &look);
            app.hit_regions.push(HitRegion {
                rect: layout.overlay_scrim,
                action: ClickAction::SidebarBackdrop,
            });
        }
        draw_sidebar(frame, layout.overlay_sidebar, app, &look);
    }
    if let Some(modal) = app.modal.clone() {
        draw_modal(frame, area, app, &look, &modal);
    } else if app.help_open {
        // 帮助层是最顶层覆盖层：先整屏压暗（清掉底层残字），再在居中矩形绘制帮助框。
        draw_scrim(frame, area, &look);
        draw_help(frame, area, app, &look);
    }
    draw_toast_overlay(frame, area, app, &look);
    if app.command_palette.is_some() {
        draw_command_palette(frame, area, app, &look);
    }
}

fn draw_toast_overlay(frame: &mut Frame, area: Rect, app: &App, look: &Look) {
    let Some(toast) = &app.toast else {
        return;
    };
    if toast.expires_at <= std::time::Instant::now() {
        return;
    }
    let text = sanitize_single_line(&toast.text);
    if text.is_empty() || area.width < 4 {
        return;
    }
    let max_width = area.width.saturating_sub(4) as usize;
    let text = truncate_to_width(&text, max_width);
    let width = (display_width(&text) as u16)
        .saturating_add(4)
        .min(area.width);
    let x = area.x + area.width.saturating_sub(width) / 2;
    let y = area.y + area.height.saturating_sub(1);
    let rect = Rect::new(x, y, width, 1);
    frame.render_widget(Clear, rect);
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(
            format!(
                " {} ",
                truncate_to_width(&text, width.saturating_sub(2) as usize)
            ),
            Style::default()
                .fg(look.palette.accent)
                .bg(look.palette.surface_high)
                .add_modifier(Modifier::BOLD),
        )))
        .style(Style::default().bg(look.palette.surface_high)),
        rect,
    );
}

fn draw_command_palette(frame: &mut Frame, area: Rect, app: &mut App, look: &Look) {
    let Some(palette) = app.command_palette.clone() else {
        return;
    };
    draw_scrim(frame, area, look);
    let rows = app.command_palette_rows();
    draw_searchable_list_dialog(
        frame,
        area,
        app,
        look,
        ListDialog {
            title: &i18n::t("tui.palette.title"),
            query: &palette.query,
            rows: &rows,
            selected: palette.selected,
            empty_text: &i18n::t("tui.palette.empty"),
            hint: &i18n::t("tui.palette.hint"),
        },
    );
}

fn draw_completion_popup(frame: &mut Frame, anchor: Rect, app: &mut App, look: &Look) {
    if app.completion.is_none()
        || app.command_palette.is_some()
        || app.help_open
        || (app.mode == ChatMode::Workspace && app.native.modal.is_some())
        || (app.mode == ChatMode::Bot && app.modal.is_some())
    {
        return;
    }
    let rows = app.completion_rows();
    let selected = app
        .completion
        .as_ref()
        .map(|state| state.selected)
        .unwrap_or(0);
    let area = frame.area();
    if area.width < 4 || area.height < 4 {
        return;
    }
    let palette = &look.palette;
    let desired_height = (rows.len().clamp(1, 8) as u16).saturating_add(3);
    let height = desired_height.min(area.height.saturating_sub(1)).max(3);
    let width = anchor.width.max(1).min(area.width);
    let x = anchor.x.min(area.x + area.width.saturating_sub(width));
    let y = anchor.y.saturating_sub(height).max(area.y);
    let rect = Rect::new(x, y, width, height);
    frame.render_widget(Clear, rect);
    let block = Block::default()
        .borders(Borders::ALL)
        .style(Style::default().bg(palette.surface))
        .border_style(Style::default().fg(palette.accent));
    let inner = block.inner(rect);
    frame.render_widget(block, rect);
    if inner.height == 0 || inner.width == 0 {
        return;
    }
    let list_height = inner.height.saturating_sub(1) as usize;
    let inner_width = inner.width as usize;
    if rows.is_empty() {
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                truncate_to_width_ellipsis(&i18n::t("tui.completion.empty"), inner_width),
                Style::default().fg(palette.text_faint).bg(palette.surface),
            )))
            .style(Style::default().bg(palette.surface)),
            Rect::new(inner.x, inner.y, inner.width, 1),
        );
    } else {
        let offset = if selected >= list_height && list_height > 0 {
            selected + 1 - list_height
        } else {
            0
        };
        for (position, row) in rows.iter().enumerate().skip(offset).take(list_height) {
            let y = inner.y + (position - offset) as u16;
            let selected_row = position == selected;
            let bg = if selected_row {
                palette.surface_high
            } else {
                palette.surface
            };
            let mut spans = vec![Span::styled(
                row.label.clone(),
                Style::default()
                    .fg(if selected_row {
                        palette.accent
                    } else {
                        palette.text_bright
                    })
                    .bg(bg),
            )];
            if !row.detail.is_empty() {
                spans.push(Span::styled(
                    " · ".to_owned(),
                    Style::default().fg(palette.text_muted).bg(bg),
                ));
                spans.push(Span::styled(
                    row.detail.clone(),
                    Style::default().fg(palette.text_muted).bg(bg),
                ));
            }
            if !row.badge.is_empty() {
                spans.push(Span::styled(
                    format!("  {}", row.badge),
                    Style::default().fg(palette.accent).bg(bg),
                ));
            }
            let row_rect = Rect::new(inner.x, y, inner.width, 1);
            frame.render_widget(
                Paragraph::new(Line::from(clip_spans_ellipsis(spans, inner_width)))
                    .style(row_style(selected_row, look)),
                row_rect,
            );
            register_hit(app, row_rect, ClickAction::CompletionChoice(position));
        }
    }
    if inner.height > 1 {
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                truncate_to_width_ellipsis(&i18n::t("tui.completion.hint"), inner_width),
                Style::default().fg(palette.text_faint).bg(palette.surface),
            )))
            .style(Style::default().bg(palette.surface)),
            Rect::new(inner.x, inner.y + inner.height - 1, inner.width, 1),
        );
    }
}

/// 覆盖层下方的整屏暗化遮罩：清空已有字符并铺上比页面更深的表面。
/// `NO_COLOR` 时退回终端默认背景（不引入颜色）。
fn draw_scrim(frame: &mut Frame, area: Rect, look: &Look) {
    let background = if look.no_color {
        Color::Reset
    } else {
        look.palette.scrim
    };
    frame.render_widget(Clear, area);
    frame
        .buffer_mut()
        .set_style(area, Style::default().bg(background));
}

fn display_field(app: &App, text: &str) -> String {
    sanitize_single_line(&app.redactor.redact(text))
}

fn truncate_to_width(text: &str, width: usize) -> String {
    if width == 0 {
        return String::new();
    }
    if display_width(text) <= width {
        return text.to_owned();
    }
    let mut output = String::new();
    let mut used = 0usize;
    for character in text.chars() {
        let mut buffer = [0u8; 4];
        let cells = display_width(character.encode_utf8(&mut buffer));
        if used + cells > width {
            break;
        }
        used += cells;
        output.push(character);
    }
    output
}

fn truncate_to_width_ellipsis(text: &str, width: usize) -> String {
    if width == 0 {
        return String::new();
    }
    if display_width(text) <= width {
        return text.to_owned();
    }
    if width == 1 {
        return "…".to_owned();
    }
    let mut output = truncate_to_width(text, width - 1);
    output.push('…');
    output
}

/// 把 span 列表按显示列宽裁剪，避免右侧提示或输入溢出。
fn clip_spans(spans: Vec<Span<'static>>, width: usize) -> Vec<Span<'static>> {
    if width == 0 {
        return Vec::new();
    }
    let mut used = 0usize;
    let mut output = Vec::new();
    for span in spans {
        if used >= width {
            break;
        }
        let mut content = String::new();
        for character in span.content.chars() {
            let mut buffer = [0u8; 4];
            let cells = display_width(character.encode_utf8(&mut buffer));
            if used + cells > width {
                break;
            }
            used += cells;
            content.push(character);
        }
        if !content.is_empty() {
            output.push(Span::styled(content, span.style));
        }
    }
    output
}

fn wrap_char_width(character: char) -> usize {
    if character.is_control() {
        0
    } else {
        let mut buffer = [0u8; 4];
        display_width(character.encode_utf8(&mut buffer)).max(1)
    }
}

fn spans_from_chars(chars: &[(char, Style)]) -> Vec<Span<'static>> {
    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut current = String::new();
    let mut style: Option<Style> = None;
    for (character, character_style) in chars {
        if style == Some(*character_style) {
            current.push(*character);
        } else {
            if let Some(previous) = style {
                if !current.is_empty() {
                    spans.push(Span::styled(std::mem::take(&mut current), previous));
                }
            }
            style = Some(*character_style);
            current.push(*character);
        }
    }
    if let Some(style) = style {
        if !current.is_empty() {
            spans.push(Span::styled(current, style));
        }
    }
    spans
}

/// 按显示列宽把带样式的 Markdown 行预换行：与 opencode 一致，中文/宽字符任意断行，
/// 拉丁单词优先在空格处折行，超长串硬切；样式与 CJK 宽度逐字符保留。
fn wrap_line_spans(spans: &[Span<'static>], width: usize) -> Vec<Vec<Span<'static>>> {
    let width = width.max(1);
    let chars: Vec<(char, Style)> = spans
        .iter()
        .flat_map(|span| {
            span.content
                .chars()
                .map(move |character| (character, span.style))
        })
        .collect();
    if chars.is_empty() {
        return vec![Vec::new()];
    }
    let mut rows = Vec::new();
    let mut start = 0usize;
    while start < chars.len() {
        let mut used = 0usize;
        let mut end = start;
        while end < chars.len() {
            let step = wrap_char_width(chars[end].0);
            if used > 0 && used + step > width {
                break;
            }
            used += step;
            end += 1;
        }
        if end < chars.len() && end > start {
            let next_word = !chars[end].0.is_whitespace() && wrap_char_width(chars[end].0) == 1;
            let last_word =
                !chars[end - 1].0.is_whitespace() && wrap_char_width(chars[end - 1].0) == 1;
            if next_word && last_word {
                if let Some(space) = (start..end)
                    .rev()
                    .find(|&index| chars[index].0.is_whitespace())
                {
                    if space > start {
                        end = space;
                    }
                }
            }
        }
        while end > start && chars[end - 1].0.is_whitespace() {
            end -= 1;
        }
        if end == start {
            end = start + 1;
        }
        rows.push(spans_from_chars(&chars[start..end]));
        start = end;
        while start < chars.len() && chars[start].0 == ' ' {
            start += 1;
        }
    }
    rows
}

/// opencode 式页脚按键提示：键名亮白、动作 muted，同组之间用两个空格分隔。
fn hint_spans(text: &str, palette: &Palette) -> Vec<Span<'static>> {
    let mut spans = Vec::new();
    for (index, segment) in text.split(" · ").enumerate() {
        if segment.is_empty() {
            continue;
        }
        if index > 0 {
            spans.push(Span::raw("  "));
        }
        if let Some((key, rest)) = segment.split_once(' ') {
            spans.push(Span::styled(
                key.to_owned(),
                Style::default().fg(palette.text_bright),
            ));
            spans.push(Span::styled(
                format!(" {rest}"),
                Style::default().fg(palette.text_muted),
            ));
        } else {
            spans.push(Span::styled(
                segment.to_owned(),
                Style::default().fg(palette.text_muted),
            ));
        }
    }
    spans
}

fn status_text(_app: &App, status: BotRowStatus) -> String {
    match status {
        BotRowStatus::Unknown => i18n::t("tui.state.unknown"),
        BotRowStatus::Idle => i18n::t("tui.state.idle"),
        BotRowStatus::Working => i18n::t("tui.state.working"),
        BotRowStatus::WaitingApproval => i18n::t("tui.state.waiting_approval"),
        BotRowStatus::WaitingQuestion => i18n::t("tui.state.waiting_question"),
        BotRowStatus::WaitingExternal => i18n::t("tui.state.waiting_external"),
        BotRowStatus::Done => i18n::t("tui.state.done"),
        BotRowStatus::Error => i18n::t("tui.state.error"),
        BotRowStatus::Interrupted => i18n::t("tui.state.interrupted"),
    }
    .to_owned()
}

fn connection_text(app: &App) -> String {
    match &app.connection {
        ConnectionState::Connecting { attempt } => {
            if *attempt == 0 {
                i18n::t("tui.conn.connecting")
            } else {
                let attempt = attempt.to_string();
                i18n::t_args(
                    "tui.conn.connecting_attempt",
                    &[("attempt", attempt.as_str())],
                )
            }
        }
        ConnectionState::Retrying {
            attempt,
            max,
            delay_ms,
        } => {
            let attempt = attempt.to_string();
            let max = max.to_string();
            let delay = ((delay_ms.saturating_add(999)) / 1000).to_string();
            i18n::t_args(
                "tui.conn.retrying",
                &[
                    ("attempt", attempt.as_str()),
                    ("max", max.as_str()),
                    ("delay", delay.as_str()),
                ],
            )
        }
        ConnectionState::Connected => i18n::t("tui.conn.connected"),
        ConnectionState::Failed(error) => {
            let title = error.render_title(i18n::active());
            i18n::t_args("tui.conn.failed_detail", &[("error", title.as_str())])
        }
        ConnectionState::ConfigError(error) => {
            let title = error.render_title(i18n::active());
            i18n::t_args("tui.conn.error_detail", &[("error", title.as_str())])
        }
    }
}

/// 右侧栏：与 opencode 会话侧栏一致，使用 raised 背景、padding_x(2)、标题与分区。
/// 宽终端停靠，窄终端由 Ctrl+B 以浮层显示（同一个绘制函数）。
fn draw_sidebar(frame: &mut Frame, area: Rect, app: &mut App, look: &Look) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let palette = &look.palette;
    frame.render_widget(Clear, area);
    frame
        .buffer_mut()
        .set_style(area, Style::default().bg(palette.surface));
    let padding_x = if area.width >= 8 {
        2
    } else {
        u16::from(area.width > 0)
    };
    let padding_top = u16::from(area.height >= 4);
    let inner = Rect::new(
        area.x + padding_x,
        area.y + padding_top,
        area.width.saturating_sub(padding_x.saturating_mul(2)),
        area.height.saturating_sub(padding_top),
    );
    if inner.width == 0 || inner.height == 0 {
        return;
    }
    let width = inner.width as usize;
    let show_collapse_btn = width >= 6;
    let title_budget = if show_collapse_btn {
        width.saturating_sub(3)
    } else {
        width
    };
    let mut header: Vec<Line<'static>> = Vec::new();
    match app.selected_bot() {
        Some(row) => {
            header.push(Line::from(Span::styled(
                truncate_to_width_ellipsis(&display_field(app, &row.display_name), title_budget),
                Style::default()
                    .fg(palette.text_bright)
                    .add_modifier(Modifier::BOLD),
            )));
            let status = app.selected_status();
            header.push(Line::from(Span::styled(
                truncate_to_width_ellipsis(&status_text(app, status), width),
                Style::default().fg(look.status_color(status)),
            )));
        }
        None => header.push(Line::from(Span::styled(
            truncate_to_width_ellipsis(&i18n::t("tui.status.no_bot"), title_budget),
            Style::default().fg(palette.text_muted),
        ))),
    }
    header.push(Line::default());
    header.push(Line::from(Span::styled(
        i18n::t("tui.sidebar.title"),
        Style::default().fg(palette.text_muted),
    )));
    let header_height = u16::try_from(header.len())
        .unwrap_or(u16::MAX)
        .min(inner.height);
    // 停靠态下最底行已有全宽页脚展示连接状态，侧栏内部不再重复画截断的地址；浮层抽屉保留底行。
    let show_sidebar_footer = area.height >= frame.area().height;
    let footer_height =
        u16::from(show_sidebar_footer && inner.height >= header_height.saturating_add(3));
    let list_height = inner.height.saturating_sub(header_height + footer_height);
    let header_rect = Rect::new(inner.x, inner.y, inner.width, header_height);
    frame.render_widget(
        Paragraph::new(Text::from(header)).style(Style::default().bg(palette.surface)),
        header_rect,
    );
    if show_collapse_btn && header_height >= 1 {
        let collapse_rect = Rect::new(inner.x + inner.width.saturating_sub(3), inner.y, 3, 1);
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                " ◂ ",
                Style::default()
                    .fg(palette.text_muted)
                    .bg(palette.surface_high),
            )))
            .style(Style::default().bg(palette.surface_high)),
            collapse_rect,
        );
        register_hit(app, collapse_rect, ClickAction::ToggleSidebar);
    }
    if list_height > 0 {
        let list_rect = Rect::new(inner.x, inner.y + header_height, inner.width, list_height);
        if app.bots.is_empty() {
            let mut lines = Vec::new();
            if matches!(
                app.connection,
                ConnectionState::Connecting { .. } | ConnectionState::Retrying { .. }
            ) {
                lines.push(Line::from(Span::styled(
                    i18n::t("tui.bots.loading"),
                    Style::default().fg(palette.warning),
                )));
            }
            lines.push(Line::from(Span::styled(
                i18n::t("tui.bots.empty"),
                Style::default().fg(palette.text_muted),
            )));
            lines.push(Line::from(Span::styled(
                i18n::t("tui.bots.empty_hint"),
                Style::default().fg(palette.text_faint),
            )));
            frame.render_widget(
                Paragraph::new(Text::from(lines))
                    .wrap(Wrap { trim: false })
                    .style(Style::default().bg(palette.surface)),
                list_rect,
            );
        } else {
            let items: Vec<ListItem> = app
                .bots
                .iter()
                .enumerate()
                .map(|(index, row)| {
                    let status = app.bot_status(index);
                    let mut first = vec![Span::styled(
                        display_field(app, &row.display_name),
                        Style::default()
                            .fg(palette.text)
                            .add_modifier(Modifier::BOLD),
                    )];
                    if row.summary.is_main {
                        first.push(Span::styled(
                            i18n::t("tui.bots.main_tag"),
                            Style::default()
                                .fg(palette.accent)
                                .add_modifier(Modifier::BOLD),
                        ));
                    }
                    let mut second = vec![Span::styled(
                        status_text(app, status),
                        Style::default().fg(look.status_color(status)),
                    )];
                    let id = display_field(app, &row.summary.id);
                    second.push(Span::styled(
                        format!(" · {id}"),
                        Style::default().fg(palette.text_muted),
                    ));
                    let role = display_field(app, &row.summary.role);
                    if !role.is_empty() {
                        second.push(Span::styled(
                            format!(" · {role}"),
                            Style::default().fg(palette.text_faint),
                        ));
                    }
                    let content_width = inner.width.saturating_sub(2) as usize;
                    ListItem::new(vec![
                        Line::from(clip_spans_ellipsis(first, content_width)),
                        Line::from(clip_spans_ellipsis(second, content_width)),
                    ])
                })
                .collect();
            let mut state = ListState::default().with_selected(app.selected_bot);
            let selected_style = Style::default()
                .bg(palette.surface_high)
                .add_modifier(Modifier::BOLD);
            let list = List::new(items)
                .style(Style::default().bg(palette.surface).fg(palette.text))
                .highlight_symbol(Line::from(Span::styled(
                    "> ",
                    Style::default()
                        .fg(palette.accent)
                        .add_modifier(Modifier::BOLD),
                )))
                .highlight_style(selected_style);
            frame.render_stateful_widget(list, list_rect, &mut state);
            let visible_items = (list_height as usize) / 2;
            if visible_items > 0 {
                let selected = app.selected_bot.unwrap_or(0);
                let offset = if selected >= visible_items {
                    selected + 1 - visible_items
                } else {
                    0
                };
                let mut hits = Vec::new();
                for index in 0..app.bots.len() {
                    if index < offset || index >= offset + visible_items {
                        continue;
                    }
                    let row = index - offset;
                    let y = list_rect.y + (row * 2) as u16;
                    if y >= list_rect.y + list_rect.height {
                        continue;
                    }
                    let height = 2u16.min(list_rect.y + list_rect.height - y);
                    hits.push(HitRegion {
                        rect: Rect::new(list_rect.x, y, list_rect.width, height),
                        action: ClickAction::BotSelect(index),
                    });
                }
                app.hit_regions.extend(hits);
            }
        }
    }
    if footer_height > 0 {
        let footer_rect = Rect::new(inner.x, inner.y + inner.height - 1, inner.width, 1);
        let connection = connection_text(app);
        let line = match app.endpoint_display.as_deref() {
            Some(endpoint) => {
                let endpoint = display_field(app, endpoint);
                i18n::t_args(
                    "tui.status.connection_with_endpoint",
                    &[
                        ("connection", connection.as_str()),
                        ("endpoint", endpoint.as_str()),
                    ],
                )
            }
            None => connection,
        };
        let color = if app.connection.is_connected() {
            palette.text_muted
        } else {
            look.connection_color(app)
        };
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                truncate_to_width_ellipsis(&line, width),
                Style::default().fg(color),
            )))
            .style(Style::default().bg(palette.surface)),
            footer_rect,
        );
    }
}

fn error_lines(app: &App, look: &Look, error: &UiError, color: Color) -> Vec<Line<'static>> {
    let locale = i18n::active();
    let palette = &look.palette;
    let mut lines = Vec::new();
    lines.push(Line::from(Span::styled(
        error.render_title(locale),
        Style::default().fg(color).add_modifier(Modifier::BOLD),
    )));
    if let Some(detail) = error.render_detail(locale, &app.redactor) {
        lines.push(Line::from(Span::styled(detail, Style::default().fg(color))));
    }
    for guidance in error.render_guidance(locale) {
        lines.push(Line::from(Span::styled(
            format!("• {guidance}"),
            Style::default().fg(palette.text_muted),
        )));
    }
    lines
}

struct RenderSegment {
    lines: Rc<[Line<'static>]>,
    clickable: Option<EntryId>,
}

fn segment(lines: Vec<Line<'static>>, clickable: Option<EntryId>) -> Option<RenderSegment> {
    shared_segment(Rc::from(lines.into_boxed_slice()), clickable)
}

fn shared_segment(lines: Rc<[Line<'static>]>, clickable: Option<EntryId>) -> Option<RenderSegment> {
    if lines.is_empty() {
        return None;
    }
    Some(RenderSegment { lines, clickable })
}

fn wrap_owned_lines(lines: Vec<Line<'static>>, width: u16) -> Vec<Line<'static>> {
    let mut wrapped = Vec::new();
    for line in lines {
        for row in wrap_line_spans(&line.spans, width.max(1) as usize) {
            wrapped.push(Line {
                style: line.style,
                alignment: line.alignment,
                spans: row,
            });
        }
    }
    wrapped
}

fn fixed_line(text: String, style: Style, width: u16) -> Vec<Line<'static>> {
    wrap_owned_lines(vec![Line::from(Span::styled(text, style))], width)
}

fn push_segment_lines(
    segments: &mut Vec<RenderSegment>,
    lines: Vec<Line<'static>>,
    clickable: Option<EntryId>,
) {
    if let Some(seg) = segment(lines, clickable) {
        segments.push(seg);
    }
}

fn conversation_segments(app: &mut App, look: &Look, width: u16) -> Vec<RenderSegment> {
    let palette = &look.palette;
    let mut segments: Vec<RenderSegment> = Vec::new();
    let warning = Style::default().fg(palette.warning);
    if app.conversation.history_initial_loading {
        push_segment_lines(
            &mut segments,
            fixed_line(i18n::t("tui.hist.loading"), warning, width),
            None,
        );
    }
    if app.conversation.history_earlier_loading {
        push_segment_lines(
            &mut segments,
            fixed_line(i18n::t("tui.hist.loading_earlier"), warning, width),
            None,
        );
    }
    let timeline_len = app.conversation.timeline.len();
    if timeline_len > 0 {
        push_segment_lines(&mut segments, vec![Line::default()], None);
    }
    let meta_name = app
        .selected_bot()
        .map(|row| display_field(app, &row.display_name))
        .unwrap_or_default();
    let meta_provider = i18n::t("tui.chat.meta_provider");
    for index in 0..timeline_len {
        let rendered = entry_lines(
            &app.conversation.timeline[index],
            look,
            width,
            &meta_name,
            &meta_provider,
            &mut app.render_cache,
        );
        if let Some(lines) = rendered {
            if let Some(seg) = shared_segment(lines, None) {
                segments.push(seg);
            }
            if index + 1 < timeline_len {
                push_segment_lines(&mut segments, vec![Line::default()], None);
            }
        }
    }
    app.render_cache.retain_timeline(&app.conversation.timeline);
    if app.conversation.history_loaded
        && app.conversation.timeline.is_empty()
        && !app.conversation.history_initial_loading
        && app.selected_bot().is_some()
    {
        push_segment_lines(
            &mut segments,
            fixed_line(
                i18n::t("tui.hist.empty"),
                Style::default().fg(palette.text_faint),
                width,
            ),
            None,
        );
    }
    if let Some(error) = &app.conversation.history_error {
        if !segments.is_empty() {
            push_segment_lines(&mut segments, vec![Line::default()], None);
        }
        push_segment_lines(
            &mut segments,
            wrap_owned_lines(error_lines(app, look, error, palette.error), width),
            None,
        );
        push_segment_lines(
            &mut segments,
            fixed_line(
                i18n::t("tui.hist.retry_hint"),
                Style::default().fg(palette.text_muted),
                width,
            ),
            None,
        );
    }
    if let ConnectionState::Failed(error) = &app.connection {
        if !segments.is_empty() {
            push_segment_lines(&mut segments, vec![Line::default()], None);
        }
        push_segment_lines(
            &mut segments,
            wrap_owned_lines(error_lines(app, look, error, palette.error), width),
            None,
        );
    }
    if segments.is_empty() {
        push_segment_lines(&mut segments, vec![Line::default()], None);
    }
    segments
}

#[cfg(test)]
fn conversation_lines(app: &mut App, look: &Look, width: u16) -> Vec<Line<'static>> {
    let segments = conversation_segments(app, look, width);
    segments
        .iter()
        .flat_map(|segment| segment.lines.iter().cloned())
        .collect()
}

fn entry_lines(
    entry: &ChatEntry,
    look: &Look,
    width: u16,
    meta_name: &str,
    meta_provider: &str,
    cache: &mut EntryRenderCache,
) -> Option<Rc<[Line<'static>]>> {
    let palette = &look.palette;
    let key = markdown_key(entry, meta_name, meta_provider);
    if let Some(rendered) = cache.get(&key) {
        return Some(rendered);
    }
    let safe = sanitize_display_text(&entry.text);
    if safe.trim().is_empty() && !entry.streaming {
        return None;
    }
    let has_body = !safe.is_empty();
    let assistant = entry.role == ChatRole::Assistant;
    let muted_style = Style::default().fg(palette.text_muted);
    let faint_style = Style::default()
        .fg(palette.text_faint)
        .bg(palette.background);
    let mut rendered: Vec<Line<'static>> = Vec::new();
    match entry.role {
        ChatRole::User => {
            let base_style = Style::default().fg(palette.text_bright).bg(palette.surface);
            if width >= 5 {
                let content_width = width - 5;
                let block_style = Style::default().bg(palette.surface);
                let border_style = Style::default().fg(palette.accent).bg(palette.surface);
                let blank = || {
                    Line::from(vec![
                        Span::styled("┃", border_style),
                        Span::styled(" ".repeat((width - 1) as usize), block_style),
                    ])
                };
                rendered.push(blank());
                let content = markdown::render_lines(
                    &safe,
                    content_width,
                    palette,
                    base_style,
                    look.no_color,
                );
                for mut line in content {
                    let styled: Vec<Span<'static>> = line
                        .spans
                        .drain(..)
                        .map(|span| Span::styled(span.content, base_style.patch(span.style)))
                        .collect();
                    for row in wrap_line_spans(&styled, content_width as usize) {
                        let used: usize = row.iter().map(Span::width).sum();
                        let mut spans = Vec::with_capacity(row.len() + 3);
                        spans.push(Span::styled("┃", border_style));
                        spans.push(Span::styled("  ", block_style));
                        spans.extend(row);
                        let pad = usize::from(width).saturating_sub(3 + used);
                        if pad > 0 {
                            spans.push(Span::styled(" ".repeat(pad), block_style));
                        }
                        rendered.push(Line {
                            style: block_style,
                            alignment: line.alignment,
                            spans,
                        });
                    }
                }
                rendered.push(blank());
            } else {
                rendered.extend(markdown::render_lines(
                    &safe,
                    width.max(1),
                    palette,
                    base_style,
                    look.no_color,
                ));
            }
        }
        ChatRole::Assistant | ChatRole::System | ChatRole::Error => {
            let base_style = match entry.role {
                ChatRole::Assistant => Style::default().fg(palette.text).bg(palette.background),
                ChatRole::System => Style::default()
                    .fg(palette.text_muted)
                    .bg(palette.background),
                ChatRole::Error => Style::default().fg(palette.error).bg(palette.background),
                ChatRole::User => unreachable!(),
            };
            let indent_width = if width > 4 { 3 } else { 0 };
            let indent_text = " ".repeat(indent_width);
            let content_width = width.saturating_sub(indent_width as u16).max(1);
            let content = if has_body {
                markdown::render_lines(&safe, content_width, palette, base_style, look.no_color)
            } else {
                Vec::new()
            };
            for mut line in content {
                let styled: Vec<Span<'static>> = line
                    .spans
                    .drain(..)
                    .map(|span| Span::styled(span.content, base_style.patch(span.style)))
                    .collect();
                for row in wrap_line_spans(&styled, content_width as usize) {
                    let mut spans = Vec::with_capacity(row.len() + 1);
                    if indent_width > 0 {
                        spans.push(Span::styled(indent_text.clone(), faint_style));
                    }
                    spans.extend(row);
                    rendered.push(Line {
                        style: base_style,
                        alignment: line.alignment,
                        spans,
                    });
                }
            }
            if assistant {
                let mut spans = Vec::new();
                if indent_width > 0 {
                    spans.push(Span::styled(indent_text, faint_style));
                }
                let name = if meta_name.is_empty() {
                    i18n::t("tui.chat.role_assistant")
                } else {
                    meta_name.to_owned()
                };
                spans.push(Span::styled(name, Style::default().fg(palette.accent)));
                spans.push(Span::styled(" · ".to_owned(), muted_style));
                spans.push(Span::styled(meta_provider.to_owned(), muted_style));
                rendered.push(Line::from(clip_spans_ellipsis(spans, width as usize)));
            }
        }
    }
    Some(cache.insert(key, rendered))
}

fn collect_visible(segments: &[RenderSegment], offset: usize, height: usize) -> Vec<Line<'static>> {
    let end = offset.saturating_add(height);
    let mut visible = Vec::with_capacity(height);
    let mut cursor = 0usize;
    for seg in segments {
        let len = seg.lines.len();
        let seg_end = cursor.saturating_add(len);
        cursor = seg_end;
        if seg_end <= offset {
            continue;
        }
        if cursor > end {
            let start = offset.saturating_sub(cursor - len).min(len);
            let stop = end.saturating_sub(cursor - len).min(len);
            visible.extend(seg.lines[start..stop].iter().cloned());
            break;
        }
        let start = offset.saturating_sub(cursor - len);
        visible.extend(seg.lines[start..].iter().cloned());
        if visible.len() >= height {
            break;
        }
    }
    visible.truncate(height);
    visible
}

fn render_segments(
    frame: &mut Frame,
    area: Rect,
    look: &Look,
    segments: &[RenderSegment],
    scroll: &mut ScrollState,
    hit_regions: &mut Vec<HitRegion>,
) {
    let palette = &look.palette;
    let view_height = area.height as usize;
    let total_lines: usize = segments.iter().map(|segment| segment.lines.len()).sum();
    let old_max_scroll = scroll.max_scroll;
    let max_scroll = total_lines.saturating_sub(view_height);
    if scroll.scroll_back == 0 {
        scroll.follow = true;
        scroll.new_content = false;
    }
    if !scroll.follow && max_scroll > old_max_scroll {
        scroll.scroll_back = scroll
            .scroll_back
            .saturating_add(max_scroll - old_max_scroll);
    }
    scroll.max_scroll = max_scroll;
    scroll.viewport_lines = view_height.max(1);
    scroll.scroll_back = scroll.scroll_back.min(max_scroll);
    if scroll.scroll_back == 0 {
        scroll.follow = true;
        scroll.new_content = false;
    }
    let offset = if scroll.follow {
        max_scroll
    } else {
        max_scroll.saturating_sub(scroll.scroll_back)
    };
    let visible = collect_visible(segments, offset, view_height);
    frame.render_widget(
        Paragraph::new(Text::from(visible))
            .style(Style::default().fg(palette.text).bg(palette.background)),
        area,
    );
    let mut start = 0usize;
    let view_end = offset.saturating_add(view_height);
    for seg in segments {
        let seg_len = seg.lines.len();
        let end = start.saturating_add(seg_len);
        if let Some(id) = seg.clickable {
            let visible_start = start.max(offset);
            let visible_end = end.min(view_end);
            if visible_start < visible_end {
                let rect = Rect::new(
                    area.x,
                    area.y + (visible_start - offset) as u16,
                    area.width,
                    (visible_end - visible_start) as u16,
                );
                if rect.width > 0 && rect.height > 0 {
                    hit_regions.push(HitRegion {
                        rect,
                        action: ClickAction::NativeToggleEntry(id),
                    });
                }
            }
        }
        start = end;
        if start >= view_end {
            break;
        }
    }
}

fn draw_conversation(frame: &mut Frame, area: Rect, app: &mut App, look: &Look) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let palette = &look.palette;
    app.render_cache.prepare(CacheKey {
        width: area.width,
        mode: palette.mode,
        no_color: look.no_color,
    });
    let segments = conversation_segments(app, look, area.width);
    render_segments(
        frame,
        area,
        look,
        &segments,
        &mut app.scroll,
        &mut app.hit_regions,
    );
    let mut overlay = Vec::new();
    if let Some(notice) = &app.notice {
        overlay.push(notice_text(app, notice));
    }
    if app.scroll.new_content && !app.scroll.follow {
        overlay.push(i18n::t("tui.chat.new_content"));
    }
    if !overlay.is_empty() {
        let text = overlay.join(" · ");
        let row = Rect::new(
            area.x,
            area.y + area.height.saturating_sub(1),
            area.width,
            1,
        );
        frame.render_widget(Clear, row);
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                text,
                Style::default()
                    .fg(palette.warning)
                    .add_modifier(Modifier::BOLD),
            )))
            .style(Style::default().bg(palette.surface_high)),
            row,
        );
    }
}

fn notice_text(app: &App, notice: &Notice) -> String {
    match notice {
        Notice::BotNotFound { wanted } => {
            let wanted = display_field(app, wanted);
            i18n::t_args("tui.notice.bot_not_found", &[("wanted", wanted.as_str())])
        }
        Notice::ConfigMissingFallback => i18n::t("tui.notice.config_missing_fallback"),
        Notice::Message(message) => display_field(app, message),
    }
}

fn disabled_input_hint(app: &App) -> Option<String> {
    if app.selected_bot().is_none() {
        return Some(i18n::t("tui.input.disabled_no_bot"));
    }
    if !app.connection.is_connected() {
        return Some(i18n::t("tui.input.disabled_not_connected"));
    }
    if let Some(run) = &app.active_run {
        if run.pending.is_some() {
            return Some(i18n::t("tui.input.disabled_waiting_human"));
        }
        return Some(i18n::t("tui.input.disabled_running"));
    }
    if !app.conversation.history_initial_done {
        return Some(i18n::t("tui.input.disabled_history_loading"));
    }
    if app.modal.is_some() {
        return Some(i18n::t("tui.input.disabled_modal"));
    }
    if app.help_open {
        return Some(i18n::t("tui.input.disabled_help"));
    }
    None
}

/// 底部提示框：与 opencode `prompt::editor` 对齐——左侧 `┃` 边框、`╹▀` 底边、
/// 上方留白 + 多行文本区 + 底部元信息行（bot · 状态 · DS-Bot）。
fn draw_prompt(frame: &mut Frame, area: Rect, app: &mut App, look: &Look) {
    let disabled = disabled_input_hint(app);
    let placeholder = i18n::t("tui.input.placeholder");
    draw_prompt_box(frame, area, app, look, &placeholder, disabled);
}

/// 共用提示框绘制：聊天/Bot 两种模式分别读取各自的草稿，提示框几何与 opencode `prompt::editor` 对齐。
fn draw_prompt_box(
    frame: &mut Frame,
    area: Rect,
    app: &mut App,
    look: &Look,
    placeholder: &str,
    disabled_hint: Option<String>,
) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let palette = &look.palette;
    let focused = app.modal.is_none()
        && app.native.modal.is_none()
        && !app.help_open
        && !app.sidebar_overlay_open()
        && app.command_palette.is_none();
    let (input_value, input_cursor) = match app.mode {
        ChatMode::Workspace => (
            app.native.input.value().to_owned(),
            app.native.input.cursor(),
        ),
        ChatMode::Bot => (app.input.value().to_owned(), app.input.cursor()),
    };
    let boxed = area.height >= 5 && area.width >= 5;
    if !boxed {
        let hint = disabled_hint;
        let (text, color) = if let Some(hint) = hint {
            (hint, palette.warning)
        } else if input_value.trim().is_empty() {
            (placeholder.to_owned(), palette.text_muted)
        } else {
            (sanitize_display_text(&input_value), palette.text_bright)
        };
        let line = Line::from(Span::styled(
            truncate_to_width_ellipsis(&text, area.width as usize),
            Style::default().fg(color).bg(palette.background),
        ));
        frame.render_widget(
            Paragraph::new(line).style(Style::default().bg(palette.background)),
            area,
        );
        app.hit_regions.push(HitRegion {
            rect: area,
            action: ClickAction::PromptFocus,
        });
        return;
    }
    let padding = if app.viewport.0 < 44 { 1 } else { 2 };
    let body_height = area.height - 1;
    let bottom_y = area.y + area.height - 1;
    let body_rect = Rect::new(area.x + 1, area.y, area.width - 1, body_height);
    frame
        .buffer_mut()
        .set_style(body_rect, Style::default().bg(palette.surface_high));
    let border_style = Style::default().fg(palette.accent).bg(palette.background);
    for y in area.y..area.y + body_height {
        frame.buffer_mut().set_string(area.x, y, "┃", border_style);
    }
    frame
        .buffer_mut()
        .set_string(area.x, bottom_y, "╹", border_style);
    if area.width > 1 {
        let edge_style = Style::default()
            .fg(palette.surface_high)
            .bg(palette.background);
        let edge_rect = Rect::new(area.x + 1, bottom_y, area.width - 1, 1);
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                "▀".repeat((area.width - 1) as usize),
                edge_style,
            )))
            .style(Style::default().bg(palette.background)),
            edge_rect,
        );
    }
    let body_bg = Style::default().bg(palette.surface_high);
    let textarea_rows = body_height.saturating_sub(3).max(1);
    let text_x = body_rect.x + padding;
    let text_width = body_rect
        .width
        .saturating_sub(padding.saturating_mul(2))
        .max(1) as usize;
    let textarea_y = area.y + 1;
    let meta_y = textarea_y + textarea_rows + 1;
    app.hit_regions.push(HitRegion {
        rect: area,
        action: ClickAction::PromptFocus,
    });
    if let Some(hint) = disabled_hint {
        let line = Line::from(Span::styled(
            truncate_to_width_ellipsis(&hint, text_width),
            Style::default()
                .fg(palette.warning)
                .bg(palette.surface_high),
        ));
        frame.render_widget(
            Paragraph::new(line).style(body_bg),
            Rect::new(text_x, textarea_y, text_width as u16, 1),
        );
        app.hit_regions.push(HitRegion {
            rect: Rect::new(text_x, textarea_y, text_width as u16, 1),
            action: ClickAction::PromptCaret {
                line: 0,
                col: 0,
                width: text_width as u16,
            },
        });
    } else if input_value.trim().is_empty() {
        if focused {
            let placeholder_text = truncate_to_width_ellipsis(placeholder, text_width);
            frame.render_widget(
                Paragraph::new(Line::from(Span::styled(
                    placeholder_text,
                    Style::default()
                        .fg(palette.text_muted)
                        .bg(palette.surface_high),
                )))
                .style(body_bg),
                Rect::new(text_x, textarea_y, text_width as u16, 1),
            );
        }
        app.hit_regions.push(HitRegion {
            rect: Rect::new(text_x, textarea_y, text_width as u16, 1),
            action: ClickAction::PromptCaret {
                line: 0,
                col: 0,
                width: text_width as u16,
            },
        });
    } else {
        let ranges = wrapped_lines(&input_value, text_width);
        let current = cursor_line(&input_value, input_cursor, &ranges);
        let window_start = current.saturating_sub(textarea_rows as usize - 1);
        for row in 0..textarea_rows as usize {
            let rect = Rect::new(text_x, textarea_y + row as u16, text_width as u16, 1);
            app.hit_regions.push(HitRegion {
                rect,
                action: ClickAction::PromptCaret {
                    line: window_start + row,
                    col: 0,
                    width: text_width as u16,
                },
            });
            let line_index = window_start + row;
            let Some(&(start, end)) = ranges.get(line_index) else {
                break;
            };
            let mut spans: Vec<Span<'static>> = Vec::new();
            let text_style = Style::default()
                .fg(palette.text_bright)
                .bg(palette.surface_high);
            if line_index == current && focused {
                let cursor = input_cursor.clamp(start, end);
                let before = &input_value[start..cursor];
                let rest = &input_value[cursor..end];
                let cursor_char = rest.chars().next();
                let after = cursor_char
                    .map(|character| &rest[character.len_utf8()..])
                    .unwrap_or("");
                if !before.is_empty() {
                    spans.push(Span::styled(before.to_owned(), text_style));
                }
                let cursor_text = cursor_char
                    .map(|character| character.to_string())
                    .unwrap_or_else(|| " ".to_owned());
                spans.push(Span::styled(
                    cursor_text,
                    text_style.add_modifier(Modifier::REVERSED),
                ));
                if !after.is_empty() {
                    spans.push(Span::styled(after.to_owned(), text_style));
                }
            } else {
                let content = &input_value[start..end];
                if !content.is_empty() {
                    spans.push(Span::styled(content.to_owned(), text_style));
                }
            }
            if spans.is_empty() {
                continue;
            }
            frame.render_widget(Paragraph::new(Line::from(spans)).style(body_bg), rect);
        }
    }
    let meta_rect = Rect::new(text_x, meta_y, text_width as u16, 1);
    let (meta_spans, buttons) = match app.mode {
        ChatMode::Bot => {
            let spans: Vec<Span<'static>> = match app.selected_bot() {
                Some(row) => {
                    let status = truncate_to_width_ellipsis(
                        &status_text(app, app.selected_status()),
                        text_width,
                    );
                    vec![
                        Span::styled(
                            truncate_to_width_ellipsis(
                                &display_field(app, &row.display_name),
                                text_width,
                            ),
                            Style::default().fg(palette.accent).bg(palette.surface_high),
                        ),
                        Span::styled(
                            " · ".to_owned(),
                            Style::default()
                                .fg(palette.text_muted)
                                .bg(palette.surface_high),
                        ),
                        Span::styled(
                            status,
                            Style::default()
                                .fg(palette.text_bright)
                                .bg(palette.surface_high),
                        ),
                        Span::styled("  ".to_owned(), Style::default().bg(palette.surface_high)),
                        Span::styled(
                            i18n::t("tui.chat.meta_provider"),
                            Style::default()
                                .fg(palette.text_muted)
                                .bg(palette.surface_high),
                        ),
                    ]
                }
                None => vec![Span::styled(
                    i18n::t("tui.status.no_bot"),
                    Style::default()
                        .fg(palette.text_muted)
                        .bg(palette.surface_high),
                )],
            };
            (spans, Vec::new())
        }
        ChatMode::Workspace => {
            let mode_label = i18n::t("tui.mode.workspace");
            let model_label = display_field(app, &app.native.current_model_label());
            let provider = app
                .native
                .selected_model
                .as_ref()
                .map(|choice| display_field(app, choice.provider_display()))
                .unwrap_or_else(|| "DSH".to_owned());
            let mode_width = display_width(&mode_label).min(text_width);
            let model_width = display_width(&model_label)
                .min(text_width.saturating_sub(mode_width.saturating_add(3)));
            let buttons = vec![(
                Rect::new(
                    text_x.saturating_add((mode_width + 3) as u16),
                    meta_y,
                    model_width as u16,
                    1,
                ),
                ClickAction::OpenModelPicker,
            )];
            let spans = vec![
                Span::styled(
                    mode_label,
                    Style::default().fg(palette.accent).bg(palette.surface_high),
                ),
                Span::styled(
                    " · ".to_owned(),
                    Style::default()
                        .fg(palette.text_muted)
                        .bg(palette.surface_high),
                ),
                Span::styled(
                    model_label,
                    Style::default()
                        .fg(palette.text_bright)
                        .bg(palette.surface_high),
                ),
                Span::styled("  ".to_owned(), Style::default().bg(palette.surface_high)),
                Span::styled(
                    provider,
                    Style::default()
                        .fg(palette.text_muted)
                        .bg(palette.surface_high),
                ),
                Span::styled(
                    " · ".to_owned(),
                    Style::default()
                        .fg(palette.text_muted)
                        .bg(palette.surface_high),
                ),
                Span::styled(
                    i18n::t_args(
                        "tui.effort.meta",
                        &[("effort", app.native.reasoning_effort_label().as_str())],
                    ),
                    Style::default()
                        .fg(palette.warning)
                        .bg(palette.surface_high),
                ),
            ];
            (spans, buttons)
        }
    };
    frame.render_widget(
        Paragraph::new(Line::from(clip_spans_ellipsis(meta_spans, text_width))).style(body_bg),
        meta_rect,
    );
    for (rect, action) in buttons {
        if rect.width > 0 {
            app.hit_regions.push(HitRegion { rect, action });
        }
    }
}

const SPINNER_FRAMES: [char; 10] = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];

fn composer_status_line(app: &App, look: &Look, width: u16) -> Option<Line<'static>> {
    if width == 0 {
        return None;
    }
    let palette = &look.palette;
    let style = |fg| Style::default().fg(fg).bg(palette.background);
    if app.leader_active {
        return Some(Line::from(clip_spans_ellipsis(
            vec![
                Span::styled(
                    i18n::t("tui.leader.active"),
                    style(palette.accent).add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!("  {}", i18n::t("tui.leader.hint")),
                    style(palette.text_muted),
                ),
            ],
            width as usize,
        )));
    }
    let generating = match app.mode {
        ChatMode::Workspace => app.native.running,
        ChatMode::Bot => app
            .active_run
            .as_ref()
            .is_some_and(|run| run.phase != super::app::RunPhase::Interrupted),
    };
    if !generating {
        return None;
    }
    let spinner = SPINNER_FRAMES[(app.spin_tick as usize) % SPINNER_FRAMES.len()];
    let mut spans: Vec<Span<'static>> = vec![
        Span::styled(spinner.to_string(), style(palette.accent)),
        Span::styled(" ".to_owned(), Style::default().bg(palette.background)),
    ];
    let name = match app.mode {
        ChatMode::Workspace => Some(app.native.current_model_label()),
        ChatMode::Bot => app
            .selected_bot()
            .map(|row| display_field(app, &row.display_name))
            .filter(|name| !name.is_empty()),
    };
    if app.mode == ChatMode::Workspace {
        if let Some(started) = app.native.run_started_at {
            spans.push(Span::styled(
                format!("{:.1}s", started.elapsed().as_secs_f32()),
                style(palette.text_muted),
            ));
            spans.push(Span::styled(
                " · ".to_owned(),
                Style::default().bg(palette.background),
            ));
        }
    }
    if let Some(name) = name {
        spans.push(Span::styled(
            truncate_to_width_ellipsis(&name, width as usize),
            style(palette.accent),
        ));
        if app.mode == ChatMode::Workspace {
            spans.push(Span::styled(
                " · ".to_owned(),
                Style::default().bg(palette.background),
            ));
            spans.push(Span::styled(
                app.native.reasoning_effort_label(),
                style(palette.text_muted),
            ));
        }
        spans.push(Span::styled(
            " · ".to_owned(),
            Style::default().bg(palette.background),
        ));
    }
    spans.push(Span::styled(
        i18n::t("tui.chat.generating"),
        style(palette.warning),
    ));
    Some(Line::from(clip_spans_ellipsis(spans, width as usize)))
}

fn draw_composer_status(frame: &mut Frame, area: Rect, app: &App, look: &Look) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let Some(line) = composer_status_line(app, look, area.width) else {
        return;
    };
    frame.render_widget(
        Paragraph::new(line).style(Style::default().bg(look.palette.background)),
        area,
    );
}

fn footer_hint(app: &App) -> String {
    if app.modal.is_some() {
        return i18n::t("tui.hint.modal");
    }
    if app.help_open {
        return i18n::t("tui.hint.help");
    }
    if app
        .active_run
        .as_ref()
        .is_some_and(|run| run.phase == super::app::RunPhase::Interrupted)
    {
        return i18n::t("tui.hint.interrupted");
    }
    if app.active_run.is_some() {
        return i18n::t("tui.hint.running");
    }
    if app.connection.is_failed() {
        return i18n::t("tui.hint.connection_failed");
    }
    if app.conversation.history_error.is_some() {
        return i18n::t("tui.hint.history_error");
    }
    i18n::t("tui.hint.normal")
}

fn native_footer_hint(app: &App) -> String {
    if app.native.modal.is_some() {
        return i18n::t("tui.hint.modal");
    }
    if app.help_open || app.sidebar_overlay_open() {
        return footer_hint(app);
    }
    match app.native.connection {
        NativeConnection::Failed(_) => i18n::t("tui.hint.native_failed"),
        _ if app.native.in_home() => i18n::t("tui.hint.native_home"),
        _ if app.native.running => i18n::t("tui.hint.native_running"),
        _ => i18n::t("tui.hint.native"),
    }
}

fn draw_footer(frame: &mut Frame, area: Rect, app: &mut App, look: &Look) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let palette = &look.palette;
    let (left, left_color, hint) = match app.mode {
        ChatMode::Workspace => (
            app.native.active_dir_display(),
            if matches!(app.native.connection, NativeConnection::Connected) {
                palette.text_muted
            } else if matches!(app.native.connection, NativeConnection::Failed(_)) {
                palette.error
            } else {
                palette.warning
            },
            native_footer_hint(app),
        ),
        ChatMode::Bot => {
            let connection = connection_text(app);
            let left = match app.endpoint_display.as_deref() {
                Some(endpoint) => {
                    let endpoint = display_field(app, endpoint);
                    i18n::t_args(
                        "tui.status.connection_with_endpoint",
                        &[
                            ("connection", connection.as_str()),
                            ("endpoint", endpoint.as_str()),
                        ],
                    )
                }
                None => connection,
            };
            let color = if app.connection.is_connected() {
                palette.text_muted
            } else {
                look.connection_color(app)
            };
            (left, color, footer_hint(app))
        }
    };
    draw_footer_bar(frame, area, app, look, &left, left_color, &hint);
}

fn draw_footer_bar(
    frame: &mut Frame,
    area: Rect,
    app: &mut App,
    look: &Look,
    left: &str,
    left_color: Color,
    hint: &str,
) {
    let palette = &look.palette;
    let bg_style = Style::default().bg(palette.background);
    let chip_label = match app.mode {
        ChatMode::Workspace => i18n::t("tui.mode.workspace"),
        ChatMode::Bot => i18n::t("tui.mode.bot"),
    };
    let mut chip_text = String::new();
    chip_text.push(' ');
    chip_text.push_str(&chip_label);
    chip_text.push(' ');
    let chip_width = display_width(&chip_text).min(area.width as usize);
    let chip_rect = Rect::new(area.x, area.y, chip_width as u16, 1);
    if chip_width > 0 {
        let chip_style = Style::default()
            .fg(palette.accent)
            .bg(palette.surface_high)
            .add_modifier(Modifier::BOLD);
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                truncate_to_width(&chip_text, chip_width),
                chip_style,
            )))
            .style(Style::default().bg(palette.background)),
            chip_rect,
        );
        app.hit_regions.push(HitRegion {
            rect: chip_rect,
            action: ClickAction::SwitchMode,
        });
    }
    let mut used_left = chip_width;
    if app.mode == ChatMode::Bot && used_left.saturating_add(1) < area.width as usize {
        let expanded = app.sidebar_visible();
        let toggle_label = if expanded {
            i18n::t("tui.sidebar.collapse")
        } else {
            i18n::t("tui.sidebar.expand")
        };
        let mut toggle_text = String::new();
        toggle_text.push(' ');
        toggle_text.push_str(&toggle_label);
        toggle_text.push(' ');
        let avail = (area.width as usize).saturating_sub(used_left + 1);
        let toggle_width = display_width(&toggle_text).min(avail);
        if toggle_width > 0 {
            let toggle_rect = Rect::new(
                area.x + used_left as u16 + 1,
                area.y,
                toggle_width as u16,
                1,
            );
            let toggle_style = if expanded {
                Style::default()
                    .fg(palette.text_muted)
                    .bg(palette.surface_high)
            } else {
                Style::default()
                    .fg(palette.accent)
                    .bg(palette.surface_high)
                    .add_modifier(Modifier::BOLD)
            };
            frame.render_widget(
                Paragraph::new(Line::from(Span::styled(
                    truncate_to_width(&toggle_text, toggle_width),
                    toggle_style,
                )))
                .style(bg_style),
                toggle_rect,
            );
            register_hit(app, toggle_rect, ClickAction::ToggleSidebar);
            used_left = used_left.saturating_add(1 + toggle_width);
        }
    }
    let used_chip = used_left.saturating_add(2).min(area.width as usize);
    let remaining = area.width as usize - used_chip;
    let desired_left = display_width(left);
    let right_all = hint_spans(hint, palette);
    let desired_right: usize = right_all.iter().map(Span::width).sum();
    let (left_budget, right_budget) = if desired_left + desired_right + 2 <= remaining {
        (desired_left, desired_right)
    } else if desired_right > 0 && remaining >= 50 {
        // 较宽底栏上左侧若为超长错误/路径，保留至少 24 列给右侧快捷键提示（如 Ctrl+R / F1 / Ctrl+B）。
        let right_min = desired_right.min(24);
        let left_cap = desired_left.min(remaining.saturating_sub(right_min.saturating_add(2)));
        (
            left_cap,
            remaining.saturating_sub(left_cap.saturating_add(2)),
        )
    } else {
        let left_cap = desired_left.min(remaining.saturating_sub(2));
        (
            left_cap,
            remaining.saturating_sub(left_cap.saturating_add(2)),
        )
    };
    let right_spans = clip_spans_ellipsis(right_all, right_budget);
    let right_width: usize = right_spans.iter().map(Span::width).sum();
    if left_budget > 0 {
        let left_text = truncate_to_width_ellipsis(left, left_budget);
        let left_rect = Rect::new(area.x + used_chip as u16, area.y, left_budget as u16, 1);
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                left_text,
                Style::default().fg(left_color).bg(palette.background),
            )))
            .style(bg_style),
            left_rect,
        );
    }
    if right_width > 0 {
        let right_x = area.x + area.width.saturating_sub(right_width as u16);
        let right_rect = Rect::new(right_x, area.y, right_width as u16, 1);
        frame.render_widget(
            Paragraph::new(Line::from(right_spans)).style(bg_style),
            right_rect,
        );
    }
}

fn register_hit(app: &mut App, rect: Rect, action: ClickAction) {
    if rect.width > 0 && rect.height > 0 {
        app.hit_regions.push(HitRegion { rect, action });
    }
}

fn native_dialog_width(area: Rect, min: u16, max: u16) -> u16 {
    let preferred = (area.width as u32 * 7 / 10) as u16;
    let lower = min.min(area.width);
    let upper = max.min(area.width).max(lower);
    preferred.clamp(lower, upper)
}

fn draw_dialog(
    frame: &mut Frame,
    area: Rect,
    title: String,
    desired_width: u16,
    desired_height: u16,
    look: &Look,
) -> Rect {
    let width = desired_width.min(area.width).max(1);
    let height = desired_height.min(area.height).max(area.height.min(3));
    let x = area.x + (area.width.saturating_sub(width)) / 2;
    let y = area.y + (area.height.saturating_sub(height)) / 2;
    let rect = Rect::new(x, y, width, height);
    frame.render_widget(Clear, rect);
    let palette = &look.palette;
    let block = Block::default()
        .borders(Borders::ALL)
        .style(Style::default().bg(palette.surface))
        .border_style(Style::default().fg(palette.accent))
        .title(Line::from(Span::styled(
            truncate_to_width(&title, width.saturating_sub(2) as usize),
            Style::default()
                .fg(palette.accent)
                .add_modifier(Modifier::BOLD),
        )));
    let inner = block.inner(rect);
    frame.render_widget(block, rect);
    inner
}

fn row_style(selected: bool, look: &Look) -> Style {
    if selected {
        Style::default()
            .fg(look.palette.accent)
            .bg(look.palette.surface_high)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default()
            .fg(look.palette.text)
            .bg(look.palette.surface)
    }
}

fn draw_workspace(frame: &mut Frame, app: &mut App, look: &Look) {
    let area = frame.area();
    frame
        .buffer_mut()
        .set_style(area, Style::default().bg(look.palette.background));
    let home = app.native.in_home();
    let mut modal_scrim = area;
    if home {
        if let NativeConnection::Failed(error) = app.native.connection.clone() {
            draw_native_error(frame, area, app, look, &error);
        } else {
            draw_native_home(frame, area, app, look);
        }
    } else {
        let layout = compute_layout(area, app);
        if !layout.sidebar.is_empty() {
            app.sidebar_rect = layout.sidebar;
            draw_native_sidebar(frame, layout.sidebar, app, look);
        }
        if !layout.conversation.is_empty() {
            draw_native_conversation(frame, layout.conversation, app, look);
        }
        if !layout.status.is_empty() {
            draw_composer_status(frame, layout.status, app, look);
        }
        if !layout.prompt.is_empty() {
            let disabled = if app.native.timeline_loading {
                Some(i18n::t("tui.native.loading_session"))
            } else if !matches!(app.native.connection, NativeConnection::Connected) {
                Some(i18n::t("tui.native.not_connected"))
            } else {
                None
            };
            let placeholder = i18n::t("tui.input.placeholder");
            draw_prompt_box(frame, layout.prompt, app, look, &placeholder, disabled);
            draw_completion_popup(frame, layout.prompt, app, look);
        }
        if !layout.footer.is_empty() {
            draw_footer(frame, layout.footer, app, look);
            modal_scrim = Rect::new(
                area.x,
                area.y,
                area.width,
                layout.footer.y.saturating_sub(area.y),
            );
        }
        if !layout.overlay_sidebar.is_empty() && app.native.modal.is_none() && !app.help_open {
            app.sidebar_rect = layout.overlay_sidebar;
            if !layout.overlay_scrim.is_empty() {
                draw_scrim(frame, layout.overlay_scrim, look);
                register_hit(app, layout.overlay_scrim, ClickAction::SidebarBackdrop);
            }
            draw_native_sidebar(frame, layout.overlay_sidebar, app, look);
        }
    }
    if home && app.sidebar_overlay_open() && app.native.modal.is_none() && !app.help_open {
        let width = 42.min(area.width);
        let panel = Rect::new(
            area.x + area.width.saturating_sub(width),
            area.y,
            width,
            area.height,
        );
        let scrim = Rect::new(
            area.x,
            area.y,
            area.width.saturating_sub(width),
            area.height,
        );
        if width > 0 {
            app.sidebar_rect = panel;
            draw_scrim(frame, scrim, look);
            register_hit(app, scrim, ClickAction::SidebarBackdrop);
            draw_native_sidebar(frame, panel, app, look);
        }
    }
    if app.native.modal.is_some() {
        draw_native_modal(frame, area, modal_scrim, app, look);
    } else if app.help_open {
        draw_scrim(frame, area, look);
        draw_help(frame, area, app, look);
    }
}

fn draw_native_error(frame: &mut Frame, area: Rect, app: &mut App, look: &Look, error: &UiError) {
    let palette = &look.palette;
    let margin = horizontal_margin(area.width);
    let inner = Rect::new(
        area.x + margin,
        area.y,
        area.width.saturating_sub(margin.saturating_mul(2)),
        area.height.saturating_sub(1),
    );
    let mut lines = error_lines(app, look, error, palette.error);
    lines.push(Line::default());
    lines.push(Line::from(Span::styled(
        i18n::t("tui.hint.native_failed"),
        Style::default().fg(palette.text_faint),
    )));
    let paragraph = Paragraph::new(Text::from(lines))
        .wrap(Wrap { trim: false })
        .style(Style::default().fg(palette.text).bg(palette.background));
    frame.render_widget(paragraph, inner);
    if area.height > 0 {
        let footer = Rect::new(
            area.x + margin,
            area.y + area.height - 1,
            area.width.saturating_sub(margin.saturating_mul(2)),
            1,
        );
        let hint = native_footer_hint(app);
        draw_footer_bar(
            frame,
            footer,
            app,
            look,
            &i18n::t("tui.native.current_dir"),
            palette.text_muted,
            &hint,
        );
    }
}

const NATIVE_HOME_LOGO: [&str; 5] = [
    "      _              _          _           _",
    "   __| | ___  ___   | |__      | |_  _   _ (_)",
    "  / _` |/ _ \\/ __|  | '_ \\     | __|| | | || |",
    " | (_| |  __/\\__ \\  | | | |    | |_ | |_| || |",
    "  \\__,_|\\___||___/  |_| |_|     \\__| \\__,_||_|",
];
const NATIVE_HOME_LOGO_WIDTH: u16 = 46;

/// 底部左侧模式切换控件：与右下角度数/版本号对位，显示「对话 / Bot」两个分段并整体可点击。
fn draw_mode_toggle(frame: &mut Frame, slot: Rect, app: &mut App, look: &Look) -> u16 {
    if slot.width == 0 || slot.height == 0 {
        return 0;
    }
    let palette = &look.palette;
    let segments = [
        (ChatMode::Workspace, i18n::t("tui.mode.chat")),
        (ChatMode::Bot, i18n::t("tui.mode.bot")),
    ];
    let mut spans = Vec::new();
    for (index, (mode, label)) in segments.into_iter().enumerate() {
        if index > 0 {
            spans.push(Span::styled(
                " ".to_owned(),
                Style::default().bg(palette.background),
            ));
        }
        let style = if app.mode == mode {
            Style::default()
                .fg(palette.accent)
                .bg(palette.surface_high)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default()
                .fg(palette.text_muted)
                .bg(palette.surface_high)
        };
        spans.push(Span::styled(format!(" {label} "), style));
    }
    let clipped = clip_spans(spans, slot.width as usize);
    let width: usize = clipped.iter().map(Span::width).sum();
    if width == 0 {
        return 0;
    }
    let rect = Rect::new(slot.x, slot.y, width as u16, 1);
    frame.render_widget(
        Paragraph::new(Line::from(clipped)).style(Style::default().bg(palette.background)),
        rect,
    );
    app.hit_regions.push(HitRegion {
        rect,
        action: ClickAction::SwitchMode,
    });
    width as u16
}

fn draw_native_home(frame: &mut Frame, area: Rect, app: &mut App, look: &Look) {
    let palette = &look.palette;
    let padding: u16 = if area.width < 44 { 1 } else { 2 };
    let logo_height: u16 = if area.width >= NATIVE_HOME_LOGO_WIDTH + 4 && area.height >= 13 {
        NATIVE_HOME_LOGO.len() as u16
    } else {
        0
    };
    let gap: u16 = if logo_height > 0 { 1 } else { 0 };
    let total_block = logo_height + gap + 6;
    let top = area.y + (area.height.saturating_sub(total_block)) / 2;
    let home_width = 75
        .min(area.width.saturating_sub(padding.saturating_mul(2)))
        .max(1);
    let home_x = area.x + area.width.saturating_sub(home_width).div_ceil(2);
    if logo_height > 0 {
        let logo_width = NATIVE_HOME_LOGO_WIDTH.min(area.width);
        let logo_x = area.x + area.width.saturating_sub(logo_width) / 2;
        let logo_style = Style::default()
            .fg(palette.accent)
            .bg(palette.background)
            .add_modifier(Modifier::BOLD);
        for (index, line) in NATIVE_HOME_LOGO.iter().enumerate() {
            frame.render_widget(
                Paragraph::new(Line::from(Span::styled((*line).to_owned(), logo_style)))
                    .style(Style::default().bg(palette.background)),
                Rect::new(logo_x, top + index as u16, logo_width, 1),
            );
        }
    }
    let footer_y = top + total_block.saturating_sub(1);
    let text_width = home_width.saturating_sub(5).max(1) as usize;
    let input_lines = wrapped_lines(app.native.input.value(), text_width)
        .len()
        .max(1) as u16;
    let max_textarea = (area.height / 3).max(6);
    let textarea_rows = input_lines.min(max_textarea);
    let prompt_height = textarea_rows.saturating_add(4);
    let prompt_top = footer_y
        .saturating_sub(prompt_height)
        .max(area.y + logo_height + gap)
        .min(footer_y.saturating_sub(1));
    let prompt_rect = Rect::new(
        home_x,
        prompt_top,
        home_width,
        prompt_height.min(footer_y.saturating_sub(prompt_top)),
    );
    if prompt_rect.y > area.y + logo_height {
        draw_composer_status(
            frame,
            Rect::new(prompt_rect.x, prompt_rect.y - 1, prompt_rect.width, 1),
            app,
            look,
        );
    }
    if prompt_rect.height >= 5 {
        let placeholder = i18n::t("tui.input.home_placeholder");
        draw_prompt_box(frame, prompt_rect, app, look, &placeholder, None);
        draw_completion_popup(frame, prompt_rect, app, look);
    }
    if footer_y < area.y + area.height {
        let footer = Rect::new(home_x, footer_y, home_width, 1);
        let hints = i18n::t("tui.hint.native_home");
        let hint_spans = clip_spans_ellipsis(hint_spans(&hints, palette), home_width as usize);
        let hint_width: usize = hint_spans.iter().map(Span::width).sum();
        let left_budget = (home_width as usize).saturating_sub(hint_width.saturating_add(2));
        if left_budget > 0 {
            let path = truncate_to_width_ellipsis(
                &display_field(app, &app.native.active_dir_display()),
                left_budget,
            );
            frame.render_widget(
                Paragraph::new(Line::from(Span::styled(
                    path,
                    Style::default()
                        .fg(palette.text_muted)
                        .bg(palette.background),
                )))
                .style(Style::default().bg(palette.background)),
                Rect::new(footer.x, footer.y, left_budget as u16, 1),
            );
        }
        if hint_width > 0 {
            frame.render_widget(
                Paragraph::new(Line::from(hint_spans))
                    .style(Style::default().bg(palette.background)),
                Rect::new(
                    footer.x + home_width.saturating_sub(hint_width as u16),
                    footer.y,
                    hint_width as u16,
                    1,
                ),
            );
        }
    }
    if area.height >= 1 {
        let bottom_y = area.y + area.height - 1;
        let version = format!("dsh-tui {}", env!("CARGO_PKG_VERSION"));
        let version_width = display_width(&version) as u16;
        let show_version = area.width > version_width + 2;
        let version_x = if show_version {
            area.x + area.width - version_width - 2
        } else {
            area.x + area.width
        };
        if show_version {
            frame.render_widget(
                Paragraph::new(Line::from(Span::styled(
                    version,
                    Style::default()
                        .fg(palette.text_muted)
                        .bg(palette.background),
                ))),
                Rect::new(version_x, bottom_y, version_width, 1),
            );
        }
        let chat_label = i18n::t("tui.mode.chat");
        let bot_label = i18n::t("tui.mode.bot");
        let toggle_min = (display_width(&chat_label) + display_width(&bot_label) + 5) as u16;
        let toggle_x = area.x + 2;
        let toggle_end = if show_version {
            version_x.saturating_sub(2)
        } else {
            area.x + area.width.saturating_sub(2)
        };
        let toggle_budget = toggle_end.saturating_sub(toggle_x);
        if toggle_budget >= toggle_min {
            draw_mode_toggle(
                frame,
                Rect::new(toggle_x, bottom_y, toggle_budget, 1),
                app,
                look,
            );
        }
    }
}

struct NativeSidebarRow {
    line: Line<'static>,
    action: Option<ClickAction>,
    selected: bool,
}

fn draw_native_sidebar(frame: &mut Frame, area: Rect, app: &mut App, look: &Look) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let palette = &look.palette;
    frame.render_widget(Clear, area);
    frame
        .buffer_mut()
        .set_style(area, Style::default().bg(palette.surface));
    let padding_x = if area.width >= 8 {
        2
    } else {
        u16::from(area.width > 0)
    };
    let padding_top = u16::from(area.height >= 4);
    let inner = Rect::new(
        area.x + padding_x,
        area.y + padding_top,
        area.width.saturating_sub(padding_x.saturating_mul(2)),
        area.height.saturating_sub(padding_top),
    );
    if inner.width == 0 || inner.height == 0 {
        return;
    }
    let width = inner.width as usize;
    let raw_title = if app.native.session_title.trim().is_empty() {
        app.native
            .active_workspace()
            .map(|workspace| workspace.title.clone())
            .filter(|title| !title.trim().is_empty())
            .unwrap_or_else(|| i18n::t("tui.native.current_dir"))
    } else {
        app.native.session_title.clone()
    };
    let title = display_field(app, &raw_title);
    let dir_text =
        truncate_to_width_ellipsis(&display_field(app, &app.native.active_dir_display()), width);
    let mut header = vec![
        Line::from(Span::styled(
            truncate_to_width_ellipsis(&title, width),
            Style::default()
                .fg(palette.text_bright)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(Span::styled(
            dir_text,
            Style::default().fg(palette.text_muted),
        )),
        Line::default(),
        Line::from(Span::styled(
            i18n::t("tui.native.sidebar.workspaces"),
            Style::default().fg(palette.text_muted),
        )),
    ];
    let header_height = u16::try_from(header.len())
        .unwrap_or(u16::MAX)
        .min(inner.height);
    let footer_height = u16::from(inner.height >= header_height.saturating_add(4));
    let list_height = inner.height.saturating_sub(header_height + footer_height);

    let workspaces = app.native.workspaces.items.clone();
    let active_workspace_id = app.native.active_workspace_id.clone();
    let current_session = app.native.current_session.clone();
    let mut rows: Vec<NativeSidebarRow> = Vec::new();
    rows.push(NativeSidebarRow {
        line: Line::from(Span::styled(
            i18n::t("tui.native.sidebar.new_session"),
            Style::default().fg(palette.accent),
        )),
        action: Some(ClickAction::NativeNewSession),
        selected: false,
    });
    let unclassified = app.native.unclassified_sessions();
    let has_any_workspace_or_session = !workspaces.is_empty() || !app.native.sessions.is_empty();
    if !app.native.workspaces.loaded && app.native.sessions.is_empty() {
        rows.push(NativeSidebarRow {
            line: Line::from(Span::styled(
                i18n::t("tui.native.sidebar.loading"),
                Style::default().fg(palette.text_faint),
            )),
            action: None,
            selected: false,
        });
    } else if !has_any_workspace_or_session {
        rows.push(NativeSidebarRow {
            line: Line::from(Span::styled(
                i18n::t("tui.native.sidebar.empty"),
                Style::default().fg(palette.text_faint),
            )),
            action: None,
            selected: false,
        });
    }
    for workspace in &workspaces {
        let active = active_workspace_id.as_deref() == Some(workspace.id.as_str());
        let label = if workspace.title.trim().is_empty() {
            Path::new(&workspace.path)
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or(&workspace.path)
                .to_owned()
        } else {
            workspace.title.clone()
        };
        let label = display_field(app, &label);
        rows.push(NativeSidebarRow {
            line: Line::from(Span::styled(
                truncate_to_width_ellipsis(&format!("▸ {label}"), width),
                Style::default()
                    .fg(if active { palette.accent } else { palette.text })
                    .add_modifier(Modifier::BOLD),
            )),
            action: Some(ClickAction::NativeWorkspace(workspace.id.clone())),
            selected: active,
        });
        let session_ids = app.native.workspace_sessions(&workspace.id);
        for session_id in session_ids {
            if let Some(session) = app.native.session_by_id(&session_id) {
                let running = session.running;
                let selected = current_session.as_deref() == Some(session.id.as_str());
                let session_title = display_field(app, &session.title);
                let mut spans = vec![
                    Span::styled("  • ", Style::default().fg(palette.text_faint)),
                    Span::styled(
                        truncate_to_width_ellipsis(&session_title, width.saturating_sub(4)),
                        Style::default().fg(if selected {
                            palette.accent
                        } else {
                            palette.text
                        }),
                    ),
                ];
                if running {
                    spans.push(Span::styled(" ●", Style::default().fg(palette.warning)));
                }
                rows.push(NativeSidebarRow {
                    line: Line::from(clips_to_width(spans, width)),
                    action: Some(ClickAction::NativeSession(session.id.clone())),
                    selected,
                });
            }
        }
    }
    if !unclassified.is_empty() {
        rows.push(NativeSidebarRow {
            line: Line::from(Span::styled(
                i18n::t("tui.native.sidebar.unclassified"),
                Style::default().fg(palette.text_muted),
            )),
            action: None,
            selected: false,
        });
        for session in unclassified {
            let selected = current_session.as_deref() == Some(session.id.as_str());
            let session_title = display_field(app, &session.title);
            let mut spans = vec![
                Span::styled("  • ", Style::default().fg(palette.text_faint)),
                Span::styled(
                    truncate_to_width_ellipsis(&session_title, width.saturating_sub(4)),
                    Style::default().fg(if selected {
                        palette.accent
                    } else {
                        palette.text
                    }),
                ),
            ];
            if session.running {
                spans.push(Span::styled(" ●", Style::default().fg(palette.warning)));
            }
            rows.push(NativeSidebarRow {
                line: Line::from(clips_to_width(spans, width)),
                action: Some(ClickAction::NativeSession(session.id.clone())),
                selected,
            });
        }
    }
    if list_height == 0 {
        rows.clear();
    }
    let max_scroll = rows.len().saturating_sub(list_height as usize);
    app.native.sidebar_scroll = app.native.sidebar_scroll.min(max_scroll);
    let offset = app.native.sidebar_scroll;

    let header_rect = Rect::new(inner.x, inner.y, inner.width, header_height);
    frame.render_widget(
        Paragraph::new(Text::from(std::mem::take(&mut header)))
            .style(Style::default().bg(palette.surface)),
        header_rect,
    );
    if list_height > 0 {
        let list_rect = Rect::new(inner.x, inner.y + header_height, inner.width, list_height);
        for (position, row) in rows
            .iter()
            .skip(offset)
            .take(list_height as usize)
            .enumerate()
        {
            let rect = Rect::new(
                list_rect.x,
                list_rect.y + position as u16,
                list_rect.width,
                1,
            );
            let style = if row.selected {
                Style::default()
                    .fg(palette.accent)
                    .bg(palette.surface_high)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().bg(palette.surface)
            };
            frame.render_widget(Paragraph::new(row.line.clone()).style(style), rect);
            if let Some(action) = &row.action {
                register_hit(app, rect, action.clone());
            }
        }
    }
    if footer_height > 0 {
        let footer_rect = Rect::new(inner.x, inner.y + inner.height - 1, inner.width, 1);
        let (text, color) = match &app.native.connection {
            NativeConnection::Connected => {
                let base = if app.native.base_url.is_empty() {
                    i18n::t("tui.conn.connected")
                } else {
                    sanitize_endpoint_display(&app.redactor, &app.native.base_url)
                };
                (base, palette.text_muted)
            }
            NativeConnection::Connecting { .. } => {
                (i18n::t("tui.conn.connecting"), palette.warning)
            }
            NativeConnection::Failed(_) => (i18n::t("tui.native.not_connected"), palette.error),
        };
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                truncate_to_width_ellipsis(&text, width),
                Style::default().fg(color),
            )))
            .style(Style::default().bg(palette.surface)),
            footer_rect,
        );
    }
}

fn clips_to_width(spans: Vec<Span<'static>>, width: usize) -> Vec<Span<'static>> {
    clip_spans(spans, width)
}

fn clip_spans_ellipsis(spans: Vec<Span<'static>>, width: usize) -> Vec<Span<'static>> {
    if width == 0 {
        return Vec::new();
    }
    let total: usize = spans.iter().map(Span::width).sum();
    if total <= width {
        return spans;
    }
    let style = spans.last().map(|span| span.style).unwrap_or_default();
    let mut clipped = clip_spans(spans, width.saturating_sub(1));
    while let Some(last) = clipped.last_mut() {
        let trimmed_width = last.content.trim_end_matches([' ', '·']);
        if trimmed_width.len() == last.content.len() {
            break;
        }
        let trimmed = trimmed_width.to_owned();
        if trimmed.is_empty() {
            clipped.pop();
        } else {
            last.content = trimmed.into();
            break;
        }
    }
    clipped.push(Span::styled("…".to_owned(), style));
    clipped
}

const NATIVE_COLLAPSED_EDIT_PREVIEW_LINES: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NativeDiffKind {
    Context,
    Added,
    Removed,
}

struct NativeDiffLine {
    kind: NativeDiffKind,
    text: String,
}

fn native_compact_meta(meta: &NativeEntryMeta) -> bool {
    !matches!(meta, NativeEntryMeta::CodeEdit { .. })
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(max_chars).collect();
    out.push('…');
    out
}

fn summary_text(text: &str, max_chars: usize) -> String {
    truncate_chars(&sanitize_single_line(text), max_chars)
}

fn argument_string<'a>(value: Option<&'a serde_json::Value>, keys: &[&str]) -> Option<&'a str> {
    let object = value.and_then(serde_json::Value::as_object)?;
    keys.iter().find_map(|key| {
        object
            .get(*key)
            .and_then(serde_json::Value::as_str)
            .filter(|text| !text.trim().is_empty())
    })
}

fn tool_call_summary(name: &str, arguments: &str) -> String {
    let parsed: Option<serde_json::Value> = serde_json::from_str(arguments).ok();
    let args = parsed.as_ref();
    match name {
        "bash" | "execute" => {
            let detail = argument_string(args, &["description"])
                .map(str::to_owned)
                .or_else(|| {
                    argument_string(args, &["command"])
                        .and_then(|command| command.lines().next())
                        .map(str::to_owned)
                })
                .map(|text| summary_text(&text, 96))
                .filter(|text| !text.is_empty());
            match detail {
                Some(detail) => i18n::t_args(
                    "tui.native.tool_run_command",
                    &[("detail", detail.as_str())],
                ),
                None => i18n::t_args("tui.native.tool_call", &[("name", name)]),
            }
        }
        "read" => match argument_string(args, &["file_path", "filePath", "path"])
            .map(|path| summary_text(path, 96))
            .filter(|path| !path.is_empty())
        {
            Some(detail) => {
                i18n::t_args("tui.native.tool_read_file", &[("detail", detail.as_str())])
            }
            None => i18n::t_args("tui.native.tool_call", &[("name", name)]),
        },
        "edit" | "write" | "apply_patch" | "patch" => {
            match argument_string(args, &["file_path", "filePath", "path"])
                .map(|path| summary_text(path, 96))
                .filter(|path| !path.is_empty())
            {
                Some(detail) => {
                    i18n::t_args("tui.native.tool_edit_file", &[("detail", detail.as_str())])
                }
                None => i18n::t_args("tui.native.tool_call", &[("name", name)]),
            }
        }
        _ => {
            let detail = parsed
                .as_ref()
                .map(|value| serde_json::to_string(value).unwrap_or_default())
                .or_else(|| {
                    if arguments.trim().is_empty() {
                        None
                    } else {
                        Some(arguments.to_owned())
                    }
                })
                .map(|text| summary_text(&text, 96))
                .filter(|text| !text.is_empty());
            match detail {
                Some(detail) => i18n::t_args(
                    "tui.native.tool_call_detail",
                    &[("name", name), ("detail", detail.as_str())],
                ),
                None => i18n::t_args("tui.native.tool_call", &[("name", name)]),
            }
        }
    }
}

fn pretty_tool_arguments(arguments: &str) -> String {
    match serde_json::from_str::<serde_json::Value>(arguments) {
        Ok(value) => serde_json::to_string_pretty(&value).unwrap_or_else(|_| arguments.to_owned()),
        Err(_) => arguments.to_owned(),
    }
}

fn native_summary_line(
    indent: &str,
    expanded: bool,
    summary: String,
    detail: Option<String>,
    error_suffix: bool,
    look: &Look,
    width: u16,
) -> Line<'static> {
    let palette = &look.palette;
    let faint_style = Style::default()
        .fg(palette.text_faint)
        .bg(palette.background);
    let label_style = Style::default()
        .fg(palette.text_muted)
        .bg(palette.background);
    let marker = if expanded { "▾" } else { "▸" };
    let mut spans = vec![
        Span::styled(indent.to_owned(), faint_style),
        Span::styled(marker.to_owned(), faint_style),
        Span::styled(" ".to_owned(), faint_style),
        Span::styled(summary_text(&summary, 160), label_style),
    ];
    if let Some(detail) = detail {
        let detail = summary_text(&detail, 80);
        if !detail.is_empty() {
            spans.push(Span::styled(format!(" · {detail}"), faint_style));
        }
    }
    if error_suffix {
        spans.push(Span::styled(
            format!(" · {}", i18n::t("tui.native.tool_failed")),
            Style::default().fg(palette.error).bg(palette.background),
        ));
    }
    Line::from(clip_spans(spans, width as usize))
}

fn push_wrapped_body(
    lines: &mut Vec<Line<'static>>,
    text: &str,
    indent: usize,
    width: u16,
    look: &Look,
) {
    let palette = &look.palette;
    let safe = sanitize_display_text(text);
    if safe.trim().is_empty() {
        return;
    }
    let body_style = Style::default()
        .fg(palette.text_muted)
        .bg(palette.background);
    let indent_style = Style::default()
        .fg(palette.text_faint)
        .bg(palette.background);
    let indent_text = " ".repeat(indent);
    let body_width = width.saturating_sub(indent as u16).max(1) as usize;
    for raw in safe.lines() {
        if raw.trim().is_empty() {
            lines.push(Line::from(Span::styled(
                indent_text.clone(),
                Style::default().bg(palette.background),
            )));
            continue;
        }
        let rows = wrap_line_spans(&[Span::styled(raw.to_owned(), body_style)], body_width);
        if rows.is_empty() {
            continue;
        }
        for row in rows {
            let mut spans = Vec::with_capacity(row.len() + 1);
            if !indent_text.is_empty() {
                spans.push(Span::styled(indent_text.clone(), indent_style));
            }
            spans.extend(row);
            lines.push(Line::from(clip_spans(spans, width as usize)));
        }
    }
}

fn native_line_diff(old: &[&str], new: &[&str]) -> Vec<(NativeDiffKind, String)> {
    let (n, m) = (old.len(), new.len());
    if n > 250 || m > 250 {
        return old
            .iter()
            .map(|line| (NativeDiffKind::Removed, (*line).to_owned()))
            .chain(
                new.iter()
                    .map(|line| (NativeDiffKind::Added, (*line).to_owned())),
            )
            .collect();
    }
    let mut dp = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            dp[i][j] = if old[i] == new[j] {
                dp[i + 1][j + 1] + 1
            } else {
                dp[i + 1][j].max(dp[i][j + 1])
            };
        }
    }
    let mut out = Vec::new();
    let (mut i, mut j) = (0usize, 0usize);
    while i < n && j < m {
        if old[i] == new[j] {
            out.push((NativeDiffKind::Context, old[i].to_owned()));
            i += 1;
            j += 1;
        } else if dp[i + 1][j] >= dp[i][j + 1] {
            out.push((NativeDiffKind::Removed, old[i].to_owned()));
            i += 1;
        } else {
            out.push((NativeDiffKind::Added, new[j].to_owned()));
            j += 1;
        }
    }
    while i < n {
        out.push((NativeDiffKind::Removed, old[i].to_owned()));
        i += 1;
    }
    while j < m {
        out.push((NativeDiffKind::Added, new[j].to_owned()));
        j += 1;
    }
    out
}

fn compute_native_diff_lines(diffs: &[NativeDiff]) -> Vec<NativeDiffLine> {
    let mut out = Vec::new();
    for (index, diff) in diffs.iter().enumerate() {
        if diffs.len() > 1 && index > 0 {
            out.push(NativeDiffLine {
                kind: NativeDiffKind::Context,
                text: diff.path.clone(),
            });
        }
        match (&diff.old_text, &diff.new_text) {
            (None, Some(new)) => {
                for line in new.lines() {
                    out.push(NativeDiffLine {
                        kind: NativeDiffKind::Added,
                        text: line.to_owned(),
                    });
                }
            }
            (Some(old), None) => {
                for line in old.lines() {
                    out.push(NativeDiffLine {
                        kind: NativeDiffKind::Removed,
                        text: line.to_owned(),
                    });
                }
            }
            (Some(old), Some(new)) => {
                let old_lines: Vec<&str> = old.lines().collect();
                let new_lines: Vec<&str> = new.lines().collect();
                for (kind, text) in native_line_diff(&old_lines, &new_lines) {
                    out.push(NativeDiffLine { kind, text });
                }
            }
            (None, None) => {}
        }
        if out.len() >= 4000 {
            out.truncate(4000);
            break;
        }
    }
    out
}

fn native_code_edit_lines(
    diffs: &[NativeDiff],
    expanded: bool,
    look: &Look,
    width: u16,
) -> Vec<Line<'static>> {
    let palette = &look.palette;
    let indent_width = if width > 4 { 3 } else { 0 };
    let indent = " ".repeat(indent_width);
    let body_indent = indent_width + 2;
    let first_path = diffs
        .iter()
        .map(|diff| diff.path.trim())
        .find(|path| !path.is_empty());
    let label = match first_path {
        Some(path) => i18n::t_args("tui.native.code_edit", &[("path", path)]),
        None => i18n::t("tui.native.code_edit_unknown"),
    };
    let diff_lines = compute_native_diff_lines(diffs);
    let added = diff_lines
        .iter()
        .filter(|line| line.kind == NativeDiffKind::Added)
        .count();
    let removed = diff_lines
        .iter()
        .filter(|line| line.kind == NativeDiffKind::Removed)
        .count();
    let faint = Style::default()
        .fg(palette.text_faint)
        .bg(palette.background);
    let marker = if expanded { "▾" } else { "▸" };
    let spans = vec![
        Span::styled(indent.clone(), faint),
        Span::styled(marker.to_owned(), faint),
        Span::styled(" ".to_owned(), Style::default().bg(palette.background)),
        Span::styled(
            summary_text(&label, 120),
            Style::default().fg(palette.text).bg(palette.background),
        ),
        Span::styled(
            format!(" +{added}"),
            Style::default().fg(palette.success).bg(palette.background),
        ),
        Span::styled(
            format!(" -{removed}"),
            Style::default().fg(palette.error).bg(palette.background),
        ),
    ];
    let mut lines = vec![Line::from(clip_spans(spans, width as usize))];
    let limit = if expanded {
        diff_lines.len().min(2000)
    } else {
        diff_lines.len().min(NATIVE_COLLAPSED_EDIT_PREVIEW_LINES)
    };
    let body_width = width.saturating_sub(body_indent as u16).max(1) as usize;
    let body_indent_text = " ".repeat(body_indent);
    for diff_line in diff_lines.iter().take(limit) {
        let (sign, color) = match diff_line.kind {
            NativeDiffKind::Context => (' ', palette.text_muted),
            NativeDiffKind::Added => ('+', palette.success),
            NativeDiffKind::Removed => ('-', palette.error),
        };
        let content = sanitize_display_text(&diff_line.text);
        let style = Style::default().fg(color).bg(palette.background);
        let rows = wrap_line_spans(
            &[Span::styled(format!("{sign}{content}"), style)],
            body_width,
        );
        if rows.is_empty() {
            lines.push(Line::from(Span::styled(
                format!("{body_indent_text}{sign}"),
                style,
            )));
            continue;
        }
        for row in rows {
            let mut spans = Vec::with_capacity(row.len() + 1);
            if !body_indent_text.is_empty() {
                spans.push(Span::styled(body_indent_text.clone(), faint));
            }
            spans.extend(row);
            lines.push(Line::from(clip_spans(spans, width as usize)));
        }
    }
    lines
}

fn native_meta_entry_lines(
    entry: &ChatEntry,
    meta: &NativeEntryMeta,
    expanded: bool,
    look: &Look,
    width: u16,
) -> Vec<Line<'static>> {
    let indent_width = if width > 4 { 3 } else { 0 };
    let indent = " ".repeat(indent_width);
    let body_indent = indent_width + 2;
    let mut lines = Vec::new();
    match meta {
        NativeEntryMeta::ContextInjection { label } => {
            let summary =
                i18n::t_args("tui.native.context_injection", &[("label", label.as_str())]);
            lines.push(native_summary_line(
                &indent, expanded, summary, None, false, look, width,
            ));
            if expanded {
                push_wrapped_body(&mut lines, &entry.text, body_indent, width, look);
            }
        }
        NativeEntryMeta::SystemPrompt => {
            lines.push(native_summary_line(
                &indent,
                expanded,
                i18n::t("tui.native.system_prompt"),
                None,
                false,
                look,
                width,
            ));
            if expanded {
                push_wrapped_body(&mut lines, &entry.text, body_indent, width, look);
            }
        }
        NativeEntryMeta::Thinking => {
            lines.push(native_summary_line(
                &indent,
                expanded,
                i18n::t("tui.native.thinking"),
                None,
                false,
                look,
                width,
            ));
            if expanded {
                push_wrapped_body(&mut lines, &entry.text, body_indent, width, look);
            }
        }
        NativeEntryMeta::ToolCall {
            name,
            arguments,
            result,
            is_error,
            ..
        } => {
            lines.push(native_summary_line(
                &indent,
                expanded,
                tool_call_summary(name, arguments),
                None,
                *is_error,
                look,
                width,
            ));
            if expanded {
                let mut body = String::new();
                let args = pretty_tool_arguments(arguments);
                if !args.trim().is_empty() {
                    body.push_str(&args);
                }
                if let Some(result) = result {
                    if !result.trim().is_empty() {
                        if !body.is_empty() {
                            body.push_str("\n\n");
                        }
                        body.push_str(result);
                    }
                }
                if body.trim().is_empty() && !entry.text.trim().is_empty() {
                    body.push_str(&entry.text);
                }
                push_wrapped_body(&mut lines, &body, body_indent, width, look);
            }
        }
        NativeEntryMeta::ToolResult { name, is_error, .. } => {
            let summary = if name.trim().is_empty() {
                i18n::t("tui.native.tool_result")
            } else {
                format!(
                    "{} · {}",
                    i18n::t("tui.native.tool_result"),
                    summary_text(name, 80)
                )
            };
            lines.push(native_summary_line(
                &indent, expanded, summary, None, *is_error, look, width,
            ));
            if expanded {
                push_wrapped_body(&mut lines, &entry.text, body_indent, width, look);
            }
        }
        NativeEntryMeta::CodeEdit { diffs, .. } => {
            lines.extend(native_code_edit_lines(diffs, expanded, look, width));
        }
    }
    lines
}

fn native_meta_cached(
    entry: &ChatEntry,
    meta: &NativeEntryMeta,
    meta_revision: u64,
    expanded: bool,
    look: &Look,
    width: u16,
    cache: &mut EntryRenderCache,
) -> Option<Rc<[Line<'static>]>> {
    let key = native_meta_key(entry, meta, meta_revision, expanded);
    if let Some(rendered) = cache.get(&key) {
        return Some(rendered);
    }
    let rendered = native_meta_entry_lines(entry, meta, expanded, look, width);
    if rendered.is_empty() {
        return None;
    }
    Some(cache.insert(key, rendered))
}

fn native_conversation_segments(app: &mut App, look: &Look, width: u16) -> Vec<RenderSegment> {
    let palette = &look.palette;
    let mut segments: Vec<RenderSegment> = Vec::new();
    let warning = Style::default().fg(palette.warning);
    if app.native.timeline_loading && app.native.timeline.is_empty() {
        push_segment_lines(
            &mut segments,
            fixed_line(i18n::t("tui.native.loading_session"), warning, width),
            None,
        );
    }
    if let NativeConnection::Failed(error) = &app.native.connection {
        push_segment_lines(
            &mut segments,
            wrap_owned_lines(error_lines(app, look, error, palette.error), width),
            None,
        );
        push_segment_lines(&mut segments, vec![Line::default()], None);
    }
    if app.native.timeline.is_empty() && !app.native.timeline_loading {
        push_segment_lines(
            &mut segments,
            fixed_line(
                i18n::t("tui.hist.empty"),
                Style::default().fg(palette.text_faint),
                width,
            ),
            None,
        );
    }
    let meta_name = app
        .native
        .selected_model
        .as_ref()
        .map(|choice| display_field(app, choice.display_name()))
        .unwrap_or_else(|| i18n::t("tui.native.no_model"));
    let meta_provider = app
        .native
        .selected_model
        .as_ref()
        .map(|choice| display_field(app, choice.provider_display()))
        .unwrap_or_else(|| "DSH".to_owned());
    let timeline_len = app.native.timeline.len();
    if timeline_len > 0 {
        push_segment_lines(&mut segments, vec![Line::default()], None);
    }
    let mut prev_compact = false;
    {
        let native = &app.native;
        let cache = &mut app.render_cache;
        for index in 0..timeline_len {
            let entry = &native.timeline[index];
            let meta = native.entry_meta.get(&entry.id);
            let expanded = native.expanded_entries.contains(&entry.id);
            let compact = meta.is_some_and(native_compact_meta);
            if index > 0 && !(prev_compact && compact) {
                push_segment_lines(&mut segments, vec![Line::default()], None);
            }
            let rendered = if let Some(meta) = meta {
                let meta_revision = native.meta_revision(entry.id);
                native_meta_cached(entry, meta, meta_revision, expanded, look, width, cache)
                    .and_then(|lines| shared_segment(lines, Some(entry.id)))
            } else {
                entry_lines(entry, look, width, &meta_name, &meta_provider, cache)
                    .and_then(|lines| shared_segment(lines, None))
            };
            if let Some(seg) = rendered {
                segments.push(seg);
                prev_compact = compact;
            }
        }
        cache.retain_timeline(&native.timeline);
    }
    if segments.is_empty() {
        push_segment_lines(&mut segments, vec![Line::default()], None);
    }
    segments
}

fn draw_native_conversation(frame: &mut Frame, area: Rect, app: &mut App, look: &Look) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let palette = &look.palette;
    app.render_cache.prepare(CacheKey {
        width: area.width,
        mode: palette.mode,
        no_color: look.no_color,
    });
    let segments = native_conversation_segments(app, look, area.width);
    render_segments(
        frame,
        area,
        look,
        &segments,
        &mut app.native.scroll,
        &mut app.hit_regions,
    );
    let mut overlay = Vec::new();
    if let Some(notice) = &app.native.notice {
        overlay.push(sanitize_single_line(&app.redactor.redact(notice)));
    }
    if app.native.scroll.new_content && !app.native.scroll.follow {
        overlay.push(i18n::t("tui.chat.new_content"));
    }
    if !overlay.is_empty() {
        let text = overlay.join(" · ");
        let row = Rect::new(
            area.x,
            area.y + area.height.saturating_sub(1),
            area.width,
            1,
        );
        frame.render_widget(Clear, row);
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                truncate_to_width_ellipsis(&text, area.width as usize),
                Style::default()
                    .fg(palette.warning)
                    .add_modifier(Modifier::BOLD),
            )))
            .style(Style::default().bg(palette.surface_high)),
            row,
        );
    }
}

struct ListDialog<'a> {
    title: &'a str,
    query: &'a InputState,
    rows: &'a [PickerRow],
    selected: usize,
    empty_text: &'a str,
    hint: &'a str,
}

fn draw_searchable_list_dialog(
    frame: &mut Frame,
    area: Rect,
    app: &mut App,
    look: &Look,
    dialog: ListDialog<'_>,
) {
    let ListDialog {
        title,
        query,
        rows,
        selected,
        empty_text,
        hint,
    } = dialog;
    register_hit(app, area, ClickAction::DismissOverlay);
    let palette = &look.palette;
    let width = native_dialog_width(area, 40, 74);
    let desired_height = (rows.len().min(12) as u16).saturating_add(5);
    let inner = draw_dialog(
        frame,
        area,
        title.to_owned(),
        width,
        desired_height.min(area.height),
        look,
    );
    if inner.height == 0 || inner.width == 0 {
        return;
    }
    let inner_width = inner.width as usize;
    let visible = visible_input(query.input(), inner_width);
    let input_style = Style::default()
        .fg(palette_text_bright(palette))
        .bg(palette.surface);
    let carat_style = input_style.add_modifier(Modifier::REVERSED);
    let mut spans: Vec<Span<'static>> = Vec::new();
    if !visible.before.is_empty() {
        spans.push(Span::styled(visible.before, input_style));
    }
    spans.push(Span::styled(visible.cursor, carat_style));
    if !visible.after.is_empty() {
        spans.push(Span::styled(visible.after, input_style));
    }
    if query.is_blank() {
        let placeholder =
            truncate_to_width_ellipsis(&i18n::t("tui.search.placeholder"), inner_width);
        spans = vec![Span::styled(
            format!("{} {}", placeholder, " "),
            Style::default().fg(palette.text_muted).bg(palette.surface),
        )];
    }
    frame.render_widget(
        Paragraph::new(Line::from(clip_spans(spans, inner_width)))
            .style(Style::default().bg(palette.surface)),
        Rect::new(inner.x, inner.y, inner.width, 1),
    );
    let row_y = inner.y.saturating_add(2);
    let list_height = inner.height.saturating_sub(3) as usize;
    let offset = if selected >= list_height && list_height > 0 {
        selected + 1 - list_height
    } else {
        0
    };
    if rows.is_empty() {
        if list_height > 0 {
            frame.render_widget(
                Paragraph::new(Line::from(Span::styled(
                    truncate_to_width_ellipsis(empty_text, inner_width),
                    Style::default().fg(palette.text_faint).bg(palette.surface),
                )))
                .style(Style::default().bg(palette.surface)),
                Rect::new(inner.x, row_y, inner.width, 1),
            );
        }
    } else {
        for (position, row) in rows.iter().enumerate().skip(offset).take(list_height) {
            let y = row_y + (position - offset) as u16;
            if y >= inner.y.saturating_add(inner.height).saturating_sub(1) {
                break;
            }
            let selected_row = position == selected;
            let mut spans = vec![Span::styled(
                row.label.clone(),
                Style::default()
                    .fg(if selected_row {
                        palette.accent
                    } else {
                        palette.text_bright
                    })
                    .bg(if selected_row {
                        palette.surface_high
                    } else {
                        palette.surface
                    }),
            )];
            if !row.detail.is_empty() {
                spans.push(Span::styled(
                    " · ".to_owned(),
                    Style::default().fg(palette.text_muted).bg(if selected_row {
                        palette.surface_high
                    } else {
                        palette.surface
                    }),
                ));
                spans.push(Span::styled(
                    row.detail.clone(),
                    Style::default().fg(palette.text_muted).bg(if selected_row {
                        palette.surface_high
                    } else {
                        palette.surface
                    }),
                ));
            }
            if !row.badge.is_empty() {
                spans.push(Span::styled(
                    format!("  {}", row.badge),
                    Style::default().fg(palette.accent).bg(if selected_row {
                        palette.surface_high
                    } else {
                        palette.surface
                    }),
                ));
            }
            let rect = Rect::new(inner.x, y, inner.width, 1);
            frame.render_widget(
                Paragraph::new(Line::from(clip_spans_ellipsis(spans, inner_width)))
                    .style(row_style(selected_row, look)),
                rect,
            );
            register_hit(app, rect, ClickAction::ModalChoice(position));
        }
    }
    if inner.height > 1 {
        let hint_y = inner.y + inner.height - 1;
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                truncate_to_width_ellipsis(hint, inner_width),
                Style::default().fg(palette.text_faint),
            )))
            .style(Style::default().bg(palette.surface)),
            Rect::new(inner.x, hint_y, inner.width, 1),
        );
    }
}

fn palette_text_bright(palette: &Palette) -> Color {
    palette.text_bright
}

struct InputDialog<'a> {
    title: &'a str,
    input: &'a InputState,
    hint: &'a str,
    error: Option<&'a str>,
    submit_label: &'a str,
    cancel_label: &'a str,
}

fn draw_input_dialog(
    frame: &mut Frame,
    area: Rect,
    app: &mut App,
    look: &Look,
    dialog: InputDialog<'_>,
) {
    let InputDialog {
        title,
        input,
        hint,
        error,
        submit_label,
        cancel_label,
    } = dialog;
    register_hit(app, area, ClickAction::DismissOverlay);
    let palette = &look.palette;
    let width = native_dialog_width(area, 40, 70);
    let inner = draw_dialog(frame, area, title.to_owned(), width, 8, look);
    if inner.height < 3 || inner.width == 0 {
        return;
    }
    let inner_width = inner.width as usize;
    let visible = visible_input(input.input(), inner_width);
    let style = Style::default().fg(palette.text_bright).bg(palette.surface);
    let mut spans = Vec::new();
    if !visible.before.is_empty() {
        spans.push(Span::styled(visible.before, style));
    }
    spans.push(Span::styled(
        visible.cursor,
        style.add_modifier(Modifier::REVERSED),
    ));
    if !visible.after.is_empty() {
        spans.push(Span::styled(visible.after, style));
    }
    frame.render_widget(
        Paragraph::new(Line::from(clip_spans(spans, inner_width)))
            .style(Style::default().bg(palette.surface)),
        Rect::new(inner.x, inner.y, inner.width, 1),
    );
    if let Some(error) = error {
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                truncate_to_width_ellipsis(error, inner_width),
                Style::default().fg(palette.error),
            )))
            .style(Style::default().bg(palette.surface)),
            Rect::new(inner.x, inner.y.saturating_add(1), inner.width, 1),
        );
    }
    let button_y = inner.y + inner.height.saturating_sub(2);
    let submit = format!(" {} ", submit_label);
    let cancel = format!(" {} ", cancel_label);
    let submit_width = display_width(&submit) as u16;
    let cancel_width = display_width(&cancel) as u16;
    let submit_rect = Rect::new(inner.x, button_y, submit_width.min(inner.width), 1);
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(
            truncate_to_width(&submit, inner.width as usize),
            Style::default().fg(palette.accent).bg(palette.surface_high),
        )))
        .style(Style::default().bg(palette.surface_high)),
        submit_rect,
    );
    register_hit(app, submit_rect, ClickAction::ModalConfirm);
    if inner.width > submit_width + 1 {
        let cancel_rect = Rect::new(
            inner.x + submit_width + 1,
            button_y,
            cancel_width.min(inner.width.saturating_sub(submit_width + 1)),
            1,
        );
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                truncate_to_width(&cancel, inner.width as usize),
                Style::default().fg(palette.text_muted).bg(palette.surface),
            ))),
            cancel_rect,
        );
        register_hit(app, cancel_rect, ClickAction::ModalCancel);
    }
    if inner.height >= 5 {
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                truncate_to_width_ellipsis(hint, inner_width),
                Style::default().fg(palette.text_faint),
            )))
            .style(Style::default().bg(palette.surface)),
            Rect::new(inner.x, button_y.saturating_sub(1), inner.width, 1),
        );
    }
}

fn draw_native_modal(frame: &mut Frame, area: Rect, scrim: Rect, app: &mut App, look: &Look) {
    let Some(modal) = app.native.modal.clone() else {
        return;
    };
    if area.width == 0 || area.height == 0 {
        return;
    }
    draw_scrim(frame, scrim, look);
    let palette = &look.palette;
    match modal {
        NativeModal::ModelPicker { selected, query } => {
            let choices = app.filtered_model_choices(query.value());
            let rows: Vec<PickerRow> = choices
                .into_iter()
                .map(|choice| PickerRow {
                    label: display_field(app, choice.display_name()),
                    detail: display_field(app, choice.provider_display()),
                    badge: choice
                        .reasoning_effort
                        .map(|effort| sanitize_single_line(&app.redactor.redact(&effort)))
                        .unwrap_or_default(),
                    value: choice.model,
                    command: None,
                })
                .collect();
            draw_searchable_list_dialog(
                frame,
                area,
                app,
                look,
                ListDialog {
                    title: &i18n::t("tui.native.modal.model_title"),
                    query: &query,
                    rows: &rows,
                    selected,
                    empty_text: &i18n::t("tui.native.model_empty"),
                    hint: &i18n::t("tui.native.modal.model_hint"),
                },
            );
        }
        NativeModal::SessionPicker { selected, query } => {
            let session_rows = app.filtered_session_rows(query.value());
            let rows: Vec<PickerRow> = session_rows
                .into_iter()
                .map(|(id, title, running, pinned)| {
                    let mut badge = String::new();
                    if pinned {
                        badge.push_str(&i18n::t("tui.native.pinned_marker"));
                    }
                    if running {
                        if !badge.is_empty() {
                            badge.push(' ');
                        }
                        badge.push_str(&i18n::t("tui.native.running_marker"));
                    }
                    PickerRow {
                        label: display_field(app, &title),
                        detail: String::new(),
                        badge,
                        value: id,
                        command: None,
                    }
                })
                .collect();
            draw_searchable_list_dialog(
                frame,
                area,
                app,
                look,
                ListDialog {
                    title: &i18n::t("tui.native.modal.sessions_title"),
                    query: &query,
                    rows: &rows,
                    selected,
                    empty_text: &i18n::t("tui.native.modal.sessions_empty"),
                    hint: &i18n::t("tui.native.modal.sessions_hint_inline"),
                },
            );
        }
        NativeModal::GlobalSearch {
            query,
            selected,
            results,
            loading,
            ..
        } => {
            let rows: Vec<PickerRow> = results
                .into_iter()
                .map(|hit| PickerRow {
                    label: display_field(app, &hit.session_title),
                    detail: display_field(app, &hit.snippet),
                    badge: String::new(),
                    value: hit.session_id,
                    command: None,
                })
                .collect();
            let empty = if loading {
                i18n::t("tui.native.modal.search_loading")
            } else {
                i18n::t("tui.native.modal.search_empty")
            };
            draw_searchable_list_dialog(
                frame,
                area,
                app,
                look,
                ListDialog {
                    title: &i18n::t("tui.native.modal.search_title"),
                    query: &query,
                    rows: &rows,
                    selected,
                    empty_text: &empty,
                    hint: &i18n::t("tui.native.modal.search_hint"),
                },
            );
        }
        NativeModal::EffortPicker { selected, query } => {
            let rows: Vec<PickerRow> = app
                .filtered_effort_options(query.value())
                .into_iter()
                .map(|option| PickerRow {
                    label: if option == "default" {
                        i18n::t("tui.effort.default")
                    } else {
                        option.to_owned()
                    },
                    detail: String::new(),
                    badge: String::new(),
                    value: option.to_owned(),
                    command: None,
                })
                .collect();
            draw_searchable_list_dialog(
                frame,
                area,
                app,
                look,
                ListDialog {
                    title: &i18n::t("tui.effort.title"),
                    query: &query,
                    rows: &rows,
                    selected,
                    empty_text: &i18n::t("tui.effort.empty"),
                    hint: &i18n::t("tui.effort.hint"),
                },
            );
        }
        NativeModal::RenameSession { input, .. } => {
            draw_input_dialog(
                frame,
                area,
                app,
                look,
                InputDialog {
                    title: &i18n::t("tui.native.rename.title"),
                    input: &input,
                    hint: &i18n::t("tui.native.rename.hint"),
                    error: None,
                    submit_label: &i18n::t("tui.native.rename.submit"),
                    cancel_label: &i18n::t("tui.native.modal.open_dir_cancel"),
                },
            );
        }
        NativeModal::OpenDirectory { input, error } => {
            draw_input_dialog(
                frame,
                area,
                app,
                look,
                InputDialog {
                    title: &i18n::t("tui.native.modal.open_dir_title"),
                    input: &input,
                    hint: &i18n::t("tui.native.modal.open_dir_hint"),
                    error: error.as_deref(),
                    submit_label: &i18n::t("tui.native.modal.open_dir_submit"),
                    cancel_label: &i18n::t("tui.native.modal.open_dir_cancel"),
                },
            );
        }
        NativeModal::WorkspaceConfirm { path, selected_add } => {
            register_hit(app, area, ClickAction::DismissOverlay);
            let width = native_dialog_width(area, 40, 70);
            let inner = draw_dialog(
                frame,
                area,
                i18n::t("tui.native.modal.workspace_title"),
                width,
                10,
                look,
            );
            if inner.height < 3 || inner.width == 0 {
                return;
            }
            let text = i18n::t_args(
                "tui.native.modal.workspace_body",
                &[("path", path.display().to_string().as_str())],
            );
            let body = wrap_line_spans(
                &[Span::styled(text, Style::default().fg(palette.text))],
                inner.width as usize,
            );
            for (offset, row) in body
                .iter()
                .take(inner.height.saturating_sub(3) as usize)
                .enumerate()
            {
                frame.render_widget(
                    Paragraph::new(Line::from(clip_spans(row.clone(), inner.width as usize)))
                        .style(Style::default().bg(palette.surface)),
                    Rect::new(inner.x, inner.y + offset as u16, inner.width, 1),
                );
            }
            let add = i18n::t("tui.native.modal.workspace_add");
            let skip = i18n::t("tui.native.modal.workspace_skip");
            let button_y = inner.y + inner.height - 2;
            let add_style = if selected_add {
                Style::default().fg(palette.accent).bg(palette.surface_high)
            } else {
                Style::default().fg(palette.text).bg(palette.surface)
            };
            let skip_style = if selected_add {
                Style::default().fg(palette.text).bg(palette.surface)
            } else {
                Style::default().fg(palette.accent).bg(palette.surface_high)
            };
            let half = inner.width / 2;
            let add_rect = Rect::new(inner.x, button_y, half, 1);
            let skip_rect = Rect::new(inner.x + half, button_y, inner.width - half, 1);
            frame.render_widget(
                Paragraph::new(Line::from(Span::styled(
                    truncate_to_width(&format!(" {add} "), half as usize),
                    add_style,
                ))),
                add_rect,
            );
            frame.render_widget(
                Paragraph::new(Line::from(Span::styled(
                    truncate_to_width(&format!(" {skip} "), skip_rect.width as usize),
                    skip_style,
                ))),
                skip_rect,
            );
            register_hit(app, add_rect, ClickAction::ModalAddWorkspace(true));
            register_hit(app, skip_rect, ClickAction::ModalAddWorkspace(false));
            frame.render_widget(
                Paragraph::new(Line::from(Span::styled(
                    truncate_to_width_ellipsis(
                        &i18n::t("tui.native.modal.workspace_hint"),
                        inner.width as usize,
                    ),
                    Style::default().fg(palette.text_faint),
                ))),
                Rect::new(inner.x, inner.y + inner.height - 1, inner.width, 1),
            );
        }
        NativeModal::Approval {
            tool_name,
            reason,
            selected,
            ..
        } => {
            register_hit(app, area, ClickAction::DismissOverlay);
            let width = native_dialog_width(area, 40, 70);
            let inner = draw_dialog(
                frame,
                area,
                i18n::t("tui.native.modal.approval_title"),
                width,
                10,
                look,
            );
            if inner.height < 4 || inner.width == 0 {
                return;
            }
            let tool_name = sanitize_single_line(&app.redactor.redact(&tool_name));
            let tool_line = i18n::t_args(
                "tui.native.modal.approval_tool",
                &[("tool", tool_name.as_str())],
            );
            let mut lines = vec![Line::from(Span::styled(
                truncate_to_width_ellipsis(&tool_line, inner.width as usize),
                Style::default().fg(palette.text_bright),
            ))];
            if let Some(reason) = reason {
                let reason = sanitize_display_text(&app.redactor.redact(&reason));
                let reason_text = i18n::t_args(
                    "tui.native.modal.approval_reason",
                    &[("reason", reason.as_str())],
                );
                for row in wrap_line_spans(
                    &[Span::styled(
                        reason_text,
                        Style::default().fg(palette.text_muted),
                    )],
                    inner.width as usize,
                ) {
                    lines.push(Line::from(clip_spans(row, inner.width as usize)));
                }
            }
            let max_body = inner.height.saturating_sub(4) as usize;
            for (offset, line) in lines.iter().take(max_body).enumerate() {
                frame.render_widget(
                    Paragraph::new(line.clone()).style(Style::default().bg(palette.surface)),
                    Rect::new(inner.x, inner.y + offset as u16, inner.width, 1),
                );
            }
            let button_y = inner.y + inner.height - 2;
            let choices = [
                (
                    NativeApprovalChoice::AllowOnce,
                    i18n::t("tui.native.modal.allow"),
                ),
                (
                    NativeApprovalChoice::AllowAlways,
                    i18n::t("tui.native.modal.allow_always"),
                ),
                (
                    NativeApprovalChoice::Reject,
                    i18n::t("tui.native.modal.reject"),
                ),
            ];
            let mut x = inner.x;
            for (choice, label) in choices {
                let text = format!(" {label} ");
                let width = display_width(&text) as u16;
                if width == 0 || x >= inner.x + inner.width {
                    continue;
                }
                let rect = Rect::new(x, button_y, width.min(inner.x + inner.width - x), 1);
                frame.render_widget(
                    Paragraph::new(Line::from(Span::styled(
                        truncate_to_width(&text, rect.width as usize),
                        if selected == choice {
                            Style::default()
                                .fg(palette.accent)
                                .bg(palette.surface_high)
                                .add_modifier(Modifier::BOLD)
                        } else {
                            Style::default().fg(palette.text).bg(palette.surface)
                        },
                    ))),
                    rect,
                );
                register_hit(app, rect, ClickAction::NativeApprovalChoice(choice));
                x = x.saturating_add(width).saturating_add(1);
            }
            frame.render_widget(
                Paragraph::new(Line::from(Span::styled(
                    truncate_to_width_ellipsis(
                        &i18n::t("tui.native.modal.approval_hint"),
                        inner.width as usize,
                    ),
                    Style::default().fg(palette.text_faint),
                ))),
                Rect::new(inner.x, inner.y + inner.height - 1, inner.width, 1),
            );
        }
        NativeModal::Question {
            questions,
            index,
            selected,
            custom,
            checked,
            ..
        } => {
            register_hit(app, area, ClickAction::DismissOverlay);
            let Some(question) = questions.get(index) else {
                return;
            };
            let width = native_dialog_width(area, 40, 70);
            let title = format!(
                "{} · {}",
                i18n::t("tui.native.modal.question_title"),
                i18n::t_args(
                    "tui.native.modal.question_progress",
                    &[
                        ("index", &(index + 1).to_string()),
                        ("total", &questions.len().to_string())
                    ],
                )
            );
            let inner = draw_dialog(
                frame,
                area,
                title,
                width,
                (area.height * 2 / 3).max(10),
                look,
            );
            if inner.height < 3 || inner.width == 0 {
                return;
            }
            let mut rows: Vec<(Line<'static>, Option<ClickAction>, Option<usize>)> = Vec::new();
            if let Some(header) = &question.header {
                rows.push((
                    Line::from(Span::styled(
                        sanitize_single_line(&app.redactor.redact(header)),
                        Style::default()
                            .fg(palette.accent)
                            .add_modifier(Modifier::BOLD),
                    )),
                    None,
                    None,
                ));
            }
            for row in wrap_line_spans(
                &[Span::styled(
                    sanitize_display_text(&app.redactor.redact(&question.question)),
                    Style::default().fg(palette.text_bright),
                )],
                inner.width as usize,
            ) {
                rows.push((
                    Line::from(clip_spans(row, inner.width as usize)),
                    None,
                    None,
                ));
            }
            if let Some(detail) = &question.detail {
                for row in wrap_line_spans(
                    &[Span::styled(
                        sanitize_display_text(&app.redactor.redact(detail)),
                        Style::default().fg(palette.text_muted),
                    )],
                    inner.width as usize,
                ) {
                    rows.push((
                        Line::from(clip_spans(row, inner.width as usize)),
                        None,
                        None,
                    ));
                }
            }
            rows.push((Line::default(), None, None));
            for (option_index, option) in question.options.iter().enumerate() {
                let active = selected == option_index;
                let checkbox = if question.multi_select {
                    if checked.iter().any(|label| label == &option.label) {
                        i18n::t("tui.native.modal.checkbox_on")
                    } else {
                        i18n::t("tui.native.modal.checkbox_off")
                    }
                } else {
                    String::new()
                };
                let label = format!(
                    "{} {}{}",
                    if active { ">" } else { " " },
                    checkbox,
                    sanitize_single_line(&app.redactor.redact(&option.label))
                );
                rows.push((
                    Line::from(Span::styled(
                        truncate_to_width_ellipsis(&label, inner.width as usize),
                        if active {
                            Style::default()
                                .fg(palette.accent)
                                .bg(palette.surface_high)
                                .add_modifier(Modifier::BOLD)
                        } else {
                            Style::default().fg(palette.text).bg(palette.surface)
                        },
                    )),
                    Some(ClickAction::ModalChoice(option_index)),
                    Some(option_index),
                ));
                if let Some(description) = &option.description {
                    for row in wrap_line_spans(
                        &[Span::styled(
                            format!(
                                "    {}",
                                sanitize_single_line(&app.redactor.redact(description))
                            ),
                            Style::default().fg(palette.text_muted),
                        )],
                        inner.width as usize,
                    ) {
                        rows.push((
                            Line::from(clip_spans(row, inner.width as usize)),
                            None,
                            None,
                        ));
                    }
                }
            }
            let custom_active = selected >= question.options.len();
            let custom_label = i18n::t("tui.native.modal.question_other");
            if custom_active {
                let input_line = custom
                    .as_ref()
                    .map(|input| {
                        let visible = visible_input(input.input(), inner.width as usize - 4);
                        format!(
                            "> {} {}{}{}",
                            custom_label, visible.before, visible.cursor, visible.after
                        )
                    })
                    .unwrap_or_else(|| format!("> {custom_label}"));
                rows.push((
                    Line::from(Span::styled(
                        truncate_to_width_ellipsis(&input_line, inner.width as usize),
                        Style::default().fg(palette.accent).bg(palette.surface_high),
                    )),
                    Some(ClickAction::ModalChoice(question.options.len())),
                    Some(question.options.len()),
                ));
            } else {
                let custom_line = ["  ", custom_label.as_str()].concat();
                rows.push((
                    Line::from(Span::styled(
                        truncate_to_width_ellipsis(&custom_line, inner.width as usize),
                        Style::default().fg(palette.text_muted),
                    )),
                    Some(ClickAction::ModalChoice(question.options.len())),
                    Some(question.options.len()),
                ));
            }
            let hint = if question.multi_select {
                i18n::t("tui.native.modal.question_multi_hint")
            } else {
                i18n::t("tui.native.modal.question_hint")
            };
            let list_height = inner.height.saturating_sub(2) as usize;
            let offset = if selected + 4 >= list_height {
                (selected + 4).saturating_sub(list_height.saturating_sub(1))
            } else {
                0
            };
            for (row_offset, (line, action, _)) in
                rows.iter().skip(offset).take(list_height).enumerate()
            {
                let y = inner.y + row_offset as u16;
                frame.render_widget(
                    Paragraph::new(line.clone()).style(Style::default().bg(palette.surface)),
                    Rect::new(inner.x, y, inner.width, 1),
                );
                if let Some(action) = action {
                    register_hit(app, Rect::new(inner.x, y, inner.width, 1), action.clone());
                }
            }
            if inner.height > 1 {
                frame.render_widget(
                    Paragraph::new(Line::from(Span::styled(
                        truncate_to_width_ellipsis(&hint, inner.width as usize),
                        Style::default().fg(palette.text_faint),
                    ))),
                    Rect::new(inner.x, inner.y + inner.height - 1, inner.width, 1),
                );
            }
        }
    }
}

fn draw_modal(frame: &mut Frame, area: Rect, app: &mut App, look: &Look, modal: &ModalState) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let footer = compute_layout(area, app).footer;
    let scrim = if footer.is_empty() {
        area
    } else {
        Rect::new(area.x, area.y, area.width, footer.y.saturating_sub(area.y))
    };
    draw_scrim(frame, scrim, look);
    register_hit(app, area, ClickAction::DismissOverlay);
    let palette = &look.palette;
    let (title, lines) = modal_content(app, look, modal, area.width);
    let width = if area.width >= 40 {
        ((area.width as u32 * 7 / 10) as u16).clamp(40, area.width)
    } else {
        area.width
    };
    let inner_width = width.saturating_sub(2).max(1);
    let clickable_lines = lines.clone();
    let paragraph = Paragraph::new(Text::from(lines))
        .wrap(Wrap { trim: false })
        .style(Style::default().fg(palette.text));
    let total_lines = paragraph.line_count(inner_width);
    let desired_height = u16::try_from(total_lines)
        .unwrap_or(u16::MAX)
        .saturating_add(2);
    let height = desired_height.min(area.height).max(area.height.min(5));
    let x = area.x + (area.width - width) / 2;
    let y = area.y + (area.height - height) / 2;
    let modal_rect = Rect::new(x, y, width, height);
    frame.render_widget(Clear, modal_rect);
    let block = Block::default()
        .borders(Borders::ALL)
        .style(Style::default().bg(palette.surface))
        .border_style(Style::default().fg(palette.accent))
        .title(Line::from(Span::styled(
            title,
            Style::default()
                .fg(palette.accent)
                .add_modifier(Modifier::BOLD),
        )));
    let inner = block.inner(modal_rect);
    frame.render_widget(block, modal_rect);
    frame.render_widget(paragraph, inner);
    register_bot_modal_hits(app, modal, &clickable_lines, inner, inner_width);
}

fn register_bot_modal_hits(
    app: &mut App,
    modal: &ModalState,
    lines: &[Line<'static>],
    inner: Rect,
    inner_width: u16,
) {
    let mut y = inner.y;
    let cancel_label = i18n::t("tui.hint.modal_cancel");
    for line in lines {
        let text = line.to_string();
        let trimmed = text.trim();
        let option = trimmed.trim_start_matches('>').trim();
        let height = Paragraph::new(Text::from(vec![line.clone()]))
            .wrap(Wrap { trim: false })
            .line_count(inner_width)
            .max(1) as u16;
        if y < inner.y.saturating_add(inner.height) && !trimmed.is_empty() {
            let row = Rect::new(
                inner.x,
                y,
                inner.width,
                height.min(inner.y.saturating_add(inner.height).saturating_sub(y)),
            );
            match modal {
                ModalState::Approval { .. } => {
                    if option == i18n::t("tui.modal.option_allow") {
                        register_hit(app, row, ClickAction::ModalApproval(true));
                    } else if option == i18n::t("tui.modal.option_reject") {
                        register_hit(app, row, ClickAction::ModalApproval(false));
                    }
                }
                ModalState::Question { options, .. } => {
                    for (index, candidate) in options.iter().enumerate() {
                        let label = sanitize_display_text(&app.redactor.redact(&candidate.label));
                        if option == label {
                            register_hit(app, row, ClickAction::ModalChoice(index));
                            break;
                        }
                    }
                    if option == i18n::t("tui.modal.option_custom") {
                        register_hit(app, row, ClickAction::ModalChoice(options.len()));
                    }
                }
                ModalState::QuestionCustom { .. } | ModalState::Unavailable { .. } => {}
            }
            if trimmed == cancel_label {
                register_hit(app, row, ClickAction::ModalCancel);
            }
        }
        y = y.saturating_add(height);
        if y >= inner.y.saturating_add(inner.height) {
            break;
        }
    }
}

fn modal_content(
    app: &App,
    look: &Look,
    modal: &ModalState,
    area_width: u16,
) -> (String, Vec<Line<'static>>) {
    let palette = &look.palette;
    let mut lines = Vec::new();
    let cancel_line = Line::from(Span::styled(
        i18n::t("tui.hint.modal_cancel"),
        Style::default().fg(palette.text_faint),
    ));
    let submitting_line = || {
        Line::from(Span::styled(
            i18n::t("tui.modal.submitting"),
            Style::default().fg(palette.warning),
        ))
    };
    match modal {
        ModalState::Approval {
            action,
            selected,
            submitting,
            error,
        } => {
            push_summary(app, action.summary.as_str(), &mut lines);
            lines.push(option_line(
                look,
                i18n::t("tui.modal.option_allow"),
                *selected == crate::ds_bot::ApprovalChoice::Allow,
            ));
            lines.push(option_line(
                look,
                i18n::t("tui.modal.option_reject"),
                *selected == crate::ds_bot::ApprovalChoice::Reject,
            ));
            if *submitting {
                lines.push(submitting_line());
            }
            if let Some(error) = error {
                lines.extend(error_lines(app, look, error, palette.error));
            }
            lines.push(cancel_line);
            (i18n::t("tui.modal.approval_title"), lines)
        }
        ModalState::Question {
            action,
            selected,
            options,
            submitting,
            error,
        } => {
            push_summary(app, action.summary.as_str(), &mut lines);
            for (index, option) in options.iter().enumerate() {
                let label = sanitize_display_text(&app.redactor.redact(&option.label));
                lines.push(option_line(look, label, *selected == index));
                if let Some(description) = &option.description {
                    let description = sanitize_display_text(&app.redactor.redact(description));
                    if !description.is_empty() {
                        lines.push(Line::from(Span::styled(
                            format!("  {description}"),
                            Style::default().fg(palette.text_muted),
                        )));
                    }
                }
            }
            lines.push(option_line(
                look,
                i18n::t("tui.modal.option_custom"),
                *selected >= options.len(),
            ));
            if *submitting {
                lines.push(submitting_line());
            }
            if let Some(error) = error {
                lines.extend(error_lines(app, look, error, palette.error));
            }
            lines.push(cancel_line);
            (i18n::t("tui.modal.question_title"), lines)
        }
        ModalState::QuestionCustom {
            action,
            input,
            submitting,
            error,
        } => {
            push_summary(app, action.summary.as_str(), &mut lines);
            let prompt = i18n::t("tui.modal.custom_prompt");
            let prompt_width = display_width(&prompt);
            let width = area_width
                .saturating_sub(6)
                .saturating_sub(u16::try_from(prompt_width).unwrap_or(u16::MAX))
                as usize;
            let visible = visible_input(input.input(), width.max(1));
            let text_style = Style::default().fg(palette.text);
            let mut spans = vec![Span::styled(
                prompt,
                Style::default()
                    .fg(palette.accent)
                    .add_modifier(Modifier::BOLD),
            )];
            spans.push(Span::styled(visible.before, text_style));
            if *submitting {
                spans.push(Span::styled(visible.cursor, text_style));
            } else {
                spans.push(Span::styled(
                    visible.cursor,
                    Style::default()
                        .fg(palette.text)
                        .add_modifier(Modifier::REVERSED),
                ));
            }
            spans.push(Span::styled(visible.after, text_style));
            lines.push(Line::from(spans));
            if *submitting {
                lines.push(submitting_line());
            }
            if let Some(error) = error {
                lines.extend(error_lines(app, look, error, palette.error));
            }
            lines.push(cancel_line);
            (i18n::t("tui.modal.question_custom_title"), lines)
        }
        ModalState::Unavailable { action, reason } => {
            push_summary(app, action.summary.as_str(), &mut lines);
            let reason_text = match reason {
                UnavailableReason::NotApiAnswerable => i18n::t("tui.modal.unavailable_not_api"),
                UnavailableReason::Secret => i18n::t("tui.modal.unavailable_secret"),
                UnavailableReason::BrowserHold => i18n::t("tui.modal.unavailable_browser_hold"),
                UnavailableReason::View => i18n::t("tui.modal.unavailable_view"),
            };
            lines.push(Line::from(Span::styled(
                reason_text,
                Style::default()
                    .fg(palette.warning)
                    .add_modifier(Modifier::BOLD),
            )));
            lines.push(Line::from(Span::styled(
                i18n::t("tui.modal.external_hint"),
                Style::default().fg(palette.text_muted),
            )));
            lines.push(cancel_line);
            (i18n::t("tui.modal.unavailable_title"), lines)
        }
    }
}

fn push_summary(app: &App, summary: &str, lines: &mut Vec<Line<'static>>) {
    let summary = sanitize_display_text(&app.redactor.redact(summary));
    if !summary.is_empty() {
        for part in summary.split('\n') {
            lines.push(Line::from(Span::raw(part.to_owned())));
        }
        lines.push(Line::default());
    }
}

fn option_line(look: &Look, label: String, selected: bool) -> Line<'static> {
    let palette = &look.palette;
    let marker = if selected { ">" } else { " " };
    let style = if selected {
        Style::default()
            .fg(palette.accent)
            .bg(palette.surface_high)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(palette.text)
    };
    let mut text = String::new();
    text.push_str(marker);
    text.push(' ');
    text.push_str(&label);
    Line::from(Span::styled(text, style))
}

fn help_lines(app: &App, look: &Look) -> Vec<Line<'static>> {
    if app.mode == ChatMode::Workspace {
        return native_help_lines(app, look);
    }
    let palette = &look.palette;
    let section_style = Style::default()
        .fg(palette.accent)
        .add_modifier(Modifier::BOLD);
    let mut lines = vec![
        Line::from(Span::styled(
            i18n::t("tui.help.intro"),
            Style::default()
                .fg(palette.text)
                .add_modifier(Modifier::BOLD),
        )),
        Line::default(),
        Line::from(Span::styled(
            i18n::t("tui.help.section_keys"),
            section_style,
        )),
    ];
    for text in [
        i18n::t("tui.help.key_enter"),
        i18n::t("tui.help.key_paste"),
        i18n::t("tui.help.key_tab"),
        i18n::t("tui.help.key_ctrl_x"),
        i18n::t("tui.help.key_ctrl_r"),
        i18n::t("tui.help.key_ctrl_b"),
        i18n::t("tui.help.key_ctrl_l"),
        i18n::t("tui.help.key_ctrl_a"),
        i18n::t("tui.help.key_ctrl_q"),
        i18n::t("tui.help.key_ctrl_c"),
        i18n::t("tui.help.key_scroll"),
        i18n::t("tui.help.key_esc"),
        i18n::t("tui.help.key_modal"),
        i18n::t("tui.help.key_mode"),
        i18n::t("tui.help.key_mouse"),
        i18n::t("tui.help.key_f1"),
    ] {
        lines.push(key_hint_line(text, look));
    }
    lines.push(Line::default());
    lines.push(Line::from(Span::styled(
        i18n::t("tui.help.section_connection"),
        section_style,
    )));
    let endpoint = app
        .endpoint_display
        .as_deref()
        .map(|endpoint| display_field(app, endpoint))
        .unwrap_or_else(|| i18n::t("tui.help.endpoint_unknown"));
    lines.push(Line::from(Span::styled(
        i18n::t_args("tui.help.endpoint", &[("endpoint", endpoint.as_str())]),
        Style::default().fg(palette.text_muted),
    )));
    lines.push(Line::from(Span::styled(
        if app.osc_enabled {
            i18n::t("tui.help.osc_enabled")
        } else {
            i18n::t("tui.help.osc_disabled")
        },
        Style::default().fg(palette.text_muted),
    )));
    if app.config_missing {
        lines.push(Line::from(Span::styled(
            i18n::t("tui.notice.config_missing_fallback"),
            Style::default().fg(palette.warning),
        )));
    }
    lines.push(Line::default());
    lines.push(Line::from(Span::styled(
        i18n::t("tui.help.section_limits"),
        section_style,
    )));
    lines.push(Line::from(Span::styled(
        i18n::t("tui.help.limits"),
        Style::default().fg(palette.text_muted),
    )));
    lines.push(Line::default());
    lines.push(Line::from(Span::styled(
        i18n::t("tui.help.footer"),
        Style::default().fg(palette.text_faint),
    )));
    lines
}

fn native_help_lines(app: &App, look: &Look) -> Vec<Line<'static>> {
    let palette = &look.palette;
    let section_style = Style::default()
        .fg(palette.accent)
        .add_modifier(Modifier::BOLD);
    let mut lines = vec![
        Line::from(Span::styled(
            i18n::t("tui.help.intro"),
            Style::default()
                .fg(palette.text)
                .add_modifier(Modifier::BOLD),
        )),
        Line::default(),
        Line::from(Span::styled(
            i18n::t("tui.help.section_keys"),
            section_style,
        )),
    ];
    for text in [
        i18n::t("tui.help.key_mode"),
        i18n::t("tui.help.key_enter"),
        i18n::t("tui.help.key_paste"),
        i18n::t("tui.help.key_native_new"),
        i18n::t("tui.help.key_native_sessions"),
        i18n::t("tui.help.key_native_models"),
        i18n::t("tui.help.key_native_directory"),
        i18n::t("tui.help.key_native_cancel"),
        i18n::t("tui.help.key_ctrl_x"),
        i18n::t("tui.help.key_ctrl_p"),
        i18n::t("tui.help.key_ctrl_l"),
        i18n::t("tui.help.key_ctrl_b"),
        i18n::t("tui.help.key_ctrl_r_workspace"),
        i18n::t("tui.help.key_ctrl_q"),
        i18n::t("tui.help.key_ctrl_c"),
        i18n::t("tui.help.key_scroll"),
        i18n::t("tui.help.key_esc"),
        i18n::t("tui.help.key_mouse"),
        i18n::t("tui.help.key_f1"),
    ] {
        lines.push(key_hint_line(text, look));
    }
    let commands: Vec<String> = app
        .native
        .commands
        .iter()
        .map(|command| display_field(app, &format!("/{}", command.name)))
        .collect();
    let command_list = if commands.is_empty() {
        i18n::t("tui.help.commands_remote_empty")
    } else {
        let joined = commands.join(" ");
        i18n::t_args("tui.help.commands_remote", &[("commands", joined.as_str())])
    };
    lines.push(Line::default());
    lines.push(Line::from(Span::styled(
        i18n::t("tui.help.section_commands"),
        section_style,
    )));
    lines.push(key_hint_line(i18n::t("tui.help.commands_local"), look));
    lines.push(Line::from(Span::styled(
        command_list,
        Style::default().fg(palette.text_muted),
    )));
    lines.push(Line::default());
    lines.push(Line::from(Span::styled(
        i18n::t("tui.help.section_connection"),
        section_style,
    )));
    let endpoint = if app.native.base_url.is_empty() {
        i18n::t("tui.help.endpoint_unknown")
    } else {
        sanitize_endpoint_display(&app.redactor, &app.native.base_url)
    };
    lines.push(Line::from(Span::styled(
        i18n::t_args("tui.help.endpoint", &[("endpoint", endpoint.as_str())]),
        Style::default().fg(palette.text_muted),
    )));
    lines.push(Line::from(Span::styled(
        format!(
            "{}：{}",
            i18n::t("tui.native.current_dir"),
            display_field(app, &app.native.active_dir_display())
        ),
        Style::default().fg(palette.text_muted),
    )));
    lines.push(Line::from(Span::styled(
        if app.osc_enabled {
            i18n::t("tui.help.osc_enabled")
        } else {
            i18n::t("tui.help.osc_disabled")
        },
        Style::default().fg(palette.text_muted),
    )));
    lines.push(Line::default());
    lines.push(Line::from(Span::styled(
        i18n::t("tui.help.section_limits"),
        section_style,
    )));
    lines.push(Line::from(Span::styled(
        i18n::t("tui.help.limits"),
        Style::default().fg(palette.text_muted),
    )));
    lines.push(Line::default());
    lines.push(Line::from(Span::styled(
        i18n::t("tui.help.footer"),
        Style::default().fg(palette.text_faint),
    )));
    lines
}

/// 帮助里的按键提示：冒号前的键名用强调色加粗，其余用 muted。
fn key_hint_line(text: String, look: &Look) -> Line<'static> {
    let palette = &look.palette;
    if let Some(index) = text.find(['：', ':']) {
        let (key, rest) = text.split_at(index);
        if !key.is_empty() {
            return Line::from(vec![
                Span::styled(
                    key.to_owned(),
                    Style::default()
                        .fg(palette.accent)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(rest.to_owned(), Style::default().fg(palette.text_muted)),
            ]);
        }
    }
    Line::from(Span::styled(text, Style::default().fg(palette.text_muted)))
}

fn draw_help(frame: &mut Frame, area: Rect, app: &mut App, look: &Look) {
    if area.width < 4 || area.height < 4 {
        return;
    }
    let palette = &look.palette;
    let width = if area.width >= 20 {
        ((area.width as u32 * 8 / 10) as u16).clamp(20, area.width)
    } else {
        area.width
    };
    let height = if area.height >= 8 {
        ((area.height as u32 * 8 / 10) as u16).clamp(8, area.height)
    } else {
        area.height
    };
    let x = area.x + (area.width - width) / 2;
    let y = area.y + (area.height - height) / 2;
    let rect = Rect::new(x, y, width, height);
    frame.render_widget(Clear, rect);
    let block = Block::default()
        .borders(Borders::ALL)
        .style(Style::default().bg(palette.surface))
        .border_style(Style::default().fg(palette.accent))
        .title(Line::from(Span::styled(
            i18n::t("tui.help.title"),
            Style::default()
                .fg(palette.accent)
                .add_modifier(Modifier::BOLD),
        )));
    let inner = block.inner(rect);
    frame.render_widget(block, rect);
    let inner_width = inner.width.max(1);
    let inner_height = inner.height as usize;
    let lines = help_lines(app, look);
    let paragraph = Paragraph::new(Text::from(lines))
        .wrap(Wrap { trim: false })
        .style(Style::default().fg(palette.text).bg(palette.surface));
    let total_lines = paragraph.line_count(inner_width);
    let max_scroll = total_lines.saturating_sub(inner_height);
    app.help_max_scroll = max_scroll;
    app.help_viewport = inner_height.max(1);
    app.help_scroll = app.help_scroll.min(max_scroll);
    let offset = u16::try_from(app.help_scroll).unwrap_or(u16::MAX);
    frame.render_widget(paragraph.scroll((offset, 0)), inner);
    register_hit(app, area, ClickAction::DismissOverlay);
}

fn draw_config_error(frame: &mut Frame, area: Rect, app: &mut App, look: &Look, error: &UiError) {
    let palette = &look.palette;
    let mut lines = error_lines(app, look, error, palette.error);
    lines.push(Line::default());
    lines.push(Line::from(Span::styled(
        i18n::t("tui.error.startup_footer"),
        Style::default().fg(palette.text_faint),
    )));
    let margin_x = u16::from(area.width >= 12) * 2;
    let footer_height = u16::from(area.height >= 2);
    let inner = Rect::new(
        area.x + margin_x,
        area.y,
        area.width.saturating_sub(margin_x.saturating_mul(2)),
        area.height.saturating_sub(footer_height),
    );
    let paragraph = Paragraph::new(Text::from(lines))
        .wrap(Wrap { trim: false })
        .style(Style::default().fg(palette.text).bg(palette.background));
    frame.render_widget(Clear, area);
    frame
        .buffer_mut()
        .set_style(area, Style::default().bg(palette.background));
    frame.render_widget(paragraph, inner);
    if footer_height > 0 {
        let footer = Rect::new(
            area.x + margin_x,
            area.y + area.height - 1,
            area.width.saturating_sub(margin_x.saturating_mul(2)),
            1,
        );
        draw_footer(frame, footer, app, look);
    }
}

#[cfg(test)]
mod tests {
    use super::draw;
    use crate::ds_bot::{
        ApprovalChoice, BotSummary, HistoryCursor, HistoryItem, PendingAction, PendingOption,
    };
    use crate::i18n;
    use crate::tui::app::{
        App, AppInit, ChatEntry, ChatMode, ChatRole, ClickAction, ConnectionState, EntrySource,
        ModalState, Notice, UnavailableReason,
    };
    use crate::tui::bridge::{BridgeEvent, ConnectionPhase};
    use crate::tui::error::{ConfigProblem, SecretRedactor, UiError};
    use crate::tui::input::InputState;
    use crate::tui::native::{
        NativeApprovalChoice, NativeConnectPhase, NativeDiff, NativeEntryMeta, NativeEvent,
        NativeModal,
    };
    use crossterm::event::{
        KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
    };
    use ratatui::backend::TestBackend;
    use ratatui::style::Color;
    use ratatui::Terminal;

    fn sample_bot(id: &str, name: &str, busy: bool) -> BotSummary {
        BotSummary {
            id: id.to_owned(),
            name: name.to_owned(),
            role: "main".to_owned(),
            busy,
            is_main: id == "bot-a",
            private: false,
            engine: "ds".to_owned(),
            model: None,
            active_task_count: if busy { 1 } else { 0 },
            session_id: None,
        }
    }

    fn app_with_bots(preferred: &str) -> App {
        let mut app = App::new(AppInit {
            preferred_bot_id: preferred.to_owned(),
            config_missing: false,
            redactor: SecretRedactor::new(Some("unit-test-secret".to_owned())),
            osc_enabled: true,
            endpoint_display: Some("http://127.0.0.1:17830".to_owned()),
            config_error: None,
        });
        let request_id = app.catalog_request_id.unwrap_or(1);
        app.on_bridge_event(BridgeEvent::Connection {
            request_id: Some(request_id),
            phase: ConnectionPhase::Connected,
        });
        app.on_bridge_event(BridgeEvent::CatalogLoaded {
            request_id: app.catalog_request_id.unwrap_or(1),
            bots: vec![
                sample_bot("bot-a", "Bot A", false),
                sample_bot("bot-b", "Bot B", true),
            ],
            health: None,
            error: None,
        });
        app.on_bridge_event(BridgeEvent::HistoryLoaded {
            epoch: app.epoch,
            bot_id: app.selected_bot_id().unwrap_or_default().to_owned(),
            requested_cursor: None,
            result: Ok(crate::ds_bot::HistoryResponse {
                bot_id: "bot-a".to_owned(),
                items: vec![HistoryItem {
                    kind: "user".to_owned(),
                    text: "你好".to_owned(),
                    time: None,
                    images: None,
                    image_refs: Vec::new(),
                    file_refs: Vec::new(),
                    view: None,
                    title: None,
                    seq: Some(1),
                    turn: None,
                    extra: serde_json::Map::new(),
                }],
                cursor: Some(HistoryCursor {
                    part: 1,
                    before_seq: Some(1),
                }),
            }),
        });
        let _ = app.drain_commands();
        let _ = app.drain_osc();
        app
    }

    fn key_prefix(key: &str, length: usize) -> String {
        i18n::t(key).chars().take(length).collect()
    }

    fn render_to_string(app: &mut App, width: u16, height: u16) -> String {
        let backend = TestBackend::new(width, height);
        let mut terminal = Terminal::new(backend).expect("terminal");
        terminal
            .draw(|frame| draw(frame, app))
            .expect("draw should not panic");
        let buffer = terminal.backend().buffer();
        let mut output = String::new();
        for y in 0..buffer.area.height {
            let mut skip = 0usize;
            for x in 0..buffer.area.width {
                if let Some(cell) = buffer.cell((x, y)) {
                    let symbol = cell.symbol();
                    if skip == 0 {
                        output.push_str(symbol);
                    }
                    let width = super::display_width(symbol);
                    skip = skip.max(width).saturating_sub(1);
                }
            }
            output.push('\n');
        }
        output
    }

    #[test]
    fn renders_chat_surface_with_prompt_and_footer_at_80x24() {
        let mut app = app_with_bots("Bot A");
        let screen = render_to_string(&mut app, 80, 24);
        // Bot 模式在 ≥48 列默认显示左侧 24 列侧栏，并带有可点击的展开/收起按钮。
        assert!(screen.contains(&i18n::t("tui.conn.connected")));
        assert!(screen.contains("http://127.0.0.1:17830"));
        assert!(screen.contains("Bot A"));
        assert!(screen.contains("你好"));
        assert!(screen.contains(&i18n::t("tui.input.placeholder")));
        assert!(screen.contains(&i18n::t("tui.bots.main_tag")));
        assert!(screen.contains(&i18n::t("tui.sidebar.collapse")));
        assert!(screen.contains('┃'));
        assert!(screen.contains('╹'));
        assert!(screen.contains('▀'));
        assert!(!screen.contains(&i18n::t("tui.chat.role_user")));

        // 收起侧栏后页脚按钮切换为「展开」提示，会话区占满全宽。
        app.sidebar_hidden = true;
        let collapsed = render_to_string(&mut app, 80, 24);
        assert!(!collapsed.contains(&i18n::t("tui.bots.main_tag")));
        assert!(collapsed.contains(&i18n::t("tui.sidebar.expand")));
    }

    #[test]
    fn renders_errors_and_config_missing_notice() {
        let mut app = app_with_bots("Bot A");
        app.sidebar_hidden = true;
        app.connection = ConnectionState::Failed(UiError::Api {
            status: Some(401),
            code: Some("api/unauthorized".to_owned()),
            message: Some("invalid token".to_owned()),
        });
        let screen = render_to_string(&mut app, 80, 24);
        assert!(screen.contains(&i18n::t("tui.error.unauthorized")));
        assert!(screen.contains(&key_prefix("tui.error.guide.unauthorized", 4)));
        assert!(screen.contains(&i18n::t("tui.input.disabled_not_connected")));
        assert!(screen.contains("Ctrl+R"));

        app.connection = ConnectionState::Connected;
        app.notice = Some(Notice::ConfigMissingFallback);
        let screen = render_to_string(&mut app, 80, 24);
        assert!(screen.contains(&i18n::t("tui.notice.config_missing_fallback")));
    }

    #[test]
    fn renders_history_loading_empty_and_hist_error_states() {
        let mut app = app_with_bots("Bot A");
        app.conversation.timeline.clear();
        app.conversation.history_loaded = true;
        let screen = render_to_string(&mut app, 80, 24);
        assert!(screen.contains(&i18n::t("tui.hist.empty")));

        app.conversation.history_initial_loading = true;
        app.conversation.history_initial_done = false;
        let screen = render_to_string(&mut app, 80, 24);
        assert!(screen.contains(&i18n::t("tui.hist.loading")));
        assert!(screen.contains(&i18n::t("tui.input.disabled_history_loading")));

        app.conversation.history_initial_loading = false;
        app.conversation.history_initial_done = true;
        app.conversation.history_error = Some(UiError::Api {
            status: Some(500),
            code: None,
            message: Some("oops".to_owned()),
        });
        let screen = render_to_string(&mut app, 80, 24);
        assert!(screen.contains(&i18n::t("tui.hist.retry_hint")));
        assert!(screen.contains("Ctrl+L"));
    }

    #[test]
    fn renders_modal_states_and_ctrl_x_cancel_hint() {
        let mut app = app_with_bots("Bot A");
        app.input.set_value("hi");
        app.on_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        let _ = app.drain_commands();
        let mut pending = PendingAction::from_value(&serde_json::json!({
            "kind": "approval",
            "actionId": "act-1",
            "summary": "允许执行工具?",
            "canRespondViaApi": true
        }));
        pending.can_respond_via_api = true;
        app.on_bridge_event(BridgeEvent::RunFrame {
            request_id: 2,
            epoch: app.epoch,
            bot_id: "bot-a".to_owned(),
            frame_id: Some("run-1:1".to_owned()),
            event: crate::ds_bot::RunEvent::HumanRequired {
                run_id: "run-1".to_owned(),
                pending_action: pending,
            },
        });
        let screen = render_to_string(&mut app, 80, 24);
        assert!(screen.contains(&i18n::t("tui.modal.approval_title")));
        assert!(screen.contains(&i18n::t("tui.modal.option_allow")));
        assert!(screen.contains(&i18n::t("tui.modal.option_reject")));
        assert!(screen.contains(&i18n::t("tui.hint.modal_cancel")));
        assert!(!screen.contains("按 Ctrl+X 取消"));

        let question = PendingAction::from_value(&serde_json::json!({
            "kind": "question",
            "actionId": "q-1",
            "summary": "选哪个?",
            "options": [{"label": "A", "description": "第一项"}, "B"],
            "canRespondViaApi": true
        }));
        app.modal = Some(ModalState::Question {
            action: question.clone(),
            selected: 0,
            options: vec![
                PendingOption {
                    label: "A".to_owned(),
                    description: Some("第一项".to_owned()),
                },
                PendingOption {
                    label: "B".to_owned(),
                    description: None,
                },
            ],
            submitting: false,
            error: None,
        });
        let screen = render_to_string(&mut app, 80, 24);
        assert!(screen.contains(&i18n::t("tui.modal.question_title")));
        assert!(screen.contains(&i18n::t("tui.modal.option_custom")));

        app.modal = Some(ModalState::QuestionCustom {
            action: question,
            input: crate::tui::input::InputState::from_value("自定义"),
            submitting: false,
            error: None,
        });
        let screen = render_to_string(&mut app, 80, 24);
        assert!(screen.contains(&i18n::t("tui.modal.question_custom_title")));
        assert!(screen.contains("自定义"));

        let secret = PendingAction::from_value(&serde_json::json!({
            "kind": "secret",
            "actionId": "s-1",
            "summary": "输入密码",
            "canRespondViaApi": false
        }));
        app.modal = Some(ModalState::Unavailable {
            action: secret,
            reason: UnavailableReason::Secret,
        });
        let screen = render_to_string(&mut app, 80, 24);
        assert!(screen.contains(&i18n::t("tui.modal.unavailable_title")));
        assert!(screen.contains(&key_prefix("tui.modal.unavailable_secret", 4)));
        assert!(screen.contains(&i18n::t("tui.modal.external_hint")));
        assert!(screen.contains(&i18n::t("tui.hint.modal_cancel")));
    }

    #[test]
    fn renders_modal_submitting_and_error_without_fake_success() {
        let mut app = app_with_bots("Bot A");
        let action = PendingAction::from_value(&serde_json::json!({
            "kind": "approval",
            "actionId": "act-2",
            "summary": "允许?",
            "canRespondViaApi": true
        }));
        app.modal = Some(ModalState::Approval {
            action,
            selected: ApprovalChoice::Allow,
            submitting: true,
            error: Some(UiError::Api {
                status: Some(403),
                code: Some("api/scope-required".to_owned()),
                message: Some("missing approval scope".to_owned()),
            }),
        });
        let screen = render_to_string(&mut app, 80, 24);
        assert!(screen.contains(&i18n::t("tui.modal.submitting")));
        assert!(screen.contains(&i18n::t("tui.error.scope_required")));
        assert!(screen.contains(&key_prefix("tui.error.guide.scope_required", 5)));
        assert!(!screen.contains("unit-test-secret"));
    }

    #[test]
    fn renders_small_and_large_terminals_without_panic_and_resize() {
        let mut app = app_with_bots("Bot A");
        for (width, height) in [(40u16, 12u16), (80, 24), (120, 40), (20, 5), (1, 1)] {
            let _ = render_to_string(&mut app, width, height);
        }
        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).expect("terminal");
        terminal.draw(|frame| draw(frame, &mut app)).expect("draw");
        terminal.backend_mut().resize(100, 30);
        app.on_resize();
        terminal
            .draw(|frame| draw(frame, &mut app))
            .expect("redraw");
        let text = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>();
        assert!(text.contains("Bot A"));
    }

    #[test]
    fn renders_cjk_wrapping_scrolling_and_no_control_escapes() {
        let mut app = app_with_bots("Bot A");
        app.conversation.timeline.push(ChatEntry {
            id: 99,
            role: ChatRole::Assistant,
            text: "中文字符很长的内容".repeat(6) + "\u{1b}[31mRED\u{1b}\u{7}",
            source: EntrySource::LiveStream,
            streaming: true,
            time: None,
            seq: None,
            history_key: None,
            revision: 1,
        });
        let screen = render_to_string(&mut app, 80, 24);
        assert!(screen.contains("中文"));
        let buffer_has_escape = screen.contains('\u{1b}');
        assert!(
            !buffer_has_escape,
            "server control escape must not reach buffer"
        );
        assert!(!screen.contains('\u{7}'));

        app.conversation.timeline = (0..30)
            .map(|index| ChatEntry {
                id: 100 + index,
                role: ChatRole::User,
                text: format!("line {index}"),
                source: EntrySource::History,
                streaming: false,
                time: None,
                seq: Some(index),
                history_key: None,
                revision: 1,
            })
            .collect();
        let _ = render_to_string(&mut app, 80, 24);
        app.on_key(KeyEvent::new(KeyCode::PageUp, KeyModifiers::NONE));
        assert!(app.scroll.scroll_back > 0);
        let _ = render_to_string(&mut app, 80, 24);
        app.on_key(KeyEvent::new(KeyCode::End, KeyModifiers::CONTROL));
        assert!(app.scroll.follow);
        let screen = render_to_string(&mut app, 80, 24);
        assert!(screen.contains("line 29"));
    }

    #[test]
    fn renders_startup_config_error_screen() {
        let mut app = App::new(AppInit {
            preferred_bot_id: String::new(),
            config_missing: false,
            redactor: SecretRedactor::none(),
            osc_enabled: false,
            endpoint_display: None,
            config_error: Some(UiError::Config(ConfigProblem::Invalid)),
        });
        let screen = render_to_string(&mut app, 80, 24);
        assert!(screen.contains(&i18n::t("tui.error.config_invalid")));
        assert!(screen.contains(&i18n::t("tui.error.guide.config_invalid")));
        assert!(screen.contains(&i18n::t("tui.error.startup_footer")));
        assert!(screen.contains("Ctrl+Q"));
    }

    #[test]
    fn renders_help_overlay_with_endpoint_and_osc_state() {
        let mut app = app_with_bots("Bot A");
        app.help_open = true;
        let screen = render_to_string(&mut app, 80, 24);
        assert!(screen.contains(&i18n::t("tui.help.title")));
        assert!(screen.contains("Ctrl+X"));
        assert!(!screen.contains("unit-test-secret"));
        app.on_key(KeyEvent::new(KeyCode::PageDown, KeyModifiers::NONE));
        let screen = render_to_string(&mut app, 120, 40);
        assert!(screen.contains(&i18n::t("tui.help.title")));
        assert!(screen.contains("http://127.0.0.1:17830"));
        assert!(screen.contains(&i18n::t("tui.help.osc_enabled")));
        assert!(!screen.contains("unit-test-secret"));
    }

    #[test]
    fn help_overlay_dims_the_whole_screen_with_scrim() {
        let mut app = app_with_bots("Bot A");
        app.conversation.timeline = vec![entry(
            1,
            ChatRole::Assistant,
            &"底层会话内容 ".repeat(30),
            false,
        )];
        let palette = super::Look::new(&app).palette;
        app.help_open = true;
        let buffer = render_buffer(&mut app, 80, 24);
        // 帮助框外（左上角/右下角）均为遮罩色，底层会话文本不可见。
        assert_eq!(cell(&buffer, 0, 0).bg, palette.scrim);
        assert_eq!(cell(&buffer, 79, 23).bg, palette.scrim);
        // 帮助框内部为 raised 表面（帮助内容行本身是透明背景，取框内上边框区域验证）。
        assert_eq!(cell(&buffer, 40, 2).bg, palette.surface);
        let screen = render_to_string(&mut app, 80, 24);
        assert!(screen.contains(&i18n::t("tui.help.title")));
        // 底层会话内容不得在帮助框外残留。
        assert!(!screen.contains("底层会话内容"));

        // NO_COLOR：遮罩退回 Reset，不引入颜色。
        app.no_color = true;
        let buffer = render_buffer(&mut app, 80, 24);
        assert_eq!(cell(&buffer, 0, 0).bg, Color::Reset);
        assert_eq!(cell(&buffer, 40, 2).bg, Color::Reset);
    }

    #[test]
    fn no_color_uses_reset_foreground_and_conditional_hints() {
        let mut app = app_with_bots("Bot A");
        app.sidebar_hidden = true;
        app.no_color = true;
        app.connection = ConnectionState::Failed(UiError::Config(ConfigProblem::Invalid));
        let buffer = render_buffer(&mut app, 80, 24);
        for cell in buffer.content() {
            assert_ne!(cell.fg, Color::Red);
            assert_eq!(cell.fg, Color::Reset);
            assert_eq!(cell.bg, Color::Reset);
        }
        let screen = render_to_string(&mut app, 80, 24);
        assert!(screen.contains("Ctrl+R"));
        assert!(screen.contains("F1"));
    }

    #[test]
    fn no_color_resets_all_colors_across_surfaces() {
        let base_app = |no_color: bool| {
            let mut app = app_with_bots("Bot A");
            app.no_color = no_color;
            app
        };
        let assert_all_reset = |app: &mut App, label: &str| {
            let buffer = render_buffer(app, 80, 24);
            for cell in buffer.content() {
                assert_eq!(cell.fg, Color::Reset, "{label}: fg {}", cell.symbol());
                assert_eq!(cell.bg, Color::Reset, "{label}: bg {}", cell.symbol());
            }
        };
        // 普通主界面
        assert_all_reset(&mut base_app(true), "main");
        // 连接失败 + notice
        let mut failed = base_app(true);
        failed.connection = ConnectionState::Failed(UiError::Config(ConfigProblem::Invalid));
        failed.notice = Some(Notice::ConfigMissingFallback);
        assert_all_reset(&mut failed, "failed");
        // 模态弹层
        let mut modal = base_app(true);
        let action = PendingAction::from_value(&serde_json::json!({
            "kind": "secret",
            "actionId": "s-mono",
            "summary": "secret summary",
            "canRespondViaApi": false
        }));
        modal.modal = Some(ModalState::Unavailable {
            action,
            reason: UnavailableReason::Secret,
        });
        assert_all_reset(&mut modal, "modal");
        // 帮助层
        let mut help = base_app(true);
        help.help_open = true;
        assert_all_reset(&mut help, "help");
        // 启动配置错误页
        let mut config_error = App::new(AppInit {
            preferred_bot_id: String::new(),
            config_missing: false,
            redactor: SecretRedactor::none(),
            osc_enabled: false,
            endpoint_display: None,
            config_error: Some(UiError::Config(ConfigProblem::Invalid)),
        });
        config_error.no_color = true;
        assert_all_reset(&mut config_error, "config error");
    }

    fn render_buffer(app: &mut App, width: u16, height: u16) -> ratatui::buffer::Buffer {
        let backend = TestBackend::new(width, height);
        let mut terminal = Terminal::new(backend).expect("terminal");
        terminal.draw(|frame| draw(frame, app)).expect("draw");
        terminal.backend().buffer().clone()
    }

    fn cell(buffer: &ratatui::buffer::Buffer, x: u16, y: u16) -> ratatui::buffer::Cell {
        buffer.cell((x, y)).expect("cell in bounds").clone()
    }

    /// 直接生成会话区行（含缓存失效逻辑），用于断言内容与宽度。
    fn conversation_lines_at(app: &mut App, width: u16) -> Vec<ratatui::text::Line<'static>> {
        let look = super::Look::new(app);
        app.render_cache.prepare(super::CacheKey {
            width,
            mode: look.palette.mode,
            no_color: look.no_color,
        });
        super::conversation_lines(app, &look, width)
    }

    /// 按可见单元格遍历矩形：跳过宽字符右侧被 ratatui 重置的隐藏格。
    fn visible_cells(
        buffer: &ratatui::buffer::Buffer,
        rect: ratatui::layout::Rect,
    ) -> Vec<(u16, u16, ratatui::buffer::Cell)> {
        let mut cells = Vec::new();
        for y in rect.top()..rect.bottom() {
            let mut x = rect.left();
            while x < rect.right() {
                let current = cell(buffer, x, y);
                let width = super::display_width(current.symbol()).max(1) as u16;
                cells.push((x, y, current));
                x = x.saturating_add(width);
            }
        }
        cells
    }

    #[test]
    fn sidebar_and_conversation_have_distinct_non_reset_surfaces() {
        let mut app = app_with_bots("Bot A");
        let buffer = render_buffer(&mut app, 170, 45);
        let layout = super::compute_layout(ratatui::layout::Rect::new(0, 0, 170, 45), &app);
        assert_eq!(layout.sidebar, ratatui::layout::Rect::new(0, 0, 24, 44));
        assert_eq!(
            layout.conversation,
            ratatui::layout::Rect::new(26, 0, 142, 38)
        );
        assert_eq!(layout.status, ratatui::layout::Rect::new(26, 38, 142, 1));
        assert_eq!(layout.prompt, ratatui::layout::Rect::new(26, 39, 142, 5));
        assert_eq!(layout.footer, ratatui::layout::Rect::new(2, 44, 166, 1));
        let palette = super::Look::new(&app).palette;
        assert_eq!(cell(&buffer, 0, 0).bg, palette.surface);
        assert_eq!(cell(&buffer, 24, 20).bg, palette.background);
        assert_ne!(palette.surface, palette.background);
        // 最底行左右边缘均为页面底色，让 Ghostty 等终端的边缘延展色不因侧栏切色露白边。
        assert_eq!(cell(&buffer, 0, 44).bg, palette.background);
        assert_eq!(cell(&buffer, 169, 44).bg, palette.background);
        // 提示框：左边框列用页面底色、正文表面用 raised.high、底边用 ╹▀。
        assert_eq!(cell(&buffer, 26, 40).bg, palette.background);
        assert_eq!(cell(&buffer, 26, 40).fg, palette.accent);
        assert_eq!(cell(&buffer, 28, 40).bg, palette.surface_high);
        assert_eq!(cell(&buffer, 27, 43).symbol(), "▀");
        assert_eq!(cell(&buffer, 27, 43).fg, palette.surface_high);
        assert_eq!(cell(&buffer, 2, 44).bg, palette.surface_high);
        // 侧栏整块只有 raised 与 raised.high 两种背景，绝无 Reset。
        for (x, y, current) in visible_cells(&buffer, layout.sidebar) {
            let bg = current.bg;
            assert!(
                bg == palette.surface || bg == palette.surface_high,
                "sidebar cell ({x},{y}) {:?} bg {bg:?}",
                current.symbol()
            );
        }
        // 对话区只有页面底色与用户消息的 raised 表面。
        for (x, y, current) in visible_cells(&buffer, layout.conversation) {
            let bg = current.bg;
            assert!(
                bg == palette.background || bg == palette.surface,
                "conversation cell ({x},{y}) {:?} bg {bg:?}",
                current.symbol()
            );
        }
    }

    #[test]
    fn selected_sidebar_entry_uses_highlight_background() {
        use std::collections::BTreeSet;
        let mut app = app_with_bots("Bot A");
        let palette = super::Look::new(&app).palette;
        let buffer = render_buffer(&mut app, 170, 45);
        let layout = super::compute_layout(ratatui::layout::Rect::new(0, 0, 170, 45), &app);
        let list_rect = ratatui::layout::Rect::new(
            layout.sidebar.left() + 2,
            layout.sidebar.top() + 5,
            layout.sidebar.width.saturating_sub(4),
            layout.sidebar.height.saturating_sub(10),
        );
        let high_rows = |buffer: &ratatui::buffer::Buffer| {
            visible_cells(buffer, list_rect)
                .into_iter()
                .filter(|(_, _, cell)| cell.bg == palette.surface_high)
                .map(|(_, y, _)| y)
                .collect::<BTreeSet<_>>()
        };
        // 头部 4 行之后是两行高的选中项；第一项（Bot A）被高亮。
        assert_eq!(high_rows(&buffer), BTreeSet::from([5, 6]));
        app.selected_bot = Some(1);
        let buffer = render_buffer(&mut app, 170, 45);
        assert_eq!(high_rows(&buffer), BTreeSet::from([7, 8]));
    }

    #[test]
    fn user_and_assistant_messages_are_visually_distinct() {
        let mut app = app_with_bots("Bot A");
        app.sidebar_hidden = true;
        app.conversation.timeline.push(ChatEntry {
            id: 42,
            role: ChatRole::Assistant,
            text: "好的".to_owned(),
            source: EntrySource::LiveStream,
            streaming: false,
            time: None,
            seq: None,
            history_key: None,
            revision: 1,
        });
        let buffer = render_buffer(&mut app, 80, 24);
        let palette = super::Look::new(&app).palette;
        // 主区左右留白 2 列：首行留 1 行空白（同 opencode 行顶 margin），其后是 raised 用户块。
        let border = cell(&buffer, 2, 1);
        assert_eq!(border.symbol(), "┃");
        assert_eq!(border.fg, palette.accent);
        assert_eq!(border.bg, palette.surface);
        assert_eq!(cell(&buffer, 10, 1).bg, palette.surface);
        let user_text = cell(&buffer, 5, 2);
        assert_eq!(user_text.symbol(), "你");
        assert_eq!(user_text.fg, palette.text_bright);
        assert_eq!(user_text.bg, palette.surface);
        // 空行之后是助手消息：页面底色、左缩进 3 列、无角色标签前缀，底部有 bot 元信息行。
        assert_eq!(cell(&buffer, 5, 5).symbol(), "好");
        assert_eq!(cell(&buffer, 5, 5).fg, palette.text);
        assert_eq!(cell(&buffer, 5, 5).bg, palette.background);
        let meta = cell(&buffer, 5, 6);
        assert_eq!(meta.symbol(), "B");
        assert_eq!(meta.fg, palette.accent);
        assert_eq!(meta.bg, palette.background);
        let screen = render_to_string(&mut app, 80, 24);
        assert!(screen.contains("Bot A · ") || screen.contains(&i18n::t("tui.chat.meta_provider")));
    }

    fn entry(id: u64, role: ChatRole, text: &str, streaming: bool) -> ChatEntry {
        ChatEntry {
            id,
            role,
            text: text.to_owned(),
            source: EntrySource::History,
            streaming,
            time: None,
            seq: Some(id),
            history_key: None,
            revision: 1,
        }
    }

    fn cell_for_symbol(
        buffer: &ratatui::buffer::Buffer,
        symbol: &str,
    ) -> Vec<ratatui::buffer::Cell> {
        buffer
            .content()
            .iter()
            .filter(|cell| cell.symbol() == symbol)
            .cloned()
            .collect()
    }

    #[test]
    fn render_cache_invalidates_on_theme_mode_change() {
        let mut app = app_with_bots("Bot A");
        app.conversation.timeline = vec![entry(1, ChatRole::Assistant, "**粗体**", false)];
        let _ = render_to_string(&mut app, 80, 24);
        assert_eq!(app.render_cache.misses(), 1);
        let _ = render_to_string(&mut app, 80, 24);
        assert_eq!(app.render_cache.hits(), 1);
        // 直接切换缓存键中的明暗模式（等价于 DSH_TUI_THEME 改变），必须整体失效。
        let look = super::Look::new(&app);
        let next_mode = match look.palette.mode {
            super::ThemeMode::Dark => super::ThemeMode::Light,
            super::ThemeMode::Light => super::ThemeMode::Dark,
        };
        app.render_cache.prepare(super::CacheKey {
            width: 80,
            mode: next_mode,
            no_color: look.no_color,
        });
        let lines = super::conversation_lines(&mut app, &look, 80);
        assert!(!lines.is_empty());
        assert_eq!(app.render_cache.misses(), 1);
        assert_eq!(app.render_cache.hits(), 0);
    }

    #[test]
    fn markdown_renders_user_assistant_system_and_error_entries() {
        let mut app = app_with_bots("Bot A");
        app.conversation.timeline = vec![
            entry(1, ChatRole::User, "**加粗** 与 `x = 1`", false),
            entry(
                2,
                ChatRole::Assistant,
                "# 标题\n\n- 列表项\n- [链接](https://example.com)",
                false,
            ),
            entry(3, ChatRole::System, "**系统** 提示", false),
            entry(4, ChatRole::Error, "**错误** 详情", false),
        ];
        let palette = super::Look::new(&app).palette;
        let buffer = render_buffer(&mut app, 80, 24);
        let screen = render_to_string(&mut app, 80, 24);
        // 所有角色都经过 Markdown 渲染：标记符号不再原样显示。
        assert!(!screen.contains("**"), "markdown markers leaked:\n{screen}");
        assert!(
            !screen.contains("`x = 1`"),
            "inline code markers leaked:\n{screen}"
        );
        assert!(screen.contains("加粗"), "{screen}");
        assert!(screen.contains("x = 1"), "{screen}");
        assert!(screen.contains("标题"), "{screen}");
        assert!(screen.contains("• 列表项"), "{screen}");
        assert!(screen.contains("https://example.com"), "{screen}");
        assert!(screen.contains("系统"), "{screen}");
        assert!(screen.contains("错误"), "{screen}");
        // 错误条目正文保留错误语义色。
        let error_cells: Vec<_> = cell_for_symbol(&buffer, "详");
        assert_eq!(error_cells.len(), 1);
        assert_eq!(error_cells[0].fg, palette.error);
        // 用户消息正文保持 raised 表面与非 Reset 文本色。
        let user_cells: Vec<_> = cell_for_symbol(&buffer, "加");
        assert!(!user_cells.is_empty());
        assert_eq!(user_cells[0].fg, palette.text_bright);
        assert_eq!(user_cells[0].bg, palette.surface);
        // 助手列表行中的行内代码使用代码样式（surface_high 背景）。
        let code_cells: Vec<_> = cell_for_symbol(&buffer, "x");
        assert!(!code_cells.is_empty());
        assert_eq!(code_cells[0].fg, palette.text);
        assert_eq!(code_cells[0].bg, palette.surface_high);
    }

    #[test]
    fn render_cache_reuses_entries_and_invalidates_on_text_width_and_palette() {
        let mut app = app_with_bots("Bot A");
        app.conversation.timeline = (0..500)
            .map(|index| {
                entry(
                    10_000 + index,
                    ChatRole::Assistant,
                    &format!("第 {index} 行 **加粗** 与 `code`"),
                    false,
                )
            })
            .collect();
        let _ = render_to_string(&mut app, 80, 24);
        assert_eq!(app.render_cache.misses(), 500);
        assert_eq!(app.render_cache.hits(), 0);
        let _ = render_to_string(&mut app, 80, 24);
        assert_eq!(app.render_cache.hits(), 500);
        assert_eq!(app.render_cache.misses(), 0);

        // 流式条目文本变化时只重渲染它自己。
        app.conversation
            .timeline
            .push(entry(20_000, ChatRole::Assistant, "第一段", true));
        let _ = render_to_string(&mut app, 80, 24);
        assert_eq!(app.render_cache.misses(), 1);
        assert_eq!(app.render_cache.hits(), 500);
        app.conversation
            .timeline
            .last_mut()
            .unwrap()
            .text
            .push_str("续写");
        app.conversation
            .timeline
            .last_mut()
            .unwrap()
            .bump_revision();
        let _ = render_to_string(&mut app, 80, 24);
        assert_eq!(app.render_cache.misses(), 1);
        assert_eq!(app.render_cache.hits(), 500);

        // 流式结束（streaming 标志变化）失效一次，之后命中。
        app.conversation.timeline.last_mut().unwrap().streaming = false;
        let _ = render_to_string(&mut app, 80, 24);
        assert_eq!(app.render_cache.misses(), 1);
        let _ = render_to_string(&mut app, 80, 24);
        assert_eq!(app.render_cache.hits(), 501);

        // 宽度变化使全部条目失效。
        let _ = render_to_string(&mut app, 100, 24);
        assert_eq!(app.render_cache.misses(), 501);
        assert_eq!(app.render_cache.hits(), 0);

        // NO_COLOR 变化使全部条目失效。
        app.no_color = true;
        let _ = render_to_string(&mut app, 100, 24);
        assert_eq!(app.render_cache.misses(), 501);
    }

    #[test]
    fn single_newlines_in_entries_keep_their_own_lines() {
        let mut app = app_with_bots("Bot A");
        app.conversation.timeline = vec![entry(
            1,
            ChatRole::System,
            "第一行系统提示\n第二行系统提示",
            false,
        )];
        let lines = conversation_lines_at(&mut app, 80);
        let first_row = lines
            .iter()
            .position(|line| line.to_string().contains("第一行系统提示"));
        let second_row = lines
            .iter()
            .position(|line| line.to_string().contains("第二行系统提示"));
        let (Some(first_row), Some(second_row)) = (first_row, second_row) else {
            panic!("both lines must render: {lines:?}");
        };
        assert_ne!(first_row, second_row, "soft break must start a new line");
    }

    #[test]
    fn markdown_table_uses_conversation_width_and_draws_box() {
        let mut app = app_with_bots("Bot A");
        app.conversation.timeline = vec![entry(
            1,
            ChatRole::Assistant,
            "| 名称 | 值 |\n| --- | --- |\n| alpha | beta |",
            false,
        )];
        let screen = render_to_string(&mut app, 80, 24);
        assert!(screen.contains("┌"), "{screen}");
        assert!(screen.contains("┬"), "{screen}");
        assert!(screen.contains("│"), "{screen}");
        assert!(screen.contains("└"), "{screen}");
        assert!(screen.contains("alpha"), "{screen}");
        assert!(screen.contains("beta"), "{screen}");
        assert!(!screen.contains("| --- |"), "{screen}");

        // 长单元格：表格跟随会话区宽度换行，行宽不超过面板宽度。
        app.conversation.timeline = vec![entry(
            2,
            ChatRole::Assistant,
            "| 名称 | 描述 |\n| --- | --- |\n| alpha | 一段很长很长的描述文字 beta gamma delta epsilon zeta eta theta |",
            false,
        )];
        let wide = conversation_lines_at(&mut app, 100);
        let narrow = conversation_lines_at(&mut app, 48);
        for (width, lines) in [(100u16, &wide), (48, &narrow)] {
            for line in lines.iter() {
                assert!(
                    line.width() <= usize::from(width),
                    "table line wider than {width}: {:?}",
                    line.to_string()
                );
            }
        }
        assert!(
            narrow.len() > wide.len(),
            "narrow table must wrap into more rows: wide={} narrow={}",
            wide.len(),
            narrow.len()
        );
        let narrow_text = narrow
            .iter()
            .map(|line| line.to_string())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(narrow_text.contains("alpha"), "{narrow_text}");
        assert!(narrow_text.contains("theta"), "{narrow_text}");
    }

    #[test]
    fn markdown_code_block_has_highlight_colors_within_conversation_area() {
        let mut app = app_with_bots("Bot A");
        app.conversation.timeline = vec![entry(
            1,
            ChatRole::Assistant,
            "```rust\nfn main() {\n    let value = 1;\n}\n```",
            false,
        )];
        let palette = super::Look::new(&app).palette;
        let buffer = render_buffer(&mut app, 80, 24);
        let layout = super::compute_layout(ratatui::layout::Rect::new(0, 0, 80, 24), &app);
        let colors: Vec<Color> = visible_cells(&buffer, layout.conversation)
            .into_iter()
            .filter(|(_, _, cell)| cell.symbol() == "f" || cell.symbol() == "n")
            .map(|(_, _, cell)| cell.fg)
            .collect();
        assert!(!colors.is_empty());
        assert!(
            colors
                .iter()
                .any(|color| *color != palette.text && *color != Color::Reset),
            "expected syntect highlight color, got {colors:?}"
        );
        let screen = render_to_string(&mut app, 80, 24);
        assert!(screen.contains("fn main()"), "{screen}");
        assert!(screen.contains("let value = 1;"), "{screen}");
    }

    #[test]
    fn mermaid_fence_renders_as_highlighted_code_in_conversation() {
        let mut app = app_with_bots("Bot A");
        app.conversation.timeline = vec![entry(
            1,
            ChatRole::Assistant,
            "```mermaid\nflowchart LR\n  Start --> Done\n```",
            false,
        )];
        let screen = render_to_string(&mut app, 80, 24);
        assert!(screen.contains("Start"), "{screen}");
        assert!(screen.contains("Done"), "{screen}");
        assert!(screen.contains("flowchart LR"), "{screen}");

        app.conversation.timeline = vec![entry(
            2,
            ChatRole::Assistant,
            "```mermaid\nflowchart LR\n  bogus statement\n  A --> B\n```",
            false,
        )];
        let screen = render_to_string(&mut app, 80, 24);
        assert!(screen.contains("bogus statement"), "{screen}");
    }

    #[test]
    fn streaming_incomplete_markdown_and_mermaid_do_not_panic() {
        let mut app = app_with_bots("Bot A");
        for text in [
            "**未闭合粗体",
            "```rust\nfn main() {",
            "```mermaid\nflowchart LR\n  A --> B",
            "```mermaid\nflowchart LR\n  A -->",
            "```mermaid\nflowchart LR\n  A --> B\n  C((cir",
            "| a | b |\n| --- | --- |\n| 1 |",
            "",
        ] {
            app.conversation.timeline = vec![entry(1, ChatRole::Assistant, text, true)];
            for (width, height) in [(80u16, 24u16), (40, 12), (20, 5), (1, 1)] {
                let _ = render_to_string(&mut app, width, height);
            }
            app.conversation.timeline[0].streaming = false;
            let _ = render_to_string(&mut app, 80, 24);
        }

        let joined = |app: &mut App, text: &str| {
            app.conversation.timeline = vec![entry(1, ChatRole::Assistant, text, true)];
            conversation_lines_at(app, 80)
                .iter()
                .map(|line| line.to_string())
                .collect::<Vec<_>>()
                .join("\n")
        };
        // 流式不完整的 mermaid 代码块按普通高亮代码优雅渲染，永不 panic。
        let prefix = joined(&mut app, "```mermaid\nflowchart LR\n  A --> B\n  C((cir");
        assert!(prefix.contains("flowchart LR"), "{prefix}");
        assert!(prefix.contains("A --> B"), "{prefix}");
        let fallback = joined(&mut app, "```mermaid\nflowchart LR\n  A -->");
        assert!(fallback.contains("flowchart LR"), "{fallback}");
        assert!(fallback.contains("A -->"), "{fallback}");
    }

    #[test]
    fn markdown_still_strips_control_escapes_from_entries() {
        let mut app = app_with_bots("Bot A");
        app.conversation.timeline = vec![entry(
            1,
            ChatRole::Assistant,
            "**ok**\u{1b}[31mRED\u{1b}\u{7} `code`",
            false,
        )];
        let screen = render_to_string(&mut app, 80, 24);
        assert!(screen.contains("ok"), "{screen}");
        assert!(!screen.contains('\u{1b}'));
        assert!(!screen.contains('\u{7}'));
    }

    #[test]
    fn markdown_and_mermaid_render_without_panic_at_small_sizes() {
        let mut app = app_with_bots("Bot A");
        app.conversation.timeline = vec![
            entry(
                1,
                ChatRole::User,
                "# 标题\n\n**粗体** 与 `code`\n\n- 列表",
                false,
            ),
            entry(
                2,
                ChatRole::Assistant,
                "| a | b |\n| --- | --- |\n| 1 | 2 |",
                false,
            ),
            entry(
                3,
                ChatRole::Assistant,
                "```mermaid\nflowchart LR\n  A --> B\n```",
                false,
            ),
        ];
        for (width, height) in [(80u16, 24u16), (40, 12), (20, 5), (1, 1)] {
            let _ = render_to_string(&mut app, width, height);
        }
        app.no_color = true;
        for (width, height) in [(80u16, 24u16), (40, 12), (20, 5), (1, 1)] {
            let _ = render_to_string(&mut app, width, height);
        }
    }

    #[test]
    fn input_placeholder_and_disabled_hint_use_palette() {
        let mut app = app_with_bots("Bot A");
        app.sidebar_hidden = true;
        let palette = super::Look::new(&app).palette;
        // 80×24：conversation 17 行 + status 1 行 + prompt 5 行（y=18..22）+ footer 1 行（y=23 填满末行）。
        let buffer = render_buffer(&mut app, 80, 24);
        let border = cell(&buffer, 2, 18);
        assert_eq!(border.symbol(), "┃");
        assert_eq!(border.fg, palette.accent);
        assert_eq!(border.bg, palette.background);
        assert_eq!(cell(&buffer, 4, 18).bg, palette.surface_high);
        let placeholder = cell(&buffer, 5, 19);
        assert_eq!(placeholder.fg, palette.text_muted);
        assert_eq!(placeholder.bg, palette.surface_high);

        app.connection = ConnectionState::Failed(UiError::Config(ConfigProblem::Invalid));
        let buffer = render_buffer(&mut app, 80, 24);
        let hint = cell(&buffer, 5, 19);
        assert_eq!(hint.fg, palette.warning);
        assert_eq!(hint.bg, palette.surface_high);
    }

    #[test]
    fn renders_required_small_sizes_without_panic_in_all_surfaces() {
        let sizes = [(80u16, 24u16), (40, 12), (20, 5), (1, 1)];
        let mut app = app_with_bots("Bot A");
        for (width, height) in sizes {
            let _ = render_to_string(&mut app, width, height);
        }
        app.help_open = true;
        for (width, height) in sizes {
            let _ = render_to_string(&mut app, width, height);
        }
        app.help_open = false;
        app.no_color = true;
        for (width, height) in sizes {
            let _ = render_to_string(&mut app, width, height);
        }
        let action = PendingAction::from_value(&serde_json::json!({
            "kind": "approval",
            "actionId": "act-small",
            "summary": "允许?",
            "canRespondViaApi": true
        }));
        app.modal = Some(ModalState::Approval {
            action,
            selected: ApprovalChoice::Allow,
            submitting: false,
            error: None,
        });
        for (width, height) in sizes {
            let _ = render_to_string(&mut app, width, height);
        }
    }

    #[test]
    fn help_and_modal_render_without_panicking_at_all_small_sizes() {
        let mut app = app_with_bots("Bot A");
        app.help_open = true;
        for (width, height) in [
            (1u16, 1u16),
            (3, 5),
            (4, 4),
            (4, 7),
            (10, 5),
            (19, 7),
            (20, 8),
            (40, 12),
        ] {
            let _ = render_to_string(&mut app, width, height);
        }
        app.help_open = false;
        let action = PendingAction::from_value(&serde_json::json!({
            "kind": "secret",
            "actionId": "s-1",
            "summary": "secret summary",
            "canRespondViaApi": false
        }));
        app.modal = Some(ModalState::Unavailable {
            action,
            reason: UnavailableReason::Secret,
        });
        for (width, height) in [(4u16, 4u16), (19, 7), (20, 8)] {
            let _ = render_to_string(&mut app, width, height);
        }
    }

    #[test]
    fn sidebar_and_prompt_keep_status_visible_and_sanitize_server_fields() {
        let mut app = app_with_bots("Bot A");
        app.bots[0].display_name = "VeryLongBotNameWithControls\u{1b}[31m\u{202e}Bot".to_owned();
        app.bots[0].summary.id = "bot-id-with-long-prefix\u{7}\u{1b}".to_owned();
        app.bots[0].summary.role = "role-with-controls\u{1b}".to_owned();
        app.notice = Some(Notice::BotNotFound {
            wanted: "unit-test-secret\u{1b}[2J".to_owned(),
        });
        let screen = render_to_string(&mut app, 170, 45);
        assert!(!screen.contains('\u{1b}'));
        assert!(!screen.contains('\u{7}'));
        assert!(!screen.contains('\u{202e}'));
        assert!(!screen.contains("unit-test-secret"));
        let idle = i18n::t("tui.state.idle");
        assert!(
            screen.contains(&idle),
            "selected bot status must remain visible"
        );
        assert!(
            screen.matches(&idle).count() >= 2,
            "sidebar and prompt metadata must both show the selected status"
        );

        let mut secret_endpoint = App::new(AppInit {
            preferred_bot_id: "Bot A".to_owned(),
            config_missing: false,
            redactor: SecretRedactor::new(Some("unit-test-secret".to_owned())),
            osc_enabled: true,
            endpoint_display: Some("http://user:pass@127.0.0.1:17830".to_owned()),
            config_error: None,
        });
        secret_endpoint.on_bridge_event(BridgeEvent::Connection {
            request_id: secret_endpoint.catalog_request_id,
            phase: ConnectionPhase::Connected,
        });
        secret_endpoint.on_bridge_event(BridgeEvent::CatalogLoaded {
            request_id: secret_endpoint.catalog_request_id.unwrap_or(1),
            bots: vec![sample_bot("bot-a", "Bot A", false)],
            health: None,
            error: None,
        });
        let _ = secret_endpoint.drain_osc();
        // 主界面与帮助层：不泄露 userinfo/密码，端点可读。
        let screen = render_to_string(&mut secret_endpoint, 100, 30);
        assert!(!screen.contains("pass"));
        assert!(!screen.contains("user@"));
        assert!(
            screen.contains("http://127.0.0.1:17830"),
            "screen:\n{screen}"
        );
        secret_endpoint.help_open = true;
        let screen = render_to_string(&mut secret_endpoint, 100, 30);
        assert!(!screen.contains("pass"));
        assert!(!screen.contains("user@"));
        assert!(screen.contains("http://127.0.0.1:17830"));
    }

    #[test]
    fn connection_and_history_errors_are_visible_at_bottom_with_long_history() {
        let mut app = app_with_bots("Bot A");
        app.conversation.timeline = (0..60)
            .map(|index| ChatEntry {
                id: 1000 + index,
                role: ChatRole::User,
                text: format!("history line {index}"),
                source: EntrySource::History,
                streaming: false,
                time: None,
                seq: Some(index),
                history_key: None,
                revision: 1,
            })
            .collect();
        app.connection = ConnectionState::Failed(UiError::Api {
            status: Some(500),
            code: None,
            message: Some("connection detail".to_owned()),
        });
        let screen = render_to_string(&mut app, 80, 24);
        assert!(screen.contains(&i18n::t("tui.error.server")));
        assert!(screen.contains("connection detail"));
        assert!(screen.contains(&key_prefix("tui.error.guide.server", 4)));

        app.connection = ConnectionState::Connected;
        app.conversation.history_error = Some(UiError::Api {
            status: Some(500),
            code: None,
            message: Some("history detail".to_owned()),
        });
        let screen = render_to_string(&mut app, 80, 24);
        assert!(screen.contains("history detail"));
        assert!(screen.contains(&i18n::t("tui.hist.retry_hint")));
    }

    #[test]
    fn wrapped_word_layout_reaches_bottom_and_scroll_anchor_stays_stable() {
        let mut app = app_with_bots("Bot A");
        app.conversation.timeline = vec![ChatEntry {
            id: 2000,
            role: ChatRole::Assistant,
            text: "alpha beta gamma delta epsilon zeta eta theta iota kappa lambda".to_owned(),
            source: EntrySource::History,
            streaming: false,
            time: None,
            seq: Some(1),
            history_key: None,
            revision: 1,
        }];
        app.scroll.follow = true;
        let screen = render_to_string(&mut app, 28, 9);
        assert!(
            screen.contains("lambda"),
            "follow mode must render the real wrapped bottom line"
        );

        let mut anchor_app = app_with_bots("Bot A");
        anchor_app.conversation.timeline = (0..20)
            .map(|index| ChatEntry {
                id: 3000 + index,
                role: ChatRole::User,
                text: format!("anchor line {index}"),
                source: EntrySource::History,
                streaming: false,
                time: None,
                seq: Some(index),
                history_key: None,
                revision: 1,
            })
            .collect();
        anchor_app.scroll.follow = true;
        let _ = render_to_string(&mut anchor_app, 40, 9);
        assert!(anchor_app.scroll.max_scroll > 5);
        anchor_app.on_key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE));
        anchor_app.on_key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE));
        anchor_app.on_key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE));
        let _ = render_to_string(&mut anchor_app, 40, 9);
        let offset_before = anchor_app
            .scroll
            .max_scroll
            .saturating_sub(anchor_app.scroll.scroll_back);
        anchor_app.conversation.timeline.push(ChatEntry {
            id: 9999,
            role: ChatRole::Assistant,
            text: "new content\nwith extra wrapped lines that shift the bottom".to_owned(),
            source: EntrySource::LiveStream,
            streaming: false,
            time: None,
            seq: None,
            history_key: None,
            revision: 1,
        });
        let _ = render_to_string(&mut anchor_app, 40, 9);
        let offset_after = anchor_app
            .scroll
            .max_scroll
            .saturating_sub(anchor_app.scroll.scroll_back);
        assert_eq!(
            offset_after, offset_before,
            "new content must not drift the viewport while not following"
        );

        // 顶部前置历史时保持 offset=0 并只按真实换行增量推进 scroll_back。
        anchor_app.scroll.follow = false;
        anchor_app.scroll.scroll_back = anchor_app.scroll.max_scroll;
        let _ = render_to_string(&mut anchor_app, 40, 9);
        let old_max = anchor_app.scroll.max_scroll;
        anchor_app.conversation.timeline.insert(
            0,
            ChatEntry {
                id: 8888,
                role: ChatRole::User,
                text: "prepended first line\nprepended second line\nprepended third line"
                    .to_owned(),
                source: EntrySource::History,
                streaming: false,
                time: None,
                seq: None,
                history_key: None,
                revision: 1,
            },
        );
        let _ = render_to_string(&mut anchor_app, 40, 9);
        assert!(anchor_app.scroll.max_scroll > old_max);
        assert_eq!(
            anchor_app
                .scroll
                .max_scroll
                .saturating_sub(anchor_app.scroll.scroll_back),
            0
        );
    }

    #[test]
    fn modal_height_accounts_for_word_wrapped_summary() {
        let mut app = app_with_bots("Bot A");
        let action = PendingAction::from_value(&serde_json::json!({
            "kind": "secret",
            "actionId": "s-1",
            "summary": "alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu nu xi omicron pi rho sigma tau upsilon",
            "canRespondViaApi": false
        }));
        app.modal = Some(ModalState::Unavailable {
            action,
            reason: UnavailableReason::Secret,
        });
        let screen = render_to_string(&mut app, 50, 14);
        assert!(screen.contains(&i18n::t("tui.modal.external_hint")));
        assert!(screen.contains(&i18n::t("tui.hint.modal_cancel")));
    }

    #[test]
    fn prompt_box_grows_for_multiline_input_with_borders_and_meta() {
        let mut app = app_with_bots("Bot A");
        app.sidebar_hidden = true;
        app.input.set_value("第一行\n第二行");
        let buffer = render_buffer(&mut app, 80, 24);
        let palette = super::Look::new(&app).palette;
        let layout = super::compute_layout(ratatui::layout::Rect::new(0, 0, 80, 24), &app);
        // 两行输入使提示框从 5 行长到 6 行，会话区相应缩一行，页脚紧贴最底行（y=23）。
        assert_eq!(layout.prompt, ratatui::layout::Rect::new(2, 17, 76, 6));
        assert_eq!(layout.footer, ratatui::layout::Rect::new(2, 23, 76, 1));
        assert_eq!(cell(&buffer, 2, 17).symbol(), "┃");
        assert_eq!(cell(&buffer, 2, 21).symbol(), "┃");
        assert_eq!(cell(&buffer, 2, 22).symbol(), "╹");
        assert_eq!(cell(&buffer, 3, 22).symbol(), "▀");
        assert_eq!(cell(&buffer, 5, 18).symbol(), "第");
        assert_eq!(cell(&buffer, 5, 18).fg, palette.text_bright);
        assert_eq!(cell(&buffer, 5, 18).bg, palette.surface_high);
        assert_eq!(cell(&buffer, 5, 19).symbol(), "第");
        assert_eq!(cell(&buffer, 5, 21).symbol(), "B");
        assert_eq!(cell(&buffer, 5, 21).fg, palette.accent);
    }

    #[test]
    fn user_message_wraps_as_full_width_raised_block_with_border() {
        let mut app = app_with_bots("Bot A");
        let text = "这是一段很长很长的用户消息，用来验证自动换行之后每一行都保留左侧 heavy 边框和 raised 表面背景。";
        app.conversation.timeline = vec![entry(1, ChatRole::User, text, false)];
        let lines = conversation_lines_at(&mut app, 30);
        assert!(lines.len() >= 5, "long user text must wrap: {lines:?}");
        for line in lines.iter().filter(|line| !line.to_string().is_empty()) {
            let rendered = line.to_string();
            assert!(rendered.starts_with('┃'), "user block row: {rendered:?}");
            assert_eq!(super::display_width(&rendered), 30, "row: {rendered:?}");
        }
    }

    #[test]
    fn assistant_wrapped_lines_keep_indent_and_meta_line() {
        let mut app = app_with_bots("Bot A");
        app.conversation.timeline = vec![entry(
            1,
            ChatRole::Assistant,
            "alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu nu xi omicron pi",
            false,
        )];
        let lines = conversation_lines_at(&mut app, 30);
        assert!(lines.len() >= 4, "long reply must wrap: {lines:?}");
        for line in lines.iter().filter(|line| !line.to_string().is_empty()) {
            let rendered = line.to_string();
            assert!(
                rendered.starts_with("   "),
                "assistant row indent: {rendered:?}"
            );
            assert!(
                super::display_width(&rendered) <= 30,
                "assistant row width: {rendered:?}"
            );
        }
        let meta = lines.last().expect("meta line").to_string();
        assert!(meta.starts_with("   Bot A · "), "{meta:?}");
        assert!(
            meta.contains(&i18n::t("tui.chat.meta_provider")),
            "{meta:?}"
        );

        app.conversation.timeline = vec![entry(2, ChatRole::Assistant, "", true)];
        let lines = conversation_lines_at(&mut app, 30);
        let non_empty: Vec<_> = lines
            .iter()
            .map(|line| line.to_string())
            .filter(|line| !line.is_empty())
            .collect();
        assert_eq!(non_empty.len(), 1);
        let streaming = non_empty[0].clone();
        assert!(
            streaming.contains(&i18n::t("tui.chat.meta_provider")),
            "{streaming:?}"
        );
        assert!(!streaming.contains(&i18n::t("tui.chat.generating")));
    }

    #[test]
    fn bot_sidebar_docks_left_and_ctrl_b_hides_it() {
        let mut app = app_with_bots("Bot A");
        let screen = render_to_string(&mut app, 170, 45);
        assert!(screen.contains(&i18n::t("tui.bots.main_tag")));
        let buffer = render_buffer(&mut app, 170, 45);
        let palette = super::Look::new(&app).palette;
        assert_eq!(cell(&buffer, 0, 0).bg, palette.surface);

        app.on_key(KeyEvent::new(KeyCode::Char('b'), KeyModifiers::CONTROL));
        assert!(app.sidebar_hidden);
        let buffer = render_buffer(&mut app, 170, 45);
        assert_eq!(cell(&buffer, 0, 20).bg, palette.background);
        let screen = render_to_string(&mut app, 170, 45);
        assert!(!screen.contains(&i18n::t("tui.bots.main_tag")));
    }

    #[test]
    fn bot_sidebar_toggle_button_and_narrow_overlay_work() {
        // 常规宽度（100×30）下默认显示左侧栏，点击侧栏顶部/页脚按钮即可收缩和展开。
        let mut app = app_with_bots("Bot A");
        let _ = render_to_string(&mut app, 100, 30);
        let layout = super::compute_layout(ratatui::layout::Rect::new(0, 0, 100, 30), &app);
        assert_eq!(layout.sidebar.width, 24);
        let toggle_regions: Vec<_> = app
            .hit_regions
            .iter()
            .filter(|region| region.action == ClickAction::ToggleSidebar)
            .map(|region| region.rect)
            .collect();
        assert_eq!(
            toggle_regions.len(),
            2,
            "sidebar header + footer toggle buttons must both be registered"
        );
        // 点击页脚收起按钮 -> 隐藏侧栏占满全宽。
        let footer_btn = toggle_regions[1];
        app.on_mouse(crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
            column: footer_btn.x,
            row: footer_btn.y,
            modifiers: KeyModifiers::NONE,
        });
        assert!(app.sidebar_hidden);
        let _ = render_to_string(&mut app, 100, 30);
        let collapsed_layout =
            super::compute_layout(ratatui::layout::Rect::new(0, 0, 100, 30), &app);
        assert_eq!(collapsed_layout.sidebar.width, 0);
        assert_eq!(collapsed_layout.conversation.width, 96);
        // 再次点击页脚展开按钮 -> 恢复左侧栏。
        let expand_btn = app
            .hit_regions
            .iter()
            .find(|region| region.action == ClickAction::ToggleSidebar)
            .expect("expand button")
            .rect;
        app.on_mouse(crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
            column: expand_btn.x,
            row: expand_btn.y,
            modifiers: KeyModifiers::NONE,
        });
        assert!(!app.sidebar_hidden);

        // 极窄终端（<48 列）退回浮层抽屉，Ctrl+B 呼出、Esc 关闭。
        let _ = render_to_string(&mut app, 40, 24);
        let narrow = super::compute_layout(ratatui::layout::Rect::new(0, 0, 40, 24), &app);
        assert_eq!(narrow.sidebar.width, 0);
        let palette = super::Look::new(&app).palette;
        app.on_key(KeyEvent::new(KeyCode::Char('b'), KeyModifiers::CONTROL));
        assert!(app.sidebar_overlay_open());
        let buffer = render_buffer(&mut app, 40, 24);
        assert_eq!(cell(&buffer, 4, 10).bg, palette.surface);
        assert_eq!(cell(&buffer, 30, 10).bg, palette.scrim);
        app.on_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(!app.sidebar_overlay_open());
    }

    #[test]
    fn workspace_narrow_sidebar_overlay_dims_main_pane_and_esc_closes_it() {
        let mut app = native_app("/tmp/project");
        let _ = render_to_string(&mut app, 80, 24);
        let palette = super::Look::new(&app).palette;
        app.on_key(KeyEvent::new(KeyCode::Char('b'), KeyModifiers::CONTROL));
        assert!(app.sidebar_overlay_open());
        let buffer = render_buffer(&mut app, 80, 24);
        assert_eq!(cell(&buffer, 10, 10).bg, palette.scrim);
        assert_eq!(cell(&buffer, 38, 10).bg, palette.surface);
        let screen = render_to_string(&mut app, 80, 24);
        assert!(screen.contains(&i18n::t("tui.native.sidebar.workspaces")));

        app.on_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(!app.sidebar_overlay_open());
        let buffer = render_buffer(&mut app, 80, 24);
        assert_ne!(cell(&buffer, 10, 10).bg, palette.scrim);
        assert_eq!(cell(&buffer, 38, 10).bg, palette.background);
    }

    fn native_app(dir: &str) -> App {
        let mut app = app_with_bots("Bot A");
        app.enable_workspace_mode(std::path::PathBuf::from(dir), false, None);
        app.on_native_event(NativeEvent::Connection {
            phase: NativeConnectPhase::Connected,
            base_url: Some("http://127.0.0.1:3080".to_owned()),
        });
        app.on_native_event(NativeEvent::Catalog {
            result: Ok(serde_json::json!({
                "default": {"provider": "p", "model": "m"},
                "groups": [{"id": "p", "name": "Provider", "models": [
                    {"id": "m", "name": "Model M"},
                    {"id": "n", "name": "Model N"}
                ]}],
                "failures": []
            })),
        });
        app.on_native_event(NativeEvent::WorkspaceFrame {
            frame: serde_json::json!({
                "type": "baseline",
                "value": {
                    "items": [{"workspaceId": "ws-1", "path": dir, "title": "project", "sessionIds": ["s-2"]}],
                    "archivedSessionIds": [],
                    "pinnedSessionIds": []
                }
            }),
        });
        app.on_native_event(NativeEvent::Sessions {
            result: Ok(serde_json::json!({
                "items": [
                    {"sessionId": "s-2", "running": false, "blank": false, "cwd": dir, "updatedAt": 200,
                     "projections": {"kind": "sequenced", "asOfSeq": 1, "values": {"title": "修复登录", "modelSelection": {"lastUsed": {"provider": "p", "model": "m"}}}}},
                    {"sessionId": "s-1", "running": false, "blank": false, "cwd": "/tmp/other", "updatedAt": 100,
                     "projections": {"kind": "sequenced", "asOfSeq": 1, "values": {"title": "未分类会话"}}}
                ]
            })),
        });
        let _ = app.native.drain_commands();
        app
    }

    fn click_region(app: &mut App, rect: ratatui::layout::Rect) {
        let event = MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: rect.x + rect.width / 2,
            row: rect.y + rect.height / 2,
            modifiers: KeyModifiers::NONE,
        };
        app.on_mouse(event);
    }

    fn find_action(app: &App, predicate: impl Fn(&ClickAction) -> bool) -> ratatui::layout::Rect {
        app.hit_regions
            .iter()
            .rev()
            .find(|region| predicate(&region.action))
            .map(|region| region.rect)
            .expect("expected hit region")
    }

    #[test]
    fn native_home_matches_opencode_layout_with_own_ascii_logo() {
        let mut app = native_app("/tmp/project");
        let screen = render_to_string(&mut app, 120, 40);
        for line in super::NATIVE_HOME_LOGO {
            assert!(
                screen.contains(line.trim()),
                "logo line missing: {line}\n{screen}"
            );
        }
        assert!(screen.contains(&i18n::t("tui.input.home_placeholder")));
        assert!(screen.contains(&i18n::t("tui.mode.workspace")));
        assert!(screen.contains(&i18n::t("tui.mode.chat")));
        assert!(screen.contains(&i18n::t("tui.mode.bot")));
        assert!(screen.contains("Model M"));
        assert!(screen.contains("/tmp/project"));
        assert!(screen.contains("dsh-tui"));
        assert!(screen.contains(env!("CARGO_PKG_VERSION")));
        let buffer = render_buffer(&mut app, 120, 40);
        let palette = super::Look::new(&app).palette;
        assert_eq!(cell(&buffer, 23, 20).symbol(), "┃");
        assert_eq!(cell(&buffer, 23, 20).fg, palette.accent);
        assert_eq!(cell(&buffer, 23, 20).bg, palette.background);
        assert_eq!(cell(&buffer, 24, 20).bg, palette.surface_high);
        assert_eq!(cell(&buffer, 23, 24).symbol(), "╹");
        assert_eq!(cell(&buffer, 24, 24).symbol(), "▀");
        assert!(cell(&buffer, 23, 25).symbol() != " ");
        let toggle_width = (super::display_width(&i18n::t("tui.mode.chat"))
            + super::display_width(&i18n::t("tui.mode.bot"))
            + 5) as u16;
        let mode_rect = find_action(&app, |action| matches!(action, ClickAction::SwitchMode));
        assert_eq!(
            mode_rect,
            ratatui::layout::Rect::new(2, 39, toggle_width, 1)
        );
        assert_eq!(cell(&buffer, 2, 39).bg, palette.surface_high);
        let version = format!("dsh-tui {}", env!("CARGO_PKG_VERSION"));
        let version_x = 120 - super::display_width(&version) as u16 - 2;
        assert_eq!(cell(&buffer, version_x, 39).symbol(), "d");
    }

    #[test]
    fn native_session_view_renders_workspace_sidebar_timeline_and_meta() {
        let mut app = native_app("/tmp/project");
        app.native.open_session("s-2");
        app.on_native_event(NativeEvent::FollowFrame {
            session_id: "s-2".to_owned(),
            frame: serde_json::json!({
                "type": "snapshot",
                "header": {"version": 4, "id": "s-2", "createdAt": 1, "cwd": "/tmp/project", "isSeeded": false},
                "cursor": 2,
                "records": [
                    {"type": "event", "event": {"type": "user/message", "seq": 1, "time": 1, "data": {"id": "u1", "role": "user", "content": [{"type": "text", "text": "你好"}]}}},
                    {"type": "event", "event": {"type": "assistant/message", "seq": 2, "time": 2, "data": {"message": {"content": [{"type": "text", "text": "世界"}]}}}}
                ],
                "hasMore": false,
                "projections": {"asOfSeq": 2, "values": {"title": "修复登录"}}
            }),
        });
        let screen = render_to_string(&mut app, 170, 45);
        assert!(screen.contains("修复登录"));
        assert!(screen.contains("你好"));
        assert!(screen.contains("世界"));
        assert!(screen.contains("Model M"));
        assert!(screen.contains(&i18n::t("tui.mode.workspace")));
        assert!(screen.contains(&i18n::t("tui.native.sidebar.unclassified")));
        let buffer = render_buffer(&mut app, 170, 45);
        let palette = super::Look::new(&app).palette;
        assert_eq!(cell(&buffer, 128, 0).bg, palette.surface);
    }

    #[test]
    fn native_transcript_collapses_system_and_tools_and_click_expands() {
        let mut app = native_app("/tmp/project");
        app.native.open_session("s-2");
        let old_lines = (1..=10)
            .map(|index| format!("old{index}"))
            .collect::<Vec<_>>()
            .join("\n");
        let new_lines = (1..=10)
            .map(|index| format!("new{index}"))
            .collect::<Vec<_>>()
            .join("\n");
        app.on_native_event(NativeEvent::FollowFrame {
            session_id: "s-2".to_owned(),
            frame: serde_json::json!({
                "type": "snapshot",
                "header": {"version": 4, "id": "s-2", "createdAt": 1, "cwd": "/tmp/project", "isSeeded": false},
                "cursor": 9,
                "records": [
                    {"type": "event", "event": {"type": "system/message", "seq": 1, "time": 1, "data": {"turn": 1, "step": 1, "message": {"role": "system", "content": [{"type": "text", "text": "SYS-SECRET-BODY"}], "source": {"kind": "system-prompt"}}}}},
                    {"type": "event", "event": {"type": "user/message", "seq": 2, "time": 2, "data": {"id": "c1", "role": "user", "content": [{"type": "text", "text": "CTX-SECRET-BODY"}], "source": {"kind": "runtime-context", "form": "snapshot"}}}},
                    {"type": "event", "event": {"type": "user/message", "seq": 3, "time": 3, "data": {"id": "u1", "role": "user", "content": [{"type": "text", "text": "HUMAN-QUESTION"}], "source": {"kind": "user"}}}},
                    {"type": "event", "event": {"type": "assistant/message", "seq": 4, "time": 4, "data": {"turn": 1, "step": 1, "message": {"role": "assistant", "content": [{"type": "reasoning", "text": "THINK-SECRET-BODY"}, {"type": "text", "text": "AGENT-REPLY"}]}, "stream": []}}},
                    {"type": "event", "event": {"type": "tool/call", "seq": 5, "time": 5, "data": {"turn": 1, "step": 1, "callId": "tc1", "name": "bash", "arguments": "{\"command\":\"ls\",\"description\":\"List files\"}"}}},
                    {"type": "event", "event": {"type": "tool/result", "seq": 6, "time": 6, "data": {"message": {"role": "tool", "toolCallId": "tc1", "content": [{"type": "text", "text": "TOOL-SECRET-RESULT"}]}, "meta": {"cwd": "/tmp"}}}},
                    {"type": "event", "event": {"type": "tool/call", "seq": 7, "time": 7, "data": {"turn": 1, "step": 1, "callId": "tc2", "name": "edit", "arguments": "{\"file_path\":\"src/lib.rs\"}"}}},
                    {"type": "event", "event": {"type": "tool/result", "seq": 8, "time": 8, "data": {"message": {"role": "tool", "toolCallId": "tc2", "content": [{"type": "text", "text": "Updated"}]}, "meta": {"path": "src/lib.rs", "diffs": [{"path": "src/lib.rs", "oldText": old_lines, "newText": new_lines}]}}}}
                ],
                "hasMore": false,
                "projections": {"asOfSeq": 8, "values": {"title": "折叠"}}
            }),
        });
        let timeline = app.native.timeline.clone();
        let id_of = |predicate: &dyn Fn(&crate::tui::native::NativeEntryMeta) -> bool| {
            timeline
                .iter()
                .find_map(|entry| match app.native.entry_meta.get(&entry.id) {
                    Some(meta) if predicate(meta) => Some(entry.id),
                    _ => None,
                })
                .expect("native entry id")
        };
        let system_id =
            id_of(&|meta| matches!(meta, crate::tui::native::NativeEntryMeta::SystemPrompt));
        let context_id = id_of(&|meta| {
            matches!(
                meta,
                crate::tui::native::NativeEntryMeta::ContextInjection { .. }
            )
        });
        let thinking_id =
            id_of(&|meta| matches!(meta, crate::tui::native::NativeEntryMeta::Thinking));
        let tool_id =
            id_of(&|meta| matches!(meta, crate::tui::native::NativeEntryMeta::ToolCall { .. }));
        let edit_id =
            id_of(&|meta| matches!(meta, crate::tui::native::NativeEntryMeta::CodeEdit { .. }));

        let screen = render_to_string(&mut app, 120, 40);
        assert!(screen.contains("HUMAN-QUESTION"));
        assert!(screen.contains("AGENT-REPLY"));
        for text in [
            i18n::t("tui.native.system_prompt"),
            i18n::t_args(
                "tui.native.context_injection",
                &[("label", "runtime-context")],
            ),
            i18n::t("tui.native.thinking"),
            i18n::t_args("tui.native.tool_run_command", &[("detail", "List files")]),
        ] {
            assert!(
                screen.contains(&text),
                "missing summary {text}:
{screen}"
            );
        }
        for hidden in [
            "SYS-SECRET-BODY",
            "CTX-SECRET-BODY",
            "THINK-SECRET-BODY",
            "TOOL-SECRET-RESULT",
        ] {
            assert!(
                !screen.contains(hidden),
                "collapsed body leaked {hidden}:
{screen}"
            );
        }
        assert!(screen.contains("编辑 src/lib.rs"));
        assert!(screen.contains("-old1"));
        assert!(screen.contains("-old5"));
        assert!(
            !screen.contains("-old6"),
            "code edit must preview at most 5 lines:
{screen}"
        );
        assert!(
            !screen.contains("+new1"),
            "code edit preview should stop before added lines:
{screen}"
        );

        for (id, visible) in [
            (system_id, "SYS-SECRET-BODY"),
            (context_id, "CTX-SECRET-BODY"),
            (thinking_id, "THINK-SECRET-BODY"),
            (tool_id, "TOOL-SECRET-RESULT"),
        ] {
            let region = find_action(
                &app,
                |action| matches!(action, ClickAction::NativeToggleEntry(target) if *target == id),
            );
            click_region(&mut app, region);
            assert!(app.native.expanded_entries.contains(&id));
            let screen = render_to_string(&mut app, 120, 40);
            assert!(
                screen.contains(visible),
                "expanded body missing {visible}:\n{screen}"
            );
        }

        let region = find_action(
            &app,
            |action| matches!(action, ClickAction::NativeToggleEntry(target) if *target == edit_id),
        );
        click_region(&mut app, region);
        assert!(app.native.expanded_entries.contains(&edit_id));
        let screen = render_to_string(&mut app, 120, 40);
        assert!(
            screen.contains("+new10"),
            "expanded code edit tail missing:\n{screen}"
        );
        assert!(
            screen.contains("-old10"),
            "expanded code edit tail missing:\n{screen}"
        );

        let region = find_action(
            &app,
            |action| matches!(action, ClickAction::NativeToggleEntry(target) if *target == edit_id),
        );
        click_region(&mut app, region);
        assert!(!app.native.expanded_entries.contains(&edit_id));
        let screen = render_to_string(&mut app, 120, 40);
        assert!(!screen.contains("+new10"));
        assert!(screen.contains("-old5"));
    }

    #[test]
    fn native_mouse_clicks_toggle_mode_and_choose_modal_rows() {
        let mut app = native_app("/tmp/project");
        let _ = render_to_string(&mut app, 120, 40);
        let mode_rect = find_action(&app, |action| matches!(action, ClickAction::SwitchMode));
        click_region(&mut app, mode_rect);
        assert_eq!(app.mode, ChatMode::Bot);

        let mut app = native_app("/tmp/project");
        app.native.modal = Some(NativeModal::ModelPicker {
            selected: 0,
            query: InputState::new(),
        });
        let _ = render_to_string(&mut app, 80, 24);
        let row = find_action(
            &app,
            |action| matches!(action, ClickAction::ModalChoice(index) if *index == 1),
        );
        click_region(&mut app, row);
        assert_eq!(
            app.native.selected_model.as_ref().unwrap().display_name(),
            "Model N"
        );
        assert!(app.native.modal.is_none());

        app.native.modal = Some(NativeModal::WorkspaceConfirm {
            path: std::path::PathBuf::from("/tmp/new-dir"),
            selected_add: true,
        });
        let _ = render_to_string(&mut app, 80, 24);
        let decline = find_action(&app, |action| {
            matches!(action, ClickAction::ModalAddWorkspace(false))
        });
        click_region(&mut app, decline);
        assert!(app.native.modal.is_none());
        assert!(app.native.active_workspace_id.is_none());

        app.native.modal = Some(NativeModal::Approval {
            client_id: "client-1".to_owned(),
            event_id: "ev-1".to_owned(),
            session_id: "s-1".to_owned(),
            tool_name: "bash".to_owned(),
            reason: Some("需要权限".to_owned()),
            selected: NativeApprovalChoice::AllowOnce,
        });
        let _ = render_to_string(&mut app, 80, 24);
        let reject = find_action(&app, |action| {
            matches!(
                action,
                ClickAction::NativeApprovalChoice(NativeApprovalChoice::Reject)
            )
        });
        click_region(&mut app, reject);
        assert!(app.native.modal.is_none());
        assert!(app
            .native
            .drain_commands()
            .iter()
            .any(|command| matches!(command, crate::tui::native::NativeCommand::AnswerEvents { outcome, .. } if outcome == &serde_json::json!({"kind":"result","value":"rejected"}))));
    }

    #[test]
    fn config_error_footer_mode_chip_returns_to_workspace() {
        let mut app = app_with_bots("Bot A");
        app.mode = ChatMode::Bot;
        app.connection = ConnectionState::ConfigError(crate::tui::error::UiError::Config(
            crate::tui::error::ConfigProblem::Invalid,
        ));
        let screen = render_to_string(&mut app, 80, 24);
        assert!(screen.contains(&i18n::t("tui.mode.bot")));
        let mode_rect = find_action(&app, |action| matches!(action, ClickAction::SwitchMode));
        click_region(&mut app, mode_rect);
        assert_eq!(app.mode, ChatMode::Workspace);
    }

    #[test]
    fn native_mouse_wheel_moves_modal_picker_selection() {
        let mut app = native_app("/tmp/project");
        app.native.modal = Some(NativeModal::ModelPicker {
            selected: 0,
            query: InputState::new(),
        });
        let _ = render_to_string(&mut app, 80, 24);
        app.on_mouse(MouseEvent {
            kind: MouseEventKind::ScrollDown,
            column: 10,
            row: 10,
            modifiers: KeyModifiers::NONE,
        });
        assert!(matches!(
            app.native.modal,
            Some(NativeModal::ModelPicker { selected: 1, .. })
        ));
        app.on_mouse(MouseEvent {
            kind: MouseEventKind::ScrollUp,
            column: 10,
            row: 10,
            modifiers: KeyModifiers::NONE,
        });
        assert!(matches!(
            app.native.modal,
            Some(NativeModal::ModelPicker { selected: 0, .. })
        ));
        app.native.modal = Some(NativeModal::SessionPicker {
            selected: 0,
            query: InputState::new(),
        });
        let _ = render_to_string(&mut app, 80, 24);
        app.on_mouse(MouseEvent {
            kind: MouseEventKind::ScrollDown,
            column: 10,
            row: 10,
            modifiers: KeyModifiers::NONE,
        });
        assert!(matches!(
            app.native.modal,
            Some(NativeModal::SessionPicker { selected: 1, .. })
        ));
    }

    #[test]
    fn native_mouse_prompt_caret_and_wheel_scroll_work() {
        let mut app = native_app("/tmp/project");
        app.native.open_session("s-2");
        app.on_native_event(NativeEvent::FollowFrame {
            session_id: "s-2".to_owned(),
            frame: serde_json::json!({
                "type": "snapshot",
                "header": {"version": 4, "id": "s-2", "createdAt": 1, "cwd": "/tmp/project", "isSeeded": false},
                "cursor": 1,
                "records": [{"type": "event", "event": {"type": "assistant/message", "seq": 1, "time": 1, "data": {"message": {"content": [{"type": "text", "text": "第一行\n第二行\n第三行\n第四行\n第五行\n第六行\n第七行\n第八行\n第九行\n第十行\n第十一行\n第十二行"}]}}}}],
                "hasMore": false,
                "projections": {"asOfSeq": 1, "values": {"title": "修复登录"}}
            }),
        });
        app.native.input.set_value("abcd");
        let _ = render_to_string(&mut app, 80, 24);
        let caret = find_action(&app, |action| {
            matches!(action, ClickAction::PromptCaret { line: 0, .. })
        });
        let event = MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: caret.x + 2,
            row: caret.y,
            modifiers: KeyModifiers::NONE,
        };
        app.on_mouse(event);
        assert_eq!(app.native.input.cursor(), 2);
        let _ = render_to_string(&mut app, 40, 12);
        assert!(app.native.scroll.max_scroll > 0);
        let scroll_event = MouseEvent {
            kind: MouseEventKind::ScrollUp,
            column: 5,
            row: 5,
            modifiers: KeyModifiers::NONE,
        };
        app.on_mouse(scroll_event);
        assert!(!app.native.scroll.follow);
        assert!(app.native.scroll.scroll_back > 0);
    }

    #[test]
    fn native_no_color_resets_all_native_surfaces() {
        let mut app = native_app("/tmp/project");
        app.no_color = true;
        let buffer = render_buffer(&mut app, 120, 40);
        for cell in buffer.content() {
            assert_eq!(cell.fg, Color::Reset);
            assert_eq!(cell.bg, Color::Reset);
        }
        app.native.open_session("s-2");
        let buffer = render_buffer(&mut app, 170, 45);
        for cell in buffer.content() {
            assert_eq!(cell.fg, Color::Reset);
            assert_eq!(cell.bg, Color::Reset);
        }
    }

    #[test]
    fn bot_sidebar_click_selects_bot() {
        let mut app = app_with_bots("Bot A");
        let _ = render_to_string(&mut app, 170, 45);
        let row = find_action(&app, |action| matches!(action, ClickAction::BotSelect(1)));
        click_region(&mut app, row);
        assert_eq!(app.selected_bot, Some(1));
    }

    #[test]
    fn generating_status_is_pinned_above_prompt_and_slash_hints_show() {
        let mut app = native_app("/tmp/project");
        app.native.show_home = false;
        app.native.current_session = Some("s-2".to_owned());
        app.native.running = true;
        app.native.timeline.push(ChatEntry {
            id: 900,
            role: ChatRole::Assistant,
            text: "partial answer".to_owned(),
            source: EntrySource::LiveStream,
            streaming: true,
            time: None,
            seq: None,
            history_key: None,
            revision: 1,
        });
        let screen = render_to_string(&mut app, 80, 24);
        let layout = super::compute_layout(ratatui::layout::Rect::new(0, 0, 80, 24), &app);
        assert_eq!(layout.status.y + 1, layout.prompt.y);
        let status_line = screen
            .lines()
            .nth(layout.status.y as usize)
            .unwrap_or_default();
        assert!(
            status_line.contains(&i18n::t("tui.chat.generating")),
            "{status_line:?}"
        );
        assert!(status_line.contains("Model M"), "{status_line:?}");

        app.native.running = false;
        app.native.timeline.clear();
        app.native.show_home = true;
        app.native.current_session = None;
        app.on_paste("/".to_owned());
        let screen = render_to_string(&mut app, 80, 24);
        assert!(screen.contains("/resume"), "{screen}");
        assert!(screen.contains(&i18n::t("tui.command.resume")));
    }

    #[test]
    fn scroll_down_to_bottom_reengages_follow_for_new_content() {
        let mut app = native_app("/tmp/project");
        app.native.show_home = false;
        app.native.current_session = Some("s-2".to_owned());
        app.native.timeline = (0..20)
            .map(|index| ChatEntry {
                id: index + 1,
                role: ChatRole::User,
                text: format!("anchor {index}"),
                source: EntrySource::History,
                streaming: false,
                time: None,
                seq: Some(index),
                history_key: None,
                revision: 1,
            })
            .collect();
        let _ = render_to_string(&mut app, 40, 12);
        assert!(app.native.scroll.max_scroll > 2);
        app.on_key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE));
        assert!(!app.native.scroll.follow);
        for _ in 0..50 {
            app.on_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        }
        assert!(app.native.scroll.follow);
        app.native.timeline.push(ChatEntry {
            id: 901,
            role: ChatRole::User,
            text: "NEWEST LINE".to_owned(),
            source: EntrySource::LiveUser,
            streaming: false,
            time: None,
            seq: None,
            history_key: None,
            revision: 1,
        });
        let screen = render_to_string(&mut app, 40, 12);
        assert!(screen.contains("NEWEST LINE"), "{screen}");
    }

    #[test]
    fn native_meta_cache_reuses_rows_and_invalidates_on_diff_change() {
        let mut app = native_app("/tmp/project");
        app.native.show_home = false;
        app.native.current_session = Some("s-2".to_owned());
        app.native.timeline_loading = false;
        app.native.timeline = vec![
            ChatEntry {
                id: 8001,
                role: ChatRole::System,
                text: "SYS".to_owned(),
                source: EntrySource::History,
                streaming: false,
                time: None,
                seq: Some(1),
                history_key: None,
                revision: 1,
            },
            ChatEntry {
                id: 8002,
                role: ChatRole::Assistant,
                text: "".to_owned(),
                source: EntrySource::History,
                streaming: false,
                time: None,
                seq: Some(2),
                history_key: None,
                revision: 1,
            },
        ];
        app.native
            .set_entry_meta(8001, NativeEntryMeta::SystemPrompt);
        app.native.set_entry_meta(
            8002,
            NativeEntryMeta::CodeEdit {
                call_id: "c1".to_owned(),
                diffs: vec![NativeDiff {
                    path: "src/a.rs".to_owned(),
                    old_text: Some("old".to_owned()),
                    new_text: Some("new1".to_owned()),
                }],
            },
        );
        let _ = render_to_string(&mut app, 100, 30);
        assert_eq!(app.render_cache.misses(), 2);
        assert_eq!(app.render_cache.hits(), 0);
        let _ = render_to_string(&mut app, 100, 30);
        assert_eq!(app.render_cache.misses(), 0);
        assert_eq!(app.render_cache.hits(), 2);
        app.native.set_entry_meta(
            8002,
            NativeEntryMeta::CodeEdit {
                call_id: "c1".to_owned(),
                diffs: vec![NativeDiff {
                    path: "src/a.rs".to_owned(),
                    old_text: Some("old".to_owned()),
                    new_text: Some("new2".to_owned()),
                }],
            },
        );
        let _ = render_to_string(&mut app, 100, 30);
        assert_eq!(app.render_cache.misses(), 1);
        assert_eq!(app.render_cache.hits(), 1);
    }

    #[test]
    fn completion_popup_palette_toast_leader_and_spinner_render() {
        let mut app = native_app("/tmp/project");
        app.native.show_home = false;
        app.native.current_session = Some("s-2".to_owned());
        app.native.timeline_loading = false;
        app.native.input.set_value("/");
        app.sync_completion();
        let screen = render_to_string(&mut app, 110, 32);
        assert!(screen.contains("/new"), "{screen}");
        assert!(screen.contains(&i18n::t("tui.completion.hint")), "{screen}");
        app.native.input.clear();
        app.sync_completion();

        app.toggle_command_palette();
        let screen = render_to_string(&mut app, 110, 32);
        assert!(screen.contains(&i18n::t("tui.palette.title")), "{screen}");
        assert!(screen.contains("Ctrl+N"), "{screen}");
        assert!(screen.contains(&i18n::t("tui.palette.hint")), "{screen}");
        app.command_palette = None;

        app.set_toast("操作回执");
        app.leader_active = true;
        let screen = render_to_string(&mut app, 110, 32);
        assert!(screen.contains(&i18n::t("tui.leader.active")), "{screen}");
        assert!(screen.contains("操作回执"), "{screen}");

        app.leader_active = false;
        app.native.running = true;
        app.native.run_started_at = Some(std::time::Instant::now());
        app.spin_tick = 0;
        let screen = render_to_string(&mut app, 110, 32);
        assert!(screen.contains('⠋'), "{screen}");
        assert!(screen.contains("Model M"), "{screen}");
        assert!(screen.contains(&i18n::t("tui.chat.generating")), "{screen}");
        assert!(
            screen.contains(&i18n::t_args("tui.effort.meta", &[("effort", "default")])),
            "{screen}"
        );
    }

    #[test]
    fn workspace_notice_renders_once_and_clears_after_turn_end() {
        let mut app = native_app("/tmp/project");
        app.native.show_home = false;
        app.native.current_session = Some("s-2".to_owned());
        app.native.timeline_loading = false;
        app.native.timeline = vec![ChatEntry {
            id: 7001,
            role: ChatRole::Assistant,
            text: "短会话".to_owned(),
            source: EntrySource::History,
            streaming: false,
            time: None,
            seq: Some(1),
            history_key: None,
            revision: 1,
        }];
        let notice = i18n::t("tui.notice.ctrl_c_stop");
        app.native.notice = Some(notice.clone());
        app.native.running = true;
        let screen = render_to_string(&mut app, 120, 35);
        assert_eq!(screen.matches(&notice).count(), 1, "{screen}");
        app.on_native_event(NativeEvent::FollowFrame {
            session_id: "s-2".to_owned(),
            frame: serde_json::json!({"type": "event", "event": {"type": "turn/end"}}),
        });
        assert!(app.native.notice.is_none());
    }

    #[test]
    fn workspace_modal_footer_hint_and_scrim_cover_background() {
        let mut app = native_app("/tmp/project");
        app.native.show_home = false;
        app.native.current_session = Some("s-2".to_owned());
        app.native.timeline_loading = false;
        app.native.timeline = vec![ChatEntry {
            id: 7002,
            role: ChatRole::Assistant,
            text: "底层内容".to_owned(),
            source: EntrySource::History,
            streaming: false,
            time: None,
            seq: Some(1),
            history_key: None,
            revision: 1,
        }];
        app.native.modal = Some(NativeModal::RenameSession {
            session_id: "s-2".to_owned(),
            input: InputState::from_value("新名字"),
        });
        let buffer = render_buffer(&mut app, 120, 35);
        let screen = render_to_string(&mut app, 120, 35);
        let normalize = |text: String| text.replace(" · ", "  ");
        assert!(
            screen.contains(&normalize(i18n::t("tui.hint.modal"))),
            "{screen}"
        );
        assert!(
            !screen.contains(&normalize(i18n::t("tui.hint.normal"))),
            "{screen}"
        );
        let palette = super::Look::new(&app).palette;
        assert_eq!(cell(&buffer, 0, 0).bg, palette.scrim);
    }

    #[test]
    fn native_help_lists_leader_palette_reload_and_workspace_refresh() {
        let app = native_app("/tmp/project");
        let look = super::Look::new(&app);
        let text = super::native_help_lines(&app, &look)
            .iter()
            .map(|line| line.to_string())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(text.contains(&i18n::t("tui.help.key_ctrl_x")), "{text}");
        assert!(text.contains(&i18n::t("tui.help.key_ctrl_p")), "{text}");
        assert!(text.contains(&i18n::t("tui.help.key_ctrl_l")), "{text}");
        assert!(
            text.contains(&i18n::t("tui.help.key_ctrl_r_workspace")),
            "{text}"
        );
        assert!(!text.contains(&i18n::t("tui.help.key_ctrl_r")), "{text}");
        assert_ne!(
            crate::tui::commands::BuiltinCommand::Sessions.shortcut(),
            crate::tui::commands::BuiltinCommand::Resume.shortcut()
        );
        assert_eq!(
            crate::tui::commands::BuiltinCommand::Resume.shortcut(),
            "Ctrl+X l"
        );
    }

    #[test]
    fn narrow_status_and_sidebar_hints_end_with_ellipsis() {
        let mut app = native_app("/tmp/project");
        app.native.show_home = false;
        app.native.current_session = Some("s-2".to_owned());
        app.native.timeline_loading = false;
        app.native.running = true;
        app.native.run_started_at = Some(std::time::Instant::now());
        if let Some(model) = app.native.selected_model.as_mut() {
            model.model_name = "VeryLongModelNameForNarrowTerminalTruncation".to_owned();
        }
        let screen = render_to_string(&mut app, 50, 16);
        assert!(screen.contains('…'), "{screen}");

        let truncated = super::truncate_to_width_ellipsis("abcdef", 4);
        assert_eq!(truncated, "abc…");
        let spans = vec![
            ratatui::text::Span::styled("空闲".to_owned(), ratatui::style::Style::default()),
            ratatui::text::Span::styled(" · ".to_owned(), ratatui::style::Style::default()),
            ratatui::text::Span::styled("bot-main".to_owned(), ratatui::style::Style::default()),
            ratatui::text::Span::styled(
                " · translator".to_owned(),
                ratatui::style::Style::default(),
            ),
        ];
        let clipped = super::clip_spans_ellipsis(spans, 10);
        let text: String = clipped.iter().map(|span| span.content.as_ref()).collect();
        assert!(super::display_width(&text) <= 10);
        assert!(text.ends_with('…'), "{text}");
        assert!(!text.contains("· …"), "{text}");
    }
}
