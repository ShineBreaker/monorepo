package com.dakala.app.widget

import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.util.Log
import android.view.View
import android.widget.RemoteViews
import com.dakala.app.R
import com.dakala.app.data.local.database.AppUsageDatabase
import com.dakala.app.data.local.entity.AppSetting
import com.dakala.app.data.local.entity.CustomCheckItem
import com.dakala.app.data.local.entity.CustomCheckRecord
import com.dakala.app.data.org.NoteIdentity
import com.dakala.app.data.repository.OrgTodoRepository
import com.dakala.app.domain.model.AppMonitorStatus
import com.dakala.app.domain.model.DayResetTime
import com.dakala.app.domain.model.WidgetOpacity
import com.dakala.app.domain.model.computeCheckInHistory
import com.dakala.app.domain.model.dateKeyDaysAgo
import com.dakala.app.domain.usecase.GetIncompleteAppsUseCase
import com.dakala.app.ui.AppSelectionActivity
import com.dakala.app.ui.MainActivity
import com.dakala.app.ui.util.PermissionHelper
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import java.time.Clock

/**
 * 应用使用状态桌面小部件
 *
 * 显示未完成打卡的应用列表、自定义打卡项和 Org 待办，点击可快速打开对应应用、
 * 切换打卡/待办状态或直达主界面对应 Tab。
 *
 * 功能特点：
 * 1. 顶部标题展示今日进度，下方细进度条随完成度推进
 * 2. Tab 切换：应用打卡 / 自定义打卡 / Org 待办（带剩余数量）
 * 3. 快捷新建：应用 Tab 进入应用选择，自定义/待办 Tab 直达对应新建对话框
 * 4. 点击应用项可直接打开应用
 * 5. 点击自定义打卡项或待办可切换状态
 * 6. 列表数据经 WidgetDataCache 与列表工厂共享，避免双倍取数
 * 7. 定期自动刷新（通过 WorkManager）与手动刷新按钮
 * 8. 深浅色切换时经 CONFIGURATION_CHANGED 重绘配色
 */
