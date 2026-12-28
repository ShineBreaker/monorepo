# dsh-i18n

跨项目共享的多语言运行时：语言标识、语言目录、翻译查找、参数插值与结构化本地化消息。

被 `dsh-tui`、`dsh-glance`、`bot-glance`（`bot-glance-core`）以 path 依赖引用；字典内容、key 组与
`t` / `t_args` / `t_in` 等项目级 API 仍留在各项目的 `i18n` 模块里。

## 用法

```rust
use dsh_i18n::{Catalog, CatalogSource};

pub struct ProjectCatalog;

impl CatalogSource for ProjectCatalog {
    fn catalog() -> &'static Catalog {
        static CATALOG: std::sync::OnceLock<Catalog> = std::sync::OnceLock::new();
        CATALOG.get_or_init(|| Catalog::from_groups(&ZH_CN_GROUPS, &EN_GROUPS))
    }
}

pub type LocalizedMessage = dsh_i18n::LocalizedMessage<ProjectCatalog>;
```

- `Locale` / `resolve_locale` / `system_locale` / `active` / `set_active`：语言解析与进程语言状态
- `Catalog`：`from_groups` 合并分组 JSON，`translate` 缺 key 回退 `zh-CN`，`interpolate` 替换 `{name}` 占位符
- `LocalizedMessage<C>` / `Argument<C>`：结构化本地化消息（含嵌套消息）
- `CatalogSource`：项目语言目录的标记类型接口

## 测试

```sh
guix shell -m ../../../apps/agents/dsh-tui/manifest.scm -- \
  sh -c 'RUSTC="$(command -v rustc)" RUSTDOC="$(command -v rustdoc)" cargo test'
```
