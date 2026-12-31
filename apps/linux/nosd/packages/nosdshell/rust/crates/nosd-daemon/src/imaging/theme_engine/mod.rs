//! nosd-theme 配色算法的进程内移植（无子进程、无 ImageMagick 依赖）。
//!
//! 各子模块保持与 `tools/nosd-theme/src/` 相同的算法与测试 oracle，
//! 只把模块路径换成 `crate::imaging::theme_engine::*`；图像解码在
//! `crate::imaging::theme` 中改用 `image` crate 完成。

pub mod accent;
pub mod color;
pub mod contrast;
pub mod hct;
pub mod material;
pub mod palette;
pub mod quantizer;
pub mod renderer;
pub mod scheme;
pub mod shell_accent;
pub mod terminal;
pub mod theme;