class UsageWidgetProvider : AppWidgetProvider() {
    companion object {
        private const val TAG = "UsageWidgetProvider"

        const val ACTION_REFRESH = "com.dakala.app.ACTION_REFRESH_WIDGET"
        const val ACTION_TAB_SWITCH = "com.dakala.app.ACTION_TAB_SWITCH"
        const val ACTION_CUSTOM_CHECK_TOGGLE = "com.dakala.app.ACTION_CUSTOM_CHECK_TOGGLE"
        const val ACTION_TODO_TOGGLE = "com.dakala.app.ACTION_TODO_TOGGLE"
        const val EXTRA_PACKAGE_NAME = "package_name"
        const val EXTRA_TAB_INDEX = "tab_index"
        const val EXTRA_ITEM_ID = "item_id"
        const val EXTRA_IS_COMPLETED = "is_completed"
        const val EXTRA_LINE_INDEX = "line_index"

        // 待办条目身份指纹（tags 逗号连接），与 EXTRA_LINE_INDEX 一起用于写回校验
        const val EXTRA_NOTE_STATE = "note_state"
        const val EXTRA_NOTE_TITLE = "note_title"
        const val EXTRA_NOTE_PRIORITY = "note_priority"
        const val EXTRA_NOTE_TAGS = "note_tags"

        // Tab 索引（与 MainActivity.CheckTab.ordinal 一致）
        private const val TAB_APP = 0
        private const val TAB_CUSTOM = 1
        private const val TAB_TODO = 2

        // 每个小部件实例预留的 PendingIntent requestCode 槽位
        private const val REQUEST_SLOTS_PER_WIDGET = 16
        private const val SLOT_TEMPLATE_APP = 0
        private const val SLOT_TEMPLATE_CUSTOM = 1
        private const val SLOT_TEMPLATE_TODO = 2
        private const val SLOT_TAB_SWITCH_BASE = 3
        private const val SLOT_MAIN_OPEN = 6
        private const val SLOT_QUICK_ADD = 7
        private const val SLOT_REFRESH = 8

        // 连击统计回看天数：一次查询覆盖全部自定义打卡项
        private const val STREAK_LOOKBACK_DAYS = 60L

        // SharedPreferences key for current tab
        private const val PREFS_NAME = "widget_prefs"
        private const val KEY_CURRENT_TAB = "current_tab"

        // 上次重绘时的系统明暗位，用于过滤非主题类配置变化
        private const val KEY_LAST_NIGHT = "last_night_mode"

        /**
         * 手动更新所有小部件
         *
         * @param context 上下文
         */
        fun updateWidget(context: Context) {
            val appWidgetManager = AppWidgetManager.getInstance(context)
            val componentName = ComponentName(context, UsageWidgetProvider::class.java)
            val appWidgetIds = appWidgetManager.getAppWidgetIds(componentName)

            val intent =
                Intent(context, UsageWidgetProvider::class.java).apply {
                    action = AppWidgetManager.ACTION_APPWIDGET_UPDATE
                    putExtra(AppWidgetManager.EXTRA_APPWIDGET_IDS, appWidgetIds)
                }
            context.sendBroadcast(intent)
        }

        /**
         * 获取当前选中的 Tab
         */
        private fun getCurrentTab(context: Context): Int {
            val prefs = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
            // 缺省落在待办 Tab（Tab 顺序：待办/应用打卡/自定义打卡，索引语义不变）
            return prefs.getInt(KEY_CURRENT_TAB, TAB_TODO)
        }

        /**
         * 设置当前选中的 Tab
         */
        private fun setCurrentTab(
            context: Context,
            tabIndex: Int,
        ) {
            val prefs = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
            prefs.edit().putInt(KEY_CURRENT_TAB, tabIndex).apply()
        }

        /**
         * 生成小部件内唯一 requestCode：同实例不同动作不互相覆盖
         */
        private fun requestCode(
            appWidgetId: Int,
            slot: Int,
        ): Int = appWidgetId * REQUEST_SLOTS_PER_WIDGET + slot

        /**
         * 加载自定义打卡项及今日完成状态 / 当前连击
         *
         * 近 60 天已完成记录一次查询覆盖所有项；Provider 与列表工厂共用同一加载函数。
         */
        internal suspend fun loadCustomCheckItems(context: Context): List<CustomCheckItemWithStatus> {
            val database = AppUsageDatabase.getInstance(context)
            val items = database.customCheckItemDao().getAllItems()
            if (items.isEmpty()) return emptyList()

            val today =
                DayResetTime
                    .parse(
                        database.appSettingDao().getSetting(AppSetting.KEY_DEFAULT_RESET_TIME),
                    ).dateKey(Clock.systemDefaultZone())
            val records =
                database
                    .customCheckRecordDao()
                    .getCompletedRecordsSince(dateKeyDaysAgo(today, STREAK_LOOKBACK_DAYS))
            val completedDatesByItem = records.groupBy({ it.itemId }, { it.date })
            val completedTodayIds = records.filter { it.date == today }.map { it.itemId }.toSet()

            return items.map { item ->
                val history =
                    computeCheckInHistory(
                        completedDatesByItem[item.id]?.toSet().orEmpty(),
                        today,
                    )
                CustomCheckItemWithStatus(
                    item = item,
                    isCompleted = item.id in completedTodayIds,
                    currentStreak = history.currentStreak,
                )
            }
        }

        /**
         * 读取并解析 Org 待办文件；Provider 与列表工厂共用同一加载函数
         */
        internal suspend fun loadTodoResult(context: Context): OrgTodoRepository.ReadResult {
            val database = AppUsageDatabase.getInstance(context)
            val repository = OrgTodoRepository(context, database.appSettingDao())
            return repository.readTodos()
        }
    }

    override fun onUpdate(
        context: Context,
        appWidgetManager: AppWidgetManager,
        appWidgetIds: IntArray,
    ) {
        Log.d(TAG, "onUpdate: 更新 ${appWidgetIds.size} 个小部件")

        // goAsync 延长广播生命周期，更新移入 IO 协程，避免 SAF/UsageStats 阻塞主线程
        val pendingResult = goAsync()
        CoroutineScope(Dispatchers.IO).launch {
            try {
                updateAllWidgets(context, appWidgetManager, appWidgetIds)
            } catch (e: Exception) {
                Log.e(TAG, "更新小部件失败", e)
            } finally {
                pendingResult.finish()
            }
        }
    }

    override fun onAppWidgetOptionsChanged(
        context: Context,
        appWidgetManager: AppWidgetManager,
        appWidgetId: Int,
        newOptions: android.os.Bundle,
    ) {
        super.onAppWidgetOptionsChanged(context, appWidgetManager, appWidgetId, newOptions)
        Log.d(TAG, "onAppWidgetOptionsChanged: 小部件 $appWidgetId 选项已更改")
        onUpdate(context, appWidgetManager, intArrayOf(appWidgetId))
    }

