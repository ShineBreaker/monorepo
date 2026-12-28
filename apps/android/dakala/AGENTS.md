# AGENTS.md — Dakala (打卡啦) 项目知识库

> Android 日常打卡提醒应用。监测应用使用时长，在设定时间提醒未完成打卡。

界面与交互设计遵循 [全局设计准则](../../../docs/DESIGN.md)；与全局准则冲突时以全局准则为准。

## 构建命令

共享 Gradle 根在 `apps/android/`（wrapper、版本目录、`gradle.properties` 共用；项目不再自带 `gradlew`），以下命令在 `apps/android/` 下执行；项目目录内等价写法是 `../gradlew -p .. :dakala:app:<task>`。

```bash
# Debug 构建（所有命令统一加 --no-configuration-cache）
./gradlew :dakala:app:assembleDebug --no-configuration-cache

# Release 构建（需要 keystore.properties + dakala.keystore）
./gradlew :dakala:app:assembleRelease --no-configuration-cache

# 测试（仅 JVM 单元测试，JUnit 4；无 androidTest 源集）
./gradlew :dakala:app:test --no-configuration-cache

# 代码检查
./gradlew :dakala:app:ktlintCheck --no-configuration-cache   # Kotlin 代码风格
./gradlew :dakala:app:lint --no-configuration-cache          # Android Lint（abortOnError=false）
```

### 构建注意事项

- **统一加 `--no-configuration-cache`**：构建历史上因 AGP/WorkManager 插件兼容性问题要求禁用；实测缓存命中时不带该参数也能通过，但 clean build 未验证，故所有构建与检查命令统一带上。
- **JDK 25**（OpenJDK 25），AGP 9.5.3（Gradle wrapper 9.9.4），compileSdk 37.2（material3 1.5 要求 ≥37），minSdk 29，targetSdk 36。在 Guix 宿主机若 `~/.local/share/gradle/gradle.properties` 内旧 JDK 路径已随 GC 失效，命令行附加 `-Dorg.gradle.java.home=... -Dorg.gradle.java.installations.paths=...` 指向当前 `openjdk:jdk` 即可。
- **自定义 aapt2**：`tools/aapt2/aapt2` 是为 Guix/Nix 等 non-FHS Linux 打包的 wrapper，`gradlew` 通过 `GRADLE_OPTS` 传入系统属性 `-Dorg.gradle.project.android.aapt2FromMavenOverride` 指向它。在标准 Linux 发行版上构建不影响。
- Release 签名文件（`keystore.properties`、`dakala.keystore`）已 gitignored，本地构建 debug 不需要。

## 项目结构

单模块 `:app`，MVVM + Clean Architecture：

```
app/src/main/java/com/dakala/app/
├── data/
│   ├── local/
│   │   ├── dao/          # Room DAO 接口（含 60 天区间历史查询与设置批量查询）
│   │   ├── database/     # AppUsageDatabase (Room v4, 含 MIGRATION_3_4)
│   │   └── entity/       # Room 实体
│   ├── org/              # org 解析/全字段写回/紧迫度与过滤（OrgParser、OrgWriter、OrgSyntax、OrgDateUtils）
│   └── repository/       # Repository 实现（含 SettingsSnapshot 与 WRITE_LOCK）
├── di/
│   └── AppModule.kt      # @Module: DataModule + DomainModule（Hilt）
├── domain/
│   ├── model/            # 领域模型（AppMonitorStatus、CheckInStreak、DayResetTime、NotificationTime、WidgetOpacity）
│   └── usecase/          # 用例（UsageStatsUseCase、GetIncompleteAppsUseCase）
├── ui/
│   ├── components/       # 可复用 Compose 组件（含 DailyMomentumComponents、统一 TodoEditorDialog 等）
│   ├── theme/            # Material 3 主题（Theme.kt 含双模语义色、Typography.kt）
│   ├── util/             # UI 工具类（PermissionHelper、AppIconCache 4MB LRU）
│   ├── viewmodel/        # ViewModel 层（MainViewModel 单飞刷新、TodoViewModel、SettingsViewModel）
│   ├── MainActivity.kt   # 主界面（@AndroidEntryPoint，singleTop 支持小部件直达与快捷新建）
│   ├── SettingsActivity.kt    # 设置页（@AndroidEntryPoint）
│   └── AppSelectionActivity.kt  # 应用选择界面
├── widget/
│   ├── UsageWidgetProvider.kt  # 桌面小部件（FLAG_MUTABLE 模板 + goAsync + 进度头 + 一键动作）
│   ├── WidgetDataCache.kt      # 小部件 5s TTL 进程内结果快照缓存
│   ├── WidgetLaunchActivity.kt # 透明跳转代理 Activity
│   ├── WidgetPalette.kt        # 小部件调色板（ColorScheme → ARGB）
│   ├── WidgetService.kt        # RemoteViewsService（3 个 Factory 复用缓存）
│   └── WidgetSummaryFormatter.kt # 小部件顶部进度与副标题纯函数
├── worker/
│   ├── NotificationWorker.kt   # 通知推送（WorkManager）
│   └── WidgetRefreshWorker.kt  # 小组件刷新
├── receiver/
│   └── BootReceiver.kt         # 开机自启
└── DakalaApplication.kt        # @HiltAndroidApp，WorkManager 自定义初始化
```

