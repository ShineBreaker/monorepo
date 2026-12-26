# 设计原则

> 打卡啦的视觉与交互设计准则。新增界面或调整既有界面时，先读本文件；本文件记录的是「为什么这么做」，怎么实现见代码。
> 本文件服从 [全局设计准则](../DESIGN.md)；与全局准则冲突时以全局准则为准。

## 1. 色彩：单一调色板来源

- **Material You 动态取色优先**：Android 12（API 31）及以上，应用与小部件共用同一套由壁纸推导的系统调色板（Compose 侧 `dynamicLightColorScheme` / `dynamicDarkColorScheme`）。用户换壁纸或切主题色，应用与小部件颜色一起变。
- **静态色为降级方案**：API 29/30 无动态取色，回退到 `Theme.kt` 中的品牌静态配色（`LightColorScheme` / `DarkColorScheme`）。深色模式必须使用经过 WCAG AA 对比度校验的独立深色容器色（禁止复用浅色模式的 `PrimaryContainer`/`ErrorContainer`）。动态与静态两套色在代码里走同一个 `ColorScheme` 接口，调用方不感知差异。
- **实心表面分层，禁用粉彩分组块**：遵守全局设计准则第 4、5 条——卡片一律采用实心表面色分层（未完成 `surfaceContainerLow`，已完成 `surfaceContainerLowest`，零阴影），不再用半透明粉红/浅绿底色区分完成态；强调色与语义成功绿（`DakalaColors.success()` / `successContainer()` 双模自适应）严格留给进度条、连击徽标、勾选图标与全清横幅。
- **小部件与应用同色**：小部件的取色不走 `colors.xml` 里写死的另一份调色板，而是与应用同一来源（`WidgetPalette` 从 `ColorScheme` 取值）。任何颜色只定义一次。
- **语义色归位**：状态含义固定——未完成/逾期/错误用 `error` 系，完成/达标用 `primary`/`DakalaColors.success()` 系，弱化信息用 `onSurfaceVariant`。小部件 RemoteViews 不能引用 Compose 主题，统一经 `WidgetPalette` 把 `ColorScheme` 拍平成具体色值。

## 2. 明暗模式：自动跟随系统

- 应用内由 Compose `isSystemInDarkTheme()` 驱动，天然跟随系统。
- **小部件按当前模式单次构建**：色值在构建时按 `WidgetPalette.current()` 烘焙进 RemoteViews 动作列表；系统配置变化广播（`ACTION_CONFIGURATION_CHANGED`，manifest 可声明的豁免广播）在明暗位变化时触发重绘，切深浅色约一秒内跟随。
- **不用 `RemoteViews(a, b)` 双视图构造器**：它的语义是 (landscape, portrait) 按尺寸选版，不是 (light, dark) 按主题选版——竖屏永远应用第二份，曾被误当明暗机制导致浅色模式下仍渲染深色版。（动态色值是运行时计算的，也无法走 layout-night/setColor 资源限定符路线。）

## 3. 小部件视觉

- **半透明底**：背景是独立的 `ImageView` 层（`widget_bg`），圆角由形状 drawable 提供，颜色经 `setColorFilter` 染色，透明度经 `setImageAlpha` 应用用户设置。内容层（文字、列表、图标）保持不透明，保证可读性。
- **半透明下保住对比度**：壁纸会从半透明底透出来吃掉文字对比，配色要为此补偿——背景色不用裸 `surface`，而是在其上向极端方向偏移（深色模式更黑、浅色模式更白）；次级文字不用 `onSurfaceVariant`（半透明底上太灰），用 `onSurface` 混入 30% `onSurfaceVariant` 的实体色 `secondary`；完成绿按明暗分档（深亮/浅深）；完成态标题用删除线标识而不是单纯降色。
- **圆角半径 16dp**，与 Material 3 卡片一致；内容内边距 12dp。
- **透明度可调**：范围 10%–100%，默认 90%。值存 `app_settings` 表（`widget_opacity`），改动后立即触发小部件重绘。低于 10% 不允许——内容悬浮在桌面上会丢失边界。默认值取高不取低：用户要更透可以手动降，但默认必须先保证可读。
- **Tab 仅文字着色与紧凑剩余计数**：选中 Tab 用 `accent` 文字色、未选中用 `secondary`，不做底框/胶囊——半透明底上再叠一层色块会削弱「浮于壁纸」的观感，文字染色已足够区分。为适应 3×2 紧凑宽度，Tab 文案收短为「待办 / 应用 / 打卡」，仅当有未完成项时追加数字（如 `待办 3`）。
- **高频一键动作直达**：
  - 顶栏标题显示当前 Tab 进度（如 `待办 2/5`、`打卡 4/4 ✓`）与下方 3dp 细进度条，点击标题或空态直达 `MainActivity` 对应 Tab（`singleTop` + `EXTRA_INITIAL_TAB`）。
  - 顶栏右侧提供 `+` 快捷按钮：待办 Tab 直达全功能新建待办窗口，自定义打卡 Tab 直达新建打卡窗口，应用 Tab 直达应用选择页。
  - 列表项触控高度不小于 `44dp`：点击应用项直接启动目标应用（附剩余时长与启动箭头示能），点击自定义打卡项与待办项直接就地切换完成状态并即时重绘（自定义行展示当前连击天数，待办行展示优先级与逾期/今日截止提示）。
