package com.dakala.app.ui.viewmodel

import android.app.Application
import android.util.Log
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import com.dakala.app.data.local.entity.AppItem
import com.dakala.app.data.local.entity.CustomCheckItem
import com.dakala.app.data.local.entity.CustomCheckRecord
import com.dakala.app.data.local.entity.UsageRecord
import com.dakala.app.data.repository.AppUsageRepository
import com.dakala.app.domain.model.AppMonitorStatus
import com.dakala.app.domain.model.CustomCheckStatus
import com.dakala.app.domain.model.DailyRhythmSummary
import com.dakala.app.domain.model.DayResetTime
import com.dakala.app.domain.model.StatusGroup
import com.dakala.app.domain.model.computeCheckInHistory
import com.dakala.app.domain.model.computeDailyRhythmSummary
import com.dakala.app.domain.model.dateKeyDaysAgo
import com.dakala.app.domain.usecase.AppUsageQuery
import com.dakala.app.domain.usecase.UsageStatsUseCase
import com.dakala.app.widget.UsageWidgetProvider
import com.dakala.app.widget.WidgetDataCache
import dagger.hilt.android.lifecycle.HiltViewModel
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.flatMapLatest
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import java.time.Clock
import javax.inject.Inject

/**
 * 主界面ViewModel
 *
 * 负责管理主界面的数据和业务逻辑，包括：
 * 1. 加载和显示被监控的应用列表
 * 2. 获取和更新应用使用时长
 * 3. 管理通知时间设置
 * 4. 提供应用选择功能
 *
 * @property application 应用上下文
 * @property repository 数据仓库
 * @property usageStatsUseCase 使用统计用例
 */
