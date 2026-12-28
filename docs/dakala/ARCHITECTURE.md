# Dakala（打卡啦）系统架构与不变量手册

> 本文件是 Dakala 的高密度技术全景参考，用于长期维护与跨会话交接，记录**模块边界、核心数据流、连击/节律算法、桌面小部件交互契约、缓存失效矩阵与高危红线**。
> 界面与交互视觉原则见 [DESIGN.md](DESIGN.md) 与全仓 [全局设计准则](../DESIGN.md)；改动流程与门禁见 [CONTRIBUTING.md](CONTRIBUTING.md)。

## 1. 产品三大支柱

Dakala 是完全离线的 Android 日常打卡与轻待办工具，由三条互不耦合但共享每日仪式感的数据流组成：

| 支柱 | 核心数据源 | 典型动作 | 桌面小部件能力 |
| --- | --- | --- | --- |
| **应用打卡** | Android `UsageStatsManager`（事件流聚合）+ Room `app_items` / `usage_records` | 点卡片启动目标 App、配置时长阈值与每应用重置点 | 点行直启目标 App、顶部进度条、`+` 进应用选择 |
| **自定义打卡** | Room `custom_check_items` / `custom_check_records` | 一键勾选完成（触感 + 弹跳 + 撤销）、点卡编辑 | 点行直接切换完成、展示当前连击天数、`+` 唤起新建框 |
| **Org 待办** | 用户通过 SAF 指定的 `.org` 文件（唯一数据源） | 全功能窗口创建/编辑、一键勾选（自动写 `CLOSED`）与撤销、紧迫度筛选 | 点行直接写回 `.org` 切换状态、展示优先级与紧迫度、`+` 唤起全功能新建框 |

## 2. 架构与数据流总览

```mermaid
flowchart LR
    subgraph UI["UI 层 (Compose + Material 3 Expressive)"]
        Main["MainActivity / MainScreen"]
        Momentum["DailyMomentumComponents\n(总览卡 / 7天节律 / 全清庆祝)"]
        Cards["AppMonitorCard\nCustomCheckComponents\nTodoComponents (TodoEditorDialog)"]
        Settings["SettingsActivity\nAppSelectionActivity"]
    end

    subgraph VM["ViewModel 层 (Hilt)"]
        MainVM["MainViewModel\n(单飞 Mutex 刷新 + 60天历史 Flow)"]
        TodoVM["TodoViewModel\n(全字段读写 + 筛选/撤销)"]
        SetVM["SettingsViewModel\n(单次批量读库)"]
    end

    subgraph Cache["进程内缓存"]
        IconCache["AppIconCache\n(4MB LRU, 包更新时间失效)"]
        WidgetCache["WidgetDataCache\n(5s TTL + Epoch 防陈旧写回)"]
    end

    subgraph Data["数据与领域层"]
        Room["AppUsageDatabase (Room v4)\napp_items / usage_records\ncustom_check_* / app_settings"]
        Usage["UsageStatsUseCase\n(queryEvents 事件流聚合)"]
        Streak["CheckInStreak\n(宽限连击 + 7天节律纯函数)"]
        Org["OrgParser / OrgWriter\nOrgDateUtils / OrgTodoRepository"]
    end

    subgraph Widget["桌面小部件 (RemoteViews)"]
        Provider["UsageWidgetProvider\n(goAsync + FLAG_MUTABLE 模板)"]
        Service["WidgetService\n(3个 RemoteViewsFactory)"]
        Proxy["WidgetLaunchActivity\n(透明启动转发)"]
    end

    Main --> MainVM
    Main --> TodoVM
    Main --> Momentum
    Main --> Cards
    Settings --> SetVM

    MainVM --> Room
    MainVM --> Usage
    MainVM --> Streak
    MainVM --> WidgetCache
    TodoVM --> Org
    TodoVM --> WidgetCache
    SetVM --> Room
    SetVM --> WidgetCache

    Cards --> IconCache
    Settings --> IconCache
    Service --> IconCache

    Provider --> WidgetCache
    Service --> WidgetCache
    Provider --> Service
    Provider --> Proxy
    Provider --> Main
```

## 3. 核心模块清单

