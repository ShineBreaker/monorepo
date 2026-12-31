//! 兼容模块：accent 阴影族与叠加梯派生已并入 `scheme`，保留旧路径 re-export。

pub use super::scheme::{
    apply_accent_override, derive_accent_family, expand_predefined_scheme, inject_accent_family,
    inject_overlay_ladder, inject_terminal_colors,
};
