//! 「台词包」页：当前台词包状态、外部 JSON 文件选择/校验与写作入口。
//! 本页处于设置中心重设计框架阶段，由后续页面提交填充。

use super::{page_shell, Icon};
use std::rc::Rc;

pub struct LinesPage {
    root: gtk4::Box,
}

impl LinesPage {
    pub fn new() -> Rc<Self> {
        let (root, _content) = page_shell(
            Icon::Quote,
            &crate::i18n::t("wt.settings.lines_title"),
            &crate::i18n::t("wt.settings.lines_page_description"),
        );
        Rc::new(Self { root })
    }

    pub fn root(&self) -> &gtk4::Box {
        &self.root
    }

    pub fn refresh(self: &Rc<Self>) {}
}