| 层级 | 文件 | 职责 |
| --- | --- | --- |
| **领域层** | `domain/model/CheckInStreak.kt` | 纯函数 `computeCheckInHistory`（连击宽限规则 + 7 天布尔序列）与 `computeDailyRhythmSummary`（全清连击 + 7 天完成率单元） |
| **领域层** | `domain/model/DayResetTime.kt` | 自定义每日翻篇点（如 `04:00`、`23:00`）的周期起点与 `yyyyMMdd` 日期键计算 |
| **领域层** | `domain/model/AppMonitorStatus.kt` | 应用与自定义打卡展示模型（携带 `CheckInHistory`）与统一 `StatusGroup<T>` 分组 |
| **领域层** | `domain/usecase/UsageStatsUseCase.kt` | 基于 `UsageStatsManager.queryEvents` 的单次批量事件流扫描，支持任意每应用重置边界 |
| **领域层** | `domain/usecase/GetIncompleteAppsUseCase.kt` | 小部件与通知共用的未完成应用查询入口 |
| **数据层** | `data/local/database/AppUsageDatabase.kt` | Room v4 主库，含显式 `MIGRATION_3_4` |
| **数据层** | `data/local/dao/AppDao.kt` | 5 张表 DAO，含 60 天区间历史 Flow/挂起查询与 `AppSettingDao.getSettings(keys)` 批量读 |
| **数据层** | `data/repository/AppUsageRepository.kt` | 协调 Room 数据访问与 `SettingsSnapshot` 一次批量快照 |
| **数据层** | `data/org/OrgParser.kt` / `OrgWriter.kt` | 轻量 Org-mode 标题/planning 行解析与最小 diff 写回（含全字段 `appendNote`、`NoteIdentity` 防行号漂移） |
| **数据层** | `data/org/OrgDateUtils.kt` | 纯函数 `OrgNote.urgency`（逾期/今日截止/即将截止/今日计划）、`filterOrgNotes` 与 `extractTopTags` |
| **数据层** | `data/repository/OrgTodoRepository.kt` | SAF 持久化权限读写，内部用全局 `WRITE_LOCK: Mutex` 串行化应用内与小部件的并发改写 |
| **缓存与工具** | `ui/util/AppIconCache.kt` | 进程内 4MB 字节上限 LRU，缓存应用图标（含灰度版，按 `lastUpdateTime` 自动失效）与自定义打卡采样/居中裁剪圆角图 |
| **缓存与工具** | `widget/WidgetDataCache.kt` | 进程内 5 秒短 TTL 快照缓存（应用/自定义/待办三槽位），带 `epoch` 计数器防止并发失效期间陈旧回填 |
| **界面层** | `ui/components/DailyMomentumComponents.kt` | `DailyRhythmSummaryCard`、`MiniRhythmDots`、`AllClearCelebrationBanner`、`ConstructiveEmptyState` |
| **界面层** | `ui/components/TodoComponents.kt` | 创建/编辑统一的 `TodoEditorDialog`、横滑筛选与按需搜索条 `TodoFilterBar`、紧迫度卡片 `TodoCard` |
| **界面层** | `ui/MainActivity.kt` | `singleTop` 主入口，支持小部件 `EXTRA_INITIAL_TAB` / `EXTRA_QUICK_ACTION` 直达、乐观撤销 Snackbar、下拉刷新、全清庆祝触发 |
| **小部件层** | `widget/UsageWidgetProvider.kt` | 小部件广播控制器、进度头装配、高频一键动作与 `FLAG_MUTABLE` 模板绑定 |
| **小部件层** | `widget/WidgetService.kt` | 三个 `RemoteViewsFactory`，复用 `WidgetDataCache` 与 `AppIconCache` |
| **小部件层** | `widget/WidgetSummaryFormatter.kt` | 小部件标题进度、应用剩余时长副标题、待办过滤与 Tab 计数纯函数 |
| **小部件层** | `widget/WidgetPalette.kt` | 将 Material 3 `ColorScheme` 拍平为半透明底可读的 ARGB 色值 |
| **小部件层** | `widget/WidgetLaunchActivity.kt` | 透明转发 Activity，绕开 Android 10+ 广播后台启动 Activity 限制 |

## 4. 连击与 7 天节律算法（零 Schema 迁移）

