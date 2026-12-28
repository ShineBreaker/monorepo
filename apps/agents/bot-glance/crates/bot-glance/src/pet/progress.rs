//! 工作时气泡旁的只读任务清单：摘要文案、展开/收起面板与顶边界几何。
//!
//! 清单数据来自 [`bot_glance_backend_api::progress::ProgressList`]（DSH `todo/write`、Alma
//! 清单工具 parts、驱动协议 `work_status.steps`）。这里只负责展示：摘要一行挂在原气泡上，
//! 点按钮展开当前会话的只读步骤列表，面板带明确的「收起」按钮；不编辑、不持久化、不新增窗口，
//! 也不抢键盘（按钮不取焦点，窗口本来就是 `KeyboardMode::None`）。

use super::status::WorkState;
use bot_glance_backend_api::progress::{
    counts_label, truncate_chars, ProgressList, ProgressStepStatus,
};
use bot_glance_core::i18n;
use gtk4::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// 摘要里当前项的码点上限（与工作气泡任务文案同宽）。
pub const SUMMARY_CURRENT_MAX: usize = 40;
/// 面板与气泡之间的间隙（px）。
pub const PANEL_GAP: i32 = 4;
/// 面板最小高度（px）：再挤也保留标题行加一行步骤。
const PANEL_MIN_HEIGHT: i32 = 64;
/// 面板默认最大高度（px）：上方空间更高时也不铺满整个屏幕。
const PANEL_MAX_HEIGHT: i32 = 320;

/// 气泡是否用进度摘要顶替普通工作台词：只在忙档位显示，等待/出错/完成保持各自优先级。
pub fn summary_state(state: Option<WorkState>) -> bool {
    matches!(
        state,
        Some(WorkState::Thinking | WorkState::Working | WorkState::Result)
    )
}

/// 工作气泡里的进度摘要：完成数/总数 + 当前项；全部完成时报完成数。
pub fn summary_text(progress: &ProgressList) -> String {
    let counts = counts_label(progress);
    if !progress.is_active() {
        return i18n::t_args("pb.progress.summary_done", &[("counts", counts.as_str())]);
    }
    match progress
        .current()
        .map(|text| truncate_chars(text, SUMMARY_CURRENT_MAX))
    {
        Some(current) => i18n::t_args(
            "pb.progress.summary",
            &[("counts", counts.as_str()), ("item", current.as_str())],
        ),
        None => counts,
    }
}

/// 面板可用高度：气泡上方到屏幕顶边之间的净空，夹在最小值与默认最大值之间。
///
/// `available` 是气泡顶边以上还能用的像素（`strip_bottom - 气泡高度`）。桌宠被拖到屏幕最上沿时
/// `available` 很小，这里保底给 [`PANEL_MIN_HEIGHT`]，保证面板永远不出屏幕顶边（宁可挡住一点头顶）。
pub fn panel_max_height(available: i32, screen_height: i32) -> i32 {
    let room = available.min(PANEL_MAX_HEIGHT).min(screen_height.max(0));
    room.max(PANEL_MIN_HEIGHT)
}

/// 步骤状态对应的行首标记（纯符号，不走语言目录）。
pub fn step_marker(status: ProgressStepStatus) -> &'static str {
    match status {
        ProgressStepStatus::Completed => "✓",
        ProgressStepStatus::InProgress => "●",
        ProgressStepStatus::Pending => "○",
    }
}

/// 步骤状态的样式类：完成淡化、当前项强调、待做常规。
pub fn step_class(status: ProgressStepStatus, current: bool) -> &'static str {
    match (status, current) {
        (ProgressStepStatus::Completed, _) => "is-done",
        (_, true) => "is-current",
        _ => "is-pending",
    }
}

/// 气泡下方的展开按钮与只读清单面板。
pub struct ProgressUi {
    toggle: gtk4::Button,
    panel: gtk4::Box,
    title: gtk4::Label,
    collapse: gtk4::Button,
    scroller: gtk4::ScrolledWindow,
    list: gtk4::Box,
    expanded: Cell<bool>,
    /// 上次渲染的内容键：内容与展开态都没变时不做任何控件操作。
    key: RefCell<Option<String>>,
}

