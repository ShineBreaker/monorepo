# 改进候选清单

> 由《贡献与改进指南》（`docs/dakala/CONTRIBUTING.md`）维护：审计产出卡片，复核与验收写回同一张卡。
> 本文件是仓库内唯一候选清单；下轮审计先复核旧卡（重排重要度、剔除已被提交修掉的），再取前 8 张实施。

首轮审计：2026-10-19 —— 分区审计 5 个区域、产出 15 张卡，独立复核 15 张全部通过；8 张当日实施。剩余 6 张于同日第二轮全部实施完毕（见下）。
第二轮全面升级：2026-12-27 —— 面向产品吸引力、小部件交互故障、待办全功能创建与 2026-12-02 性能复审全量落地 4 张需求/缺陷卡（`领域层-2`、`界面层-5`、`后台层-2`、`界面层-6`），并同步建立 `docs/dakala/ARCHITECTURE.md`。

## 界面层-6 | 重要度 高 | 状态：已实施（476ed087）

> 来源：用户需求（提升软件吸引力与日常打开动力）+ 全局设计准则合规整改。

- **位置**：`ui/theme/Theme.kt`、`Typography.kt`、`ui/components/DailyMomentumComponents.kt`（新增）、`AppMonitorCard.kt`、`CustomCheckComponents.kt`、`MainActivity.kt`、`AppSelectionActivity.kt`、`SettingsActivity.kt`、`ui/viewmodel/TodoViewModel.kt`
- **问题**：应用卡片使用大面积半透明粉红/浅绿底色（违背全局 `DESIGN.md` 第 5 条），深色模式误复用浅色容器色值；主界面无今日总览、无连击与 7 天节律反馈、无全清庆祝、无触感与乐观撤销、无下拉刷新与 Tab 计数，FAB 遮挡末行且顶部刷新按钮不刷新待办页；同时残留 3 条 `hiltViewModel` 废弃告警。
- **目标形态与验收**：重构为 M3 实心表面层级与 WCAG AA 深色色板，新增 `DailyRhythmSummaryCard`、`MiniRhythmDots`、`AllClearCelebrationBanner`、`ConstructiveEmptyState`，补齐乐观撤销 Snackbar、`PullToRefreshBox`、Tab 未完成 `Badge`、弹窗动词+对象主按钮、`AppIconCache` 接入与 `hiltViewModel` 迁移；验收：`./gradlew :app:ktlintCheck :app:compileDebugKotlin :app:testDebugUnitTest :app:assembleDebug --rerun-tasks --no-configuration-cache` 全绿（159 项单测 0 失败、0 Kotlin 废弃告警）。
- **代码依据**：原 `AppMonitorCard.kt:94` 调 `DakalaColors.getIncompleteBackground()`；`Theme.kt:105-120` 深色主题复用浅色 container 常量；`MainActivity.kt:200` 顶部刷新只调 `viewModel.refreshUsageStats()`。
- **收益**：彻底解决界面平淡无动力与深色对比度缺陷；所有列表图标统一走 `AppIconCache` 消除滚动期重复解码。
- **工作量**：大（10 个文件）。
- **改动风险**：低-中（纯 UI/交互增强，保留既有业务入口与数据契约）。
- **重要度**：高（用户首要诉求）。

**复核记录**：2026-12-27 独立复核 —— 修正 3 处细节：`DailyRhythmSummaryCard` 火焰图标改用品牌主色 `primary`、`MiniRhythmDots` 完成格统一用 `DakalaColors.success()`、`CustomCheckCard` 勾选缩放改为 `Animatable` 弹起后回落 `1f`（避免已完成图标长期偏大）。
**验收记录**：2026-12-27 —— 目标形态逐条达成；全量 `--rerun-tasks` 跑通 `ktlintCheck`、`compileDebugKotlin`（0 废弃告警）、159 项 JVM 单测与 `assembleDebug`；提交：`476ed087`。