    override fun onReceive(
        context: Context,
        intent: Intent,
    ) {
        super.onReceive(context, intent)

        when (intent.action) {
            ACTION_TAB_SWITCH -> {
                val tabIndex = intent.getIntExtra(EXTRA_TAB_INDEX, TAB_TODO)
                runAsync("tab_switch") {
                    setCurrentTab(context, tabIndex)
                    Log.d(TAG, "onReceive: 切换到 Tab $tabIndex")
                    refreshAllWidgets(context)
                }
            }

            ACTION_CUSTOM_CHECK_TOGGLE -> {
                val itemId = intent.getIntExtra(EXTRA_ITEM_ID, -1)
                val isCompleted = intent.getBooleanExtra(EXTRA_IS_COMPLETED, false)
                runAsync("custom_check_toggle") {
                    if (itemId >= 0) {
                        toggleCustomCheckStatus(context, itemId, !isCompleted)
                    }
                }
            }

            ACTION_TODO_TOGGLE -> {
                val lineIndex = intent.getIntExtra(EXTRA_LINE_INDEX, -1)
                val identity = noteIdentityFrom(intent)
                runAsync("todo_toggle") {
                    if (lineIndex >= 0) {
                        toggleTodoNote(context, lineIndex, identity)
                    }
                }
            }

            ACTION_REFRESH -> {
                runAsync("refresh") {
                    Log.d(TAG, "onReceive: 手动刷新小部件")
                    WidgetDataCache.shared.invalidateAll()
                    refreshAllWidgets(context)
                }
            }

            Intent.ACTION_CONFIGURATION_CHANGED -> {
                runAsync("configuration_changed") {
                    // 系统配置变化：仅在明暗位变化时重绘（旋转/字体等不重绘）
                    val nightNow = WidgetPalette.isNightMode(context)
                    val prefs = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
                    val nightBefore = prefs.getBoolean(KEY_LAST_NIGHT, nightNow)
                    if (nightNow != nightBefore) {
                        prefs.edit().putBoolean(KEY_LAST_NIGHT, nightNow).apply()
                        Log.d(TAG, "onReceive: 深浅色切换 night=$nightNow，重绘小部件")
                        refreshAllWidgets(context)
                    }
                }
            }
        }
    }

    /**
     * 在 goAsync 保护下用 IO 协程执行异步处理，finally 统一 finish
     *
     * 广播接收器返回后系统即可能回收进程，所有读写库/SAF/重绘都必须在这里完成。
     */
    private fun runAsync(
        label: String,
        block: suspend () -> Unit,
    ) {
        val pendingResult = goAsync()
        CoroutineScope(Dispatchers.IO).launch {
            try {
                block()
            } catch (e: Exception) {
                Log.e(TAG, "处理 $label 失败", e)
            } finally {
                pendingResult.finish()
            }
        }
    }

    /**
     * 后台协程刷新全部小部件实例（调用方负责 goAsync 生命周期）
     */
    private suspend fun refreshAllWidgets(context: Context) {
        val appWidgetManager = AppWidgetManager.getInstance(context)
        val componentName = ComponentName(context, UsageWidgetProvider::class.java)
        val appWidgetIds = appWidgetManager.getAppWidgetIds(componentName)
        if (appWidgetIds.isEmpty()) return
        updateAllWidgets(context, appWidgetManager, appWidgetIds)
    }

    /**
     * 切换自定义打卡状态
     */
    private suspend fun toggleCustomCheckStatus(
        context: Context,
        itemId: Int,
        isCompleted: Boolean,
    ) {
        val database = AppUsageDatabase.getInstance(context)
        val today =
            DayResetTime
                .parse(
                    database.appSettingDao().getSetting(AppSetting.KEY_DEFAULT_RESET_TIME),
                ).dateKey(Clock.systemDefaultZone())
        val record =
            CustomCheckRecord(
                itemId = itemId,
                date = today,
                isCompleted = isCompleted,
                completedAt = if (isCompleted) System.currentTimeMillis() else null,
            )
        database.customCheckRecordDao().insertOrUpdateRecord(record)

        Log.d(TAG, "切换自定义打卡状态: itemId=$itemId, isCompleted=$isCompleted")
        WidgetDataCache.shared.invalidateCustom()
        refreshAllWidgets(context)
    }