## 代码风格

- **ktlint 全局强制**：root `build.gradle.kts` 的 `subprojects` 块配置，`android=true`，`outputColorName=RED`；ktlint 15 覆盖 `.kt` 与 `.kts`。
- `kotlin.code.style=official`（gradle.properties）。
- `.editorconfig` 允许 `@Composable` 函数用 PascalCase、关闭通配导入规则；其余标准规则生效；无 detekt。
- 提交前确保 `./gradlew :dakala:app:ktlintCheck --no-configuration-cache` 通过。

## 改进流程

改代码前先读 `docs/dakala/CONTRIBUTING.md`（分区审计 → 独立复核 → 最小实施 → 验收 → 门禁 → 提交）。

- **门禁**：`./gradlew :dakala:app:ktlintCheck :dakala:app:test --no-configuration-cache` 必须绿才提交；交付前加跑 `./gradlew :dakala:app:assembleDebug --no-configuration-cache`。
- **提交**：约定式提交；类型表来源为本机 `~/.config/git/gitmessage`，格式（header/body/署名）见 `docs/dakala/CONTRIBUTING.md`。

## 技术约束

| 约束 | 说明 |
|------|------|
| 完全离线 | 无网络层，无 Retrofit/OkHttp，无 API 密钥 |
| PACKAGE_USAGE_STATS | 系统「使用情况访问」权限，无法代码请求，需引导用户到系统设置手动开启 |
| Room 主线程查询 | `allowMainThreadQueries=true`（简单场景刻意为之） |
| Room 迁移 | Schema 变更**必须配套显式 `Migration`**（已有 `MIGRATION_3_4`）；`fallbackToDestructiveMigration()` 仅作未映射版本跳跃的兜底，不能替代迁移——v1.2.0 曾因纯 fallback 删光用户数据 |
| 小部件交互红线 | `setPendingIntentTemplate` 必须用显式 Component Intent + `PendingIntent.FLAG_MUTABLE`（Android 12+ `FLAG_IMMUTABLE` 会静默丢弃 `fillInIntent`）；`onReceive` 所有异步操作必须 `goAsync()`；仅调用 `@RemotableViewMethod` 白名单方法 |
| Lint 宽松 | `abortOnError=false, checkReleaseBuilds=false` |

## 依赖管理

版本目录：`apps/android/gradle/libs.versions.toml`（共享）。添加新依赖时在此文件统一管理版本。

## 测试

当前在 `app/src/test/` 下有 159 项 JVM 单元测试（JUnit 4）：`AppMonitorStatusTest`、`CheckInStreakTest`、`UsageStatsUseCaseTest`、`NotificationTimeTest`、`DayResetTimeTest`、`WidgetOpacityTest`、`WidgetDataCacheTest`、`WidgetSummaryFormatterTest`、`OrgParserTest`、`OrgWriterTest`、`OrgNoteSortTest`、`OrgDateUtilsTest`、`PerfBenchmarkTest`。`app/src/androidTest/` 源集不存在（`app/build.gradle.kts` 保留了 Espresso / Compose UI Test 依赖，但无设备测试）。

## 文档

- `docs/dakala/ARCHITECTURE.md` — 系统架构全景、数据流图、连击算法、小部件交互契约与缓存失效矩阵（跨会话防失忆权威参考）
- `docs/dakala/BUILD.md` — 构建指南（含 Guix 环境特殊说明）
- `docs/dakala/GUIX_ANDROID_BUILD.md` — Guix 系统上构建 Android 的详细文档
- `CHANGELOG.md` — 版本变更日志
- `docs/dakala/CONTRIBUTING.md` — 改进循环、候选卡、门禁与提交规范
- `docs/dakala/DESIGN.md` — 视觉与交互设计原则（服从全局设计准则；配色、明暗切换、每日仪式感、小部件、Org 待办、设置页）
- `docs/dakala/IMPROVEMENTS.md` — 分区审计与需求迭代候选卡及验收记录
