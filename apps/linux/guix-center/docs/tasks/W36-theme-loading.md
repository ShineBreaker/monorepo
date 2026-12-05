# W36 主题加载与 MD3 配色落地 — internal/gui + theme

## 背景

必读 DESIGN.md（仓库根，设计系统全文）与 assets/theming/（nosdshell 模板资产）。本任务把配色从 mygo 默认主题切换为 DESIGN.md 的 MD3 角色体系。

## 范围

### T1 theme.json 加载器（internal/gui/theme.go 或独立 internal/theme）

- 读取 `$XDG_STATE_HOME/guix-center/theme.json`（默认 ~/.local/state/guix-center/theme.json）：schema 是 `{"light": {role: hex…}, "dark": {…}}`，DESIGN.md「主题注入管道」一节有说明，assets/theming/guix-center-template.json 是全字段实例。
- 缺失/损坏/字段不全：回退 MD3 baseline（DESIGN.md colors 表的浅色值 + 你按 MD3 baseline dark 推导的暗色值，写死在代码里作为常量）。部分字段缺失时用 baseline 同名字段补齐，不整份丢弃。
- 文件监控热更新（fsnotify 不可用就 2 秒轮询 mtime，stdlib only）：变化后重建 theme 并触发窗口重绘。热更新失败（写到一半的坏 JSON）保留上一份好主题。
- 明暗选择：跟随系统（mygo 的 Theme().Dark 或 GTK 设置）；theme.json 同时给两套。

### T2 MD3 角色到 ui.Theme 的映射

按 DESIGN.md 角色映射表。ui.Theme 没有的角色（surface_container_low 等 container 阶梯、tertiary、error_container）定义为 guix-center 自己的扩展结构 `Palette`，GUI 组件统一从 Palette 取色，禁止就地取色值。映射纪律：
- Background ← surface；Surface ← surface_container；SurfaceHover/Pressed ← surface_container_high/highest；Border ← outline_variant；Text/TextMuted ← on_surface/on_surface_variant；Accent 系 ← primary 系。
- 状态徽标：deployed/成功 ← tertiary_container 底 + on_tertiary_container 字；注意/警告 ← tertiary 系转述（或用 secondary_container，报告里说明取舍）；错误/冲突/危险 ← error_container 底 + on_error_container 字。
- 按钮三级：filled（primary 底 on_primary 字）/tonal（secondary_container 底）/text（无底 primary 字）——按 DESIGN.md 成分节落地，现有点位逐个核对。

### T3 形状与密度对齐

按 DESIGN.md shape/spacing tokens 全仓核对：卡片 radius 8→12（radius-md）、对话框 14→16、按钮/输入 radius-sm=8、侧栏选态 pill（radius-full）+ primary_container 底。页面边距 24、卡片间距 12、卡内边距 16。这项是细节打磨，用截图逐页核对（部署/软件/服务/系统/网络/机器/插件页）。

### T4 验证

- 无 theme.json 时 baseline 浅色渲染正确（截图）。
- 手写一份 theme.json（从模板渲染或手工改几个显眼颜色）放到 ~/.local/state/guix-center/，热更新生效（截图对比）。
- 全量测试 + race + gofmt + mygo vet。

## 验收

同前命令组。分支 ShineBreaker/w36-theme-loading，child worktree。注意 main 刚合并了 W35，先同步。

## 不做

- 字体更换（系统字体是裁决）。
- 动效系统。
- 设置页的主题手动覆盖 UI（三态里的第三态，后续任务）。
