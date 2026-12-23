//! 会话消息的 Markdown 渲染：使用 `tui-markdown 0.3.15`（含 syntect 语法高亮），
//! 并把 `mermaid` fenced code block 交给移植的 [`super::mermaid`] 模块绘制为图表行。

use super::input::display_width;
use super::mermaid::{self, Rendered};
use super::theme::{Palette, ThemeMode};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use tui_markdown::pulldown_cmark::{
    CodeBlockKind, CowStr, Event, Options as ParseOptions, Parser, Tag, TagEnd,
};
use tui_markdown::{AlertKind, BuiltinCodeTheme, Options, StyleSheet};

/// 与 `tui_markdown::from_str_with_options` 一致的解析选项（GFM、表格、数学等）。
fn parse_options() -> ParseOptions {
    let mut options = ParseOptions::empty();
    options.insert(ParseOptions::ENABLE_STRIKETHROUGH);
    options.insert(ParseOptions::ENABLE_TASKLISTS);
    options.insert(ParseOptions::ENABLE_HEADING_ATTRIBUTES);
    options.insert(ParseOptions::ENABLE_YAML_STYLE_METADATA_BLOCKS);
    options.insert(ParseOptions::ENABLE_SUPERSCRIPT);
    options.insert(ParseOptions::ENABLE_SUBSCRIPT);
    options.insert(ParseOptions::ENABLE_MATH);
    options.insert(ParseOptions::ENABLE_FOOTNOTES);
    options.insert(ParseOptions::ENABLE_DEFINITION_LIST);
    options.insert(ParseOptions::ENABLE_GFM);
    options.insert(ParseOptions::ENABLE_TABLES);
    options
}

/// 基于 TUI 语义色板的 `tui-markdown` 样式表。
#[derive(Clone, Copy, Debug)]
pub struct MarkdownStyleSheet {
    palette: Palette,
}

impl MarkdownStyleSheet {
    pub fn new(palette: Palette) -> Self {
        Self { palette }
    }
}

impl StyleSheet for MarkdownStyleSheet {
    fn heading(&self, level: u8) -> Style {
        let accent = self.palette.accent;
        match level {
            1 => Style::new()
                .fg(accent)
                .add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
            2 => Style::new().fg(accent).add_modifier(Modifier::BOLD),
            3 => Style::new()
                .fg(accent)
                .add_modifier(Modifier::BOLD | Modifier::ITALIC),
            _ => Style::new().fg(accent).add_modifier(Modifier::ITALIC),
        }
    }

    fn code(&self) -> Style {
        Style::new()
            .fg(self.palette.text)
            .bg(self.palette.surface_high)
    }

    fn link(&self) -> Style {
        Style::new()
            .fg(self.palette.accent)
            .add_modifier(Modifier::UNDERLINED)
    }

    fn blockquote(&self) -> Style {
        Style::new().fg(self.palette.text_muted)
    }

    fn heading_meta(&self) -> Style {
        Style::new()
            .fg(self.palette.text_faint)
            .add_modifier(Modifier::DIM)
    }

    fn metadata_block(&self) -> Style {
        Style::new().fg(self.palette.text_faint)
    }

    /// 标题不显示 `#` 标记：层级已由样式（加粗/下划线/斜体）表达。
    fn heading_marker(&self, _level: u8) -> &str {
        ""
    }

    fn html(&self) -> Style {
        Style::new().fg(self.palette.text_faint)
    }

    fn math_inline(&self) -> Style {
        Style::new()
            .fg(self.palette.warning)
            .add_modifier(Modifier::ITALIC)
    }

    fn math_display(&self) -> Style {
        Style::new().fg(self.palette.warning)
    }

    fn footnote_ref(&self) -> Style {
        Style::new()
            .fg(self.palette.text_faint)
            .add_modifier(Modifier::ITALIC)
    }