    /**
     * 从点击 Intent 还原条目身份指纹；缺关键字段（旧版小部件视图）返回 null，
     * 退化为仅行号校验
     */
    private fun noteIdentityFrom(intent: Intent): NoteIdentity? {
        val state = intent.getStringExtra(EXTRA_NOTE_STATE) ?: return null
        val title = intent.getStringExtra(EXTRA_NOTE_TITLE) ?: return null
        val tags =
            intent
                .getStringExtra(EXTRA_NOTE_TAGS)
                ?.split(',')
                ?.filter { it.isNotEmpty() }
                ?: emptyList()
        return NoteIdentity(state, intent.getStringExtra(EXTRA_NOTE_PRIORITY), title, tags)
    }

    /**
     * 切换 org 待办状态（写回 org 文件）
     *
     * @param expected 渲染快照的条目身份指纹；行号平移且指纹不符时拒绝写入
     */
    private suspend fun toggleTodoNote(
        context: Context,
        lineIndex: Int,
        expected: NoteIdentity?,
    ) {
        val database = AppUsageDatabase.getInstance(context)
        val repository = OrgTodoRepository(context, database.appSettingDao())
        val ok = repository.toggleNoteAtLine(lineIndex, expected)
        if (!ok) {
            Log.w(TAG, "条目行已失效或指纹不符，拒绝写入: lineIndex=$lineIndex")
        }

        WidgetDataCache.shared.invalidateTodos()
        refreshAllWidgets(context)
    }

    /**
     * 更新所有小部件
     */
    private suspend fun updateAllWidgets(
        context: Context,
        appWidgetManager: AppWidgetManager,
        appWidgetIds: IntArray,
    ) {
        Log.d(TAG, "updateAllWidgets: 开始更新 ${appWidgetIds.size} 个小部件")
        val currentTab = getCurrentTab(context)
        val database = AppUsageDatabase.getInstance(context)
        val settingsDao = database.appSettingDao()
        val opacity = WidgetOpacity.parse(settingsDao.getSetting(AppSetting.KEY_WIDGET_OPACITY))
        Log.d(TAG, "updateAllWidgets: 当前 Tab = $currentTab, 不透明度 = ${opacity.percent}%")

        // 检查权限
        val hasPermission = PermissionHelper.checkUsageStatsPermission(context)
        Log.d(TAG, "updateAllWidgets: 权限检查 = $hasPermission")

        if (!hasPermission && currentTab == TAB_APP) {
            Log.d(TAG, "updateAllWidgets: 无权限，显示权限提示")
            for (appWidgetId in appWidgetIds) {
                val views =
                    createRemoteViews(context) { v, palette ->
                        applyBaseTheme(v, palette, opacity)
                        setupTabButtons(
                            context,
                            v,
                            appWidgetId,
                            TAB_APP,
                            palette,
                            appRemaining = 0,
                            customRemaining = 0,
                            todoRemaining = 0,
                        )
                        setupCommonActions(context, v, appWidgetId, TAB_APP)
                        v.setTextViewText(R.id.widget_title, context.getString(R.string.widget_permission_title))
                        v.setTextColor(R.id.widget_title, palette.onSurface)
                        v.setViewVisibility(R.id.widget_progress_bar, View.GONE)
                        v.setViewVisibility(R.id.widget_list, View.GONE)
                        v.setViewVisibility(R.id.widget_empty, View.VISIBLE)
                        v.setTextViewText(R.id.widget_empty, context.getString(R.string.widget_permission_hint))
                    }
                appWidgetManager.updateAppWidget(appWidgetId, views)
                Log.d(TAG, "updateAllWidgets: 已更新小部件 $appWidgetId (无权限提示)")
            }
            return
        }

        // 三类数据统一经 WidgetDataCache 加载，列表工厂随后命中同一 5 秒快照
        val incompleteApps =
            if (hasPermission) {
                WidgetDataCache.shared.getOrLoadIncompleteApps {
                    GetIncompleteAppsUseCase(context)()
                }
            } else {
                emptyList()
            }
        // 未完成列表不含已完成项，总数直接查监控表，零额外 UsageStats 开销
        val totalApps = if (hasPermission) database.appItemDao().getMonitoredApps().size else 0
        val customCheckItems =
            WidgetDataCache.shared.getOrLoadCustomCheckItems { loadCustomCheckItems(context) }
        val todoResult =
            WidgetDataCache.shared.getOrLoadTodoResult { loadTodoResult(context) }
        val showAllTodos = settingsDao.getSetting(AppSetting.KEY_WIDGET_TODO_SHOW_ALL).toBoolean()
        val todoRemaining =
            (todoResult as? OrgTodoRepository.ReadResult.Success)
                ?.let { result ->
                    filterWidgetTodos(result.file.notes, showAllTodos).count { note -> !note.isDone }
                } ?: 0
        val appRemaining = incompleteApps.size
        val customRemaining = customCheckItems.count { item -> !item.isCompleted }

        // 更新每个小部件
        for (appWidgetId in appWidgetIds) {
            Log.d(TAG, "updateAllWidgets: 更新小部件 $appWidgetId, Tab=$currentTab")
            when (currentTab) {
                TAB_APP -> {
                    Log.d(TAG, "updateAllWidgets: 获取到 ${incompleteApps.size} 个未完成应用")
                    updateAppCheckWidget(
                        context,
                        appWidgetManager,
                        appWidgetId,
                        incompleteApps,
                        totalApps,
                        opacity,
                        appRemaining,
                        customRemaining,
                        todoRemaining,
                    )
                }

                TAB_CUSTOM -> {
                    Log.d(TAG, "updateAllWidgets: 获取到 ${customCheckItems.size} 个自定义打卡项")
                    updateCustomCheckWidget(
                        context,
                        appWidgetManager,
                        appWidgetId,
                        customCheckItems,
                        opacity,
                        appRemaining,
                        customRemaining,
                        todoRemaining,
                    )
                }

                else -> {
                    updateTodoWidget(
                        context,
                        appWidgetManager,
                        appWidgetId,
                        todoResult,
                        showAllTodos,
                        opacity,
                        appRemaining,
                        customRemaining,
                        todoRemaining,
                    )
                }
            }
        }
        Log.d(TAG, "updateAllWidgets: 完成更新")
    }