- **默认仅未完成待办与过滤空态**：待办列表默认只显示未完成任务；设置页「小部件待办」开关打开后显示全部任务，未完成排最前（组内保持文件顺序）。空态判定必须作用于**过滤后的列表**——文件有待办但全部已完成且未开启「显示全部」时，显示「今日待办已全部完成！」而非空白列表。
- **RemoteViews 白名单与 Android 12+ 交互红线**：
  - `apply()` 逐条反射调用，只允许 `@RemotableViewMethod` 方法（严禁 `setSelected`；进度条 drawable 使用具体色值避免宿主主题解析失败）。
  - 列表项点击模板 `setPendingIntentTemplate` **必须使用显式 Component Intent + `PendingIntent.FLAG_MUTABLE`**，否则 Android 12+ 会静默丢弃 `fillInIntent` 参数导致全部列表点击失效。
  - `onReceive` 中所有读写与重绘均需在 `goAsync()` 保护下执行。

## 4. 设置页

- **每个设置项必须显示当前值或默认值**：标题在 `headlineContent`，当前值在 `supportingContent`。不允许只写「设置 XX」而不展示现状——用户应该不看二级界面就知道当前配置。
- **按用途分区**：「打卡」「待办」「小部件」「权限」，用分区头分隔，不堆成一个长列表。
- **点击行即编辑**：整行可点，修改入口是对话框（时间选择、时长输入、透明度滑杆）、开关（如小部件标签页范围）或系统界面（文件选择、权限页），页内不做就地展开编辑。开关型设置同样遵守「显示当前值」规则——`supportingContent` 同步显示开/关对应的语义文案。
- **状态型条目可点跳外**：权限行显示「已授权/未授权」，未授权点击直达系统设置页。
- **入口即图标**：主界面右上角齿轮图标直达设置页，不再用三点菜单收纳零散入口。

## 5. Org 待办编辑

- **org 文件是唯一数据源**：应用内不维护副本，每次操作都重新读文件、按行号定位、最小化改写后整体写回。外部（Emacs/syncthing）修改在下次刷新即生效，行号失效时操作安全返回 false。
- **编辑只做最小 diff**：改标题/状态/优先级/tags 只重写 headline 行，层级与星号间距原样保留；SCHEDULED/DEADLINE 只重写 planning 行中对应条目，行上 CLOSED 与其他内容不受影响；状态跨过完成边界时自动补/删 `CLOSED` 时间戳，与 Org 的记账习惯一致。
- **删除范围到下一个标题为止**：标题行 + planning + 正文整块移除，子标题不删——它们是独立条目，用户删父条目时不应连带丢失。
- **写后双刷新**：应用内重读文件 + 通知小部件重绘（`reloadAfterWrite` 收口），任何写路径都不许只刷一边。
- **删除必须二次确认**：编辑对话框内嵌删除入口（错误色），点击后弹确认框。直接改 org 文件，没有回收站。
- **创建与编辑共用全功能表单**：新建待办与编辑待办统一使用 `TodoEditorDialog`（不再用单行输入框敷衍创建）。创建即支持状态、优先级（无/A/B/C）、已有标签一键复用、计划时间（`SCHEDULED`）与截止时间（`DEADLINE`）及「今天 / 明天 / 下周」快捷日期；主按钮严格使用「动词 + 对象」（「创建待办」/「保存待办」）。
- **紧凑筛选与紧迫度分级**：待办列表顶部提供单行横滑模式筛选（全部 / 未完成 / 今日/逾期 / 高优）、按需展开的搜索框与热门标签条，不长期霸占首屏高度；卡片直接呈现逾期天数（`error`）、今天截止（`primary`）与今日计划（`secondary`）。
- **功能边界（相对 Orgzly 的轻量取舍）**：支持自定义状态工作流、优先级、tags、SCHEDULED/DEADLINE 日期、CLOSED 记账、全字段创建/编辑/删除/切换、紧迫度筛选与小部件一键勾选；不做复杂查询语法、repeater/警告期、笔记正文编辑、多笔记本与同步——本项目聚焦「快速总览 + 零摩擦打卡/勾选 + 全功能轻编辑」的核心路径。

