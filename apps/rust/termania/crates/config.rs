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
        }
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
}
