//! TUI 语义色板：暗/亮两套表面层级与语义色，支持 `DSH_GLANCE_THEME` 与 `COLORFGBG` 检测。
//!
//! 表面层级与语义色逐项对齐 opencode Rust TUI 的 `opencode` 主题
//! （`background.base` / `raised.base` / `raised.high` / `raised.max` 与默认强调色），
//! 遵循 docs/DESIGN.md 的 90/9/1 色彩原则：大面积中性表面，少量语义色只用于传达状态。

use ratatui::style::Color;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeMode {
    Dark,
    Light,
}

/// 集中式语义色板。所有绘制只取这些字段，不再散落写死颜色。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    pub mode: ThemeMode,
    /// 页面/主对话区背景（`background.base`）。
    pub background: Color,
    /// 侧栏/输入区/弹层表面（`raised.base`），与主对话区形成明确区分度。
    pub surface: Color,
    /// 侧栏选中项、弹层选中项背景（`raised.high`）。
    pub surface_high: Color,
    /// 抬升最强的表面（`raised.max`，浮层/选中）。
    pub surface_max: Color,
    /// 覆盖层遮罩（帮助层等全屏压暗背景，比页面底色更深）。
    pub scrim: Color,
    /// 助手 Markdown 正文（opencode `markdown.text`）。
    pub text: Color,
    /// 用户消息/输入文本的亮色主文本（opencode `text.base`）。
    pub text_bright: Color,
    pub text_muted: Color,
    pub text_faint: Color,
    pub border: Color,
    /// 连接/选中/助手/输入提示符。
    pub accent: Color,
    /// 系统消息/等待/notice。
    pub warning: Color,
    /// 完成。
    pub success: Color,
    /// 错误。
    pub error: Color,
}

impl Palette {
    /// `NO_COLOR` 降级：前景与背景全部退回终端默认色，保留明暗模式本身。
    pub fn without_color(self) -> Self {
        Self {
            mode: self.mode,
            background: Color::Reset,
            surface: Color::Reset,
            surface_high: Color::Reset,
            surface_max: Color::Reset,
            scrim: Color::Reset,
            text: Color::Reset,
            text_bright: Color::Reset,
            text_muted: Color::Reset,
            text_faint: Color::Reset,
            border: Color::Reset,
            accent: Color::Reset,
            warning: Color::Reset,
            success: Color::Reset,
            error: Color::Reset,
        }
    }
}

/// 暗色板（默认）：opencode 主题 dark 表面与语义色。
pub const DARK: Palette = Palette {
    mode: ThemeMode::Dark,
    background: Color::Rgb(0x08, 0x08, 0x08),
    surface: Color::Rgb(0x14, 0x14, 0x14),
    surface_high: Color::Rgb(0x20, 0x20, 0x20),
    surface_max: Color::Rgb(0x30, 0x30, 0x30),
    scrim: Color::Rgb(0x00, 0x00, 0x00),
    text: Color::Rgb(0xee, 0xee, 0xee),
    text_bright: Color::Rgb(0xff, 0xff, 0xff),
    text_muted: Color::Rgb(0x80, 0x80, 0x80),
    text_faint: Color::Rgb(0x60, 0x60, 0x60),
    border: Color::Rgb(0x44, 0x44, 0x44),
    accent: Color::Rgb(0x76, 0x99, 0xfe),
    warning: Color::Rgb(0xf5, 0xa7, 0x42),
    success: Color::Rgb(0x9e, 0xe7, 0x7a),
    error: Color::Rgb(0xef, 0x6c, 0x6c),
};

/// 亮色板：opencode 主题 light 表面与语义色。
pub const LIGHT: Palette = Palette {
    mode: ThemeMode::Light,
    background: Color::Rgb(0xfa, 0xfa, 0xfa),
    surface: Color::Rgb(0xf2, 0xf2, 0xf2),
    surface_high: Color::Rgb(0xee, 0xee, 0xee),
    surface_max: Color::Rgb(0xe6, 0xe6, 0xe6),
    scrim: Color::Rgb(0xe0, 0xe0, 0xe0),
    text: Color::Rgb(0x1a, 0x1a, 0x1a),
    text_bright: Color::Rgb(0x10, 0x10, 0x10),
    text_muted: Color::Rgb(0x80, 0x80, 0x80),
    text_faint: Color::Rgb(0xa0, 0xa0, 0xa0),
    border: Color::Rgb(0xb8, 0xb8, 0xb8),
    accent: Color::Rgb(0x6c, 0x8f, 0xfe),
    warning: Color::Rgb(0xd6, 0x8c, 0x27),
    success: Color::Rgb(0x62, 0xec, 0x62),
    error: Color::Rgb(0xec, 0x62, 0x62),
};

pub fn palette(mode: ThemeMode) -> Palette {
    match mode {
        ThemeMode::Dark => DARK,
        ThemeMode::Light => LIGHT,
    }
}

/// 按环境变量选择明暗：`DSH_GLANCE_THEME=light|dark` 显式覆盖；
/// 否则读 `COLORFGBG`（最后一段 >= 7 视为亮色），缺省暗色。
pub fn resolve_mode(env: &dyn Fn(&str) -> Option<String>) -> ThemeMode {
    if let Some(value) = env("DSH_GLANCE_THEME") {
        match value.trim().to_ascii_lowercase().as_str() {
            "light" => return ThemeMode::Light,
            "dark" => return ThemeMode::Dark,
            _ => {}
        }
    }
    if let Some(value) = env("COLORFGBG") {
        if let Some(mode) = mode_from_colorfgbg(&value) {
            return mode;
        }
    }
    ThemeMode::Dark
}

