//! ratatui 绘制层：opencode 风格会话流、侧栏、提示框、页脚与弹层。

use super::app::{
    sanitize_display_text, sanitize_single_line, App, BotRowStatus, ChatEntry, ChatRole,
    ConnectionState, EntryId, ModalState, Notice, UnavailableReason,
};
use super::error::UiError;
use super::input::{cursor_line, display_width, visible_input, wrapped_lines};
use super::markdown;
use super::theme::{self, Palette, ThemeMode};
use crate::i18n;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, Borders, Clear, List, ListItem, ListState, Paragraph, Wrap};
use ratatui::Frame;
use std::collections::HashMap;
use std::convert::TryFrom;

/// 一次绘制内的色板视图：`no_color` 时所有前景/背景统一退回终端默认色。
#[derive(Clone, Copy, Debug)]
struct Look {
    palette: Palette,
    no_color: bool,
}

impl Look {
    fn new(app: &App) -> Self {
        let palette = theme::palette(theme::current_mode());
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

/// 会话条目的 Markdown/Mermaid 渲染缓存。
///
/// 非流式条目只渲染一次；流式条目文本变化时只重渲染它自己。宽度、明暗模式或
/// `NO_COLOR` 变化时整表失效（这些都会改变最终行内容）。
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

struct CachedEntry {
    text: String,
    streaming: bool,
    meta: String,
    lines: Vec<Line<'static>>,
}

impl EntryRenderCache {
    /// 上一帧命中的条目数（测试与诊断用）。
    pub fn hits(&self) -> usize {
        self.hits
    }

    /// 上一帧重新渲染的条目数（测试与诊断用）。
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

    fn get(&mut self, entry: &ChatEntry, text: &str, meta: &str) -> Option<Vec<Line<'static>>> {
        let cached = self.entries.get(&entry.id).filter(|cached| {
            cached.text == text && cached.streaming == entry.streaming && cached.meta == meta
        })?;
        self.hits += 1;
        Some(cached.lines.clone())
    }

    fn insert(&mut self, entry: &ChatEntry, text: &str, meta: &str, lines: Vec<Line<'static>>) {
        self.misses += 1;
        self.entries.insert(
            entry.id,
            CachedEntry {
                text: text.to_owned(),
                streaming: entry.streaming,
                meta: meta.to_owned(),
                lines,
            },
        );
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
    let total_height = area.height;
    let sidebar_docked = app.sidebar_docked() && area.width > 120;
    let sidebar_width = if sidebar_docked {
        42.min(area.width)
    } else {
        0
    };
    let pane_width = area.width.saturating_sub(sidebar_width);
    let sidebar = if sidebar_docked {
        Rect::new(area.x + pane_width, area.y, sidebar_width, area.height)
    } else {
        Rect::new(area.x, area.y, 0, area.height)
    };
    let margin = horizontal_margin(pane_width);
    let content_x = area.x + margin;
    let content_width = pane_width.saturating_sub(margin.saturating_mul(2));
    let footer_height = u16::from(total_height >= 7 && content_width > 0);
    let available = total_height.saturating_sub(footer_height);
    let padding: u16 = if pane_width < 44 { 1 } else { 2 };
    let text_width = content_width
        .saturating_sub(1)
        .saturating_sub(padding.saturating_mul(2))
        .max(1) as usize;
    let textarea_lines = wrapped_lines(app.input.value(), text_width).len().max(1);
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
    let conversation_height = available.saturating_sub(prompt_height);
    let conversation = Rect::new(content_x, area.y, content_width, conversation_height);
    let prompt = Rect::new(
        content_x,
        area.y + conversation_height,
        content_width,
        prompt_height,
    );
    let footer = Rect::new(
        content_x,
        area.y + conversation_height + prompt_height,
        content_width,
        footer_height,
    );
    let overlay_open = app.sidebar_overlay_open() && !sidebar_docked && area.width > 0;
    let overlay_width = if overlay_open { 42.min(area.width) } else { 0 };
    let overlay_sidebar = if overlay_open {
        Rect::new(
            area.x + area.width - overlay_width,
            area.y,
            overlay_width,
            area.height,
        )
    } else {
        Rect::new(area.x, area.y, 0, area.height)
    };
    let overlay_scrim = if overlay_open {
        Rect::new(
            area.x,
            area.y,
            area.width.saturating_sub(overlay_width),
            area.height,
        )
    } else {
        Rect::new(area.x, area.y, 0, area.height)
    };
    Layout {
        sidebar,
        overlay_sidebar,
        overlay_scrim,
        conversation,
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
    let look = Look::new(app);
    if let ConnectionState::ConfigError(error) = &app.connection {
        draw_config_error(frame, area, app, &look, error);
        return;
    }
    // 整屏先铺页面底色，再逐区分层覆盖表面。
    frame
        .buffer_mut()
        .set_style(area, Style::default().bg(look.palette.background));
    let layout = compute_layout(area, app);

    if !layout.sidebar.is_empty() {
        draw_sidebar(frame, layout.sidebar, app, &look);
    }
    if !layout.conversation.is_empty() {
        draw_conversation(frame, layout.conversation, app, &look);
    }
    if !layout.prompt.is_empty() {
        draw_prompt(frame, layout.prompt, app, &look);
    }
    if !layout.footer.is_empty() {
        draw_footer(frame, layout.footer, app, &look);
    }
    if !layout.overlay_sidebar.is_empty() && app.modal.is_none() && !app.help_open {
        if !layout.overlay_scrim.is_empty() {
            draw_scrim(frame, layout.overlay_scrim, &look);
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
fn draw_sidebar(frame: &mut Frame, area: Rect, app: &App, look: &Look) {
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
    let mut header: Vec<Line<'static>> = Vec::new();
    match app.selected_bot() {
        Some(row) => {
            header.push(Line::from(Span::styled(
                truncate_to_width(&display_field(app, &row.display_name), width),
                Style::default()
                    .fg(palette.text_bright)
                    .add_modifier(Modifier::BOLD),
            )));
            let status = app.selected_status();
            header.push(Line::from(Span::styled(
                truncate_to_width(&status_text(app, status), width),
                Style::default().fg(look.status_color(status)),
            )));
        }
        None => header.push(Line::from(Span::styled(
            i18n::t("tui.status.no_bot"),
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
    let footer_height = u16::from(inner.height >= header_height.saturating_add(3));
    let list_height = inner.height.saturating_sub(header_height + footer_height);
    let header_rect = Rect::new(inner.x, inner.y, inner.width, header_height);
    frame.render_widget(
        Paragraph::new(Text::from(header)).style(Style::default().bg(palette.surface)),
        header_rect,
    );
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
                    ListItem::new(vec![Line::from(first), Line::from(second)])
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
                truncate_to_width(&line, width),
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

fn conversation_lines(app: &mut App, look: &Look, width: u16) -> Vec<Line<'static>> {
    let palette = &look.palette;
    let mut lines = Vec::new();
    if app.conversation.history_initial_loading {
        lines.push(Line::from(Span::styled(
            i18n::t("tui.hist.loading"),
            Style::default().fg(palette.warning),
        )));
    }
    if app.conversation.history_earlier_loading {
        lines.push(Line::from(Span::styled(
            i18n::t("tui.hist.loading_earlier"),
            Style::default().fg(palette.warning),
        )));
    }
    if app.selected_bot().is_none() {
        if app.bots.is_empty() {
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
        } else {
            lines.push(Line::from(Span::styled(
                i18n::t("tui.status.no_bot"),
                Style::default().fg(palette.text_muted),
            )));
        }
    }
    let meta_name = app
        .selected_bot()
        .map(|row| display_field(app, &row.display_name))
        .unwrap_or_default();
    let timeline_len = app.conversation.timeline.len();
    for index in 0..timeline_len {
        let cache = &mut app.render_cache;
        let entry = &app.conversation.timeline[index];
        if !entry_lines(entry, look, width, &meta_name, cache, &mut lines) {
            continue;
        }
        if index + 1 < timeline_len {
            lines.push(Line::default());
        }
    }
    app.render_cache.retain_timeline(&app.conversation.timeline);
    if app.conversation.history_loaded
        && app.conversation.timeline.is_empty()
        && !app.conversation.history_initial_loading
        && app.selected_bot().is_some()
    {
        lines.push(Line::from(Span::styled(
            i18n::t("tui.hist.empty"),
            Style::default().fg(palette.text_faint),
        )));
    }
    // 错误块放在时间线末尾：默认跟随底部时也能看到脱敏细节与指引，而不是被滚出可视区。
    if let Some(error) = &app.conversation.history_error {
        if !lines.is_empty() {
            lines.push(Line::default());
        }
        lines.extend(error_lines(app, look, error, palette.error));
        lines.push(Line::from(Span::styled(
            i18n::t("tui.hist.retry_hint"),
            Style::default().fg(palette.text_muted),
        )));
    }
    if let ConnectionState::Failed(error) = &app.connection {
        if !lines.is_empty() {
            lines.push(Line::default());
        }
        lines.extend(error_lines(app, look, error, palette.error));
    }
    if lines.is_empty() {
        lines.push(Line::default());
    }
    lines
}

fn entry_lines(
    entry: &ChatEntry,
    look: &Look,
    width: u16,
    meta_name: &str,
    cache: &mut EntryRenderCache,
    lines: &mut Vec<Line<'static>>,
) -> bool {
    let palette = &look.palette;
    let safe = sanitize_display_text(&entry.text);
    if safe.trim().is_empty() && !entry.streaming {
        return false;
    }
    let has_body = !safe.is_empty();
    let assistant = entry.role == ChatRole::Assistant;
    let meta_key = if assistant { meta_name } else { "" };
    if let Some(rendered) = cache.get(entry, &safe, meta_key) {
        lines.extend(rendered);
        return true;
    }
    let muted_style = Style::default().fg(palette.text_muted);
    let faint_style = Style::default()
        .fg(palette.text_faint)
        .bg(palette.background);
    let mut rendered: Vec<Line<'static>> = Vec::new();
    match entry.role {
        ChatRole::User => {
            let base_style = Style::default().fg(palette.text_bright).bg(palette.surface);
            if width >= 5 {
                let content_width = width - 5; // 左边框 1 + 内边距 2 + 右边距 2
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
                if entry.streaming {
                    spans.push(Span::styled(
                        i18n::t("tui.chat.generating"),
                        Style::default().fg(palette.warning),
                    ));
                } else {
                    spans.push(Span::styled(i18n::t("tui.chat.meta_provider"), muted_style));
                }
                rendered.push(Line::from(clip_spans(spans, width as usize)));
            }
        }
    }
    cache.insert(entry, &safe, meta_key, rendered.clone());
    lines.extend(rendered);
    true
}

fn draw_conversation(frame: &mut Frame, area: Rect, app: &mut App, look: &Look) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let palette = &look.palette;
    let width = area.width;
    let view_height = area.height as usize;
    app.render_cache.prepare(CacheKey {
        width,
        mode: palette.mode,
        no_color: look.no_color,
    });
    let lines = conversation_lines(app, look, width);
    let paragraph = Paragraph::new(Text::from(lines))
        .wrap(Wrap { trim: false })
        .style(Style::default().fg(palette.text).bg(palette.background));
    let total_lines = paragraph.line_count(width);
    let old_max_scroll = app.scroll.max_scroll;
    let max_scroll = total_lines.saturating_sub(view_height);
    if !app.scroll.follow && max_scroll > old_max_scroll {
        // 内容增长（底部追加或顶部前置历史）时保持当前视口锚点，避免 offset 随 max_scroll 漂移。
        app.scroll.scroll_back = app
            .scroll
            .scroll_back
            .saturating_add(max_scroll - old_max_scroll);
    }
    app.scroll.max_scroll = max_scroll;
    app.scroll.viewport_lines = view_height.max(1);
    app.scroll.scroll_back = app.scroll.scroll_back.min(max_scroll);
    let offset = if app.scroll.follow {
        max_scroll
    } else {
        max_scroll.saturating_sub(app.scroll.scroll_back)
    };
    let scroll_u16 = u16::try_from(offset).unwrap_or(u16::MAX);
    frame.render_widget(paragraph.scroll((scroll_u16, 0)), area);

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
fn draw_prompt(frame: &mut Frame, area: Rect, app: &App, look: &Look) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let palette = &look.palette;
    let focused = app.modal.is_none() && !app.help_open && !app.sidebar_overlay_open();
    let boxed = area.height >= 5 && area.width >= 5;
    if !boxed {
        let hint = disabled_input_hint(app);
        let (text, color) = if let Some(hint) = hint {
            (hint, palette.warning)
        } else if app.input.is_blank() {
            (i18n::t("tui.input.placeholder"), palette.text_muted)
        } else {
            (
                sanitize_display_text(app.input.value()),
                palette.text_bright,
            )
        };
        let line = Line::from(Span::styled(
            truncate_to_width(&text, area.width as usize),
            Style::default().fg(color).bg(palette.background),
        ));
        frame.render_widget(
            Paragraph::new(line).style(Style::default().bg(palette.background)),
            area,
        );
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
    if let Some(hint) = disabled_input_hint(app) {
        let line = Line::from(Span::styled(
            truncate_to_width(&hint, text_width),
            Style::default()
                .fg(palette.warning)
                .bg(palette.surface_high),
        ));
        frame.render_widget(
            Paragraph::new(line).style(body_bg),
            Rect::new(text_x, textarea_y, text_width as u16, 1),
        );
    } else if app.input.is_blank() {
        if focused {
            let placeholder = truncate_to_width(&i18n::t("tui.input.placeholder"), text_width);
            frame.render_widget(
                Paragraph::new(Line::from(Span::styled(
                    placeholder,
                    Style::default()
                        .fg(palette.text_muted)
                        .bg(palette.surface_high),
                )))
                .style(body_bg),
                Rect::new(text_x, textarea_y, text_width as u16, 1),
            );
        }
    } else {
        let value = app.input.value();
        let ranges = wrapped_lines(value, text_width);
        let current = cursor_line(value, app.input.cursor(), &ranges);
        let window_start = current.saturating_sub(textarea_rows as usize - 1);
        for row in 0..textarea_rows as usize {
            let line_index = window_start + row;
            let Some(&(start, end)) = ranges.get(line_index) else {
                break;
            };
            let mut spans: Vec<Span<'static>> = Vec::new();
            let text_style = Style::default()
                .fg(palette.text_bright)
                .bg(palette.surface_high);
            if line_index == current && focused {
                let cursor = app.input.cursor().clamp(start, end);
                let before = &value[start..cursor];
                let rest = &value[cursor..end];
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
                let content = &value[start..end];
                if !content.is_empty() {
                    spans.push(Span::styled(content.to_owned(), text_style));
                }
            }
            if spans.is_empty() {
                continue;
            }
            frame.render_widget(
                Paragraph::new(Line::from(spans)).style(body_bg),
                Rect::new(text_x, textarea_y + row as u16, text_width as u16, 1),
            );
        }
    }
    let meta_spans: Vec<Span<'static>> = match app.selected_bot() {
        Some(row) => {
            let status = truncate_to_width(&status_text(app, app.selected_status()), text_width);
            vec![
                Span::styled(
                    truncate_to_width(&display_field(app, &row.display_name), text_width),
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
    frame.render_widget(
        Paragraph::new(Line::from(clip_spans(meta_spans, text_width))).style(body_bg),
        Rect::new(text_x, meta_y, text_width as u16, 1),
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

fn draw_footer(frame: &mut Frame, area: Rect, app: &App, look: &Look) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let palette = &look.palette;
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
    let left_color = if app.connection.is_connected() {
        palette.text_muted
    } else {
        look.connection_color(app)
    };
    let right_spans = clip_spans(hint_spans(&footer_hint(app), palette), area.width as usize);
    let right_width: usize = right_spans.iter().map(Span::width).sum();
    let left_budget = usize::from(area.width).saturating_sub(right_width.saturating_add(2));
    let bg_style = Style::default().bg(palette.background);
    if left_budget > 0 {
        let left_text = truncate_to_width(&left, left_budget);
        let left_rect = Rect::new(area.x, area.y, left_budget as u16, 1);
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

fn draw_modal(frame: &mut Frame, area: Rect, app: &App, look: &Look, modal: &ModalState) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let palette = &look.palette;
    let (title, lines) = modal_content(app, look, modal, area.width);
    let width = if area.width >= 40 {
        ((area.width as u32 * 7 / 10) as u16).clamp(40, area.width)
    } else {
        area.width
    };
    let inner_width = width.saturating_sub(2).max(1);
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
}

fn draw_config_error(frame: &mut Frame, area: Rect, app: &App, look: &Look, error: &UiError) {
    let palette = &look.palette;
    let mut lines = error_lines(app, look, error, palette.error);
    lines.push(Line::default());
    lines.push(Line::from(Span::styled(
        i18n::t("tui.error.startup_footer"),
        Style::default().fg(palette.text_faint),
    )));
    let margin_x = u16::from(area.width >= 12) * 2;
    let inner = Rect::new(
        area.x + margin_x,
        area.y,
        area.width.saturating_sub(margin_x.saturating_mul(2)),
        area.height,
    );
    let paragraph = Paragraph::new(Text::from(lines))
        .wrap(Wrap { trim: false })
        .style(Style::default().fg(palette.text).bg(palette.background));
    frame.render_widget(Clear, area);
    frame
        .buffer_mut()
        .set_style(area, Style::default().bg(palette.background));
    frame.render_widget(paragraph, inner);
}

#[cfg(test)]
mod tests {
    use super::draw;
    use crate::ds_bot::{
        ApprovalChoice, BotSummary, HistoryCursor, HistoryItem, PendingAction, PendingOption,
    };
    use crate::i18n;
    use crate::tui::app::{
        App, AppInit, ChatEntry, ChatRole, ConnectionState, EntrySource, ModalState, Notice,
        UnavailableReason,
    };
    use crate::tui::bridge::{BridgeEvent, ConnectionPhase};
    use crate::tui::error::{ConfigProblem, SecretRedactor, UiError};
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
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
        // 窄终端与 opencode 一致：侧栏隐藏，连接信息在页脚，bot 与状态在提示框元信息行。
        assert!(screen.contains(&i18n::t("tui.conn.connected")));
        assert!(screen.contains("http://127.0.0.1:17830"));
        assert!(screen.contains("Bot A"));
        assert!(screen.contains("你好"));
        assert!(screen.contains(&i18n::t("tui.input.placeholder")));
        assert!(screen.contains("Ctrl+Q"));
        assert!(screen.contains('┃'));
        assert!(screen.contains('╹'));
        assert!(screen.contains('▀'));
        assert!(!screen.contains(&i18n::t("tui.chat.role_user")));
        assert!(!screen.contains(&i18n::t("tui.bots.main_tag")));

        // 宽终端（>120 列）右侧停靠 42 列侧栏，显示机器人列表与 [主] 标签。
        let screen = render_to_string(&mut app, 170, 45);
        assert!(screen.contains(&i18n::t("tui.bots.main_tag")));
        assert!(screen.contains(&i18n::t("tui.state.working")));
        assert!(screen.contains("http://127.0.0.1:17830"));
    }

    #[test]
    fn renders_errors_and_config_missing_notice() {
        let mut app = app_with_bots("Bot A");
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
        assert!(screen.contains("Ctrl+X"));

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
        assert_eq!(layout.sidebar, ratatui::layout::Rect::new(128, 0, 42, 45));
        assert_eq!(
            layout.conversation,
            ratatui::layout::Rect::new(2, 0, 124, 39)
        );
        assert_eq!(layout.prompt, ratatui::layout::Rect::new(2, 39, 124, 5));
        assert_eq!(layout.footer, ratatui::layout::Rect::new(2, 44, 124, 1));
        let palette = super::Look::new(&app).palette;
        assert_eq!(cell(&buffer, 128, 0).bg, palette.surface);
        assert_eq!(cell(&buffer, 125, 20).bg, palette.background);
        assert_ne!(palette.surface, palette.background);
        // 提示框：左边框列用页面底色、正文表面用 raised.high、底边用 ╹▀。
        assert_eq!(cell(&buffer, 2, 40).bg, palette.background);
        assert_eq!(cell(&buffer, 2, 40).fg, palette.accent);
        assert_eq!(cell(&buffer, 4, 40).bg, palette.surface_high);
        assert_eq!(cell(&buffer, 3, 43).symbol(), "▀");
        assert_eq!(cell(&buffer, 3, 43).fg, palette.surface_high);
        assert_eq!(cell(&buffer, 2, 44).bg, palette.background);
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
        app.conversation.timeline.push(ChatEntry {
            id: 42,
            role: ChatRole::Assistant,
            text: "好的".to_owned(),
            source: EntrySource::LiveStream,
            streaming: false,
            time: None,
            seq: None,
            history_key: None,
        });
        let buffer = render_buffer(&mut app, 80, 24);
        let palette = super::Look::new(&app).palette;
        // 主区左右留白 2 列：用户消息是整行 raised 块（顶部留白 + 正文 + 底部留白）。
        let border = cell(&buffer, 2, 0);
        assert_eq!(border.symbol(), "┃");
        assert_eq!(border.fg, palette.accent);
        assert_eq!(border.bg, palette.surface);
        assert_eq!(cell(&buffer, 10, 0).bg, palette.surface);
        let user_text = cell(&buffer, 5, 1);
        assert_eq!(user_text.symbol(), "你");
        assert_eq!(user_text.fg, palette.text_bright);
        assert_eq!(user_text.bg, palette.surface);
        // 空行之后是助手消息：页面底色、左缩进 3 列、无角色标签前缀，底部有 bot 元信息行。
        assert_eq!(cell(&buffer, 5, 4).symbol(), "好");
        assert_eq!(cell(&buffer, 5, 4).fg, palette.text);
        assert_eq!(cell(&buffer, 5, 4).bg, palette.background);
        let meta = cell(&buffer, 5, 5);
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
        // 直接切换缓存键中的明暗模式（等价于 DSH_GLANCE_THEME 改变），必须整体失效。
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
    fn mermaid_fence_renders_diagram_or_falls_back_to_code_in_conversation() {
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
        assert!(!screen.contains("flowchart LR"), "{screen}");
        assert!(!screen.contains("```"), "{screen}");

        app.conversation.timeline = vec![entry(
            2,
            ChatRole::Assistant,
            "```mermaid\nflowchart LR\n  bogus statement\n  A --> B\n```",
            false,
        )];
        let screen = render_to_string(&mut app, 80, 24);
        assert!(screen.contains("```mermaid"), "{screen}");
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
        // 出错语句之后无内容：绘制出错前的前缀图表，而不是回退代码。
        let prefix = joined(&mut app, "```mermaid\nflowchart LR\n  A --> B\n  C((cir");
        assert!(prefix.contains('A') && prefix.contains('B'), "{prefix}");
        assert!(!prefix.contains("((cir"), "{prefix}");
        // 最后一行本身不完整且没有可绘制前缀：回退为代码块。
        let fallback = joined(&mut app, "```mermaid\nflowchart LR\n  A -->");
        assert!(fallback.contains("```mermaid"), "{fallback}");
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
        let palette = super::Look::new(&app).palette;
        // 80×24：conversation 18 行 + prompt 5 行（y=18..22）+ footer 1 行。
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
        assert!(screen.contains("http://127.0.0.1:17830"));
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
        }];
        app.scroll.follow = true;
        let screen = render_to_string(&mut app, 28, 8);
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
            })
            .collect();
        anchor_app.scroll.follow = true;
        let _ = render_to_string(&mut anchor_app, 40, 8);
        assert!(anchor_app.scroll.max_scroll > 5);
        anchor_app.on_key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE));
        anchor_app.on_key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE));
        anchor_app.on_key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE));
        let _ = render_to_string(&mut anchor_app, 40, 8);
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
        });
        let _ = render_to_string(&mut anchor_app, 40, 8);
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
        let _ = render_to_string(&mut anchor_app, 40, 8);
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
            },
        );
        let _ = render_to_string(&mut anchor_app, 40, 8);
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
        app.input.set_value("第一行\n第二行");
        let buffer = render_buffer(&mut app, 80, 24);
        let palette = super::Look::new(&app).palette;
        let layout = super::compute_layout(ratatui::layout::Rect::new(0, 0, 80, 24), &app);
        // 两行输入使提示框从 5 行长到 6 行，会话区相应从 18 行缩到 17 行。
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
        for line in &lines {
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
        for line in &lines {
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
        assert_eq!(lines.len(), 1);
        let streaming = lines[0].to_string();
        assert!(
            streaming.contains(&i18n::t("tui.chat.generating")),
            "{streaming:?}"
        );
    }

    #[test]
    fn sidebar_docks_right_when_wide_and_ctrl_b_hides_it() {
        let mut app = app_with_bots("Bot A");
        let screen = render_to_string(&mut app, 170, 45);
        assert!(screen.contains(&i18n::t("tui.bots.main_tag")));
        let buffer = render_buffer(&mut app, 170, 45);
        let palette = super::Look::new(&app).palette;
        assert_eq!(cell(&buffer, 128, 0).bg, palette.surface);

        app.on_key(KeyEvent::new(KeyCode::Char('b'), KeyModifiers::CONTROL));
        assert!(app.sidebar_hidden);
        let buffer = render_buffer(&mut app, 170, 45);
        assert_eq!(cell(&buffer, 128, 20).bg, palette.background);
        let screen = render_to_string(&mut app, 170, 45);
        assert!(!screen.contains(&i18n::t("tui.bots.main_tag")));
    }

    #[test]
    fn narrow_sidebar_overlay_dims_main_pane_and_esc_closes_it() {
        let mut app = app_with_bots("Bot A");
        let _ = render_to_string(&mut app, 80, 24);
        let palette = super::Look::new(&app).palette;
        app.on_key(KeyEvent::new(KeyCode::Char('b'), KeyModifiers::CONTROL));
        assert!(app.sidebar_overlay_open());
        let buffer = render_buffer(&mut app, 80, 24);
        assert_eq!(cell(&buffer, 10, 10).bg, palette.scrim);
        assert_eq!(cell(&buffer, 38, 10).bg, palette.surface);
        let screen = render_to_string(&mut app, 80, 24);
        assert!(screen.contains(&i18n::t("tui.bots.main_tag")));

        app.on_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(!app.sidebar_overlay_open());
        let buffer = render_buffer(&mut app, 80, 24);
        assert_ne!(cell(&buffer, 10, 10).bg, palette.scrim);
        assert_eq!(cell(&buffer, 38, 10).bg, palette.background);
    }
}
