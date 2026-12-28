# 更新日志 (Changelog)

本项目的所有重要更改都将记录在此文件中。

格式基于 [Keep a Changelog](https://keepachangelog.com/zh-CN/1.0.0/)，
并且本项目遵循 [语义化版本](https://semver.org/lang/zh-CN/)。

## [Unreleased]

## [1.4.0] - 2026-12-27

### 新增

- **每日仪式感与正反馈系统**：应用打卡与自定义打卡页新增今日总览卡片（等宽完成计数、平滑波浪进度条、全清连击胶囊与近 7 天节律热力条），卡片内嵌 7 天微点阵与连击天数（宽限规则：今日未打但昨日已打时保留连击）；完成当日最后一项时呈现全清庆祝横幅与一次性克制粒子动效
- **全功能待办创建与紧迫度筛选**：新建待办与编辑待办统一使用全功能 `TodoEditorDialog`（创建即可设置状态、优先级、复用文件内已有标签以及计划/截止日期的「今天 / 明天 / 下周」快捷预设）；待办页新增紧凑横滑筛选条（全部 / 未完成 / 今日/逾期 / 高优 + 热门标签 + 按需展开搜索框）、逾期/今日截止提示及轻量进度摘要
- **桌面小部件高频一键交互**：新增顶部今日进度标题与细进度条、Tab 未完成剩余计数、`+` 快捷新建按钮（待办/自定义直达对应新建弹窗，应用直达应用选择页）、点击标题/空态直达主应用对应 Tab（`singleTop`），以及行内剩余时长、启动示能、习惯连击与待办紧迫度展示
- **交互体验增强**：自定义打卡与待办勾选接入触感反馈、轻弹簧缩放动画与底部乐观撤销 Snackbar；三个 Tab 均支持下拉刷新（`PullToRefreshBox`）与 Tab 未完成计数 `Badge`；空态统一升级为带直接行动按钮的建设性空态
- **架构文档留档**：新增 `docs/dakala/ARCHITECTURE.md` 记录全模块职责、Mermaid 数据与交互时序图、连击算法、小部件 `FLAG_MUTABLE` / `goAsync()` 红线与缓存失效矩阵

### 修复

- **桌面小部件列表项点击完全失效**：三个列表点击模板由 `PendingIntent.FLAG_IMMUTABLE` 改为显式 Component Intent + `FLAG_MUTABLE`，修复 Android 12+ 静默丢弃 `fillInIntent` 参数导致点击应用、打卡与待办无反应的问题；`onReceive` 全部异步分支统一加 `goAsync()` 保护；修复待办全部完成后未开「显示全部」时小部件空白的问题
- **深色主题与视觉层级**：修复 `DarkColorScheme` 错误复用浅色容器色值的问题，彻底移除粉彩背景卡片改为 M3 实心表面分层，辅助字号下限提升至 12sp，列表底部留白避免 FAB 遮挡，顶部刷新按钮按当前 Tab 刷新（含 Org 待办）
- **多应用未达标通知文案**：修复多个应用时长不足时只显示第一个应用分钟数的问题，改为逐应用展示已用时长

### 性能

- **进程内缓存**：新增 4MB 字节上限 `AppIconCache`（按 `lastUpdateTime` 自动失效）消除主界面、应用选择页与小部件滚动时的重复图标解码；新增 5 秒短 TTL + Epoch 防陈旧写回的 `WidgetDataCache` 消除小部件 Provider 与列表工厂双倍取数
- **数据库与刷新收敛**：复用既有 `usage_records` / `custom_check_records` 表零迁移支持 60 天连击历史查询并在数据无变化时跳过重复写库；`MainViewModel.refreshUsageStats` 改为 `Mutex` 串行合并；`SettingsViewModel.refresh` 改为单次 SQL 批量读取全部设置项；清理零调用 `NotificationWorker.cancelNotification` 与 3 处 `hiltViewModel` 废弃导入告警

## [1.3.0] - 2026-12-02

### 改进

- **Material 3 稳定版**：`material3` 1.5.0-beta02 → 1.5.0 正式版，编译与现有 Expressive 界面兼容
- **用量批量聚合**：多应用打卡时长从「每个应用各排序一次全部事件」改为「全体事件只排序、扫描一次」，同轮基准 60/200 应用分别约 6.5–7.4× / 35–39×；只保留被监控包名的事件对象，批量路径与逐包路径共用同一状态机，新增等价性单测
- **界面生命周期与列表更新**：Activity 改用 `collectAsStateWithLifecycle`，不可见时停止收集；应用/自定义打卡列表补稳定 key，待办排序与分区按输入缓存，减少无效重组
- **应用选择加载**：PackageManager 查询、应用名读取、监控列表读取与保存移到 IO 线程，消除进入应用选择页时的主线程磁盘/包管理开销
- **启动与恢复去重**：初始化用量刷新进行中时跳过 onResume 的重复周期检查；待办 org 文件仅在停留在待办页时于恢复时重读，避免每次启动都做 SAF 读文件与全量解析

## [1.2.3] - 2026-10-28

### 修复

- **滚轮预设跳转被截停**：时长/重置时间对话框中点预设，滚轮只滚 1~3 格而非到达目标值——`animateScrollToItem` 动画途经的中间项被逐帧回传打断自身；落定上报改为滚动停止后触发，外部驱动滚动期间抑制回传（用户手势接管即恢复）

## [1.2.2] - 2026-10-28

### 修复

- **应用选择页底部实色横带**：`HorizontalFloatingToolbar` 误放在 Scaffold `bottomBar` 槽，槽区预留布局高度露出底色形成不透内容的横带；移至 `floatingActionButton` 槽（`FabPosition.Center`）恢复悬浮语义，列表底部留白避免末行被工具栏遮挡

## [1.2.1] - 2026-10-28

### 修复

- **修复升级清空全部数据**：v1.1.0 → v1.2.0 时 Room v3→v4 无显式迁移路径，destructive fallback 删表重建，监控应用、使用记录、自定义打卡与设置全部丢失。新增 `Migration(3,4)`（`ALTER TABLE app_items ADD COLUMN resetTimeMinutes`），从 v3 升级保留全部数据；fallback 仅作未映射版本兜底。**已在 1.2.0 完成升级的设备数据不可恢复，请从 1.1.0 直接升到本版**

## [1.2.0] - 2026-10-28

### 新增

- **每日重置时间**：打卡周期的日界不再固定零点，可设置每天几点「翻篇」（默认 00:00）；全局默认值在设置页「默认重置时间」项修改，单个应用可覆盖为任意时刻（常用 23:00 / 04:00 快捷预设），也可恢复「跟随全局」；自定义打卡记录与小部件跟随全局重置点
- **滚轮选择控件**：时长阈值（时:分:秒）与时间选择（时:分）改用吸附式滚轮，替代此前难用的文本输入；时长对话框带 5/10/30/60 分钟预设
- **应用级设置入口**：应用卡片齿轮改为「目标时长 / 重置时间」两级设置对话框，重置行实时显示应用当前生效值

### 改进

- **使用时长统计**：日聚合桶（`queryUsageStats`）换成前台事件流聚合（`queryEvents`），支持任意重置边界；跨重置点未退出的会话经事件回溯计入，窗口起点前后台切换、Activity 乱序事件均可正确计入；时长显示支持小时级（如「1小时5分钟」）
- **跨周期自动刷新**：主界面 onResume 按「每应用重置点 + 周期日期键」快照检测翻篇，不再只认自然日零点
- Room 数据库 v3 → v4（`app_items` 新增 `resetTimeMinutes` 列，`app_settings` 新增 `default_reset_time` 键；沿用 destructive fallback）
- **Material 3 Expressive 迁移**：material3 1.3.1 → 1.5.0-beta02（1.4.0 stable 把实验 API 标为 internal，expressive 组件仅 1.5 线可用），全界面换用 expressive 组件——进度条改 `LinearWavyProgressIndicator`（波浪形）、加载态改 `LoadingIndicator`（形变）、应用选择底部操作条改 `HorizontalFloatingToolbar`+FAB、搜索栏改 `AppBarWithSearch`（SearchBarState/TextFieldState API）、主 Tab 改 `PrimaryTabRow`、打卡/待办勾选改 `IconToggleButton`、应用多选改 `Checkbox`、分区计数改 `Badge`、对话框内次要动作改 `OutlinedButton`；`ListItem`/`Slider` 同步迁移到 1.5 新签名（content lambda / SliderState）
- **应用图标加载**：监控卡片与应用选择行的图标读取/解码/灰度化移出组合线程（`produceState` + IO），列表滚动不再在主线程做磁盘 IO 与像素遍历

### 技术细节

- 新增 `DayResetTime.kt` - 重置时间值对象（HH:mm 解析/格式化、周期起点、周期日期键）
- 新增 `WheelPicker.kt` - 可复用滚轮组件（LazyColumn + 吸附惯性）
- `UsageStatsUseCase.kt` - `AppUsageQuery`（包名+重置点）批量查询，`foregroundSeconds` 纯函数可单测
- `DayStamp.kt` / `DayStampTest.kt` 删除，由 `DayResetTime` 取代（新增 `DayResetTimeTest` 8 条 + 事件聚合用例 11 条）
- composeBom 2025.01.00 → 2025.12.01（Compose 1.10）；compileSdk 36.1 → 37.2（material3 1.5 要求 ≥37，targetSdk 保持 36 不引入新运行时行为约束）
- `settings.gradle.kts`：非 CI 构建把阿里云镜像提前于 `google()`——`dl.google.com` 不可达时网络错误会直接终止解析而不回退镜像

## [1.1.0] - 2026-10-22

### 新增

- **待办完成倒序**：待办列表已完成分组按 CLOSED 完成时间从晚到早排序，最近完成的排最前；无 CLOSED 的沉底，组内保持文件顺序；小部件「显示全部」模式同样生效

### 改进

- **小部件图片图标内存**：按目标尺寸采样解码（4000×3000 原图解码产物从约 48MB 降到约 180KB），消除 Binder 事务超限风险；列表滚动不再每行重复磁盘解码
- **小部件刷新开销**：待办/自定义打卡取数从每个部件实例一次降为全部件共享一次；onUpdate 移出主线程，消除 ANR 风险
- **用量统计查询**：批量时长计算从 O(N×M) 降为 O(N+M)，查询移出主线程，主界面刷新不再卡帧
- **图片卡片解码**：自定义打卡卡片与编辑预览的图片解码移出组合线程并按目标尺寸采样，列表滚动更流畅

### 修复

- **小部件点击跳转无反应**：Android 10+ 禁止广播接收器在后台启动 Activity，应用项点击改经透明代理 Activity（`PendingIntent.getActivity`）转发到目标应用
- **图片图标重启失效**：选图改用 OpenDocument 并持久化读授权，应用重启后图标不再降级为首字母；存量临时授权的条目重新选一次图即永久生效
- **待办并发写丢失**：应用内与小部件同时写 org 文件时，后写者可能覆盖先完成者的修改导致打卡静默丢失；写路径已串行化
- **待办误改防护**：外部工具（syncthing/Emacs）修改文件导致行号平移后，点击小部件待办可能误切换另一条目；写回前现在校验条目身份指纹，不符即拒绝写入
- **移除失效的解锁刷新**：屏幕解锁刷新小部件的广播注册在 API 26+ 从未生效，已删除死代码；刷新兜底为 15 分钟周期与手动刷新

### 技术细节

- 新增 `WidgetLaunchActivity.kt` - 小部件应用项跳转的透明代理
- 新增 `app/src/test/java/com/dakala/app/benchmark/` - org 解析/写回与用量聚合的 JVM 性能基准（固定输入、预热后多轮取中位数）
- `OrgFile.kt` - 新增 `completionTime()`/`sortedForDisplay()` 排序扩展与 `NoteIdentity` 条目身份指纹
- `OrgTodoRepository.kt` - 写方法经静态 Mutex 跨实例串行化
- `UsageStatsUseCase.kt` - 单遍时长计算 + 批量按包名索引
- `CustomCheckComponents.kt` - OpenDocument 持久授权 + produceState 后台采样解码

## [1.0.7] - 2026-10-19

### 新增

- **设置页**：主界面右上角三点菜单升级为独立设置页，按「打卡 / 待办 / 小部件 / 权限」分区，每个设置项显示当前值或默认值；涵盖监控应用数量、通知时间、默认打卡时长、Org 待办文件、小部件透明度、小部件待办显示范围与使用情况访问权限状态
- **小部件透明度设置**：新增小部件背景不透明度设置项（10%–100%，默认 90%），修改后立即重绘小部件
- **小部件待办范围设置**：新增「小部件待办」开关，默认仅显示未完成任务，开启后显示全部任务（未完成排最前）
- **待办编辑与删除**：点待办卡片打开编辑对话框，可改标题、状态关键字、优先级（无/A/B/C）、tags、SCHEDULED/DEADLINE 日期；删除入口内嵌其中并二次确认；`OrgWriter` 新增 `updateNote`/`deleteNote`——headline 行与 planning 行按字段最小化改写，状态跨完成边界时自动维护 `CLOSED` 时间戳；删除移除标题到下一标题前的整块，子标题不受影响；任何写操作同时刷新应用内列表与小部件
- **设计原则文档**：新增 `docs/DESIGN.md`，记录配色、明暗切换、小部件与设置页的设计准则

### 改进

- **小部件半透明与动态取色**：小部件背景改为半透明圆角底，颜色与应用同源的 Material You 动态调色板（API 31+，含壁纸取色），API 29/30 回退到应用静态配色
- **小部件明暗自动切换**：按当前模式烘焙色值，经 `ACTION_CONFIGURATION_CHANGED` 广播在明暗位变化时自动重绘（弃用 `RemoteViews(landscape, portrait)` 双视图构造器——其为尺寸选版而非明暗选版，曾致浅色模式仍渲染深色版）
- **小部件半透明可读性**：背景色在 `surface` 上向极端方向偏移（深更黑/浅更白）；次级文字用 `onSurface` 混 30% `onSurfaceVariant` 的实体色替代 `onSurfaceVariant`；完成绿按明暗分档；完成态标题加删除线；默认透明度调至 90%
- **小部件 Tab 简化**：Tab 顺序改为待办优先，选中态仅用 accent 色文字区分、无底框（`setSelected` 非 `@RemotableViewMethod` 曾导致整条 apply 失败、宿主显示「载入窗口小部件时出现问题」）
- **小部件明暗模式列表色过期**：修复 `RemoteViewsService` factory 以 `by lazy` 缓存调色板、实例跨明暗切换存活导致浅色模式仍用深色文字的问题，改为每次 `onDataSetChanged` 重建调色板

### 技术细节

- 新增 `WidgetPalette.kt` - 把 Compose `ColorScheme` 拍平为 RemoteViews 可用的 ARGB 色值，统一应用与小部件取色来源
- 新增 `WidgetOpacity.kt` - 小部件不透明度领域模型（百分比存储 + 默认值回退），含 JVM 单测
- 新增 `SettingsActivity.kt` / `SettingsViewModel.kt` / `SettingsItems.kt` - 设置页及其组件
- 更新 `UsageWidgetProvider.kt` - 抽取 `createRemoteViews()` 构建明暗 RemoteViews 对，背景染色与透明度经 ImageView 层应用
- 更新 `WidgetService.kt` - 列表项文字与勾选图标改走 `WidgetPalette`
- 更新 `MainActivity.kt` / `MainViewModel.kt` - 三点菜单替换为设置页入口，迁移通知时间/默认时长设置到设置页
- 更新 `widget_usage.xml` / `widget_background.xml` - 背景改为独立 ImageView 层承载染色与透明度

## [1.0.6.1] - 2026-04-25

### 修复

- **跨天使用时长不刷新**：修复 1.0.6 遗留的问题，跨天后主界面仍停留在前一天的使用时长。原因是重新查询得到的数据与当前状态内容相等时被 StateFlow 去重，未触发 UI 更新
- **使用时长跨日桶穿透**：修复 `INTERVAL_BEST` 模式下，周/月/年级别的跨日统计桶被误用为当日数据的问题。表现为未打开过的应用仍显示前一日甚至更早的使用时长，直到手动打开该应用后才恢复正常

### 技术细节

- 更新 `UsageStatsUseCase.kt` - 新增 `getTodayTimeRange()`、`filterTodayStats()` 两个私有方法；`getAppUsageDuration()`、`getAppsUsageDuration()`、`getAllUsedAppsToday()` 的查询粒度由 `INTERVAL_DAILY` 改为 `INTERVAL_BEST`（前两者改用 `filterTodayStats()` 过滤）；`getAllUsedAppsToday()`、`getAppsUsageDurationInRange()` 的桶过滤条件从"有使用记录即可"改为"桶必须完全落在查询范围内"，并按 `lastTimeStamp` 降序去重，排除所有跨日大桶
- 更新 `MainViewModel.kt` - `checkDateAndRefresh()` 改调 `refreshUsageStats(forceReset = true)`，跨天刷新前先清空 `_todayUsageMap` 再重新查询写入，避免新旧数据内容相等时被 StateFlow 去重、界面不更新

## [1.0.6] - 2026-04-20

### 修复

- **跨天使用时长不刷新**：修复主界面在跨天后仍显示前一天使用时长的问题，Activity onResume 时自动检测日期变更并刷新数据
- **自定义打卡记录跨天不更新**：自定义打卡记录的日期查询改为响应式驱动，跨天后自动切换到当天记录

### 改进

- **Lifecycle API 升级**：将废弃的 `LocalLifecycleOwner` 替换为 `LifecycleResumeEffect`
- **构建环境兼容性**：`aapt2` wrapper 增加 Guix store 路径搜索，解决 non-FHS 系统上找不到 dynamic linker 和 libgcc 的问题
- **Maven 镜像配置**：添加阿里云 Maven 镜像，解决 `dl.google.com` 在部分网络环境下 TLS 握手失败的问题
- **IDE 警告清理**：修复未使用 import、冗余限定符、`Enum.values()` → `Enum.entries`、`String.format` Locale 等警告

### 技术细节

- 更新 `MainViewModel.kt` - 添加日期变更检测（`checkDateAndRefresh`），`customCheckStatusGroup` 改用 `_currentDate.flatMapLatest` 驱动
- 更新 `MainActivity.kt` - 使用 `LifecycleResumeEffect` 监听 onResume 事件
- 更新 `AppUsageRepository.kt` - 新增 `getCustomCheckRecordsByDateFlow(date)` 方法
- 更新 `settings.gradle.kts` - 添加阿里云 Maven 镜像仓库
- 更新 `tools/aapt2/aapt2` - 增强 `find_dynamic_linker` 和 `find_libgcc_dir` 的 Guix 兼容性
- 更新 `libs.versions.toml` - 添加 `lifecycle-runtime-compose` 依赖
- 更新 `app/build.gradle.kts` - 添加 `lifecycle-runtime-compose` 依赖，版本升级至 1.0.6

## [1.0.5] - 2026-03-19

### 新增

- **自定义打卡项**：新增自定义打卡能力，支持在应用内和小部件中展示与操作自定义打卡内容
- **自定义打卡小部件布局**：新增自定义打卡列表项样式与相关图标资源

### 改进

- **构建工具链升级**：升级到 Java 25，并将 Android 目标平台提升到 Android 16（API 36.1）
- **容器构建兼容性修复**：完善 `distrobox` 容器内的 `gradlew` 启动逻辑，自动修正 `JAVA_HOME` 和证书路径问题
- **依赖与注解处理升级**：更新 Kotlin、KSP、Hilt 及相关构建链路，确保新工具链下可正常编译
- **构建警告清理**：修复 Room、主题、小部件和图像处理中的废弃 API 警告，Debug/Release 构建输出更干净
- **文档更新**：补充容器化构建说明，并更新 JDK 与 Android SDK 版本要求

### 技术细节

- 更新 `app/build.gradle.kts` - 切换到 Java 25 / API 36.1，并调整打包配置
- 更新 `gradle/libs.versions.toml` - 升级 Kotlin、KSP、Hilt 与 AGP 相关依赖版本
- 更新 `build.gradle.kts` - 补充 Kotlin Gradle Plugin 兼容配置
- 更新 `gradlew` - 增强容器内构建环境自适应处理
- 更新 `README.md` - 补充 `distrobox` 容器内构建指南
- 更新多个 UI / Widget / 数据库文件 - 修复警告并完善自定义打卡功能

## [1.0.3.1] - 2026-03-08

### 新增

- **小部件手动刷新按钮**：在桌面小部件标题栏添加刷新按钮，点击即可立即刷新数据
- **WorkManager 定期刷新**：新增 `WidgetRefreshWorker`，每 15 分钟自动刷新小部件，比系统自带机制更可靠
- **屏幕解锁时自动刷新**：新增 `ScreenStateReceiver`，用户解锁屏幕时自动刷新小部件数据

### 改进

- **小部件刷新机制优化**：移除对 Android 系统 `updatePeriodMillis` 的依赖，改用 WorkManager 进行定期刷新，解决小部件长时间不自动刷新的问题
- **开机启动优化**：设备启动后立即刷新小部件，并调度定期刷新任务

### 技术细节

- 新增 `WidgetRefreshWorker.kt` - 小部件定期刷新 Worker
- 新增 `ScreenStateReceiver.kt` - 屏幕状态接收器
- 新增 `ic_refresh.xml` - 刷新按钮图标资源
- 更新 `UsageWidgetProvider.kt` - 添加手动刷新 Action 处理
- 更新 `BootReceiver.kt` - 添加小部件刷新任务调度
- 更新 `DakalaApplication.kt` - 应用启动时调度定期刷新任务
- 更新 `widget_usage.xml` - 添加刷新按钮布局

## [1.0.3] - 2026-03-06

### 新增

- 初始发布版本
- 应用监控功能：从系统应用列表中选择要监控的应用
- 状态展示：主界面显示已选应用列表、今日是否打开、今日打开时长
- 打卡提醒：设置时间点（如 22:00），自动发送通知提示未完成的应用
- 桌面小部件：快速查看未打开/时长不足的应用，点击可快速打开

[1.0.3.1]: https://github.com/user/dakala/compare/v1.0.3...v1.0.3.1
[1.0.3]: https://github.com/user/dakala/releases/tag/v1.0.3
[1.0.5]: https://github.com/user/dakala/compare/v1.0.3.1...v1.0.5
[1.0.6.1]: https://github.com/user/dakala/compare/v1.0.6...v1.0.6.1
[1.0.6]: https://github.com/user/dakala/compare/v1.0.5...v1.0.6