## 后台层-2 | 重要度 高 | 状态：已实施（438f6958）

> 来源：用户缺陷反馈（桌面小部件完全无法交互）+ 高频动作增强需求。

- **位置**：`widget/UsageWidgetProvider.kt`、`widget/WidgetService.kt`、`widget/WidgetSummaryFormatter.kt`（新增）、`widget/WidgetPalette.kt`、`res/layout/widget_*.xml`、`res/drawable/ic_add.xml` / `ic_open_in_new.xml` / `widget_progress_horizontal.xml`、`ui/MainActivity.kt`、`AndroidManifest.xml`
- **问题**：三个 `setPendingIntentTemplate` 均误用 `PendingIntent.FLAG_IMMUTABLE`，导致 Android 12+（`targetSdk=36`）静默丢弃全部 `fillInIntent` 附加参数，应用启动、自定义打卡勾选、待办勾选在小部件上全部无反应；`onReceive` 异步分支缺 `goAsync()`；待办空态判定看全量列表而非过滤后列表导致全清后空白；小部件缺 `+` 快捷新建、直达对应 Tab 与进度概览。
- **目标形态与验收**：三个列表模板改用显式 Component Intent + `FLAG_MUTABLE`，`onReceive` 全部异步入口统一经 `runAsync` + `goAsync()`，接入 `WidgetDataCache` + `AppIconCache` 消除双倍取数，新增顶部进度条、`+` 快捷新建、标题直达对应 Tab（`MainActivity` `singleTop`）、行内 44dp 热区与连击/紧迫度提示；验收：`WidgetSummaryFormatterTest` + 全量单测与 `ktlintCheck` 通过，逐行核对所有 `RemoteViews` 调用均在 `@RemotableViewMethod` 白名单内。
- **代码依据**：原 `UsageWidgetProvider.kt:489,558,639` 均为 `PendingIntent.FLAG_IMMUTABLE`；`onReceive` 直接 `CoroutineScope(Dispatchers.IO).launch` 未调用 `goAsync()`。
- **收益**：修复桌面小部件核心交互失效故障；实现零跳转完成待办勾选/自定义打卡/应用启动与一键快捷新建；消除 Provider 与 Factory 双倍查询。
- **工作量**：大（15 个文件）。
- **改动风险**：中（涉及 RemoteViews 反射约束与 PendingIntent 槽位管理，已通过白名单审校与按实例分槽隔离控制风险）。
- **重要度**：高（核心功能不可用缺陷）。

**复核记录**：2026-12-27 独立复核 —— 修正 3 处细节：`widget_progress_horizontal.xml` 去除 `?android:attr/...` 改用跨宿主安全具体色、小部件 Tab 标签收短为「待办 / 应用 / 打卡」防止 3×2 挤压、`MainActivity` 在 `NoFile`/`Error` 状态同步消费一次性快捷新建动作。
**验收记录**：2026-12-27 —— 目标形态逐条达成；`WidgetSummaryFormatterTest` 8 条断言与全量门禁全绿；提交：`438f6958`。

## 界面层-5 | 重要度 高 | 状态：已实施（0d348e67）

> 来源：用户需求（创建待办需复用编辑待办的完整窗口）+ 待办筛选增强。

