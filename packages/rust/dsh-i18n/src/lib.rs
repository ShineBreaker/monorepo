//! 跨项目共享的多语言运行时：语言标识、语言目录、翻译查找、参数插值与结构化本地化消息。
//!
//! 每个项目只提供自己的语言目录（`include_str!` 的分组 JSON）与一个 [`CatalogSource`] 标记类型：
//!
//! ```ignore
//! pub struct ProjectCatalog;
//!
//! impl dsh_i18n::CatalogSource for ProjectCatalog {
//!     fn catalog() -> &'static dsh_i18n::Catalog {
//!         static CATALOG: std::sync::OnceLock<dsh_i18n::Catalog> = std::sync::OnceLock::new();
//!         CATALOG.get_or_init(|| dsh_i18n::Catalog::from_groups(&ZH_CN_GROUPS, &EN_GROUPS))
//!     }
//! }
//!
//! pub type LocalizedMessage = dsh_i18n::LocalizedMessage<ProjectCatalog>;
//! ```
//!
//! 字典内容、key 组与 `t` / `t_args` / `t_in` 这类项目级 API 仍留在各项目的 `i18n` 模块里；
//! 共享 crate 只提供与项目无关的机制。

pub mod catalog;
pub mod locale;
pub mod message;

pub use catalog::{Catalog, CatalogSource};
pub use locale::{active, resolve_locale, set_active, system_locale, Locale};
pub use message::{interpolate, Argument, LocalizedMessage};
