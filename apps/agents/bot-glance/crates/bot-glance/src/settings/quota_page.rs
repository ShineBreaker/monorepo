//! 「额度与提醒」页：套餐来源、显示目标、提醒范围与阈值、耗尽/回满开关。
//! 本页处于设置中心重设计框架阶段，由后续页面提交填充。

use super::{page_shell, Icon};
use std::rc::Rc;

pub struct QuotaPage {
    root: gtk4::Box,
}

impl QuotaPage {
    pub fn new() -> Rc<Self> {
        let (root, _content) = page_shell(
            Icon::Gauge,
            &crate::i18n::t("wt.settings.quota_title"),
            &crate::i18n::t("wt.settings.quota_page_description"),
        );
        Rc::new(Self { root })
    }

    pub fn root(&self) -> &gtk4::Box {
        &self.root
    }

    pub fn refresh(self: &Rc<Self>) {}
}
