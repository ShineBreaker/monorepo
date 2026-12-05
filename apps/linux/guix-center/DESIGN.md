---
version: alpha
name: Guix Center
description: Guix System 桌面控制中心的设计系统。信息结构学 Windows 设置，成分学 Adwaita，配色与组件形态以 Material Design 3 Expressive 为主。
---

# Guix Center 设计系统

## 设计意图

Guix Center 是控制中心，不是展示品。它的全部视觉工作服务于一件事：**让非技术用户在配置、部署、世代三个认知层级里不迷路**。因此本系统的参照系按职责分工：

- **Windows 设置**贡献信息架构：左侧栏分组导航、顶部状态横条、卡片内分区、页面浅层级（最多两级）。用户在任何页面都应该能回答「我在哪、这层还有什么、怎么回去」。
- **Adwaita（GNOME 40+）**贡献桌面成分：圆角卡片、宽幅留白、标题与正文的两级对比、行内动作的克制排布。
- **Material Design 3 Expressive**贡献配色体系与组件形态：全套 MD3 颜色角色（primary/secondary/tertiary/surface 系列/container 系列/outline 系列/error），形状用 MD3 的全圆角尺度，状态反馈用 container 对（`primary_container` 底 + `on_primary_container` 字）。**配色是本系统权重最高的参照**——因为用户的桌面（nosdshell）本身就是 Material You 动态取色体系，控制中心必须与桌面同色同调，而不能像 Windows 应用那样自带一套孤立配色。

明确拒绝的：Fluent 的亚克力/云母材质（Linux 桌面无对应物且徒增 GPU 成本）、Windows 11 的标题栏云母高亮、MD3 的浮动动作按钮 FAB（桌面控制中心没有移动端的拇指热区问题）、任何装饰性插画与营销式排版。

## 颜色

颜色是本系统的第一等公民，也是唯一允许「随外部环境变化」的设计维度。

### 架构：三态配色

1. **跟随桌面（默认）**：配色由 nosdshell 的模板管道注入——用户换壁纸，控制中心跟着换调。这是 Material You 的桌面延伸，也是本设计与普通「支持主题」的本质区别：主题不是应用内的偏好，是桌面的属性。
2. **MD3 基准回退**：nosdshell 管道缺失或 theme.json 不存在时，用 MD3 baseline 配色（下面 tokens 的值），浅深两套随系统明暗。
3. **手动覆盖**：用户可以在设置里锁定一套配色不再跟随桌面（高级选项，默认关闭）。

### 角色映射纪律

界面任何一处颜色必须来自下表的角色，禁止就地取色值：

| 用途 | MD3 角色 | 说明 |
|---|---|---|
| 窗口底 | `surface` | 内容区大背景 |
| 卡片/侧栏底 | `surface_container` | 卡片与侧栏同一层级，靠边框分隔 |
| 悬停/按下 | `surface_container_high` / `surface_container_highest` | 交互反馈阶梯 |
| 卡片内嵌区（警告条、折叠组） | `surface_container_low` | 比卡片低半级的嵌入感 |
| 主行动（应用部署、确认） | `primary` 底 + `on_primary` 字 | 一页最多一个 |
| 次级行动（配置、移除、跳转） | `secondary_container` 底 + `on_secondary_container` 字 | MD3E 的 tonal button |
| 危险/错误 | `error` / `on_error` / `error_container` | 删除、冲突、失败状态 |
| 正向状态（已部署、已安装） | `tertiary` / `tertiary_container` | 状态徽标专用，不做按钮 |
| 正文/次级文字 | `on_surface` / `on_surface_variant` | 两级文字，无第三级 |
| 边框/分隔线 | `outline_variant` | 只用 variant 不用 outline——分隔是暗示不是强调 |
| 焦点环/选中 | `primary` 半透明 | 键盘导航与选择态 |

mygo 的 `ui.Theme` 字段是上表的子集，映射在 `internal/gui/theme.go`；guix-center 扩展角色（success/warning 等）从 MD3 角色派生，不新增色相。