    fn footnote_def(&self) -> Style {
        Style::new().fg(self.palette.text_muted)
    }

    fn definition_term(&self) -> Style {
        Style::new()
            .fg(self.palette.text)
            .add_modifier(Modifier::BOLD)
    }

    fn definition_description(&self) -> Style {
        Style::new()
    }

    fn alert(&self, kind: AlertKind) -> Style {
        let color = match kind {
            AlertKind::Note => self.palette.accent,
            AlertKind::Tip => self.palette.success,
            AlertKind::Important | AlertKind::Warning => self.palette.warning,
            AlertKind::Caution => self.palette.error,
        };
        Style::new().fg(color)
    }

    fn table_header(&self) -> Style {
        Style::new()
            .fg(self.palette.accent)
            .add_modifier(Modifier::BOLD)
    }

    fn table_cell(&self) -> Style {
        Style::new()
    }

    fn table_border(&self) -> Style {
        Style::new().fg(self.palette.border)
    }

    fn list_marker(&self) -> Style {
        Style::new().fg(self.palette.accent)
    }

    fn image_alt(&self) -> Style {
        Style::new()
            .fg(self.palette.text_faint)
            .add_modifier(Modifier::ITALIC)
    }
}

/// 把一行消息 Markdown 渲染为终端行。
///
/// - `width`：正文可用显示列宽（不含行首 2 列边框/缩进），同时作为表格与 Mermaid 的布局宽度；
/// - `palette`：当前主题色板（`NO_COLOR` 下已全部退化为 `Reset`）；
/// - `role_style`：角色基础样式（用户/助手/系统/错误的前景色与用户消息的 raised 背景），
///   Markdown 自身显式设置的样式会覆盖它；
/// - `no_color`：为真时把所有前景/背景（含 syntect 高亮色）统一压成 `Reset`。
pub fn render_lines(
    source: &str,
    width: u16,
    palette: &Palette,
    role_style: Style,
    no_color: bool,
) -> Vec<Line<'static>> {
    let content_width = width.max(1);
    let styles = MarkdownStyleSheet::new(*palette);
    let options = Options::new(styles)
        .table_width(content_width)
        .code_theme(code_theme(palette.mode));
    let mut lines: Vec<Line<'static>> = Vec::new();
    let mut segment: Vec<Event<'_>> = Vec::new();
    let mut events = Parser::new_ext(source, parse_options());
    // 只有顶层 mermaid fence 才交给图表模块；嵌在列表/引用里的保持普通代码块，
    // 这样切分出的 Markdown 事件段仍是平衡的（`render_events` 要求配对标签）。
    let mut depth = 0usize;
    while let Some(event) = events.next() {
        match &event {
            Event::Start(_) => depth += 1,
            Event::End(_) => depth = depth.saturating_sub(1),
            _ => {}
        }
        match event {
            // 单个换行保留为换行：系统/错误消息与逐行文本不再被折叠成一行。
            Event::SoftBreak => segment.push(Event::HardBreak),
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info)))
                if depth == 1 && is_mermaid(&info) =>
            {
                flush_segment(&mut segment, &options, &mut lines);
                let code = collect_code(&mut events);
                match mermaid_lines(&code, content_width, palette) {
                    Some(diagram) => {
                        push_gap(&mut lines);
                        lines.extend(diagram);
                    }
                    None => {
                        // 无法绘制（语法错误且没有可用前缀）时回退为普通代码块。
                        push_gap(&mut lines);
                        let fallback = code_block_events(info, code);
                        lines.extend(
                            options
                                .render_events(fallback)
                                .lines
                                .into_iter()
                                .map(owned_line),
                        );
                    }
                }
                depth = depth.saturating_sub(1);
            }
            other => segment.push(other),
        }
    }
    flush_segment(&mut segment, &options, &mut lines);
    lines
        .into_iter()
        .map(|line| {
            let line = Line {
                style: role_style.patch(line.style),
                alignment: line.alignment,
                spans: line.spans,
            };
            if no_color {
                without_color(line)
            } else {
                line
            }
        })
        .collect()
}