- **位置**：`data/org/OrgDateUtils.kt`（新增）、`data/org/OrgWriter.kt`、`data/repository/OrgTodoRepository.kt`、`ui/viewmodel/TodoViewModel.kt`、`ui/components/TodoComponents.kt`、`ui/MainActivity.kt`、`app/src/test/.../OrgWriterTest.kt`、`OrgDateUtilsTest.kt`（新增）
- **问题**：新建待办使用仅含单行标题框的 `AddTodoDialog`，无法在创建时设置状态、优先级、标签、计划/截止时间；列表缺乏逾期/今日截止提示与筛选搜索能力。
- **目标形态与验收**：统一为 `TodoEditorDialog`（创建/编辑同一全功能表单，支持已有标签快捷点选与今天/明天/下周日期预设），`OrgWriter.appendNote` 支持全字段与完成态自动补 `CLOSED`，新增 `OrgDateUtils` 紧迫度与过滤纯函数及紧凑横滑筛选条；验收：`OrgWriterTest` + `OrgDateUtilsTest` 与 `ktlintCheck` 全绿。
- **代码依据**：原 `TodoComponents.kt:190` `AddTodoDialog` 仅含一个 `OutlinedTextField`。
- **收益**：消除创建/编辑双份表单分裂，满足用户创建即填全字段的诉求，同时提升 Org 待办检索效率。
- **工作量**：中（9 个文件）。
- **改动风险**：低（保留旧 4 参数 `appendNote` 重载，向后兼容）。
- **重要度**：高（用户明确要求）。

**复核记录**：2026-12-27 独立复核 —— 修正 2 处体验问题：移除 `QuickDateRow` 中与 `PlanningRow` 重复的「自定义日期/清除」按钮，将 `TodoFilterBar` 改为单行横滑 + 按需展开搜索框，避免压缩列表可视高度。
**验收记录**：2026-12-27 —— 目标形态逐条达成；`OrgWriterTest` 与 `OrgDateUtilsTest` 全绿；提交：`0d348e67`。

## 领域层-2 | 重要度 高 | 状态：已实施（abed18b9）

> 来源：产品吸引力基建（连击/7天节律）+ 2026-12-02 性能专项复审 5 项全量收口 + 通知多应用时长缺陷修复。

- **位置**：`domain/model/CheckInStreak.kt`（新增）、`AppMonitorStatus.kt`、`data/local/dao/AppDao.kt`、`AppUsageRepository.kt`、`ui/util/AppIconCache.kt`（新增）、`widget/WidgetDataCache.kt`（新增）、`MainViewModel.kt`、`SettingsViewModel.kt`、`NotificationWorker.kt`、`CheckInStreakTest.kt`（新增）、`WidgetDataCacheTest.kt`（新增）
- **问题**：`usage_records` 只写不读，缺少连击与近期节律计算能力；设置页串行发 6 次查询、`MainViewModel.refreshUsageStats` 缺串行合并、图标与小部件缺进程内缓存、`NotificationWorker.cancelNotification` 零调用且多应用时长不足通知只显示首个应用分钟数。
- **目标形态与验收**：零 Schema 迁移复用 `usage_records`/`custom_check_records` 实现宽限连击与 7 天节律纯函数，新增 `AppIconCache`（4MB LRU）与 `WidgetDataCache`（5s TTL + Epoch），串行合并刷新，单次批量读取设置，清理死代码并修复通知文案；验收：`CheckInStreakTest` + `WidgetDataCacheTest` 与 `ktlintCheck` 全绿。
- **代码依据**：2026-12-02 性能专项复审 5 项清单与 `NotificationWorker.kt:258`。
- **收益**：locality + 可测性 + 性能全中，为 Chunk 3/4 提供稳定基建且零数据库迁移风险。
- **工作量**：大（11 个文件）。
- **改动风险**：低（纯增量纯函数、只读历史查询与进程内缓存）。
- **重要度**：高（性能债总收口 + 吸引力基石）。

**复核记录**：2026-12-27 独立复核 —— 修正 `AppIconCache.toRoundedBitmap` 移除多余 `BitmapShader` 并改为居中裁剪避免非方形图片拉伸；清理 `MainViewModel` 未使用导入并在写入变化后立即失效小部件应用缓存。
**验收记录**：2026-12-27 —— 目标形态逐条达成；`CheckInStreakTest`、`WidgetDataCacheTest` 与全量门禁全绿；提交：`abed18b9`。

## 界面层-4 | 重要度 - | 状态：已实施（7b2d134）