历史上 `usage_records(packageName, date, durationSeconds)` 与 `custom_check_records(itemId, date, isCompleted, completedAt)` 已按 `(对象, yyyyMMdd)` 持久化每日记录，因此本次连击与热力条功能**无需升级 Room Schema**：

1. **60 天回看窗口**：`MainViewModel` 订阅 `date >= dateKeyDaysAgo(todayDateKey, 60)` 的响应式 Flow，并把**今日内存中的实时使用时长**合并进完成判定，确保应用达标瞬间今日圆点与连击立即亮起。
2. **宽限连击规则（Grace Rule）**：
   - 若今天已完成，从今天往前连续计数；
   - 若今天尚未完成但昨天已完成，从昨天往前连续计数（防止清晨刚打开 App 时连击清零带来挫败感）；
   - 若今天与昨天均未完成，则 `currentStreak = 0`，但 `bestStreak` 始终保留历史最高纪录。
3. **全清连击（All-Clear Streak）**：某日完成项数 `>= totalItems`（且 `totalItems > 0`）计为全清日，同样走 `computeCheckInHistory` 规则计算连续全清天数与历史最长全清天数。
4. **跨重置点兼容**：应用打卡支持单应用自定义重置点（如 04:00），计算单项连击时使用该应用自己的 `appTodayDateKey`，汇总到每日总览时映射到全局 `todayDateKey`。

## 5. 桌面小部件交互契约与 Android 红线

### 5.1 交互时序

```mermaid
sequenceDiagram
    participant User as 用户桌面点击
    participant Host as 桌面 Launcher
    participant Provider as UsageWidgetProvider
    participant Proxy as WidgetLaunchActivity
    participant Main as MainActivity
    participant Cache as WidgetDataCache
    participant Service as WidgetService

    alt 点列表应用项 (Activity Template + FLAG_MUTABLE)
        User->>Host: 点击应用行
        Host->>Proxy: fillInIntent(EXTRA_PACKAGE_NAME)
        Proxy->>Host: startActivity(targetApp) & finish()
    else 点待办 / 自定义打卡项 (Broadcast Template + FLAG_MUTABLE)
        User->>Host: 点击待办或自定义打卡行
        Host->>Provider: onReceive(ACTION_*_TOGGLE + fillInIntent)
        Provider->>Provider: goAsync() + IO 协程写 Room / SAF org 文件
        Provider->>Cache: invalidateTodos() / invalidateCustom()
        Provider->>Cache: 写入新快照并 updateAppWidget + notifyDataChanged
        Host->>Service: onDataSetChanged() 命中 5s 快照渲染列表
    else 点标题 / 空态 / + 快捷按钮 (Activity PendingIntent)
        User->>Host: 点击标题或 +
        Host->>Main: singleTop + EXTRA_INITIAL_TAB / EXTRA_QUICK_ACTION
        Main->>Main: 切换 Tab 并消费一次性新建弹窗动作
    end
```

### 5.2 绝不可破的小部件四条红线

1. **列表模板必须 `FLAG_MUTABLE`**：Android 12+（本项目 `targetSdk = 36`）对 `setPendingIntentTemplate` 使用 `FLAG_IMMUTABLE` 会静默丢弃所有 `fillInIntent` extras，导致所有列表项点击完全失效。三个列表模板均使用**显式 Component Intent + `FLAG_UPDATE_CURRENT or PendingIntent.FLAG_MUTABLE`**（符合 Android 14+ 对可变 PendingIntent 须显式目标的约束）。
2. **`onReceive` 异步必须 `goAsync()`**：`UsageWidgetProvider.onReceive` 内所有写库、写 SAF 文件与重绘统一走 `runAsync`（`goAsync()` + `Dispatchers.IO` + `finally { pendingResult.finish() }`），防止返回后进程被系统挂起导致写入中断。
3. **`RemoteViews` 反射方法白名单**：仅允许调用标注 `@RemotableViewMethod` 的方法（如 `setTextViewText`、`setTextColor`、`setImageViewResource`、`setImageViewBitmap`、`setViewVisibility`、`setProgressBar`、`setColorFilter`、`setImageAlpha`、`setOnClickPendingIntent`、`setPendingIntentTemplate`、`setOnClickFillInIntent`）。严禁 `setSelected`，且 `widget_progress_horizontal.xml` 使用具体色值而非 `?android:attr/...`，避免不同桌面宿主主题解析异常。
4. **PendingIntent `requestCode` 分槽隔离**：按 `appWidgetId * 16 + slot` 分配独立槽位（`0..2` 列表模板、`3..5` 三个 Tab、`6` 标题直达、`7` 快捷新建、`8` 刷新），多小部件实例之间与同实例不同按钮之间互不覆盖。