fn code_theme(mode: ThemeMode) -> BuiltinCodeTheme {
    match mode {
        ThemeMode::Dark => BuiltinCodeTheme::Base16OceanDark,
        ThemeMode::Light => BuiltinCodeTheme::Base16OceanLight,
    }
}

/// 仅当 fenced 信息串的第一个词为 `mermaid`（忽略大小写）时视为 Mermaid 图表。
fn is_mermaid(info: &str) -> bool {
    info.split_whitespace()
        .next()
        .is_some_and(|word| word.eq_ignore_ascii_case("mermaid"))
}

fn collect_code<'a>(events: &mut impl Iterator<Item = Event<'a>>) -> String {
    let mut code = String::new();
    for event in events {
        match event {
            Event::Text(text) => code.push_str(&text),
            Event::End(TagEnd::CodeBlock) => break,
            _ => {}
        }
    }
    code
}

fn code_block_events(info: CowStr<'_>, code: String) -> Vec<Event<'static>> {
    vec![
        Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info.into_static()))),
        Event::Text(CowStr::from(code)),
        Event::End(TagEnd::CodeBlock),
    ]
}

fn flush_segment(
    segment: &mut Vec<Event<'_>>,
    options: &Options<MarkdownStyleSheet>,
    lines: &mut Vec<Line<'static>>,
) {
    if segment.is_empty() {
        return;
    }
    let rendered = options.render_events(segment.drain(..));
    if !rendered.lines.is_empty() {
        push_gap(lines);
        lines.extend(
            rendered
                .lines
                .into_iter()
                .map(owned_line)
                .map(restyle_unordered_marker),
        );
    }
}

