//! ratatui 绘制层：状态栏、bot 列表、会话、输入、提示、帮助与审批/提问弹层。

use super::app::{
    sanitize_display_text, sanitize_single_line, App, BotRowStatus, ChatEntry, ChatRole,
    ConnectionState, EntryId, ModalState, Notice, UnavailableReason,
};
use super::error::UiError;
use super::input::{display_width, visible_input};
use super::markdown;
use super::theme::{self, Palette, ThemeMode};
use crate::i18n;
use ratatui::layout::{Alignment, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{
    Block, Borders, Clear, List, ListItem, ListState, Padding, Paragraph, Wrap,
};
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

    fn role_color(&self, role: ChatRole) -> Color {
        match role {
            ChatRole::User | ChatRole::Assistant => self.palette.accent,
            ChatRole::System => self.palette.warning,
            ChatRole::Error => self.palette.error,
        }
    }

    fn role_text_color(&self, role: ChatRole) -> Color {
        match role {
            ChatRole::User | ChatRole::Assistant => self.palette.text,
            ChatRole::System => self.palette.text_muted,
            ChatRole::Error => self.palette.error,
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

    fn get(&mut self, entry: &ChatEntry, text: &str) -> Option<Vec<Line<'static>>> {
        let cached = self
            .entries
            .get(&entry.id)
            .filter(|cached| cached.text == text && cached.streaming == entry.streaming)?;
        self.hits += 1;
        Some(cached.lines.clone())
    }

    fn insert(&mut self, entry: &ChatEntry, text: &str, lines: Vec<Line<'static>>) {
        self.misses += 1;
        self.entries.insert(
            entry.id,
            CachedEntry {
                text: text.to_owned(),
                streaming: entry.streaming,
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

/// 侧栏与主对话区的布局矩形；小尺寸下侧栏可能为 0 宽。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Layout {
    status: Rect,
    sidebar: Rect,
    conversation: Rect,
    input: Rect,
    footer: Rect,
}

fn compute_layout(area: Rect) -> Layout {
    let height = area.height;
    let status_height = 1;
    let mut footer_height = u16::from(height >= 5);
    let mut input_height = u16::from(height >= 3);
    let mut main_height = height.saturating_sub(status_height + footer_height + input_height);
    if main_height == 0 && height > status_height {
        main_height = height - status_height;
        input_height = 0;
        footer_height = 0;
    }
    let status_rect = Rect::new(area.x, area.y, area.width, status_height);
    let main_rect = Rect::new(area.x, area.y + status_height, area.width, main_height);
    let input_rect = Rect::new(
        area.x,
        area.y + status_height + main_height,
        area.width,
        input_height,
    );
    let footer_rect = Rect::new(
        area.x,
        area.y + status_height + main_height + input_height,
        area.width,
        footer_height,
    );
    let sidebar_width = match area.width {
        0..=47 => 0,
        48..=59 => 16,
        60..=71 => 20,
        _ => 24,
    }
    .min(main_rect.width.saturating_sub(1));
    let (sidebar_rect, conversation_rect) = if sidebar_width > 0 && main_rect.height > 0 {
        (
            Rect::new(main_rect.x, main_rect.y, sidebar_width, main_rect.height),
            Rect::new(
                main_rect.x + sidebar_width,
                main_rect.y,
                main_rect.width.saturating_sub(sidebar_width),
                main_rect.height,
            ),
        )
    } else {
        (
            Rect::new(main_rect.x, main_rect.y, 0, main_rect.height),
            main_rect,
        )
    };
    Layout {
        status: status_rect,
        sidebar: sidebar_rect,
        conversation: conversation_rect,
        input: input_rect,
        footer: footer_rect,
    }
}

pub fn draw(frame: &mut Frame, app: &mut App) {
    let area = frame.area();
    if area.width == 0 || area.height == 0 {
        return;
    }
    let look = Look::new(app);
    if let ConnectionState::ConfigError(error) = &app.connection {
        draw_config_error(frame, area, app, &look, error);
        return;
    }
    // 整屏先铺页面底色，再逐区分层覆盖表面。
    frame
        .buffer_mut()
        .set_style(area, Style::default().bg(look.palette.background));
    let layout = compute_layout(area);

    draw_status_bar(frame, layout.status, app, &look);
    if !layout.sidebar.is_empty() {
        draw_sidebar(frame, layout.sidebar, app, &look);
    }
    if !layout.conversation.is_empty() {
        draw_conversation(frame, layout.conversation, app, &look);
    }
    if !layout.input.is_empty() {
        draw_input(frame, layout.input, app, &look);
    }
    if !layout.footer.is_empty() {
        draw_footer(frame, layout.footer, app, &look);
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

fn selected_bot_summary(app: &App) -> String {
    match app.selected_bot() {
        Some(row) => {
            let status = status_text(app, app.selected_status());
            let name = display_field(app, &row.display_name);
            i18n::t_args(
                "tui.status.selected_bot",
                &[("name", name.as_str()), ("status", status.as_str())],
            )
        }
        None => i18n::t("tui.status.no_bot"),
    }
}

fn draw_status_bar(frame: &mut Frame, area: Rect, app: &App, look: &Look) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let palette = &look.palette;
    let bar_style = Style::default().bg(palette.surface_max);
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
        None => connection.clone(),
    };
    let bot = selected_bot_summary(app);
    let left_style = Style::default()
        .fg(look.connection_color(app))
        .add_modifier(Modifier::BOLD);
    if area.width >= 60 {
        let left_width = (area.width as u32 * 60 / 100) as u16;
        let left_rect = Rect::new(area.x, area.y, left_width, 1);
        let right_rect = Rect::new(
            area.x + left_width,
            area.y,
            area.width.saturating_sub(left_width),
            1,
        );
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                truncate_to_width(&left, left_rect.width as usize),
                left_style,
            )))
            .style(bar_style),
            left_rect,
        );
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                truncate_to_width(&bot, right_rect.width as usize),
                Style::default()
                    .fg(palette.text)
                    .add_modifier(Modifier::BOLD),
            )))
            .style(bar_style)
            .alignment(Alignment::Right),
            right_rect,
        );
    } else {
        let line = i18n::t_args(
            "tui.status.compact",
            &[("bot", bot.as_str()), ("connection", left.as_str())],
        );
        let line = truncate_to_width(&line, area.width as usize);
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(line, left_style))).style(bar_style),
            area,
        );
    }
}