> 来源：用户需求（非审计产出）——核对全部界面是否符合最新 Material 3 Expressive 规范。

- **位置**：全部 `ui/` 界面与组件；`gradle/libs.versions.toml`（material3 1.3.1）；`app/build.gradle.kts`（compileSdk 36.1）
- **问题**：material3 1.3.1 时代实现与 Expressive 规范有差距——旧线性/圆形进度指示、自拼 `Surface` 底栏、`TopAppBar` 内嵌文本框冒充搜索、`IconButton` 模拟勾选（无切换语义）、`Surface` 自拼计数胶囊、对话框内次要动作用主按钮。
- **目标形态与验收**：material3 升到含 expressive 组件的版本并逐项替换；功能语义不变（回调/状态等价迁移）；编译零 deprecation 告警；门禁全绿。
- **代码依据**：1.4.0 stable AAR 实证——`ExperimentalMaterial3ExpressiveApi` 被标 internal，wavy 进度/`LoadingIndicator`/`FloatingToolbar` 等类未编进稳定版；1.5.0-beta02 含全部组件（`WavyProgressIndicatorKt`/`LoadingIndicatorKt`/`FloatingToolbarKt`/`ButtonGroupKt` 等）。
- **收益**：跟随最新 M3E 规范与官方组件演进；勾选获得正式 toggle 语义（无障碍）；图标解码移出组合线程顺带消除滚动期主线程 IO。
- **工作量**：中（9 个文件 + SDK platform 37.2）。
- **改动风险**：中（依赖大版本升级带动 Compose 1.12；beta 版 API 仍可能微调——1.5.0-beta 内 `TopSearchBar` 已改名 `AppBarWithSearch`；compileSdk 升 37.2 但 targetSdk 保持 36）。
- **重要度**：用户提出。

**复核记录**：审计逐一比对现有控件与规范——选定迁移点：wavy 进度、LoadingIndicator、FloatingToolbar+FAB、AppBarWithSearch、PrimaryTabRow、IconToggleButton、Checkbox、Badge、OutlinedButton；FilterChip/SuggestionChip/AlertDialog/ListItem 等本就在规范内，随库升级自动换新视觉。
**验收记录**：2026-10-28 —— material3 1.5.0-beta02 + composeBom 2025.12.01 + compileSdk 37.2（platform-37.2 经腾讯镜像手动安装 + 补 package.xml）；九文件迁移完成；`ListItem`/`Slider`/SearchBar 同步迁移 1.5 新签名；`./gradlew ktlintCheck test assembleDebug --no-configuration-cache` 全绿、编译零 deprecation 告警。行为等价性：回调与状态逐项等价迁移，搜索经 `snapshotFlow` 同步 ViewModel，退出搜索 `clearText()` 还原过滤。

## 界面层-3 | 重要度 - | 状态：已实施（b8695b0）

> 来源：用户需求（非审计产出）——时长输入控件难用、打卡日界需支持自定义重置点。

