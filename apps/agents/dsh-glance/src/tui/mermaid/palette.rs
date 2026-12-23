//! 图表调色板：由语义输入色派生全部图表角色颜色。
//! 移植自 anomalyco/opencode `packages/cli-rs/crates/mermaid`（MIT，Copyright (c) 2025 opencode）。
//! 许可证全文见 `src/tui/mermaid/LICENSE`；本文件保留原逻辑与测试，仅调整模块路径与本地 `Rgba`。
//!
//! 原 `Palette::read` 依赖 opencode 插件主题读取器；本项目改由 `crate::tui::theme::Palette`
//! 经 `from_theme_palette` 构造 `PaletteInput`。

use crate::tui::mermaid::core::color::{blend, with_alpha, Rgba};
use crate::tui::theme::Palette as ThemePalette;
use ratatui::style::Color;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    pub text: Rgba,
    pub primary: Rgba,
    pub secondary: Rgba,
    pub muted: Rgba,
    pub warning: Rgba,
    pub background: Rgba,
    pub request: Rgba,
    pub response: Rgba,
    pub note: Rgba,
    pub note_background: Rgba,
    pub box_text: Rgba,
    pub box_border: Rgba,
    pub line: Rgba,
    pub label_background: Rgba,
    pub group: Rgba,
    pub group_text: Rgba,
    pub marker: Rgba,
    pub note_border: Rgba,
    pub note_text: Rgba,
    pub note_connector: Rgba,
}

pub struct PaletteInput {
    pub text: Rgba,
    pub subdued: Rgba,
    pub info: Rgba,
    pub success: Rgba,
    pub warning: Rgba,
    pub background: Rgba,
    pub accent_soft: Rgba,
    pub accent_clear: Rgba,
}

impl Palette {
    /// `createOpenCodeDiagramPalette`.
    pub fn new(input: &PaletteInput) -> Self {
        let secondary = blend(input.text, input.subdued, 0.5);
        let muted = blend(input.text, input.subdued, 0.7);
        Self {
            text: input.text,
            primary: input.text,
            secondary,
            muted,
            warning: input.info,
            background: input.background,
            request: input.success,
            response: input.warning,
            note: input.text,
            note_background: blend(input.background, input.subdued, 0.25),
            box_text: input.text,
            box_border: muted,
            line: input.subdued,
            label_background: with_alpha(input.text, 0.08),
            group: input.accent_soft,
            group_text: input.accent_soft,
            marker: secondary,
            note_border: input.accent_soft,
            note_text: input.accent_clear,
            note_connector: input.accent_soft,
        }
    }
}

/// 把 dsh-glance 的 TUI 语义色板映射为 Mermaid 的调色板。
///
/// `NO_COLOR` 下主题色板全部为 `Reset`，`to_rgba` 退回白色，因此图表仍保持结构、只输出默认前景色。
pub fn from_theme_palette(palette: &ThemePalette) -> Palette {
    Palette::new(&PaletteInput {
        text: to_rgba(palette.text),
        subdued: to_rgba(palette.text_muted),
        info: to_rgba(palette.accent),
        success: to_rgba(palette.success),
        warning: to_rgba(palette.warning),
        background: to_rgba(palette.background),
        accent_soft: to_rgba(palette.accent),
        accent_clear: to_rgba(palette.text),
    })
}

/// 把主题色板里的 ratatui 颜色转成 RGBA；主题只产出 `Rgb` 与 `Reset`。
pub fn to_rgba(color: Color) -> Rgba {
    match color {
        Color::Rgb(r, g, b) => Rgba::new(r, g, b, 255),
        _ => Rgba::new(255, 255, 255, 255),
    }
}
