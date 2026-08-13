//! 配置加载：TOML → `Config`；文件缺失时使用默认值（与 `config.toml` 样例一致）。
//!
//! 键位以字符串描述（"d"/"space" 等），映射到 crossterm `KeyCode` 在 input 模块完成。

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::Deserialize;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Config {
    pub game: GameConfig,
    pub keys: KeysConfig,
    #[serde(default)]
    pub windows: Option<WindowsConfig>,
    pub input: InputConfig,
    /// 轨道颜色自定义（每轨 "r,g,b"，不足循环使用）
    pub colors: ColorsConfig,
}

impl Config {
    /// 从显式路径加载；文件不存在报错。
    pub fn load(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("读取配置文件失败: {}", path.display()))?;
        let cfg: Config = toml::from_str(&text)
            .with_context(|| format!("解析配置文件失败: {}", path.display()))?;
        Ok(cfg)
    }

    /// 默认配置：当前目录 `config.toml` 存在则加载，否则返回默认值（并记录日志）。
    pub fn load_default() -> Result<Self> {
        let path = PathBuf::from("config.toml");
        if path.exists() {
            tracing::info!(path = %path.display(), "加载配置文件");
            Self::load(&path)
        } else {
            tracing::warn!("未找到 config.toml，使用内置默认值");
            Ok(Self::default())
        }
    }

    /// 把 `audio_offset_ms` 写回 `config.toml`（字符串级替换 [game] 段内的行，
    /// 保留注释与其它字段；无该行则在 [game] 段末尾追加；文件不存在则新建）。
    pub fn save_audio_offset_ms(offset_ms: f64) -> Result<()> {
        Self::save_audio_offset_ms_at(Path::new("config.toml"), offset_ms)
    }

    /// `save_audio_offset_ms` 的实现（路径可注入，便于测试）。
    pub fn save_audio_offset_ms_at(path: &Path, offset_ms: f64) -> Result<()> {
        let mut text = if path.exists() {
            std::fs::read_to_string(path)
                .with_context(|| format!("读取配置文件失败: {}", path.display()))?
        } else {
            String::new()
        };
        let new_line = format!("audio_offset_ms = {offset_ms}");
        let replaced = if let Some(game_start) = text.find("[game]") {
            // 在 [game] 段内定位并替换 audio_offset_ms 行
            let after_game = &text[game_start..];
            let section_end = after_game
                .find("\n[")
                .map(|i| game_start + i)
                .unwrap_or(text.len());
            let head = &text[..game_start];
            let body = &text[game_start..section_end];
            let tail = &text[section_end..];
            let mut new_body = String::new();
            let mut found = false;
            for line in body.lines() {
                let trimmed = line.trim_start();
                if trimmed.starts_with("audio_offset_ms") && !trimmed.starts_with('#') {
                    // 保留缩进
                    let indent: String = line.chars().take_while(|c| c.is_whitespace()).collect();
                    new_body.push_str(&format!("{indent}{new_line}\n"));
                    found = true;
                } else {
                    new_body.push_str(line);
                    new_body.push('\n');
                }
            }
            if !found {
                // 段末追加（无换行则补）
                if !new_body.ends_with('\n') {
                    new_body.push('\n');
                }
                new_body.push_str(&new_line);
                new_body.push('\n');
            }
            format!("{head}{new_body}{tail}")
        } else {
            // 无 [game] 段：追加
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
            format!("{text}[game]\n{new_line}\n")
        };
        std::fs::write(path, replaced)
            .with_context(|| format!("写入配置文件失败: {}", path.display()))?;
        tracing::info!(offset_ms, path = %path.display(), "audio_offset_ms 已保存");
        Ok(())
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct GameConfig {
    pub target_fps: u32,
    pub scroll_speed: f64,
    pub audio_offset_ms: f64,
    pub visual_offset_ms: f64,
    pub ln_release_leniency_ms: f64,
    pub volume_master: f64,
    pub volume_music: f64,
    pub volume_hitsound: f64,
    pub fail_enabled: bool,
    /// 判定线位置偏移（行，负=上移，正=下移；默认 0，范围约 -6..+6）
    pub judge_line_offset: i32,
}

impl Default for GameConfig {
    fn default() -> Self {
        Self {
            target_fps: 60,
            scroll_speed: 20.0,
            audio_offset_ms: 0.0,
            visual_offset_ms: 0.0,
            ln_release_leniency_ms: 0.0,
            volume_master: 0.8,
            volume_music: 0.7,
            volume_hitsound: 1.0,
            fail_enabled: true,
            judge_line_offset: 0,
        }
    }
}

/// 轨道颜色配置：每轨 "r,g,b"，不足循环；默认 9 色与 LANE_COLORS 一致。
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct ColorsConfig {
    pub lanes: Vec<String>,
}

impl Default for ColorsConfig {
    fn default() -> Self {
        Self {
            lanes: vec![
                "255,80,80".into(),   // 红
                "80,160,255".into(),  // 蓝
                "255,210,80".into(),  // 黄
                "80,255,160".into(),  // 绿
                "255,130,255".into(), // 粉
                "80,230,255".into(),  // 青
                "255,160,80".into(),  // 橙
                "180,180,255".into(), // 紫
                "255,255,255".into(), // 白
            ],
        }
    }
}

/// 解析 "r,g,b" 颜色字符串 → `ratatui::style::Color::Rgb`；格式非法返回 None。
/// 也接受 "#rrggbb" 十六进制形式。
pub fn parse_color(s: &str) -> Option<ratatui::style::Color> {
    let t = s.trim();
    if let Some(hex) = t.strip_prefix('#') {
        if hex.len() == 6 {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            return Some(ratatui::style::Color::Rgb(r, g, b));
        }
        return None;
    }
    let mut it = t.split(',').map(|p| p.trim().parse::<u8>().ok());
    match (it.next(), it.next(), it.next()) {
        (Some(Some(r)), Some(Some(g)), Some(Some(b))) => Some(ratatui::style::Color::Rgb(r, g, b)),
        _ => None,
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct KeysConfig {
    #[serde(rename = "4k")]
    pub k4: KeyLanes,
    #[serde(rename = "7k")]
    pub k7: KeyLanes,
}

impl Default for KeysConfig {
    fn default() -> Self {
        Self {
            k4: KeyLanes {
                lanes: vec!["d".into(), "f".into(), "j".into(), "k".into()],
            },
            k7: KeyLanes {
                lanes: vec![
                    "s".into(),
                    "d".into(),
                    "f".into(),
                    "space".into(),
                    "j".into(),
                    "k".into(),
                    "l".into(),
                ],
            },
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct KeyLanes {
    pub lanes: Vec<String>,
}

/// 判定窗口覆盖（半宽 ms）。全 None = 用 OD 公式（计划 §3.3）。
#[derive(Debug, Clone, Copy, Deserialize)]
pub struct WindowsConfig {
    pub max: Option<f64>,
    pub n300: Option<f64>,
    pub n200: Option<f64>,
    pub n100: Option<f64>,
    pub n50: Option<f64>,
    pub miss: Option<f64>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct InputConfig {
    /// auto | kitty | evdev
    pub backend: String,
}

impl Default for InputConfig {
    fn default() -> Self {
        Self {
            backend: "auto".into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_sample_config() {
        let text = r#"
            [game]
            target_fps = 120
            audio_offset_ms = -3.5

            [keys.4k]
            lanes = ["a", "s", "k", "l"]

            [keys.7k]
            lanes = ["s", "d", "f", "space", "j", "k", "l"]

            [windows]
            max = 20.0

            [input]
            backend = "kitty"
        "#;
        let cfg: Config = toml::from_str(text).expect("样例配置应可解析");
        assert_eq!(cfg.game.target_fps, 120);
        assert_eq!(cfg.game.audio_offset_ms, -3.5);
        assert_eq!(cfg.keys.k4.lanes, vec!["a", "s", "k", "l"]);
        assert_eq!(cfg.windows.unwrap().max, Some(20.0));
        assert_eq!(cfg.input.backend, "kitty");
        // 未指定的键用默认值
        assert_eq!(cfg.game.scroll_speed, 20.0);
    }

    #[test]
    fn empty_toml_uses_defaults() {
        let cfg: Config = toml::from_str("").expect("空配置应可解析");
        assert_eq!(cfg.game.target_fps, 60);
        assert!(cfg.windows.is_none());
        assert_eq!(cfg.input.backend, "auto");
    }

    #[test]
    fn save_audio_offset_preserves_comments_and_other_fields() {
        let dir = std::env::temp_dir().join(format!("tm-cfg-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        std::fs::write(
            &path,
            "# 注释要保留\n[game]\ntarget_fps = 120\naudio_offset_ms = 3.5\nscroll_speed = 20.0\n\n[input]\nbackend = \"kitty\"\n",
        )
        .unwrap();
        Config::save_audio_offset_ms_at(&path, -12.5).unwrap();
        let out = std::fs::read_to_string(&path).unwrap();
        assert!(out.contains("# 注释要保留"), "注释应保留: {out}");
        assert!(out.contains("target_fps = 120"));
        assert!(
            out.contains("audio_offset_ms = -12.5"),
            "应替换为新值: {out}"
        );
        assert!(!out.contains("audio_offset_ms = 3.5"));
        assert!(out.contains("backend = \"kitty\""));
        // 重新解析：新值生效（负数合法）
        let cfg: Config = toml::from_str(&out).unwrap();
        assert_eq!(cfg.game.audio_offset_ms, -12.5);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn save_audio_offset_appends_when_missing() {
        let dir = std::env::temp_dir().join(format!("tm-cfg-test2-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        std::fs::write(&path, "[keys.4k]\nlanes = [\"a\",\"s\"]\n").unwrap();
        Config::save_audio_offset_ms_at(&path, -2.0).unwrap();
        let out = std::fs::read_to_string(&path).unwrap();
        assert!(
            out.contains("[game]") && out.contains("audio_offset_ms = -2"),
            "{out}"
        );
        let cfg: Config = toml::from_str(&out).unwrap();
        assert_eq!(cfg.game.audio_offset_ms, -2.0);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn save_audio_offset_creates_new_file() {
        let dir = std::env::temp_dir().join(format!("tm-cfg-test3-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        Config::save_audio_offset_ms_at(&path, 7.0).unwrap();
        let out = std::fs::read_to_string(&path).unwrap();
        let cfg: Config = toml::from_str(&out).unwrap();
        assert_eq!(cfg.game.audio_offset_ms, 7.0);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn parse_color_rgb_and_hex() {
        assert_eq!(
            parse_color("255,80,80"),
            Some(ratatui::style::Color::Rgb(255, 80, 80))
        );
        assert_eq!(
            parse_color("#ff5050"),
            Some(ratatui::style::Color::Rgb(255, 80, 80))
        );
        assert_eq!(
            parse_color(" 12 , 34 , 56 "),
            Some(ratatui::style::Color::Rgb(12, 34, 56))
        );
        assert_eq!(parse_color("red"), None);
        assert_eq!(parse_color("255,80"), None);
        assert_eq!(parse_color("#ff50"), None);
        assert_eq!(parse_color("300,0,0"), None);
    }

    #[test]
    fn custom_colors_and_judge_offset_parse() {
        let text = r##"
            [game]
            judge_line_offset = 3

            [colors]
            lanes = ["#ff0000", "0,255,0"]
        "##;
        let cfg: Config = toml::from_str(text).unwrap();
        assert_eq!(cfg.game.judge_line_offset, 3);
        assert_eq!(cfg.colors.lanes.len(), 2);
        assert_eq!(
            parse_color(&cfg.colors.lanes[0]),
            Some(ratatui::style::Color::Rgb(255, 0, 0))
        );
        // 缺省值
        let cfg2: Config = toml::from_str("").unwrap();
        assert_eq!(cfg2.game.judge_line_offset, 0);
        assert_eq!(cfg2.colors.lanes.len(), 9);
    }
}