- **位置**：`app/src/main/java/com/dakala/app/ui/components/Dialogs.kt`（DurationThresholdDialog 双文本框）；`app/src/main/java/com/dakala/app/domain/usecase/UsageStatsUseCase.kt`（自然日桶）；`domain/model/DayStamp.kt`（yyyyMMdd 日界）；`data/local/entity/AppItem.kt`（无重置点字段）
- **问题**：时长设置靠两个数字文本框输入分/秒，难用且易出界；「今日」被钉死在自然日零点，`queryUsageStats` 的日桶无法表达「每晚 12 点以外时刻翻篇」的打卡周期（用户常用 23:00、04:00）。
- **目标形态与验收**：滚轮控件（LazyColumn + 吸附）替代文本输入；`DayResetTime` 值对象承载「HH:mm 解析 + 周期起点 + 周期日期键」三规则；使用统计改走 `queryEvents` 事件流按各应用重置点聚合；全局默认重置时间入 `app_settings`、应用维度可空覆盖（null=跟随全局）。验收：`DayResetTimeTest`（跨重置点日期键/周期起点/容错解析）+ `UsageStatsUseCaseTest`（事件聚合：窗口起点前已前台、乱序、孤立 PAUSE、仍在用计到窗口末）；手工：设置页改默认重置时间、应用卡片齿轮进二级对话框选 23:00/04:00 预设或「跟随全局」。
- **代码依据**：旧 `DurationThresholdDialog` 用两个 `OutlinedTextField`；`DayStamp.today()` 在 Repository/Widget×2/ViewModel 四处定死日界；`latestDurationSeconds` 按自然日过滤桶。
- **收益**：locality（重置语义收敛到 `DayResetTime` 一处，自定义打卡/小部件/使用记录同口径）；可测性（`foregroundSeconds` 纯函数首次覆盖跨边界会话）；用户可见（滚轮 + 23:00/04:00 重置）。
- **工作量**：大（约 20 个文件）。
- **改动风险**：中（使用统计从日桶换事件流，跨零点行为经单测锚定；DB v3→v4 沿用 destructive fallback；通知语义不变——通知时间与重置时间是两个独立设置）。
- **重要度**：用户提出（交互痛点 + 数据模型缺角）。

**复核记录**：用户直接需求，按原话验收：滚轮控件、默认 00:00、可单应用覆盖、23:00/04:00 常用项 —— 全部落实。
**验收记录**：2026-10-28 —— 目标形态达成：`DayResetTime`（ofMinutes/of/parse 容错回退 00:00 + currentPeriodStart/dateKey）；`AppItem.resetTimeMinutes` 可空覆盖 + `KEY_DEFAULT_RESET_TIME` 全局键；`UsageStatsUseCase` 改 `queryEvents` + `foregroundSeconds`（事件回溯覆盖「重置点前打开未退出」）；`WheelPicker`（时分/时分秒两种）+ `ResetTimeDialog` + `AppCheckSettingsDialog`；`DayStamp` 删除。验证：新增/改写 `DayResetTimeTest` 8 条、`UsageStatsUseCaseTest` 11 条、`AppMonitorStatusTest` 小时格式化 3 条断言；`./gradlew ktlintCheck test assembleDebug --no-configuration-cache` 全绿。

## 后台层-1 | 重要度 1 | 状态：已实施（1f7e734）

- **位置**：`app/src/main/java/com/dakala/app/DakalaApplication.kt:45`、`app/src/main/java/com/dakala/app/receiver/BootReceiver.kt:28`、`app/src/main/java/com/dakala/app/worker/NotificationWorker.kt:69,251-262`；写入侧 `app/src/main/java/com/dakala/app/ui/viewmodel/MainViewModel.kt`
- **问题**：界面改的提醒时间只写进设置表，从不重排已入队的任务；而 app 每次启动与开机都用无参调用（默认 22:00）、以 `ExistingWorkPolicy.REPLACE` 覆盖既有排期。用户把提醒改到 20:30，当天仍会在 22:00 响，且下次启动又被重置回 22:00——「设置通知时间」这条设置实际不生效。
- **目标形态与验收**：排期只认设置值：`scheduleDailyNotification` 去掉默认参数，设置写入后立即重排；启动/开机改为「按设置值排期」，缺省回退仍是 22:00。
- **代码依据**：`NotificationWorker.kt` 签名带默认值 `hour: Int = 22, minute: Int = 0`；`enqueueUniqueWork(WORK_NAME, ExistingWorkPolicy.REPLACE, ...)`；`DakalaApplication`/`BootReceiver` 均无参调用。
- **收益**：locality（排期来源收敛为「设置值」一处）；修掉用户可见故障。
- **工作量**：小（3 个文件）。
- **改动风险**：中（实际提醒时刻会变，需确认设置缺失/非法时的回退仍是 22:00，且不产生重复排期）。
- **重要度**：中（用户可见：设置不生效，且每次启动被静默重置）。