impl ProgressUi {
    pub fn new() -> Rc<Self> {
        let toggle = gtk4::Button::with_label(&i18n::t("pb.progress.toggle"));
        toggle.add_css_class("dsh-pet-progress-toggle");
        toggle.set_focus_on_click(false);
        toggle.set_can_focus(false);
        toggle.set_halign(gtk4::Align::Center);
        toggle.set_tooltip_text(Some(&i18n::t("pb.progress.toggle_hint")));
        toggle.set_visible(false);

        let title = gtk4::Label::new(Some(&i18n::t("pb.progress.title")));
        title.add_css_class("dsh-pet-progress-title");
        title.set_halign(gtk4::Align::Start);
        title.set_hexpand(true);

        let collapse = gtk4::Button::with_label(&i18n::t("pb.progress.collapse"));
        collapse.add_css_class("dsh-pet-progress-collapse");
        collapse.set_focus_on_click(false);
        collapse.set_can_focus(false);
        collapse.set_halign(gtk4::Align::End);

        let header = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        header.set_valign(gtk4::Align::Center);
        header.append(&title);
        header.append(&collapse);

        let list = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
        list.add_css_class("dsh-pet-progress-list");

        let scroller = gtk4::ScrolledWindow::new();
        scroller.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::Automatic);
        scroller.set_propagate_natural_height(true);
        scroller.set_propagate_natural_width(true);
        scroller.set_child(Some(&list));
        scroller.set_vexpand(false);

        let panel = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
        panel.add_css_class("dsh-pet-progress");
        panel.append(&header);
        panel.append(&scroller);
        panel.set_halign(gtk4::Align::Center);
        panel.set_size_request(256, -1);
        scroller.set_max_content_width(300);
        panel.set_visible(false);

        Rc::new(Self {
            toggle,
            panel,
            title,
            collapse,
            scroller,
            list,
            expanded: Cell::new(false),
            key: RefCell::new(None),
        })
    }

    /// 挂在气泡下方的展开按钮。
    pub fn toggle_widget(&self) -> &gtk4::Button {
        &self.toggle
    }

    /// 展开后的只读清单面板。
    pub fn panel_widget(&self) -> &gtk4::Box {
        &self.panel
    }

    pub fn is_expanded(&self) -> bool {
        self.expanded.get()
    }

    /// 展开/收起；收起时把焦点让开，避免原子按钮继续占着焦点。
    pub fn set_expanded(&self, expanded: bool) {
        if self.expanded.get() == expanded {
            return;
        }
        self.expanded.set(expanded);
        *self.key.borrow_mut() = None;
        self.collapse.set_visible(expanded);
    }

    /// 接线：点按钮展开、点「收起」回到摘要；回调在状态变更后触发，由调用方重排布局。
    pub fn connect_actions(ui: &Rc<Self>, on_change: impl Fn() + 'static) {
        let weak = Rc::downgrade(ui);
        let callback = Rc::new(on_change);
        {
            let weak = weak.clone();
            let callback = Rc::clone(&callback);
            ui.toggle.connect_clicked(move |_| {
                if let Some(ui) = weak.upgrade() {
                    ui.set_expanded(!ui.is_expanded());
                    callback();
                }
            });
        }
        ui.collapse.connect_clicked(move |_| {
            if let Some(ui) = weak.upgrade() {
                ui.set_expanded(false);
                callback();
            }
        });
    }

    /// 同步内容与可见性；`max_height` 是面板在屏幕顶边界以内的可用高度。
    ///
    /// 返回 `true` 表示可见性或尺寸变了，调用方需要重算输入区与气泡矩形。
    pub fn sync(&self, progress: Option<&ProgressList>, max_height: i32) -> bool {
        let Some(progress) = progress.filter(|list| !list.is_empty()) else {
            self.set_expanded(false);
            let changed = self.toggle.is_visible() || self.panel.is_visible();
            self.toggle.set_visible(false);
            self.panel.set_visible(false);
            self.scroller.set_max_content_height(1);
            return changed;
        };
        let visible_changed = !self.toggle.is_visible();
        self.toggle.set_visible(!self.is_expanded());
        // 摘要被等待/出错/完成档位顶掉时自动收起面板，界面上不留一个孤立清单。
        if !self.expanded.get() {
            let changed = visible_changed || self.panel.is_visible();
            self.panel.set_visible(false);
            return changed;
        }
        let key = render_key(progress);
        let content_changed = self.key.borrow().as_deref() != Some(key.as_str());
        if content_changed {
            *self.key.borrow_mut() = Some(key);
            self.rebuild_rows(progress);
            self.title.set_label(&i18n::t_args(
                "pb.progress.title",
                &[("counts", counts_label(progress).as_str())],
            ));
        }
        self.scroller.set_max_content_height(max_height.max(1));
        self.panel.set_visible(true);
        visible_changed || content_changed
    }

    fn rebuild_rows(&self, progress: &ProgressList) {
        while let Some(child) = self.list.first_child() {
            self.list.remove(&child);
        }
        let current = progress.current_index();
        for (index, step) in progress.steps.iter().enumerate() {
            let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
            row.add_css_class("dsh-pet-progress-step");
            row.add_css_class(step_class(step.status, current == Some(index)));
            let marker = gtk4::Label::new(Some(step_marker(step.status)));
            marker.add_css_class("dsh-pet-progress-marker");
            let text = gtk4::Label::new(Some(&step.content));
            text.add_css_class("dsh-pet-progress-text");
            text.set_halign(gtk4::Align::Start);
            text.set_hexpand(true);
            text.set_ellipsize(gtk4::pango::EllipsizeMode::End);
            text.set_lines(2);
            text.set_wrap(true);
            text.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
            row.append(&marker);
            row.append(&text);
            self.list.append(&row);
        }
    }
}