## 6. 设置存储

- 全部用户设置存 Room `app_settings` 表（key-value），键名集中在 `AppSetting` companion 常量，默认值回退逻辑收敛在领域模型（如 `NotificationTime.parse`、`WidgetOpacity.parse`），读写两侧不各自 hardcode 默认值。

## 7. 组件选型：Material 3 Expressive 优先

- **expressive 组件优先**：material3 1.5.x 已带的 M3 Expressive 组件优先于经典组件——进度指示用 `LinearWavyProgressIndicator`（波浪形），不确定加载用 `LoadingIndicator`（形变），底部操作条用 `HorizontalFloatingToolbar` + FAB，主 Tab 行用 `PrimaryTabRow`，切换语义用 `IconToggleButton` / `Checkbox`，计数徽标用 `Badge`，搜索栏用 `AppBarWithSearch` + `SearchBarState`/`TextFieldState`。
- **实验 API 注解隔离**：仍挂 `@ExperimentalMaterial3ExpressiveApi` 的 API 只在调用点 `@OptIn`，不沉淀进主题层；组件稳定化后逐个摘除注解。
- **自绘不引第三方样式库**：expressive 覆盖不到的自定义件（滚轮选择器、emoji 网格、7 天节律条与全清一次性粒子反馈）沿用 `MaterialTheme.colorScheme` / `shapes` 取料，与第 1 节调色板规则同源，不出现硬编码色值。

## 8. 每日仪式感与正反馈系统

为避免打卡应用沦为冰冷的一次性清单，主界面参考 Streaks、HabitKit 与 Loop Habit Tracker 的正反馈机制，在严格遵守 90/9/1 克制原则的前提下提供持续动力：

- **今日总览与 7 天节律条（`DailyRhythmSummaryCard`）**：应用打卡与自定义打卡列表顶部展示今日等宽完成分数（`tnum`）、平滑波浪进度条（220ms 可打断过渡）、全清连击胶囊与近 7 天节律格（未开始 / 部分完成 / 全清三阶染色，今日格加 `primary` 描边）。待办页顶部展示轻量完成进度与逾期数摘要。
- **卡片级微节律与宽限连击（`MiniRhythmDots`）**：每张应用与自定义打卡卡片内嵌 7 天微点阵与当前连击天数；连击遵循宽限规则（今日未打但昨日已打时保留连击，不制造清晨挫败感）。
- **全清时刻与触感回响**：当用户完成当日最后一项（未完成数由 `> 0` 变为 `0`）时，触发触感反馈并在顶部呈现 `AllClearCelebrationBanner` 与一次 700ms 克制几何粒子散开动效（绝不循环，首次打开即全清时不重复触发）。自定义打卡勾选带轻弹簧弹跳回落（`1f → 1.22f → 1f`），列表项状态切换走 `Modifier.animateItem()`。
- **乐观撤销与建设性空态**：自定义打卡与待办勾选直接生效，底部通过 `Snackbar` 给出「撤销」退路（新操作自动顶掉旧条，不堆积）；所有空态使用 `ConstructiveEmptyState`（矢量图标 + 原因 + 唯一主操作按钮）；所有 Tab 支持下拉刷新与未完成计数 `Badge`，列表底部预留 `88dp` 避开 FAB 遮挡。
- **辅助字号与等宽数字底线**：全站 `Typography.labelSmall` 不低于 `12sp`，所有进度计数、时长与连击天数统一启用 `fontFeatureSettings = "tnum"`。