**复核记录**：2026-10-19 独立复核 —— 通过（调用链核对：`scheduleDailyNotification` 的三个调用点无一传入用户设置值）。
**验收记录**：2026-10-19 —— 目标形态达成：`scheduleDailyNotification(context, hour, minute)` 无默认参数（漏传即编译失败），新增 `scheduleFromSettings`（同步读设置）作为启动/开机入口，`setNotificationTime` 写入后立即按新值重排；回退路径统一走 `NotificationTime.parse`（缺省 22:00）。验证：`./gradlew ktlintCheck test --no-configuration-cache` 绿。手工项（设 20:30 → 杀进程重启 → WorkManager 中下次执行应为 20:30）留待统一测试。

## 界面层-1 | 重要度 2 | 状态：已实施（7b6b0d3）

- **位置**：`app/src/main/java/com/dakala/app/ui/AppSelectionActivity.kt:152`（调用后立即 `onBack()`）；写入在 `app/src/main/java/com/dakala/app/ui/viewmodel/AppSelectionViewModel.kt`
- **问题**：保存监控选择是 fire-and-forget：点「保存」即 `saveSelectedApps()` 后立刻 `finish()`，ViewModel 随之 clear、`viewModelScope` 取消，循环内逐条 suspend 写库可能被截断成「只保存了前几个」；界面没有任何反馈，用户以为存好了。
- **目标形态与验收**：写入移出不随 UI 取消的作用域，且整批原子生效。
- **代码依据**：按钮 onClick 内先 `viewModel.saveSelectedApps()` 再 `onBack()`（即 `finish()`）；`saveSelectedApps` 内 `viewModelScope.launch` + 循环逐条 suspend 写库。
- **收益**：locality（保存语义收敛到一处）、可测性（事务化）；消除静默数据丢失。
- **工作量**：中（3 个文件）。
- **改动风险**：中（保存路径行为等价，已监控项不覆盖时长阈值）。
- **重要度**：中（数据静默丢失，但只在保存后立刻退出时发生）。

**复核记录**：2026-10-19 独立复核 —— 通过（逐行读取 Activity 与 ViewModel，确认无等待、无回调）。
**验收记录**：2026-10-19 —— 目标形态达成：新增 `AppItemDao.syncMonitoredApps` `@Transaction` 默认方法承载整批「移除未选 + 插入新增」（原子生效，已监控项保持原样），ViewModel 用 `withContext(NonCancellable)` 包住调用，界面销毁后写入仍完成。验证：`./gradlew ktlintCheck test assembleDebug --no-configuration-cache` 绿（Room KSP 接受该事务方法）。手工项（勾选 20 个应用 → 保存 → 立刻杀进程 → 重开确认全在）留待统一测试；JVM 侧断言「全成或全败」需 Robolectric，项目无此基建，未做。

## 领域层-1 | 重要度 3 | 状态：已实施（4049944）

- **位置**：`app/src/main/java/com/dakala/app/domain/model/AppMonitorStatus.kt`（原 `MonitorStatusGroup` 与 `CustomCheckStatusGroup`）
- **问题**：两个分组类型是同一形状的两份拷贝，6 个派生属性逐字对应、只换名词；其中两组共 4 个属性（`totalApps`/`completionRate` 与 `totalItems`/`completionRate`）全仓零引用——接口面大于实际需要，且改一处语义必须记得改另一处。
- **目标形态与验收**：合并为一个泛型分组类型，派生只保留真正被使用的成员；调用方改用统一命名；残留旧属性名应编译失败。
- **代码依据**：两段定义逐字对应（grep 全仓零引用核实）。
- **收益**：leverage（调用方要学的属性从 6 个降到 3 个）、locality（分组规则只写一份）。
- **工作量**：中（4 个文件）。
- **改动风险**：低（纯结构收敛，无行为变化）。
- **重要度**：中（挡住后续对分组语义的任何改动）。

