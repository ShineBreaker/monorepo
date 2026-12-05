# W33 Guix 原生 dotfiles 支持 — internal/config + gui

## 背景

读 docs/design/PLUGIN.md 末尾「配套的核心原生支持」。现有 internal/dotfiles 的 stow 扫描是自制机制支持，将拆出为插件（W34）；本任务做 Guix 原生部分，并同步改造 dotfiles 页。

## 范围

### T1 home-dotfiles-service-type 的配置建模

`(service home-dotfiles-service-type (home-dotfiles-configuration (directories …) (layout 'stow) (packages …) (excluded …)))` 是标准服务配置记录——channels 索引应该有 schema（查 (gnu home services dotfiles)）。验证：服务页/桌面域里这个服务的展开是否已有字段。若 schema 缺（home 服务索引未覆盖），按四态的「schema 缺失」现状不动，在报告里记录。

### T2 dotfiles 页重做

内置 /config/dotfiles 页现在的内容是 internal/dotfiles 的 stow 扫描（mutable 机制的）。W34 会把它拆成插件；本任务先把页面语义改对：
- 页面主体改为「Guix Home 管理的 dotfiles」：从配置模型读 home-dotfiles-service-type 的服务配置，展示 directories/packages/excluded 的声明与编辑（走服务字段体系，本页只做聚合视图或干脆移除页面让服务体系承载——裁决：**移除内置 dotfiles 页**，侧栏条目删除；原生 dotfiles 配置经服务集合体系编辑；插件页经插件系统出现）。
- internal/dotfiles 包及其扫描/stow/unstow 逻辑标记为待拆（W34 搬走后删除）；本任务先不删代码，只断开 UI 入口。
- fish-configs 这类 simple-service 已在服务体系，报告里验证它在服务页可见可编辑（home-xdg-configuration-files 的列表配置是 W27 覆盖的形状）。

### T3 回归验证

真机探针：fish-configs 服务条目可见、home-dotfiles-service-type 的展开状态记录；GUI 编译通过；原有 dotfiles 页相关测试调整或删除。

## 验收

同前命令组。分支 ShineBreaker/w33-native-dotfiles，child worktree。注意与 W32 并行，文件冲突面：W32 动 channeldb/config/gui 的服务渲染，你动 gui 的 dotfiles 页与 internal/dotfiles——config.go 都有改动，先拉最新 main 再开工，冲突时按 main 优先手动合并。