/// 内容键：展开态 + 每条步骤的状态与文案；变了才重建行。
fn render_key(progress: &ProgressList) -> String {
    progress
        .steps
        .iter()
        .map(|step| format!("{}:{}", step.status.as_str(), step.content))
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use bot_glance_core::i18n::Locale;
    use serde_json::json;

    fn list(items: &[(&str, &str)]) -> ProgressList {
        bot_glance_backend_api::progress::parse_progress(&json!({
            "todos": items
                .iter()
                .map(|(status, content)| json!({ "status": status, "content": content }))
                .collect::<Vec<_>>()
        }))
        .expect("测试清单可解析")
    }

    #[test]
    fn summary_only_replaces_busy_states() {
        assert!(summary_state(Some(WorkState::Working)));
        assert!(summary_state(Some(WorkState::Thinking)));
        assert!(!summary_state(None));
        for state in [
            WorkState::Waiting,
            WorkState::Success,
            WorkState::Error,
            WorkState::Result,
        ] {
            assert_eq!(
                summary_state(Some(state)),
                state == WorkState::Result,
                "{state:?}"
            );
        }
    }

    #[test]
    fn summary_reports_counts_and_current_item() {
        let progress = list(&[
            ("completed", "读代码"),
            ("in_progress", "改渲染"),
            ("pending", "跑测试"),
        ]);
        let zh = i18n::t_args_in(
            Locale::ZhCn,
            "pb.progress.summary",
            &[("counts", "1/3"), ("item", "改渲染")],
        );
        assert_eq!(zh, "1/3 · 改渲染");
        assert!(summary_text(&progress).contains("1/3"));
        let done = list(&[("completed", "a"), ("completed", "b")]);
        assert!(summary_text(&done).contains("2/2"));
    }

    #[test]
    fn panel_height_stays_inside_the_top_boundary() {
        assert_eq!(panel_max_height(100, 1080), 100);
        assert_eq!(panel_max_height(10_000, 1080), PANEL_MAX_HEIGHT);
        // 桌宠顶到屏幕上沿：保底给最小高度，但绝不把面板顶出屏幕。
        assert_eq!(panel_max_height(0, 1080), PANEL_MIN_HEIGHT);
        assert_eq!(panel_max_height(-40, 1080), PANEL_MIN_HEIGHT);
        assert!(panel_max_height(200, 1440) <= 1440);
    }

    #[test]
    fn step_markers_and_classes_cover_every_status() {
        assert_eq!(step_marker(ProgressStepStatus::Completed), "✓");
        assert_eq!(step_marker(ProgressStepStatus::InProgress), "●");
        assert_eq!(step_marker(ProgressStepStatus::Pending), "○");
        assert_eq!(step_class(ProgressStepStatus::Completed, true), "is-done");
        assert_eq!(
            step_class(ProgressStepStatus::InProgress, true),
            "is-current"
        );
        assert_eq!(step_class(ProgressStepStatus::Pending, false), "is-pending");
    }

    #[test]
    fn render_key_changes_when_a_step_changes() {
        let first = list(&[("pending", "a"), ("pending", "b")]);
        let second = list(&[("completed", "a"), ("pending", "b")]);
        assert_ne!(render_key(&first), render_key(&second));
        assert_eq!(render_key(&first), render_key(&first.clone()));
    }
}