**复核记录**：2026-10-19 独立复核 —— 通过（成员逐行对照，零引用结论经全仓 grep 核实）。
**验收记录**：2026-10-19 —— 目标形态达成：合并为 `StatusGroup<T>`（incomplete/completed + hasIncomplete/hasCompleted/isEmpty，与实施前用点一一对应），删除零引用的 total*/completedCount/completionRate 与 `AppMonitorStatus.todayDurationMinutes`/`thresholdMinutes`，净删 86 行；MainViewModel、MainActivity、CustomCheckComponents 全部改用统一命名。验证：grep 旧名清零 + 门禁绿（残留旧名即编译失败，删除由编译器守护）。

## 界面层-2 | 重要度 4 | 状态：已实施（6b849e1）

- **位置**：`MainActivity`（解析与格式化）、`MainViewModel`（透传）、`NotificationWorker`（二次解析 + 硬编码 key）、`AppUsageRepository`（默认值）
- **问题**：通知时间以裸字符串 `"HH:mm"` 穿过 ViewModel 直抵界面：解析、格式化、默认值 22:00 在五处各写一遍，存储格式泄露给 UI 与后台 worker。
- **目标形态与验收**：值类型 + 纯函数 parse/format，存储格式不越过数据层；补 JVM 单测覆盖非法输入。
- **代码依据**：五处实现逐行读取（含 worker 硬编码 `"notification_time"` 字面量 key）。
- **收益**：locality（规则一处定义）、leverage（界面不再知道存储格式）、可测性（纯函数可直接单测）。
- **工作量**：中（6 个文件）。
- **改动风险**：低-中（行为等价，保持设置表字符串格式不变）。
- **重要度**：中（同一规则 5 处实现，改默认值必漏）。

**复核记录**：2026-10-19 独立复核 —— 通过（四处解析/格式化逐行读取，worker 侧硬编码 key 已核实）。
**验收记录**：2026-10-19 —— 目标形态达成：新增 `domain/model/NotificationTime`（parse 容错 + format + DEFAULT 回退），Repository 对外只暴露该类型，界面与 worker 消费类型本身，worker 改用 `AppSetting.KEY_NOTIFICATION_TIME` 常量；行为等价（解析回退顺序与原实现一致）。验证：新增 `NotificationTimeTest` 7 条断言（null/空串/垃圾/越界回退、单数字分量、format 补零、往返一致）全绿。

## 测试与文档-1 | 重要度 5 | 状态：已实施（121bb23）

- **位置**：`MainViewModel`、`AppUsageRepository`、`UsageWidgetProvider`、`WidgetService`（四份 `getTodayDate`/`getCurrentDate` 拷贝）
- **问题**：「今天是哪天」（`yyyyMMdd` 整数 + `Calendar.getInstance()`）在四个生产文件里各自重算一遍，跨天边界没有单一归属——而跨天判定正是 `b0c92f3`/`2cb6c8c` 两次修复的病根，且当时无法写回归测试。
- **目标形态与验收**：纯函数模块（可注入 `Clock`），四处改调它；补跨零点单测。
- **代码依据**：四处函数体逐字相同（grep 核实）。
- **收益**：locality（日期边界只存在一处）、可测性（跨天分支首次可回归）。
- **工作量**：中（6 个文件）。
- **改动风险**：低（纯函数抽取，行为等价，保持本地时区语义）。
- **重要度**：中（已知缺陷来源，且挡住回归测试）。

**复核记录**：2026-10-19 独立复核 —— 通过（四处函数体逐字对照，行号与实际一致）。
**验收记录**：2026-10-19 —— 目标形态达成：新增 `domain/model/DayStamp`（`of(clock)` 纯函数 + `today()`，java.time 无新依赖），四处调用点全部改走它，四份私有拷贝删除。验证：新增 `DayStampTest` 3 条（同一本地日 23:59:59 与次日 00:00:01 日期键不同、月末翻月、单数字月日编码）全绿。Clock 尚未注入 ViewModel（无 Robolectric 基建，注入了也测不到，未做——接缝已就位）。