```yaml
colors:
  primary: "#495D92"
  on_primary: "#FFFFFF"
  primary_container: "#DAE2FF"
  on_primary_container: "#001849"
  secondary: "#585E71"
  on_secondary: "#FFFFFF"
  secondary_container: "#DCE2F9"
  on_secondary_container: "#151B2C"
  tertiary: "#715573"
  on_tertiary: "#FFFFFF"
  tertiary_container: "#FBD7FC"
  on_tertiary_container: "#29132D"
  error: "#BA1A1A"
  on_error: "#FFFFFF"
  error_container: "#FFDAD6"
  on_error_container: "#410002"
  surface: "#FAF8FF"
  on_surface: "#1A1B21"
  on_surface_variant: "#45464F"
  surface_container_lowest: "#FFFFFF"
  surface_container_low: "#F4F3FA"
  surface_container: "#EEEDF4"
  surface_container_high: "#E8E7EF"
  surface_container_highest: "#E3E2E9"
  outline: "#757680"
  outline_variant: "#C5C6D0"
```

上表是 MD3 baseline 浅色，作为回退与参照。暗色对应值在 `internal/gui/theme.go` 的实现里一并给出，取 MD3 baseline dark 的对应角色。

## 字体排印

系统字体（GTK 平台的 fontconfig 默认），中文落 Noto Sans CJK，西文落 Inter 或 Cantarell 一族；等宽用 JetBrains Mono 或 system mono。**控制中心不指定品牌字体**——它是系统组件，用系统的字。

层级克制为五级，全部 sentence case：

```yaml
typography:
  page-title:
    fontSize: 22px
    fontWeight: 600
    lineHeight: 1.25
    usage: 页面标题，一页一个
  card-title:
    fontSize: 15px
    fontWeight: 600
    lineHeight: 1.3
    usage: 卡片标题与集合名
  body:
    fontSize: 13px
    fontWeight: 400
    lineHeight: 1.5
    usage: 正文、描述、行内容
  label:
    fontSize: 12px
    fontWeight: 500
    lineHeight: 1.3
    usage: 按钮、徽标、字段标签
  caption:
    fontSize: 11px
    fontWeight: 400
    lineHeight: 1.4
    usage: 时间戳、路径、辅助说明；禁用更小字号
```

代码与路径用等宽 12px（比正文小一档，与 label 同频）。禁止斜体表达语义，禁止用字色大小区分超过两级。

## 形状与空间

MD3E 的圆角尺度，按组件尺寸递增：

```yaml
shape:
  radius-xs: 4px
  radius-sm: 8px
  radius-md: 12px
  radius-lg: 16px
  radius-full: 999px
spacing:
  base: 4px
  card-padding: 16px
  card-gap: 12px
  section-gap: 20px
  page-padding: 24px
  sidebar-width: 240px
```

- 按钮、输入框、小徽标：radius-sm；开关、选中的侧栏条目：radius-full。
- 卡片：radius-md，无边框阴影——Linux GTK 平台的阴影不可控，分隔靠 `outline_variant` 细边框（1px）与底色阶梯。
- 对话框：radius-lg。
- 间距一律 4 的倍数；卡片内边距 16，卡片间距 12，页面边距 24。
- 密度基调是「桌面紧凑」：Adwaita 的呼吸感打八折——行高与留白比 GNOME 默认收紧约 15%，因为控制中心的信息密度天然高于一般应用。

## 成分

### 侧栏（Windows 设置式）

左侧 240px 固定宽。分四组：部署（独立置顶）、配置（软件/服务/系统/各领域页/机器）、插件页（动态）、文件与设置（置底）。当前页 `primary_container` 底 + `on_primary_container` 字 + radius-full 的 pill 形选态——这是 MD3E navigation drawer 的标准选态，也是与 Windows 设置选态的视觉交集。条目前缀 20px 图标，单排一行，溢出省略。

### 状态横条（配置页顶部）

仓库路径、分支、待应用数、未提交数、频道落后数五个事实一行排开。这行的语义是「仓库现在的健康度」：正常事实用 `on_surface_variant` 灰字，需要注意的（有待应用、有落后）用 `tertiary_container` 徽标，必须处理的（未提交、冲突）用 `error_container` 徽标。一行放不下时优先压缩路径（中间省略），徽标永不换行。

### 卡片与行

卡片是内容的唯一容器。卡内分区用「标题行 + 行列表」：行高 36-44px，行内左文右控件。行的悬停用 `surface_container_high` 整行染色（Adwaita 的 row hover）。展开行向下展开，展开区底色 `surface_container_low` 表示嵌入。

### 按钮三级

