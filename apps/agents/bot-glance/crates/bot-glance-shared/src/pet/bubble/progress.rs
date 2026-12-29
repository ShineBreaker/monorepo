//! 只读任务清单的摘要及展开、收起按钮文案。
use bot_glance_backend_api::progress::{counts_label, truncate_chars, ProgressList};
use bot_glance_core::i18n;

pub fn summary(list: &ProgressList) -> String {
    let counts = counts_label(list);
    match list.current() {
        Some(item) => i18n::t_args(
            "pb.progress.summary",
            &[("counts", &counts), ("item", &truncate_chars(item, 40))],
        ),
        None => i18n::t_args("pb.progress.summary_done", &[("counts", &counts)]),
    }
}

/// 折叠时不显示页码，展开后只在多页时显示页码。
pub fn toggle(page: Option<usize>, pages: usize) -> String {
    match page {
        Some(page) if pages > 1 => {
            format!(
                "{}  {}/{}",
                i18n::t("pb.progress.collapse"),
                page + 1,
                pages
            )
        }
        Some(_) => i18n::t("pb.progress.collapse"),
        None => i18n::t("pb.progress.toggle"),
    }
}