    /**
     * 构建 RemoteViews
     *
     * 按当前系统明暗模式取一次调色板、把色值烘焙进动作列表。
     * 系统切换深浅色时经 CONFIGURATION_CHANGED 广播触发整部件重绘
     * （见 docs/dakala/DESIGN.md 第 2 节）；RemoteViews(landscape, portrait)
     * 构造器是尺寸双视图而非明暗双视图，不能用于主题切换。
     */
    private fun createRemoteViews(
        context: Context,
        configure: (views: RemoteViews, palette: WidgetPalette) -> Unit,
    ): RemoteViews =
        RemoteViews(context.packageName, R.layout.widget_usage).apply {
            configure(this, WidgetPalette.current(context))
        }

    /**
     * 应用基础配色与背景透明度
     *
     * 背景层 ImageView 提供圆角形状蒙版：setColorFilter 染成 background
     * （surface 极端化版本），setImageAlpha 应用用户设置的不透明度；
     * 内容层保持不透明保证可读性。
     */
    private fun applyBaseTheme(
        views: RemoteViews,
        palette: WidgetPalette,
        opacity: WidgetOpacity,
    ) {
        views.setInt(R.id.widget_bg, "setColorFilter", palette.background)
        views.setInt(R.id.widget_bg, "setImageAlpha", opacity.toAlpha())
        views.setTextColor(R.id.widget_title, palette.onSurface)
        views.setTextColor(R.id.widget_empty, palette.secondary)
        views.setInt(R.id.btn_refresh, "setColorFilter", palette.secondary)
        views.setInt(R.id.btn_quick_add, "setColorFilter", palette.secondary)
    }

    /**
     * 设置顶部标题与进度条
     *
     * 只使用 RemoteViews 白名单方法；ProgressBar 不触碰 tint 反射。
     */
    private fun applyHeader(
        views: RemoteViews,
        header: WidgetHeaderProgress,
        palette: WidgetPalette,
        hasProgressData: Boolean,
    ) {
        views.setTextViewText(R.id.widget_title, header.titleText)
        views.setTextColor(R.id.widget_title, if (header.isAllClear) palette.success else palette.onSurface)
        if (hasProgressData) {
            views.setProgressBar(R.id.widget_progress_bar, header.max.coerceAtLeast(1), header.progress, false)
            views.setViewVisibility(R.id.widget_progress_bar, View.VISIBLE)
        } else {
            views.setViewVisibility(R.id.widget_progress_bar, View.GONE)
        }
    }