## 数据层-1 | 重要度 6 | 状态：已实施（4403fb0）

- **位置**：`app/src/main/java/com/dakala/app/data/repository/AppUsageRepository.kt`、`app/src/main/java/com/dakala/app/data/local/dao/AppDao.kt`、`MainViewModel`
- **问题**：数据层公开面里 20 余个成员没有任何调用方，其中 12 个正是用 `@Suppress("unused")` 压住告警的那些；接口面与实际使用面脱节，编译器无法发现死代码。
- **目标形态与验收**：逐成员确认零调用后删除，`@Suppress("unused")` 清零；门禁与 assembleDebug 为绿。
- **代码依据**：逐名 grep（排除定义文件）确认零引用。
- **收益**：leverage（接口面回到真实使用面）；属 Speculative Generality 清理。
- **工作量**：中（3 个文件）。
- **改动风险**：低（删除零引用成员）。
- **重要度**：低（无用户可见影响，但持续拖慢后续每次改动）。

**复核记录**：2026-10-19 独立复核 —— 通过（逐名 grep 排除定义处后确认零引用）。
**验收记录**：2026-10-19 —— 目标形态达成：删除 AppUsageRepository 15 个零调用公开方法、MainViewModel 9 个零调用成员、连带 16 个仅被它们使用的 DAO 方法，`@Suppress("unused")` 全部清零（仅剩 3 处 DEPRECATION），净删约 400 行。验证：删除前逐名 grep 零引用；`./gradlew ktlintCheck test assembleDebug --no-configuration-cache` 全绿。实施中曾误删小组件仍在用的 `CustomCheckRecordDao.getRecordsByDate`，编译前自查发现并恢复。

## 已被首轮提交修掉的候选

| 原候选 | 位置 | 修它的提交 |
|--------|------|-----------|
| 完成判定 / 打开判定在 widget 与 worker 三处各写一遍 | `WidgetService.kt`、`UsageWidgetProvider.kt`、`NotificationWorker.kt` | `1b531d6`、`be56423` |
| 今日桶过滤谓词三份实现，锁在 Context 类内无法单测 | `UsageStatsUseCase.kt` | `17fcc62`（并新增 `UsageStatsUseCaseTest`） |

## 2026-12-02 性能专项复审（已全部收口于 `abed18b9` / `438f6958` / `476ed087`）

- **小部件重复取数** → 已解决：`WidgetDataCache`（5s TTL + Epoch）按 Tab 共享给 `UsageWidgetProvider` 与 `WidgetService`（`abed18b9`、`438f6958`）。
- **应用图标缓存** → 已解决：`AppIconCache`（4MB 字节上限 `LruCache`，按包名 + `lastUpdateTime` + 灰度态失效）统一服务 `AppMonitorCard`、`CustomCheckComponents`、`AppSelectionActivity` 与 `WidgetService`（`abed18b9`、`438f6958`、`476ed087`）。
- **只写不读的使用记录** → 已解决：新增 60 天区间查询驱动应用打卡连击与 7 天节律条，且无变化时跳过重复写库（`abed18b9`、`476ed087`）。
- **刷新串行化** → 已解决：`MainViewModel.refreshUsageStats` 改为 `Mutex` + `pendingRefresh`/`pendingForceReset` 尾随合并（`abed18b9`）。
- **设置页读取合并** → 已解决：`AppSettingDao.getSettings(keys)` + `SettingsSnapshot` 将 6 次串行查询合并为 1 次批量查询（`abed18b9`）。
- **零调用方法清理** → 已解决：`NotificationWorker.cancelNotification` 已删除（`abed18b9`）。