fn draw_sidebar(frame: &mut Frame, area: Rect, app: &App, look: &Look) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let palette = &look.palette;
    // 侧栏独立表面：整块铺 raised 背景（含内边距），与主对话区背景形成明确区分。
    let block = Block::default()
        .style(Style::default().bg(palette.surface))
        .padding(Padding::new(1, 1, 1, 0));
    let inner = block.inner(area);
    if app.bots.is_empty() {
        frame.render_widget(block, area);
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
        let paragraph = Paragraph::new(Text::from(lines)).wrap(Wrap { trim: false });
        frame.render_widget(paragraph, inner);
        return;
    }
    let items: Vec<ListItem> = app
        .bots
        .iter()
        .enumerate()
        .map(|(index, row)| {
            let status = app.bot_status(index);
            // 第一行：粗体名称 + [主] 标签。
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
            // 第二行：状态优先（语义色），再展示 id/role（次要信息用 muted/faint）。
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
    // 选中项整行使用 raised.high 背景 + 加粗，保留状态本身的语义前景色。
    let selected_style = Style::default()
        .bg(palette.surface_high)
        .add_modifier(Modifier::BOLD);
    let list = List::new(items)
        .block(block)
        .style(Style::default().bg(palette.surface).fg(palette.text))
        .highlight_symbol(Line::from(Span::styled(
            "> ",
            Style::default()
                .fg(palette.accent)
                .add_modifier(Modifier::BOLD),
        )))
        .highlight_style(selected_style);
    frame.render_stateful_widget(list, area, &mut state);
}

fn role_label(role: ChatRole) -> String {
    match role {
        ChatRole::User => i18n::t("tui.chat.role_user"),
        ChatRole::Assistant => i18n::t("tui.chat.role_assistant"),
        ChatRole::System => i18n::t("tui.chat.role_system"),
        ChatRole::Error => i18n::t("tui.chat.role_error"),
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
    let timeline_len = app.conversation.timeline.len();
    for index in 0..timeline_len {
        let cache = &mut app.render_cache;
        let entry = &app.conversation.timeline[index];
        if !entry_lines(entry, look, width, cache, &mut lines) {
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
    cache: &mut EntryRenderCache,
    lines: &mut Vec<Line<'static>>,
) -> bool {
    let palette = &look.palette;
    let safe = sanitize_display_text(&entry.text);
    if safe.trim().is_empty() && !entry.streaming {
        return false;
    }
    let has_body = !safe.is_empty();
    let label = role_label(entry.role);
    let prefix = i18n::t_args("tui.chat.role_prefix", &[("role", label.as_str())]);
    let role_color = look.role_color(entry.role);
    let text_color = look.role_text_color(entry.role);
    let user = entry.role == ChatRole::User;
    // 用户消息：raised 表面 + 左侧 heavy 边框（与 opencode user.rs 一致）；其余消息仅角色着色。
    let user_background = user.then_some(palette.surface);
    let generating = i18n::t("tui.chat.generating");

    let source = if has_body { safe } else { generating.clone() };
    if let Some(rendered) = cache.get(entry, &source) {
        lines.extend(rendered);
        return true;
    }
    let mut rendered: Vec<Line<'static>> = Vec::new();
    let suffix = (entry.streaming && has_body).then_some(generating.as_str());
    let prefix_width = u16::try_from(display_width(&prefix)).unwrap_or(u16::MAX);
    let content_width = width.saturating_sub(2).saturating_sub(prefix_width).max(1);
    let content = markdown::render_lines(
        &source,
        content_width,
        palette,
        Style::default()
            .fg(text_color)
            .bg(user_background.unwrap_or(palette.background)),
        look.no_color,
    );

    let label_style = Style::default().fg(role_color).add_modifier(Modifier::BOLD);
    let border_style = Style::default()
        .fg(palette.accent)
        .add_modifier(Modifier::BOLD);
    let indent_style = Style::default().fg(palette.text_faint);
    let generating_style = Style::default().fg(palette.warning);
    if content.is_empty() {
        // 纯空白 Markdown 不产生任何行：保留标签行（含流式提示），与原纯文本行为一致。
        let mut spans = Vec::new();
        if user {
            spans.push(Span::styled("┃ ", border_style));
        } else {
            spans.push(Span::styled("  ", indent_style));
        }
        spans.push(Span::styled(prefix, label_style));
        if let Some(suffix) = suffix {
            spans.push(Span::styled(format!(" {suffix}"), generating_style));
        }
        rendered.push(Line::from(spans));
        cache.insert(entry, &source, rendered.clone());
        lines.extend(rendered);
        return true;
    }
    let last_index = content.len().saturating_sub(1);
    // 续行按角色标签宽度悬挂缩进，使多行代码块、表格与 Mermaid 图表各行左对齐。
    let hanging = " ".repeat(usize::from(prefix_width));
    for (index, mut line) in content.into_iter().enumerate() {
        let mut spans = Vec::with_capacity(line.spans.len() + 3);
        if user {
            spans.push(Span::styled("┃ ", border_style));
        } else {
            spans.push(Span::styled("  ", indent_style));
        }
        if index == 0 {
            spans.push(Span::styled(prefix.clone(), label_style));
        } else {
            spans.push(Span::styled(hanging.clone(), indent_style));
        }
        spans.append(&mut line.spans);
        if index == last_index {
            if let Some(suffix) = suffix {
                spans.push(Span::styled(format!(" {suffix}"), generating_style));
            }
        }
        rendered.push(Line {
            style: line.style,
            alignment: line.alignment,
            spans,
        });
    }
    cache.insert(entry, &source, rendered.clone());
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

fn draw_input(frame: &mut Frame, area: Rect, app: &App, look: &Look) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let palette = &look.palette;
    let prompt = i18n::t("tui.input.prompt");
    let prompt_width = display_width(&prompt);
    let focused = app.modal.is_none() && !app.help_open;
    let base_style = Style::default().fg(palette.text).bg(palette.surface);
    let mut spans: Vec<Span> = vec![Span::styled(
        prompt,
        Style::default()
            .fg(palette.accent)
            .add_modifier(Modifier::BOLD),
    )];
    if let Some(hint) = disabled_input_hint(app) {
        spans.push(Span::styled(hint, Style::default().fg(palette.warning)));
    } else if app.input.is_blank() && focused {
        spans.push(Span::styled(
            i18n::t("tui.input.placeholder"),
            Style::default().fg(palette.text_faint),
        ));
    } else {
        let remaining = area
            .width
            .saturating_sub(u16::try_from(prompt_width).unwrap_or(u16::MAX))
            as usize;
        let visible = visible_input(app.input.input(), remaining);
        let text_style = Style::default().fg(palette.text);
        spans.push(Span::styled(visible.before, text_style));
        if focused {
            spans.push(Span::styled(
                visible.cursor,
                Style::default()
                    .fg(palette.text)
                    .add_modifier(Modifier::REVERSED),
            ));
        } else {
            spans.push(Span::styled(visible.cursor, text_style));
        }
        spans.push(Span::styled(visible.after, text_style));
        if visible.pad > 0 {
            spans.push(Span::styled(" ".repeat(visible.pad), text_style));
        }
    }
    frame.render_widget(Paragraph::new(Line::from(spans)).style(base_style), area);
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
    let line = Line::from(Span::styled(
        footer_hint(app),
        Style::default().fg(palette.text_faint),
    ));
    frame.render_widget(
        Paragraph::new(line).style(Style::default().bg(palette.background)),
        area,
    );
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
    fn renders_status_sidebar_conversation_input_and_footer_at_80x24() {
        let mut app = app_with_bots("Bot A");
        let screen = render_to_string(&mut app, 80, 24);
        assert!(screen.contains(&i18n::t("tui.conn.connected")));
        assert!(screen.contains("http://127.0.0.1:17830"));
        assert!(screen.contains("Bot A"));
        assert!(screen.contains(&i18n::t("tui.bots.main_tag")));
        assert!(screen.contains(&i18n::t("tui.state.working")));
        assert!(screen.contains(&i18n::t("tui.chat.role_user")));
        assert!(screen.contains("你好"));
        assert!(screen.contains(&i18n::t("tui.input.placeholder")));
        assert!(screen.contains("Ctrl+Q"));
        assert!(screen.contains(&i18n::t("tui.hint.normal")));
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
        assert!(screen.contains(&i18n::t("tui.hint.connection_failed")));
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
        let buffer = render_buffer(&mut app, 80, 24);
        let layout = super::compute_layout(ratatui::layout::Rect::new(0, 0, 80, 24));
        assert_eq!(layout.sidebar, ratatui::layout::Rect::new(0, 1, 24, 21));
        assert_eq!(
            layout.conversation,
            ratatui::layout::Rect::new(24, 1, 56, 21)
        );
        let palette = super::Look::new(&app).palette;
        let sidebar_bg = cell(&buffer, 0, 1).bg;
        let conversation_bg = cell(&buffer, 79, 21).bg;
        assert_eq!(sidebar_bg, palette.surface);
        assert_eq!(conversation_bg, palette.background);
        assert_ne!(sidebar_bg, conversation_bg);
        assert_ne!(sidebar_bg, Color::Reset);
        assert_ne!(conversation_bg, Color::Reset);
        // 状态栏与输入区也使用各自的表面层。
        assert_eq!(cell(&buffer, 79, 0).bg, palette.surface_max);
        assert_eq!(cell(&buffer, 79, 22).bg, palette.surface);
        assert_eq!(cell(&buffer, 79, 23).bg, palette.background);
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
        let mut app = app_with_bots("Bot A");
        let palette = super::Look::new(&app).palette;
        let layout = super::compute_layout(ratatui::layout::Rect::new(0, 0, 80, 24));
        // 顶部 padding 1 行后是选中项（两行），下一项紧随其后（两行）。
        let selected_y = layout.sidebar.top() + 1;
        // 侧栏左右各有 1 列内边距，高亮覆盖内边距之间的整行。
        let selected_band = ratatui::layout::Rect::new(
            layout.sidebar.left() + 1,
            selected_y,
            layout.sidebar.width.saturating_sub(2),
            2,
        );
        let next_band = ratatui::layout::Rect::new(
            layout.sidebar.left() + 1,
            selected_y + 2,
            layout.sidebar.width.saturating_sub(2),
            2,
        );
        let buffer = render_buffer(&mut app, 80, 24);
        for (x, y, current) in visible_cells(&buffer, selected_band) {
            assert_eq!(
                current.bg,
                palette.surface_high,
                "selected cell ({x},{y}) {:?}",
                current.symbol()
            );
        }
        for (x, y, current) in visible_cells(&buffer, next_band) {
            assert_eq!(
                current.bg,
                palette.surface,
                "unselected cell ({x},{y}) {:?}",
                current.symbol()
            );
        }
        // 切换选中项后高亮跟随到第二项。
        app.selected_bot = Some(1);
        let buffer = render_buffer(&mut app, 80, 24);
        for (x, y, current) in visible_cells(&buffer, selected_band) {
            assert_eq!(
                current.bg,
                palette.surface,
                "old selected cell ({x},{y}) {:?}",
                current.symbol()
            );
        }
        for (x, y, current) in visible_cells(&buffer, next_band) {
            assert_eq!(
                current.bg,
                palette.surface_high,
                "new selected cell ({x},{y}) {:?}",
                current.symbol()
            );
        }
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
        // 对话区从 (24, 1) 开始：第 1 行是用户消息（左侧 heavy 边框 + raised 表面）。
        let border = cell(&buffer, 24, 1);
        assert_eq!(border.symbol(), "┃");
        assert_eq!(border.fg, palette.accent);
        assert_eq!(border.bg, palette.surface);
        let user_text = cell(&buffer, 32, 1);
        assert_eq!(user_text.symbol(), "你");
        assert_eq!(user_text.fg, palette.text);
        assert_eq!(user_text.bg, palette.surface);
        // 空行之后是助手消息：页面底色、强调色角色标签、正文用基础文本色。
        let assistant_label = cell(&buffer, 26, 3);
        assert_eq!(assistant_label.symbol(), "助");
        assert_eq!(assistant_label.fg, palette.accent);
        assert_eq!(assistant_label.bg, palette.background);
        let assistant_text = cell(&buffer, 32, 3);
        assert_eq!(assistant_text.symbol(), "好");
        assert_eq!(assistant_text.fg, palette.text);
        assert_eq!(assistant_text.bg, palette.background);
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
        assert_eq!(user_cells[0].fg, palette.text);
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
        let layout = super::compute_layout(ratatui::layout::Rect::new(0, 0, 80, 24));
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
        let buffer = render_buffer(&mut app, 80, 24);
        let prompt = cell(&buffer, 0, 22);
        assert_eq!(prompt.fg, palette.accent);
        assert_eq!(prompt.bg, palette.surface);
        let placeholder = cell(&buffer, 2, 22);
        assert_eq!(placeholder.fg, palette.text_faint);
        assert_eq!(placeholder.bg, palette.surface);

        app.connection = ConnectionState::Failed(UiError::Config(ConfigProblem::Invalid));
        let buffer = render_buffer(&mut app, 80, 24);
        let hint = cell(&buffer, 2, 22);
        assert_eq!(hint.fg, palette.warning);
        assert_eq!(hint.bg, palette.surface);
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
    fn status_bar_and_sidebar_keep_status_visible_and_sanitize_server_fields() {
        let mut app = app_with_bots("Bot A");
        app.bots[0].display_name = "VeryLongBotNameWithControls\u{1b}[31m\u{202e}Bot".to_owned();
        app.bots[0].summary.id = "bot-id-with-long-prefix\u{7}\u{1b}".to_owned();
        app.bots[0].summary.role = "role-with-controls\u{1b}".to_owned();
        app.notice = Some(Notice::BotNotFound {
            wanted: "unit-test-secret\u{1b}[2J".to_owned(),
        });
        let screen = render_to_string(&mut app, 80, 24);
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
            "status bar and sidebar must both show the selected status"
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
        let screen = render_to_string(&mut secret_endpoint, 80, 24);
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
}