    /**
     * 绑定标题/空态跳转、快捷新建与刷新按钮
     */
    private fun setupCommonActions(
        context: Context,
        views: RemoteViews,
        appWidgetId: Int,
        tabIndex: Int,
    ) {
        val mainPendingIntent = mainActivityPendingIntent(context, appWidgetId, SLOT_MAIN_OPEN, tabIndex)
        views.setOnClickPendingIntent(R.id.widget_title, mainPendingIntent)
        views.setOnClickPendingIntent(R.id.widget_empty, mainPendingIntent)

        val quickAddPendingIntent =
            if (tabIndex == TAB_APP) {
                PendingIntent.getActivity(
                    context,
                    requestCode(appWidgetId, SLOT_QUICK_ADD),
                    Intent(context, AppSelectionActivity::class.java),
                    PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
                )
            } else {
                val quickAction =
                    if (tabIndex == TAB_CUSTOM) {
                        MainActivity.QUICK_ACTION_ADD_CUSTOM
                    } else {
                        MainActivity.QUICK_ACTION_ADD_TODO
                    }
                mainActivityPendingIntent(
                    context,
                    appWidgetId,
                    SLOT_QUICK_ADD,
                    tabIndex,
                    quickAction,
                )
            }
        views.setOnClickPendingIntent(R.id.btn_quick_add, quickAddPendingIntent)

        val refreshIntent =
            Intent(context, UsageWidgetProvider::class.java).apply {
                action = ACTION_REFRESH
            }
        val refreshPendingIntent =
            PendingIntent.getBroadcast(
                context,
                requestCode(appWidgetId, SLOT_REFRESH),
                refreshIntent,
                PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
            )
        views.setOnClickPendingIntent(R.id.btn_refresh, refreshPendingIntent)
    }

    /**
     * 打开 MainActivity 并带上目标 Tab（以及可选的一次性快捷动作）
     *
     * 使用 CLEAR_TOP + SINGLE_TOP 复用已有实例并走 onNewIntent，保证 singleTop 下
     * 从任意界面点小部件都能直达对应 Tab。
     */
    private fun mainActivityPendingIntent(
        context: Context,
        appWidgetId: Int,
        slot: Int,
        tabIndex: Int,
        quickAction: String? = null,
    ): PendingIntent {
        val intent =
            Intent(context, MainActivity::class.java).apply {
                addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP)
                putExtra(MainActivity.EXTRA_INITIAL_TAB, tabIndex)
                quickAction?.let { putExtra(MainActivity.EXTRA_QUICK_ACTION, it) }
            }
        return PendingIntent.getActivity(
            context,
            requestCode(appWidgetId, slot),
            intent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
    }

    /**
     * 更新应用打卡小部件
     */
    @Suppress("DEPRECATION")
    private fun updateAppCheckWidget(
        context: Context,
        appWidgetManager: AppWidgetManager,
        appWidgetId: Int,
        incompleteApps: List<AppMonitorStatus>,
        totalApps: Int,
        opacity: WidgetOpacity,
        appRemaining: Int,
        customRemaining: Int,
        todoRemaining: Int,
    ) {
        Log.d(TAG, "updateAppCheckWidget: 开始更新小部件 $appWidgetId, 未完成应用数=${incompleteApps.size}")

        val header = headerProgressForApps(total = totalApps, incomplete = incompleteApps.size)
        val views =
            createRemoteViews(context) { v, palette ->
                applyBaseTheme(v, palette, opacity)
                setupTabButtons(
                    context,
                    v,
                    appWidgetId,
                    TAB_APP,
                    palette,
                    appRemaining,
                    customRemaining,
                    todoRemaining,
                )
                setupCommonActions(context, v, appWidgetId, TAB_APP)
                applyHeader(v, header, palette, hasProgressData = totalApps > 0)

                if (incompleteApps.isEmpty()) {
                    Log.d(TAG, "updateAppCheckWidget: 应用列表为空，显示空状态")
                    v.setViewVisibility(R.id.widget_list, View.GONE)
                    v.setViewVisibility(R.id.widget_empty, View.VISIBLE)
                    v.setTextViewText(
                        R.id.widget_empty,
                        context.getString(
                            if (totalApps == 0) R.string.widget_no_data else R.string.widget_all_completed,
                        ),
                    )
                } else {
                    Log.d(TAG, "updateAppCheckWidget: 设置 RemoteAdapter")
                    v.setViewVisibility(R.id.widget_list, View.VISIBLE)
                    v.setViewVisibility(R.id.widget_empty, View.GONE)

                    // 列表项点击模板必须是 Activity PendingIntent 且 FLAG_MUTABLE：
                    // Android 10+ 后台广播不能直接 startActivity，由透明代理 Activity 转发；
                    // Android 12+ 不可变 PendingIntent 会静默丢弃 fillInIntent 附加参数。
                    val launchProxyIntent =
                        Intent(context, WidgetLaunchActivity::class.java).apply {
                            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                        }
                    val appClickPendingIntent =
                        PendingIntent.getActivity(
                            context,
                            requestCode(appWidgetId, SLOT_TEMPLATE_APP),
                            launchProxyIntent,
                            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_MUTABLE,
                        )
                    v.setPendingIntentTemplate(R.id.widget_list, appClickPendingIntent)

                    v.setRemoteAdapter(
                        R.id.widget_list,
                        widgetServiceIntent(context, appWidgetId, TAB_APP),
                    )
                }
            }

        appWidgetManager.updateAppWidget(appWidgetId, views)
        appWidgetManager.notifyAppWidgetViewDataChanged(appWidgetId, R.id.widget_list)
        Log.d(TAG, "updateAppCheckWidget: updateAppWidget 完成")
    }