/// `COLORFGBG`（如 `15;0`）最后一段是背景 ANSI 色号：>= 7 视为亮色背景。
pub fn mode_from_colorfgbg(value: &str) -> Option<ThemeMode> {
    let background = value
        .rsplit(';')
        .next()
        .map(str::trim)
        .filter(|part| !part.is_empty())?
        .parse::<u8>()
        .ok()?;
    Some(if background >= 7 {
        ThemeMode::Light
    } else {
        ThemeMode::Dark
    })
}

/// 当前进程的明暗模式（读取进程环境）。
pub fn current_mode() -> ThemeMode {
    resolve_mode(&|key| std::env::var(key).ok())
}

#[cfg(test)]
mod tests {
    use super::{mode_from_colorfgbg, palette, resolve_mode, ThemeMode, DARK, LIGHT};
    use ratatui::style::Color;

    #[test]
    fn dark_and_light_palettes_have_distinct_surfaces() {
        let dark = palette(ThemeMode::Dark);
        let light = palette(ThemeMode::Light);
        assert_eq!(dark, DARK);
        assert_eq!(light, LIGHT);
        assert_eq!(dark.mode, ThemeMode::Dark);
        assert_eq!(light.mode, ThemeMode::Light);
        assert_ne!(dark.background, dark.surface);
        assert_ne!(dark.surface, dark.surface_high);
        assert_ne!(dark.surface_high, dark.surface_max);
        assert_ne!(light.background, light.surface);
        assert_ne!(light.surface, light.surface_high);
        assert_ne!(light.surface_high, light.surface_max);
        assert_ne!(dark.background, light.background);
        assert_ne!(dark.text, light.text);
        assert_ne!(dark.accent, light.accent);
        assert_ne!(dark.error, dark.success);
        for palette in [dark, light] {
            assert!(matches!(palette.background, Color::Rgb(..)));
            assert!(matches!(palette.surface, Color::Rgb(..)));
            assert!(matches!(palette.surface_high, Color::Rgb(..)));
            assert!(matches!(palette.surface_max, Color::Rgb(..)));
        }
    }

    #[test]
    fn without_color_resets_every_foreground_and_background() {
        for palette in [DARK, LIGHT] {
            let mono = palette.without_color();
            assert_eq!(mono.mode, palette.mode);
            assert_eq!(mono.background, Color::Reset);
            assert_eq!(mono.surface, Color::Reset);
            assert_eq!(mono.surface_high, Color::Reset);
            assert_eq!(mono.surface_max, Color::Reset);
            assert_eq!(mono.scrim, Color::Reset);
            assert_eq!(mono.text, Color::Reset);
            assert_eq!(mono.text_bright, Color::Reset);
            assert_eq!(mono.text_muted, Color::Reset);
            assert_eq!(mono.text_faint, Color::Reset);
            assert_eq!(mono.border, Color::Reset);
            assert_eq!(mono.accent, Color::Reset);
            assert_eq!(mono.warning, Color::Reset);
            assert_eq!(mono.success, Color::Reset);
            assert_eq!(mono.error, Color::Reset);
        }
    }

    #[test]
    fn colorfgbg_last_segment_selects_mode() {
        assert_eq!(mode_from_colorfgbg("15;0"), Some(ThemeMode::Dark));
        assert_eq!(mode_from_colorfgbg("0;15"), Some(ThemeMode::Light));
        assert_eq!(mode_from_colorfgbg("15;6"), Some(ThemeMode::Dark));
        assert_eq!(mode_from_colorfgbg("15;7"), Some(ThemeMode::Light));
        assert_eq!(mode_from_colorfgbg(""), None);
        assert_eq!(mode_from_colorfgbg("15;abc"), None);
    }

    #[test]
    fn env_override_then_colorfgbg_then_dark_default() {
        let none = |_: &str| None;
        assert_eq!(resolve_mode(&none), ThemeMode::Dark);

        let colorfgbg_light = |key: &str| match key {
            "COLORFGBG" => Some("0;15".to_owned()),
            _ => None,
        };
        assert_eq!(resolve_mode(&colorfgbg_light), ThemeMode::Light);

        let override_dark = |key: &str| match key {
            "COLORFGBG" => Some("0;15".to_owned()),
            "DSH_GLANCE_THEME" => Some("dark".to_owned()),
            _ => None,
        };
        assert_eq!(resolve_mode(&override_dark), ThemeMode::Dark);

        let override_light = |key: &str| match key {
            "COLORFGBG" => Some("15;0".to_owned()),
            "DSH_GLANCE_THEME" => Some("LIGHT".to_owned()),
            _ => None,
        };
        assert_eq!(resolve_mode(&override_light), ThemeMode::Light);

        let override_unknown = |key: &str| match key {
            "COLORFGBG" => Some("0;15".to_owned()),
            "DSH_GLANCE_THEME" => Some("sepia".to_owned()),
            _ => None,
        };
        assert_eq!(resolve_mode(&override_unknown), ThemeMode::Light);
    }
}
