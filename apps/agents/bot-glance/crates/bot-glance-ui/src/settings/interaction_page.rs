//! 设置页 3：「交互与台词」—— 桌面伴侣交互手感（长按拖动、完成提醒、位置重置）与台词包。
//! Batch 4 将继续升级为实时滑块 + 迷你气泡试看条；此处先承载独立页面以完成 5 页架构切分。

use super::SettingsEditor;
use super::{page_header, section_card, wrap_scroll};
use bot_glance_core::i18n;
use gtk4::prelude::*;
use gtk4::{Box as GtkBox, Orientation, ScrolledWindow, Window};

pub(super) fn build(_client: &SettingsEditor, _window: &Window) -> ScrolledWindow {
    let page = GtkBox::new(Orientation::Vertical, 16);
    page.append(&page_header(&i18n::t("wt.settings.nav_interaction")));
    let card = section_card(&i18n::t("wt.settings.assistant_interaction_title"));
    page.append(&card);
    wrap_scroll(&page)
}
