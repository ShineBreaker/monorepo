//! 纯 Rust 桌宠领域模型与 WebM 解复用器（零 GTK / 零 GStreamer / 零 Wayland）。

pub use bot_glance_core::pet_assets as assets;
pub use bot_glance_core::status;

/// 上游 `dsh-pet` 素材包版本（下载器、关于卡片与设置页共用口径）。
pub const DSH_PET_VERSION: &str = "0.4.14";

/// 解析素材根与用户覆盖根（与设置页和守护进程共用同一条发现规则）。
pub fn asset_roots(config: &crate::config::Config) -> Option<bot_glance_core::pet::PetRoots> {
    let managed = assets::managed_root();
    let located =
        assets::locate_with_managed(&config.dsh.home, &config.pet.assets_dir, managed.as_deref())?;
    let managed_selected = managed.as_deref().is_some_and(|root| located.root == root);
    let user_root = if managed_selected {
        located.root.clone()
    } else {
        bot_glance_core::pet::user_root(
            &config.dsh.home,
            std::env::var("DSH_PET_DATA_DIR").ok().as_deref(),
        )
    };
    Some(bot_glance_core::pet::PetRoots {
        package_root: located.root,
        user_root,
    })
}

pub mod balance;
pub mod bubble;
pub mod config;
pub mod flow;
pub mod font;
pub mod geometry;
pub mod lines;
pub mod memes;
pub mod menu;
pub mod motion;
pub mod physics;
pub mod pickers;
pub mod quota;
pub mod sleep;
pub mod walk;
pub mod watch;
pub mod webm;