    /**
     * 更新自定义打卡小部件
     */
    @Suppress("DEPRECATION")
    private fun updateCustomCheckWidget(
        context: Context,
        appWidgetManager: AppWidgetManager,
        appWidgetId: Int,
        customCheckItems: List<CustomCheckItemWithStatus>,
        opacity: WidgetOpacity,
        appRemaining: Int,
        customRemaining: Int,
        todoRemaining: Int,
    ) {
        val completedCount = customCheckItems.count { it.isCompleted }
        val header =
            headerProgressForCustom(
                total = customCheckItems.size,
                incomplete = customCheckItems.size - completedCount,
            )
        val views =
            createRemoteViews(context) { v, palette ->
                applyBaseTheme(v, palette, opacity)
                setupTabButtons(
                    context,
                    v,
                    appWidgetId,
                    TAB_CUSTOM,
                    palette,
                    appRemaining,
                    customRemaining,
                    todoRemaining,
                )
                setupCommonActions(context, v, appWidgetId, TAB_CUSTOM)
                applyHeader(v, header, palette, hasProgressData = customCheckItems.isNotEmpty())

                if (customCheckItems.isEmpty()) {
                    v.setViewVisibility(R.id.widget_list, View.GONE)
                    v.setViewVisibility(R.id.widget_empty, View.VISIBLE)
                    v.setTextViewText(R.id.widget_empty, context.getString(R.string.widget_no_custom_items))
                } else {
                    v.setViewVisibility(R.id.widget_list, View.VISIBLE)
                    v.setViewVisibility(R.id.widget_empty, View.GONE)

                    // Android 12+ 必须 MUTABLE：否则系统静默丢弃 fillInIntent 的 itemId / 状态
                    val checkClickIntent =
                        Intent(context, UsageWidgetProvider::class.java).apply {
                            action = ACTION_CUSTOM_CHECK_TOGGLE
                        }
                    val checkClickPendingIntent =
                        PendingIntent.getBroadcast(
                            context,
                            requestCode(appWidgetId, SLOT_TEMPLATE_CUSTOM),
                            checkClickIntent,
                            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_MUTABLE,
                        )
                    v.setPendingIntentTemplate(R.id.widget_list, checkClickPendingIntent)

                    v.setRemoteAdapter(
                        R.id.widget_list,
                        widgetServiceIntent(context, appWidgetId, TAB_CUSTOM),
                    )
                }
            }

        appWidgetManager.updateAppWidget(appWidgetId, views)
        appWidgetManager.notifyAppWidgetViewDataChanged(appWidgetId, R.id.widget_list)
    }

