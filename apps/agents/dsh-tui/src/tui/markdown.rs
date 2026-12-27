//! 会话消息的 Markdown 渲染：统一交给 `tui-markdown 0.3.15`（含 syntect 语法高亮）。
//! 所有 fenced code block（含 `mermaid`）都按普通语法高亮代码渲染，流式不完整输入也不会 panic。

use super::theme::{Palette, ThemeMode};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use tui_markdown::pulldown_cmark::{Event, Options as ParseOptions, Parser};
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

/// 把一条消息 Markdown 渲染为终端行。
///
/// - `width`：正文可用显示列宽（不含行首边框/缩进），作为表格布局宽度；
/// - `palette`：当前主题色板（`NO_COLOR` 下已全部退化为 `Reset`）；
/// - `role_style`：角色基础样式，Markdown 显式样式会覆盖它；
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
    let events: Vec<Event<'_>> = Parser::new_ext(source, parse_options())
        .map(|event| match event {
            // 单个换行保留为换行：系统/错误消息与逐行文本不再被折叠成一行。
            Event::SoftBreak => Event::HardBreak,
            other => other,
        })
        .collect();
    options
        .render_events(events)
        .lines
        .into_iter()
        .map(owned_line)
        .map(restyle_unordered_marker)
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

/// 无序列表的 `- ` 标记换成 `• `：`tui-markdown` 没有为该符号提供样式钩子。
fn restyle_unordered_marker(mut line: Line<'static>) -> Line<'static> {
    if line.spans.len() < 2 {
        return line;
    }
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

/// `NO_COLOR` 降级：前景与背景统一退化为终端默认色，保留修饰符。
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
    use crate::tui::theme::{self, Palette, ThemeMode, DARK, LIGHT};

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
        assert!(plain.contains("标题"));
        assert!(!plain.contains("# "));
        assert!(plain.contains("粗体"));
        assert!(!plain.contains("**"));
        assert!(plain.contains("• 第一项"));
        assert!(!plain.contains("- 第一项"));
        assert!(plain.contains("示例"));
        assert!(plain.contains("https://example.com"));

        let p = palette();
        let heading = &lines[0];
        assert_eq!(heading.style.fg, Some(p.accent));
        assert!(heading.style.add_modifier.contains(Modifier::BOLD));
        assert!(heading.style.add_modifier.contains(Modifier::UNDERLINED));

        let all_spans: Vec<&Span<'_>> = lines.iter().flat_map(|line| line.spans.iter()).collect();
        assert!(
            all_spans
                .iter()
                .any(|span| span.content == "粗体"
                    && span.style.add_modifier.contains(Modifier::BOLD))
        );
        let code_spans: Vec<_> = all_spans
            .iter()
            .filter(|span| span.style.bg == Some(p.surface_high))
            .collect();
        assert_eq!(code_spans.len(), 2, "inline code spans: {code_spans:?}");
        assert!(code_spans.iter().all(|span| span.style.fg == Some(p.text)));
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
    fn mermaid_fences_render_as_highlighted_code_without_panicking() {
        for source in [
            "```mermaid\nflowchart LR\n  A[开始] --> B[结束]\n```",
            "```mermaid\nflowchart LR\n  A --> B\n  C((cir",
            "```mermaid\nsequenceDiagram\n  A->>B: 你好\n  B-->>A:",
            "```mermaid\n",
            "```mermaid",
        ] {
            let lines = render(source, 60);
            let plain = text(&lines);
            assert!(
                !plain.is_empty() || source.trim() == "```mermaid",
                "{plain}"
            );
            if source.ends_with("```") && source.contains("flowchart") {
                assert!(plain.contains("flowchart"), "{plain}");
                assert!(plain.contains("```"), "{plain}");
            }
        }
    }

    #[test]
    fn nested_mermaid_fence_inside_a_list_stays_a_code_block() {
        let source = "- 列表项\n\n  ```mermaid\n  flowchart LR\n    A --> B\n  ```\n\n- 下一项";
        let lines = render(source, 60);
        let plain = text(&lines);
        assert!(plain.contains("flowchart LR"), "{plain}");
        assert!(plain.contains("下一项"), "{plain}");
    }

    #[test]
    fn non_mermaid_text_fence_is_highlighted_as_code() {
        let lines = render("```text\nflowchart LR\n  A --> B\n```", 60);
        let plain = text(&lines);
        assert!(plain.contains("flowchart LR"), "{plain}");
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