/// 无序列表的 `- ` 标记换成 `• `：`tui-markdown` 没有为该符号提供样式钩子。
///
/// 只改写行首那个内容恰为「若干空格 + `- `」且未带样式的 span，代码块与正文里的
/// `- ` 不会被误伤。
fn restyle_unordered_marker(mut line: Line<'static>) -> Line<'static> {
    // 列表标记行后面一定跟着条目内容；代码块里的 `- ` 是唯一 span，借此区分。
    if line.spans.len() < 2 {
        return line;
    }
    // 找出所有「若干空格 + `- `」且样式为默认值的 span：顶层列表在第一个 span，
    // 嵌套列表/引用内列表的标记可能在后续 span（前面是缩进或 `>` 前缀）。
    for span in &mut line.spans {
        if span.style != Style::default() {
            continue;
        }
        let Some(indent) = span.content.strip_suffix("- ") else {
            continue;
        };
        if indent.chars().any(|character| character != ' ') {
            continue;
        }
        span.content = format!("{indent}• ").into();
        break;
    }
    line
}

fn push_gap(lines: &mut Vec<Line<'static>>) {
    if !lines.is_empty() && !lines.last().is_some_and(|line| line.width() == 0) {
        lines.push(Line::default());
    }
}

fn owned_line(line: Line<'_>) -> Line<'static> {
    Line {
        style: line.style,
        alignment: line.alignment,
        spans: line
            .spans
            .into_iter()
            .map(|span| Span::styled(span.content.into_owned(), span.style))
            .collect(),
    }
}

/// 把 Mermaid 源码渲染为图表行；`Rendered::Syntax` 有可用 prefix 时绘制前缀。
/// 返回 `None` 表示应回退为代码块。
fn mermaid_lines(source: &str, width: u16, palette: &Palette) -> Option<Vec<Line<'static>>> {
    let mermaid_palette = mermaid::palette::from_theme_palette(palette);
    let diagram = match mermaid::render(source, width, &mermaid_palette) {
        Rendered::Diagram(diagram) => diagram,
        Rendered::Syntax {
            prefix: Some(diagram),
            ..
        } => diagram,
        Rendered::Code | Rendered::Syntax { prefix: None, .. } => return None,
    };
    if diagram.lines.is_empty() {
        return None;
    }
    let base = mermaid::palette::to_rgba(palette.background);
    let lines = diagram
        .lines
        .iter()
        .map(|runs| {
            let spans: Vec<Span<'static>> = runs
                .iter()
                .map(|run| Span::styled(run.text.clone(), run_style(run, base)))
                .collect();
            clip_line(Line::from(spans), usize::from(width))
        })
        .collect();
    Some(lines)
}

fn run_style(run: &mermaid::Run, base: mermaid::Rgba) -> Style {
    let mut style = Style::default();
    if let Some(fg) = run.fg.filter(|fg| fg.a != 0) {
        style = style.fg(Color::Rgb(fg.r, fg.g, fg.b));
    }
    if let Some(bg) = run.bg.filter(|bg| bg.a != 0) {
        let color = if bg.a == 255 {
            Color::Rgb(bg.r, bg.g, bg.b)
        } else {
            // 半透明背景（如 label_background）按 alpha 叠加到页面底色上。
            let mixed = mermaid::core::color::blend(base, bg, f64::from(bg.a) / 255.0);
            Color::Rgb(mixed.r, mixed.g, mixed.b)
        };
        style = style.bg(color);
    }
    if run.attributes & mermaid::flowchart::drawing::bold() != 0 {
        style = style.add_modifier(Modifier::BOLD);
    }
    if run.attributes & mermaid::flowchart::drawing::italic() != 0 {
        style = style.add_modifier(Modifier::ITALIC);
    }
    style
}

/// 裁剪一行到最大显示列宽，保证 Mermaid 图表行不超过可见会话区宽度。
fn clip_line(line: Line<'static>, max_width: usize) -> Line<'static> {
    let mut used = 0usize;
    let mut spans = Vec::new();
    for span in line.spans {
        let mut content = String::new();
        for character in span.content.chars() {
            let mut buffer = [0u8; 4];
            let cells = display_width(character.encode_utf8(&mut buffer));
            if used + cells > max_width {
                break;
            }
            used += cells;
            content.push(character);
        }
        if !content.is_empty() {
            spans.push(Span::styled(content, span.style));
        }
        if used >= max_width {
            break;
        }
    }
    Line {
        style: line.style,
        alignment: line.alignment,
        spans,
    }
}

/// `NO_COLOR` 降级：前景与背景统一退化为终端默认色，保留加粗/斜体/下划线等修饰。
fn without_color(line: Line<'static>) -> Line<'static> {
    let reset = |style: Style| style.fg(Color::Reset).bg(Color::Reset);
    Line {
        style: reset(line.style),
        alignment: line.alignment,
        spans: line
            .spans
            .into_iter()
            .map(|span| Span::styled(span.content, reset(span.style)))
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::theme::{self, Palette, DARK, LIGHT};

    fn palette() -> Palette {
        theme::palette(ThemeMode::Dark)
    }

    fn render(source: &str, width: u16) -> Vec<Line<'static>> {
        render_lines(source, width, &palette(), Style::default(), false)
    }

    fn text(lines: &[Line<'_>]) -> String {
        lines
            .iter()
            .map(|line| line.to_string())
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn renders_heading_bold_list_link_and_inline_code_with_palette_styles() {
        let lines = render(
            "# 标题\n\n**粗体** 与 `code`\n\n- 第一项\n- `第二项`\n\n[示例](https://example.com)",
            60,
        );
        let plain = text(&lines);
        // 标题与无序列表标记被消费：不原样显示 `# ` / `- `。
        assert!(plain.contains("标题"));
        assert!(!plain.contains("# "));
        assert!(plain.contains("粗体"));
        assert!(!plain.contains("**"));
        assert!(plain.contains("• 第一项"));
        assert!(!plain.contains("- 第一项"));
        assert!(plain.contains("示例"));
        assert!(plain.contains("https://example.com"));

        let p = palette();
        // 标题：accent + BOLD + UNDERLINED。
        let heading = &lines[0];
        assert_eq!(heading.style.fg, Some(p.accent));
        assert!(heading.style.add_modifier.contains(Modifier::BOLD));
        assert!(heading.style.add_modifier.contains(Modifier::UNDERLINED));

        let all_spans: Vec<&Span<'_>> = lines.iter().flat_map(|line| line.spans.iter()).collect();
        // 粗体 span：带 BOLD 修饰。
        assert!(
            all_spans
                .iter()
                .any(|span| span.content == "粗体"
                    && span.style.add_modifier.contains(Modifier::BOLD))
        );
        // 行内代码：text 前景 + surface_high 背景。
        let code_spans: Vec<_> = all_spans
            .iter()
            .filter(|span| span.style.bg == Some(p.surface_high))
            .collect();
        assert_eq!(code_spans.len(), 2, "inline code spans: {code_spans:?}");
        assert!(code_spans.iter().all(|span| span.style.fg == Some(p.text)));
        // 链接：accent + UNDERLINED。
        assert!(all_spans.iter().any(|span| span.content == "示例"
            && span.style.fg == Some(p.accent)
            && span.style.add_modifier.contains(Modifier::UNDERLINED)));
    }

    #[test]
    fn renders_table_with_box_drawing_width_and_styles() {
        let lines = render("| 名称 | 值 |\n| --- | --- |\n| alpha | beta |", 40);
        let plain = text(&lines);
        assert!(plain.contains("┌"));
        assert!(plain.contains("┬"));
        assert!(plain.contains("│"));
        assert!(plain.contains("└"));
        assert!(plain.contains("alpha"));
        assert!(plain.contains("beta"));
        assert!(!plain.contains("| --- |"));
        let p = palette();
        let border_span = lines[0]
            .spans
            .iter()
            .find(|span| span.content.contains('┌'))
            .expect("border span");
        assert_eq!(border_span.style.fg, Some(p.border));
        assert!(lines.iter().any(|line| line.width() <= 40));
    }

    #[test]
    fn renders_fenced_code_with_syntax_highlight_colors() {
        let lines = render("```rust\nfn main() {\n    let value = 1;\n}\n```", 60);
        let plain = text(&lines);
        assert!(plain.contains("fn main()"));
        let colors: Vec<Color> = lines
            .iter()
            .flat_map(|line| line.spans.iter())
            .filter_map(|span| span.style.fg)
            .collect();
        assert!(
            colors
                .iter()
                .any(|color| *color != Color::Reset && *color != palette().text),
            "syntect must produce distinct highlight colors: {colors:?}"
        );
    }

    #[test]
    fn renders_mermaid_flowchart_as_colored_diagram_lines() {
        let source = "```mermaid\nflowchart LR\n  A[开始] --> B[结束]\n```";
        let lines = render(source, 60);
        let plain = text(&lines);
        assert!(plain.contains("开始"), "{plain}");
        assert!(plain.contains("结束"), "{plain}");
        assert!(!plain.contains("flowchart LR"), "{plain}");
        let colors: Vec<Color> = lines
            .iter()
            .flat_map(|line| line.spans.iter())
            .filter_map(|span| span.style.fg)
            .collect();
        assert!(
            colors
                .iter()
                .any(|color| *color != Color::Reset && *color != palette().text),
            "mermaid diagram must carry palette colors: {colors:?}"
        );
        for line in &lines {
            assert!(line.width() <= 60);
        }
    }

    #[test]
    fn invalid_mermaid_falls_back_to_code_block_without_panicking() {
        let source = "```mermaid\nflowchart LR\n  bogus statement\n  A --> B\n```";
        let lines = render(source, 60);
        let plain = text(&lines);
        assert!(plain.contains("```mermaid"), "{plain}");
        assert!(plain.contains("bogus statement"), "{plain}");
    }

    #[test]
    fn incomplete_mermaid_draws_prefix_or_code_without_panicking() {
        for source in [
            "```mermaid\nflowchart LR\n  A --> B\n  C((cir",
            "```mermaid\nflowchart LR\n  A -->",
            "```mermaid\n",
            "```mermaid",
        ] {
            let lines = render(source, 40);
            assert!(!lines.is_empty(), "{source}");
        }
        let partial = render("```mermaid\nflowchart LR\n  A --> B\n  C((cir", 60);
        let plain = text(&partial);
        assert!(plain.contains('A'), "{plain}");
        assert!(plain.contains('B'), "{plain}");
    }

    #[test]
    fn no_color_resets_markdown_code_and_mermaid_colors() {
        let source =
            "# 标题\n\n**粗体** `code`\n\n```rust\nfn main() {}\n```\n\n```mermaid\nflowchart LR\n  A --> B\n```";
        let lines = render_lines(source, 60, &palette(), Style::default(), true);
        assert!(!lines.is_empty());
        for line in &lines {
            assert_eq!(line.style.fg, Some(Color::Reset));
            assert_eq!(line.style.bg, Some(Color::Reset));
            for span in &line.spans {
                assert_eq!(span.style.fg, Some(Color::Reset), "{:?}", span.content);
                assert_eq!(span.style.bg, Some(Color::Reset), "{:?}", span.content);
            }
        }
    }

    #[test]
    fn table_width_follows_requested_width() {
        let table = "| 名称 | 描述 |\n| --- | --- |\n| alpha | 一段很长的描述文字 beta gamma delta epsilon zeta |";
        let wide = render(table, 100);
        let narrow = render(table, 30);
        for (width, lines) in [(100u16, &wide), (30, &narrow)] {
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
            "narrow table must wrap: wide={} narrow={}",
            wide.len(),
            narrow.len()
        );
        let narrow_text = text(&narrow);
        assert!(narrow_text.contains("alpha"), "{narrow_text}");
        assert!(narrow_text.contains("zeta"), "{narrow_text}");
    }

    #[test]
    fn single_newlines_stay_on_their_own_lines() {
        let lines = render("第一行\n第二行\n\n第三段", 40);
        let rows: Vec<String> = lines.iter().map(|line| line.to_string()).collect();
        assert_eq!(rows, ["第一行", "第二行", "", "第三段"]);
    }

    #[test]
    fn headings_hide_hash_markers_and_lists_use_a_bullet() {
        let lines = render("# 一级\n\n## 二级\n\n- 项目", 40);
        let plain = text(&lines);
        assert!(plain.contains("一级"));
        assert!(plain.contains("二级"));
        assert!(!plain.contains('#'), "{plain}");
        assert!(plain.contains("• 项目"), "{plain}");
        assert!(!plain.contains("- 项目"), "{plain}");
    }

    #[test]
    fn unordered_marker_rewrite_skips_code_and_plain_text() {
        let lines = render("```text\n- \n```\n\n正文 - 不是列表", 40);
        let plain = text(&lines);
        assert!(plain.lines().any(|line| line == "- "), "{plain}");
        assert!(plain.contains("正文 - 不是列表"), "{plain}");
    }

    #[test]
    fn light_and_dark_palettes_style_headings_differently() {
        let dark = render_lines("# H", 20, &DARK, Style::default(), false);
        let light = render_lines("# H", 20, &LIGHT, Style::default(), false);
        assert_eq!(dark[0].style.fg, Some(DARK.accent));
        assert_eq!(light[0].style.fg, Some(LIGHT.accent));
        assert_ne!(dark[0].style.fg, light[0].style.fg);
    }
}

#[cfg(test)]
mod diagram_tests {
    use super::*;
    use crate::tui::theme::{self, ThemeMode};

    fn render(source: &str, width: u16) -> Vec<Line<'static>> {
        render_lines(
            source,
            width,
            &theme::palette(ThemeMode::Dark),
            Style::default(),
            false,
        )
    }

    fn diagram_source(name: &str) -> &'static str {
        match name {
            "flowchart" => "flowchart LR\n  A[开始] --> B{判断}\n  B -->|是| C[完成]\n  B -->|否| D[重试]",
            "sequence" => "sequenceDiagram\n  participant A as Alice\n  participant B as Bob\n  A->>B: 你好\n  B-->>A: 回复",
            "state" => "stateDiagram-v2\n  [*] --> Idle\n  Idle --> Running: start\n  Running --> [*]: done",
            "timeline" => "timeline\n  title 发布\n  2024 : 立项\n  2025 : 上线",
            "gitgraph" => "gitGraph\n  commit\n  branch feature\n  commit\n  checkout main\n  merge feature",
            "gantt" => "gantt\n  title 计划\n  dateFormat YYYY-MM-DD\n  section 开发\n  设计 :a1, 2024-01-01, 5d\n  实现 :a2, after a1, 10d",
            other => panic!("unknown diagram {other}"),
        }
    }

    #[test]
    fn renders_each_supported_mermaid_kind_as_multiline_colored_text() {
        for name in [
            "flowchart",
            "sequence",
            "state",
            "timeline",
            "gitgraph",
            "gantt",
        ] {
            let source = format!("```mermaid\n{}\n```", diagram_source(name));
            let lines = render(&source, 60);
            assert!(
                lines.len() >= 2,
                "{name}: expected multiline diagram, got {} line(s)",
                lines.len()
            );
            let plain = lines
                .iter()
                .map(|line| line.to_string())
                .collect::<Vec<_>>()
                .join("\n");
            assert!(
                !plain.contains("```"),
                "{name} must draw, not show code:\n{plain}"
            );
            assert!(!plain.trim().is_empty(), "{name} must not be empty");
            let colors: Vec<Color> = lines
                .iter()
                .flat_map(|line| line.spans.iter())
                .filter_map(|span| span.style.fg)
                .collect();
            assert!(
                colors.iter().any(|color| *color != Color::Reset),
                "{name} must carry colors: {colors:?}"
            );
            for line in &lines {
                assert!(
                    line.width() <= 60,
                    "{name}: line wider than viewport: {:?}",
                    line.to_string()
                );
            }
        }
    }

    #[test]
    fn mermaid_kind_detection_matches_supported_types() {
        use crate::tui::mermaid::{detect, Kind};
        for (name, kind) in [
            ("flowchart", Kind::Flowchart),
            ("sequence", Kind::Sequence),
            ("state", Kind::State),
            ("timeline", Kind::Timeline),
            ("gitgraph", Kind::GitGraph),
            ("gantt", Kind::Gantt),
        ] {
            assert_eq!(detect(diagram_source(name)), Some(kind), "{name}");
        }
    }

    #[test]
    fn nested_mermaid_fence_inside_a_list_stays_a_code_block() {
        let source = "- 列表项\n\n  ```mermaid\n  flowchart LR\n    A --> B\n  ```\n\n- 下一项";
        let lines = render(source, 60);
        let plain = lines
            .iter()
            .map(|line| line.to_string())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(plain.contains("flowchart LR"), "{plain}");
        assert!(plain.contains("下一项"), "{plain}");
    }

    #[test]
    fn mermaid_fence_is_not_highlighted_as_code_on_fallback() {
        // 非 mermaid 语言的 mermaid 字样不应被当作图表。
        let lines = render("```text\nflowchart LR\n  A --> B\n```", 60);
        let plain = lines
            .iter()
            .map(|line| line.to_string())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(plain.contains("flowchart LR"), "{plain}");
    }
}