    /**
     * 更新 Org 待办小部件
     *
     * @param todoResult 循环外统一读取的 org 待办结果，多个部件实例共享一次 SAF 读+解析
     */
    @Suppress("DEPRECATION")
    private fun updateTodoWidget(
        context: Context,
        appWidgetManager: AppWidgetManager,
        appWidgetId: Int,
        todoResult: OrgTodoRepository.ReadResult,
        showAllTodos: Boolean,
        opacity: WidgetOpacity,
        appRemaining: Int,
        customRemaining: Int,
        todoRemaining: Int,
    ) {
        val views =
            createRemoteViews(context) { v, palette ->
                applyBaseTheme(v, palette, opacity)
                setupTabButtons(
                    context,
                    v,
                    appWidgetId,
                    TAB_TODO,
                    palette,
                    appRemaining,
                    customRemaining,
                    todoRemaining,
                )
                setupCommonActions(context, v, appWidgetId, TAB_TODO)

                when (todoResult) {
                    is OrgTodoRepository.ReadResult.NoFile,
                    is OrgTodoRepository.ReadResult.Error,
                    -> {
                        applyHeader(v, headerProgressForTodos(total = 0, done = 0), palette, hasProgressData = false)
                        v.setViewVisibility(R.id.widget_list, View.GONE)
                        v.setViewVisibility(R.id.widget_empty, View.VISIBLE)
                        v.setTextViewText(R.id.widget_empty, context.getString(R.string.widget_no_org_file))
                    }

                    is OrgTodoRepository.ReadResult.Success -> {
                        val allNotes = todoResult.file.notes
                        val total = allNotes.size
                        val done = allNotes.count { it.isDone }
                        val header = headerProgressForTodos(total = total, done = done)
                        applyHeader(v, header, palette, hasProgressData = total > 0)

                        val filteredNotes = filterWidgetTodos(allNotes, showAllTodos)
                        if (filteredNotes.isNotEmpty()) {
                            v.setViewVisibility(R.id.widget_list, View.VISIBLE)
                            v.setViewVisibility(R.id.widget_empty, View.GONE)

                            // Android 12+ 必须 MUTABLE：否则系统静默丢弃 fillInIntent 的行号/身份指纹
                            val todoClickIntent =
                                Intent(context, UsageWidgetProvider::class.java).apply {
                                    action = ACTION_TODO_TOGGLE
                                }
                            val todoClickPendingIntent =
                                PendingIntent.getBroadcast(
                                    context,
                                    requestCode(appWidgetId, SLOT_TEMPLATE_TODO),
                                    todoClickIntent,
                                    PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_MUTABLE,
                                )
                            v.setPendingIntentTemplate(R.id.widget_list, todoClickPendingIntent)

                            v.setRemoteAdapter(
                                R.id.widget_list,
                                widgetServiceIntent(context, appWidgetId, TAB_TODO),
                            )
                        } else {
                            v.setViewVisibility(R.id.widget_list, View.GONE)
                            v.setViewVisibility(R.id.widget_empty, View.VISIBLE)
                            val emptyMessage =
                                if (allNotes.isEmpty()) {
                                    context.getString(R.string.widget_todo_empty)
                                } else {
                                    context.getString(R.string.widget_todo_all_done)
                                }
                            v.setTextViewText(R.id.widget_empty, emptyMessage)
                        }
                    }
                }
            }

        appWidgetManager.updateAppWidget(appWidgetId, views)
        appWidgetManager.notifyAppWidgetViewDataChanged(appWidgetId, R.id.widget_list)
    }

    /**
     * 设置 Tab 按钮状态
     *
     * 选中态仅用 accent 色文字区分，无底框；Tab 文案带剩余未完成数。
     * 注意 setSelected 不是 @RemotableViewMethod，RemoteViews 不允许调用。
     */
    private fun setupTabButtons(
        context: Context,
        views: RemoteViews,
        appWidgetId: Int,
        currentTab: Int,
        palette: WidgetPalette,
        appRemaining: Int,
        customRemaining: Int,
        todoRemaining: Int,
    ) {
        val tabs =
            listOf(
                Triple(R.id.btn_tab_app, R.string.widget_tab_app, appRemaining),
                Triple(R.id.btn_tab_custom, R.string.widget_tab_custom, customRemaining),
                Triple(R.id.btn_tab_todo, R.string.widget_tab_todo, todoRemaining),
            )
        tabs.forEachIndexed { index, (viewId, labelRes, remaining) ->
            val intent =
                Intent(context, UsageWidgetProvider::class.java).apply {
                    action = ACTION_TAB_SWITCH
                    putExtra(EXTRA_TAB_INDEX, index)
                }
            val pendingIntent =
                PendingIntent.getBroadcast(
                    context,
                    requestCode(appWidgetId, SLOT_TAB_SWITCH_BASE + index),
                    intent,
                    PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
                )
            views.setOnClickPendingIntent(viewId, pendingIntent)
            views.setTextViewText(viewId, formatWidgetTabLabel(context.getString(labelRes), remaining))
            views.setTextColor(viewId, if (index == currentTab) palette.accent else palette.secondary)
        }
    }

    /**
     * 构建列表服务 Intent；data URI 保证每个小部件实例的 RemoteViews 适配器身份唯一
     */
    private fun widgetServiceIntent(
        context: Context,
        appWidgetId: Int,
        tabType: Int,
    ): Intent =
        Intent(context, WidgetService::class.java).apply {
            putExtra(AppWidgetManager.EXTRA_APPWIDGET_ID, appWidgetId)
            putExtra("tab_type", tabType)
            data = android.net.Uri.parse(toUri(Intent.URI_INTENT_SCHEME))
        }

    /**
     * 自定义打卡项状态数据类
     */
    data class CustomCheckItemWithStatus(
        val item: CustomCheckItem,
        val isCompleted: Boolean,
        val currentStreak: Int = 0,
    )
}