@OptIn(kotlinx.coroutines.ExperimentalCoroutinesApi::class)
@HiltViewModel
class MainViewModel
    @Inject
    constructor(
        application: Application,
        private val repository: AppUsageRepository,
        private val usageStatsUseCase: UsageStatsUseCase,
    ) : AndroidViewModel(application) {
        // ==================== UI状态 ====================

        /**
         * 上次刷新时各应用打卡周期戳的快照（重置点+日期键），用于检测跨周期
         */
        private var lastRefreshStamp: String = ""

        /**
         * 全局默认重置时间（响应式），驱动应用卡片的重置时间展示
         */
        private val _defaultResetTime = MutableStateFlow(DayResetTime.DEFAULT)
        val defaultResetTime: StateFlow<DayResetTime> = _defaultResetTime.asStateFlow()

        /**
         * 今日使用时长映射（包名 -> 秒数），驱动监控状态分组
         */
        private val todayUsageMapFlow = MutableStateFlow<Map<String, Int>>(emptyMap())

        /**
         * 当前打卡日期键（响应式），用于驱动打卡历史记录查询
         */
        private val currentDateFlow =
            MutableStateFlow(
                DayResetTime.DEFAULT.dateKey(Clock.systemDefaultZone()),
            )

        /**
         * 刷新串行化：同一时刻只允许一个刷新任务执行，期间的新请求合并为一次尾随刷新
         */
        private val refreshMutex = Mutex()
        private var pendingRefresh = false
        private var pendingForceReset = false

        /**
         * 上次写入 usage_records 的快照：(packageName, date) -> durationSeconds
         */
        private var lastWrittenUsageSnapshot: Map<Pair<String, Int>, Int> = emptyMap()

        private val usageHistoryRecordsFlow: Flow<List<UsageRecord>> =
            currentDateFlow.flatMapLatest { todayDateKey ->
                repository.getUsageRecordsSinceFlow(dateKeyDaysAgo(todayDateKey, HISTORY_LOOKBACK_DAYS))
            }

        private val customHistoryRecordsFlow: Flow<List<CustomCheckRecord>> =
            currentDateFlow.flatMapLatest { todayDateKey ->
                repository.getCompletedCustomCheckRecordsSinceFlow(
                    dateKeyDaysAgo(todayDateKey, HISTORY_LOOKBACK_DAYS),
                )
            }

        private val appRhythmState: StateFlow<AppRhythmState> =
            combine(
                repository.getMonitoredAppsFlow(),
                todayUsageMapFlow,
                currentDateFlow,
                _defaultResetTime,
                usageHistoryRecordsFlow,
            ) { apps, usageMap, todayDateKey, defaultReset, records ->
                buildAppRhythmState(apps, usageMap, todayDateKey, defaultReset, records)
            }.stateIn(
                scope = viewModelScope,
                started = SharingStarted.WhileSubscribed(5000),
                initialValue = AppRhythmState(),
            )

        /**
         * 监控状态分组（按完成状态分组）
         */
        val monitorStatusGroup: StateFlow<StatusGroup<AppMonitorStatus>> =
            appRhythmState
                .map { it.statusGroup }
                .stateIn(
                    scope = viewModelScope,
                    started = SharingStarted.WhileSubscribed(5000),
                    initialValue = StatusGroup(),
                )

        /**
         * 应用打卡每日节奏汇总
         */
        val appRhythmSummary: StateFlow<DailyRhythmSummary> =
            appRhythmState
                .map { it.summary }
                .stateIn(
                    scope = viewModelScope,
                    started = SharingStarted.WhileSubscribed(5000),
                    initialValue = DailyRhythmSummary(),
                )

        private val customRhythmState: StateFlow<CustomRhythmState> =
            combine(
                repository.getCustomCheckItemsFlow(),
                customHistoryRecordsFlow,
                currentDateFlow,
            ) { items, records, todayDateKey ->
                buildCustomRhythmState(items, records, todayDateKey)
            }.stateIn(
                scope = viewModelScope,
                started = SharingStarted.WhileSubscribed(5000),
                initialValue = CustomRhythmState(),
            )

        /**
         * 自定义打卡状态分组
         */
        val customCheckStatusGroup: StateFlow<StatusGroup<CustomCheckStatus>> =
            customRhythmState
                .map { it.statusGroup }
                .stateIn(
                    scope = viewModelScope,
                    started = SharingStarted.WhileSubscribed(5000),
                    initialValue = StatusGroup(),
                )

        /**
         * 自定义打卡每日节奏汇总
         */
        val customRhythmSummary: StateFlow<DailyRhythmSummary> =
            customRhythmState
                .map { it.summary }
                .stateIn(
                    scope = viewModelScope,
                    started = SharingStarted.WhileSubscribed(5000),
                    initialValue = DailyRhythmSummary(),
                )

        /**
         * 加载状态
         */
        private val _isLoading = MutableStateFlow(false)
        val isLoading: StateFlow<Boolean> = _isLoading.asStateFlow()

        // ==================== 初始化 ====================

        init {
            refreshUsageStats()
        }

        /**
         * 检测打卡周期变更并刷新数据。
         * 应在 Activity.onResume 时调用。
         *
         * 翻篇时刻按每个应用的重置点计算（不再只看自然日零点）；
         * 重置时间本身被修改也会使快照失配，从而触发刷新。
         */
        fun checkDateAndRefresh() {
            // 初始化刷新已在读同一份数据；等它完成后再由下一次 onResume 判断周期即可
            if (_isLoading.value) return
            viewModelScope.launch {
                val clock = Clock.systemDefaultZone()
                val defaultReset = repository.getDefaultResetTime()
                val monitoredApps = repository.getMonitoredApps()
                val stamp = periodStamp(monitoredApps, defaultReset, clock)

                if (stamp != lastRefreshStamp) {
                    Log.d(TAG, "检测到打卡周期变更")
                    currentDateFlow.value = defaultReset.dateKey(clock)
                    refreshUsageStats(forceReset = true)
                }
            }
        }

        // ==================== 公共方法 ====================

        /**
         * 刷新应用使用统计
         *
         * 从UsageStatsManager获取最新的使用数据，并更新到数据库和UI。
         * 多次调用会通过 Mutex 串行化并合并为尾随刷新，避免并发重复查询。
         *
         * @param forceReset 是否强制重置（跨天时使用，先清空旧数据再查询）
         */
        fun refreshUsageStats(forceReset: Boolean = false) {
            if (forceReset) pendingForceReset = true
            pendingRefresh = true
            viewModelScope.launch {
                refreshMutex.withLock {
                    _isLoading.value = true
                    try {
                        while (pendingRefresh) {
                            pendingRefresh = false
                            val force = pendingForceReset
                            pendingForceReset = false
                            performRefreshUsageStats(force)
                        }
                    } finally {
                        _isLoading.value = false
                    }
                }
            }
        }

        /**
         * 更新应用的时长阈值
         *
         * @param packageName 应用包名
         * @param thresholdSeconds 时长阈值（秒）
         */
        fun updateDurationThreshold(
            packageName: String,
            thresholdSeconds: Int,
        ) {
            viewModelScope.launch {
                repository.updateDurationThreshold(packageName, thresholdSeconds)
                Log.d(TAG, "更新时长阈值: $packageName -> ${thresholdSeconds}秒")
                WidgetDataCache.shared.invalidateApps()
                UsageWidgetProvider.updateWidget(getApplication())
            }
        }

        /**
         * 更新应用的每日重置时间
         *
         * 写库后立即重算使用时长：周期边界变了，原周期内的累计时长不再适用。
         *
         * @param packageName 应用包名
         * @param resetTime 重置时间；null 表示恢复为跟随全局默认
         */
        fun updateResetTime(
            packageName: String,
            resetTime: DayResetTime?,
        ) {
            viewModelScope.launch {
                repository.updateResetTime(packageName, resetTime)
                Log.d(TAG, "更新重置时间: $packageName -> ${resetTime?.format() ?: "跟随全局"}")
                WidgetDataCache.shared.invalidateApps()
                UsageWidgetProvider.updateWidget(getApplication())
                refreshUsageStats()
            }
        }

        // ==================== 私有方法 ====================

        private suspend fun performRefreshUsageStats(forceReset: Boolean) {
            try {
                // 获取所有被监控的应用与全局默认重置时间
                val monitoredApps = repository.getMonitoredApps()
                val defaultReset = repository.getDefaultResetTime()
                _defaultResetTime.value = defaultReset

                val clock = Clock.systemDefaultZone()
                lastRefreshStamp = periodStamp(monitoredApps, defaultReset, clock)
                currentDateFlow.value = defaultReset.dateKey(clock)

                if (monitoredApps.isEmpty()) {
                    todayUsageMapFlow.value = emptyMap()
                    lastWrittenUsageSnapshot = emptyMap()
                    return
                }

                // 强制重置时先清空数据，确保 StateFlow 必然触发 UI 更新
                if (forceReset) {
                    todayUsageMapFlow.value = emptyMap()
                }

                // 批量获取各应用打卡周期内使用时长（binder 查询移出主线程）
                val usageMap =
                    withContext(Dispatchers.IO) {
                        usageStatsUseCase.getAppsUsageDuration(
                            monitoredApps.map {
                                AppUsageQuery(
                                    it.packageName,
                                    it.resetTimeMinutes ?: defaultReset.minutesOfDay,
                                )
                            },
                        )
                    }

                // 更新数据库记录（日期键取各应用自己的打卡周期）
                val records =
                    monitoredApps.map { app ->
                        val reset =
                            DayResetTime.ofMinutes(
                                app.resetTimeMinutes ?: defaultReset.minutesOfDay,
                            )
                        UsageRecord(
                            packageName = app.packageName,
                            date = reset.dateKey(clock),
                            durationSeconds = usageMap[app.packageName] ?: 0,
                        )
                    }
                val snapshot =
                    records.associate { (it.packageName to it.date) to it.durationSeconds }
                if (snapshot != lastWrittenUsageSnapshot) {
                    repository.updateUsageRecords(records)
                    lastWrittenUsageSnapshot = snapshot
                    WidgetDataCache.shared.invalidateApps()
                }

                // 更新UI状态：创建新Map实例，即使内容相同也触发StateFlow
                todayUsageMapFlow.value = usageMap.toMap()

                Log.d(TAG, "刷新使用统计完成: ${usageMap.size}个应用")
            } catch (e: Exception) {
                Log.e(TAG, "刷新使用统计失败", e)
            }
        }

        private fun buildAppRhythmState(
            apps: List<AppItem>,
            usageMap: Map<String, Int>,
            todayDateKey: Int,
            defaultReset: DayResetTime,
            records: List<UsageRecord>,
        ): AppRhythmState {
            val clock = Clock.systemDefaultZone()
            val recordsByPackage = records.groupBy { it.packageName }
            val dailyCompletedCounts = mutableMapOf<Int, Int>()
            val statusList =
                apps.map { appItem ->
                    val appRecords = recordsByPackage[appItem.packageName].orEmpty()
                    val appReset =
                        DayResetTime.ofMinutes(
                            appItem.resetTimeMinutes ?: defaultReset.minutesOfDay,
                        )
                    val appTodayDateKey = appReset.dateKey(clock)
                    val storedTodayDuration =
                        appRecords.firstOrNull { it.date == appTodayDateKey }?.durationSeconds ?: 0
                    val liveDuration = usageMap[appItem.packageName]
                    val todayDuration = liveDuration ?: storedTodayDuration

                    val completedDates = mutableSetOf<Int>()
                    for (record in appRecords) {
                        if (record.date != appTodayDateKey && record.durationSeconds >= appItem.durationThreshold) {
                            completedDates.add(record.date)
                        }
                    }
                    val completedToday = todayDuration >= appItem.durationThreshold
                    if (completedToday) {
                        completedDates.add(appTodayDateKey)
                    }
                    for (date in completedDates) {
                        if (date != appTodayDateKey) {
                            dailyCompletedCounts.merge(date, 1, Int::plus)
                        }
                    }
                    if (completedToday) {
                        dailyCompletedCounts.merge(todayDateKey, 1, Int::plus)
                    }

                    AppMonitorStatus(
                        appItem = appItem,
                        todayDurationSeconds = todayDuration,
                        history = computeCheckInHistory(completedDates, appTodayDateKey),
                    )
                }

            return AppRhythmState(
                statusGroup =
                    StatusGroup(
                        incomplete = statusList.filter { !it.isCompleted },
                        completed = statusList.filter { it.isCompleted },
                    ),
                summary = computeDailyRhythmSummary(apps.size, dailyCompletedCounts, todayDateKey),
            )
        }

        private fun buildCustomRhythmState(
            items: List<CustomCheckItem>,
            records: List<CustomCheckRecord>,
            todayDateKey: Int,
        ): CustomRhythmState {
            val itemIds = items.map { it.id }.toSet()
            val completedByDate = mutableMapOf<Int, MutableSet<Int>>()
            for (record in records) {
                if (record.itemId !in itemIds || !record.isCompleted) continue
                completedByDate.getOrPut(record.date) { mutableSetOf() }.add(record.itemId)
            }
            val dailyCompletedCounts =
                completedByDate.mapValues { (_, completedIds) -> completedIds.size }

            val statusList =
                items.map { item ->
                    val completedDates =
                        completedByDate
                            .filterValues { item.id in it }
                            .keys
                    CustomCheckStatus(
                        item = item,
                        isCompleted = item.id in completedByDate[todayDateKey].orEmpty(),
                        history = computeCheckInHistory(completedDates, todayDateKey),
                    )
                }

            return CustomRhythmState(
                statusGroup =
                    StatusGroup(
                        incomplete = statusList.filter { !it.isCompleted },
                        completed = statusList.filter { it.isCompleted },
                    ),
                summary = computeDailyRhythmSummary(items.size, dailyCompletedCounts, todayDateKey),
            )
        }

        /**
         * 各应用打卡周期快照：重置点 + 当前周期日期键
         *
         * 周期翻篇（跨重置点）与重置时间被修改都会产生不同的快照。
         */
        private fun periodStamp(
            apps: List<AppItem>,
            defaultReset: DayResetTime,
            clock: Clock,
        ): String =
            buildString {
                append(defaultReset.minutesOfDay)
                for (app in apps) {
                    val reset =
                        DayResetTime.ofMinutes(
                            app.resetTimeMinutes ?: defaultReset.minutesOfDay,
                        )
                    append('|')
                        .append(app.packageName)
                        .append(':')
                        .append(reset.minutesOfDay)
                        .append('@')
                        .append(reset.dateKey(clock))
                }
            }

        companion object {
            private const val TAG = "MainViewModel"
            private const val HISTORY_LOOKBACK_DAYS = 60L
        }

        // ==================== 自定义打卡相关 ====================

        /**
         * 添加自定义打卡项
         *
         * @param name 名称
         * @param iconType 图标类型
         * @param iconData 图标数据
         */
        fun addCustomCheckItem(
            name: String,
            iconType: String,
            iconData: String,
        ) {
            viewModelScope.launch {
                val item =
                    CustomCheckItem(
                        name = name,
                        iconType = iconType,
                        iconData = iconData,
                    )
                repository.addCustomCheckItem(item)
                Log.d(TAG, "添加自定义打卡项: $name")
                WidgetDataCache.shared.invalidateCustom()
                UsageWidgetProvider.updateWidget(getApplication())
            }
        }

        /**
         * 更新自定义打卡项
         *
         * @param item 打卡项
         */
        fun updateCustomCheckItem(item: CustomCheckItem) {
            viewModelScope.launch {
                repository.updateCustomCheckItem(item)
                Log.d(TAG, "更新自定义打卡项: ${item.id}")
                WidgetDataCache.shared.invalidateCustom()
                UsageWidgetProvider.updateWidget(getApplication())
            }
        }

        /**
         * 删除自定义打卡项
         *
         * @param id 打卡项ID
         */
        fun deleteCustomCheckItem(id: Int) {
            viewModelScope.launch {
                repository.deleteCustomCheckItem(id)
                Log.d(TAG, "删除自定义打卡项: $id")
                WidgetDataCache.shared.invalidateCustom()
                UsageWidgetProvider.updateWidget(getApplication())
            }
        }

        /**
         * 切换自定义打卡状态
         *
         * @param itemId 打卡项ID
         * @param isCompleted 是否完成
         */
        fun toggleCustomCheckStatus(
            itemId: Int,
            isCompleted: Boolean,
        ) {
            viewModelScope.launch {
                repository.toggleCustomCheckStatus(itemId, isCompleted)
                Log.d(TAG, "切换自定义打卡状态: itemId=$itemId, isCompleted=$isCompleted")
                WidgetDataCache.shared.invalidateCustom()
                UsageWidgetProvider.updateWidget(getApplication())
            }
        }
    }

private data class AppRhythmState(
    val statusGroup: StatusGroup<AppMonitorStatus> = StatusGroup(),
    val summary: DailyRhythmSummary = DailyRhythmSummary(),
)

private data class CustomRhythmState(
    val statusGroup: StatusGroup<CustomCheckStatus> = StatusGroup(),
    val summary: DailyRhythmSummary = DailyRhythmSummary(),
)