## 6. Org 待办全字段读写契约

- **唯一数据源**：应用内不缓存长期副本，每次写前先通过 `OrgTodoRepository.WRITE_LOCK` 串行加锁并重读文件，避免应用内与桌面小部件并发覆盖。
- **全字段创建**：`OrgWriter.appendNote` 支持 `title`、`state`、`priority`、`tags`、`scheduled`、`deadline`、`level` 与 `now`；若直接以完成态创建，自动补写 `CLOSED: [yyyy-MM-dd EEE HH:mm]`，并沿用文件已有的 planning 行缩进风格与 LF/CRLF 行尾。
- **防行号漂移校验**：列表勾选携带 `NoteIdentity(state, priority, title, tags)`；若外部编辑（Emacs / Syncthing）使行号平移导致指纹不匹配，写回安全拒绝并返回 `false`。
- **紧迫度优先级**（`OrgDateUtils.kt`）：已完成一律 `Normal`；未完成先判 `DEADLINE`（`Overdue` > `DueToday` > `DueSoon(1..3天)`），再判 `SCHEDULED <= today`（`ScheduledToday`）。

## 7. 性能与缓存失效矩阵

| 写操作入口 | 失效缓存 | 触发动作 |
| --- | --- | --- |
| `MainViewModel.performRefreshUsageStats`（仅快照有变化时写库） | `WidgetDataCache.invalidateApps()` | 更新 `todayUsageMapFlow` |
| `MainViewModel.updateDurationThreshold` / `updateResetTime` | `WidgetDataCache.invalidateApps()` | `UsageWidgetProvider.updateWidget()` |
| `MainViewModel` 自定义打卡增删改切 | `WidgetDataCache.invalidateCustom()` | `UsageWidgetProvider.updateWidget()` |
| `TodoViewModel.reloadAfterWrite` | `WidgetDataCache.invalidateTodos()` | `refresh()` + `UsageWidgetProvider.updateWidget()` |
| `SettingsViewModel` 重置点 / Org 文件 / 小部件透明度与范围 | `WidgetDataCache.invalidateAll()` | `UsageWidgetProvider.updateWidget()` |
| `UsageWidgetProvider` 手动刷新按钮 | `WidgetDataCache.invalidateAll()` | 立即全量重绘 |
| 应用自身升级 | `AppIconCache` key 含 `PackageInfo.lastUpdateTime` | 自动命中新图标、淘汰旧位图 |

此外：
- `MainViewModel.refreshUsageStats` 使用 `Mutex` + `pendingRefresh` / `pendingForceReset` 合并并发调用为一次尾随刷新。
- `SettingsViewModel.refresh` 通过 `AppUsageRepository.getSettingsSnapshot()` 单次 SQL `WHERE key IN (...)` 读取全部 Room 设置项。

## 8. 数据库迁移与构建速查

- **Room Schema 红线**：当前版本 `v4`，已内置 `MIGRATION_3_4`。未来任何表或字段改动**必须**在同一提交配套显式 `Migration(n, n+1)`，且可空列不得写 `DEFAULT NULL`（会触发 Room `PRAGMA dflt_value` 校验失败）。
- **构建命令**：所有 Gradle 命令必须加 `--no-configuration-cache`；在 Guix 宿主机若 `~/.local/share/gradle/gradle.properties` 中旧的 OpenJDK Store 路径被 GC 回收，可在命令行显式传入当前有效的 JDK 25 路径：

```bash
./gradlew :dakala:app:ktlintCheck :dakala:app:test :dakala:app:assembleDebug --no-configuration-cache \
  -Dorg.gradle.java.home="$(dirname "$(dirname "$(readlink -f "$(which javac)")")")" \
  -Dorg.gradle.java.installations.paths="$(dirname "$(dirname "$(readlink -f "$(which javac)")")")"
```