1. **filled**：`primary` 底——一页一个的主行动（应用、部署）。
2. **tonal**：`secondary_container` 底——行内动作（配置、移除、打开板块）。这是 MD3E 相对 MD2 的关键成分，也是 Adwaita 的 secondary 按钮的对应物。
3. **text**：无底字色 `primary`——跳转、查看、取消等弱动作。

危险动作用 text 按钮 + `error` 字色，不做红填充按钮（红色填充是移动端的拇指保险，桌面不需要）。

#
## 两条交互裁决（2026-12-05 第二批）

**图标是烘焙色不用 currentColor。** mygo 的 SidebarItem 把图标色与
选中态颜色绑在同一个 Accent 通道（macOS 风格假设），MD3 导航抽屉的
「未选中 on_surface_variant 灰、选中浅蓝胶囊内深蓝」无法表达。烘焙后
图标恒定灰色、选中不变色，与 Finder、Windows 设置同类；明暗两套由
bakeIcons 随显示模式切换重解析。

**服务行没有「开关」。** 配置文件是程序的序列化格式，注释切换会在
文件里留下死数据，且与「移除」语义重叠：在 = 启用，不在 = 没有。
行首是常驻多选框，勾选后底部浮现批量条：批量移除、批量聚类到
用户指定的集合（现有 define 或新建领域）。显示模式（跟随系统/
浅色/深色）在设置 › 外观，主题是桌面属性由 nosdshell 渲染，
显示模式是应用内覆盖。

## 偏好行（字段编辑的解剖学，2026-12-05 追加）

服务展开区与字段页的每一行是实体行容器，不是漂移的两个元素：

- 行最小高 40px，左右内边距 16px；行与行之间 1px `outline_variant` 分隔线，最后行无分隔。
- 行内三段：标签列固定 200px（左），副标题在标签正下方（12px `on_surface_variant`，最多两行），控件右对齐且与标签同一行垂直居中。标签超出省略，永不裁字。
- 值的形态决定控件：字面量（字符串/数字/枚举/布尔）行内直接编辑；符号引用显示符号名加「代码片段▸」按钮，编辑在符号的定义处进行；gexp 与不透明值单行省略加「代码片段▸」，编辑走字段级片段替换。**每个值都必须有编辑路径**，不存在只能看的值。
- 列表值（字符串/符号列表）用 chip 流：已有项横向排列可逐个删除，末尾一个添加输入框；禁止「值一列、输入框另一行」的纵向漂移。
- 字段按名称族分组（身份/生命周期/进程/其他），组间 12px 小标题加分组容器（radius-md 细边框），不长串平铺。
- 编辑反馈在行内：提交失败的原因显示在该行控件下方，`error` 字色。

### 开关与选择

开关用 MD3 形：track `surface_container_highest`，开时 track `primary`、thumb `on_primary`。多选态（服务分类）行首出现 checkbox，进入选择态时页面顶部浮出动作条（`surface_container_high` 底），条内是「分类到领域」与计数。

### 对话框

模态，宽 440-520px，radius-lg。标题 + 正文 + 按钮行右对齐。snippet 编辑器是对话框内嵌的等宽文本区，底色 `surface_container_low`。

## 动效

桌面控制中心几乎不动效。允许的只有：悬停/按下的色阶过渡（100ms）、展开行的展开（150ms）。禁止页面切换动画、禁止骨架屏、禁止任何循环动画（加载用确定性文案「正在加载频道索引…」而不是转圈——转圈留给真正无确定进度的外部命令）。

## 图标

20px 线性图标，stroke 1.5px，风格取 Lucide/Material Symbols outlined 的交集（都是线性、圆角接头）。一条铁律：**图标必须有文字伴随**，控制中心没有纯图标按钮——这不是移动端的寸土寸金。

## 主题注入管道

nosdshell 的模板机制接管配色生成：

```
nosdshell 取色（壁纸/方案）
  → 模板 ~/.config/nosdshell/templates/guix-center.json 渲染占位符
  → 输出 ~/.local/state/guix-center/theme.json
  → guix-center 启动读取 + 文件监控热更新
```

theme.json 的 schema 是 MD3 角色名到 hex 的平坦映射（`{"primary": "#…", "on_primary": "#…", …}`），浅深两个顶层键 `light`/`dark`。guix-center 跟随系统明暗选一套；管道缺失时回退 MD3 baseline。模板文件与 user-templates.toml 片段随本设计一并交付在 `assets/theming/`。
