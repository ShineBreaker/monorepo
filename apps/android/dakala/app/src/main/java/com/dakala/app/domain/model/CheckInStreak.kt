package com.dakala.app.domain.model

import java.time.DateTimeException
import java.time.LocalDate

private const val DAYS_IN_WEEK = 7

private val DAY_OF_WEEK_SHORT = listOf("一", "二", "三", "四", "五", "六", "日")

/**
 * 单个打卡项的连续打卡历史
 *
 * @property currentStreak 当前连续打卡天数
 * @property bestStreak 历史最长连续打卡天数
 * @property last7Days 最近 7 天是否完成打卡，按时间升序 [today-6, today-5, ..., today]
 */
data class CheckInHistory(
    val currentStreak: Int = 0,
    val bestStreak: Int = 0,
    val last7Days: List<Boolean> = List(DAYS_IN_WEEK) { false },
) {
    companion object {
        val EMPTY = CheckInHistory()
    }
}

/**
 * 近 7 天节奏图中的一天
 *
 * @property dateKey 日期键（yyyyMMdd）
 * @property dayOfWeekShort 中文星期单字（"一".."日"）
 * @property completionRatio 当日完成比例（0..1）
 * @property isToday 是否为今天
 */
data class DayRhythmCell(
    val dateKey: Int,
    val dayOfWeekShort: String,
    val completionRatio: Float,
    val isToday: Boolean,
)

/**
 * 每日打卡节奏汇总
 *
 * @property completedToday 今日已完成项数
 * @property totalToday 今日总项数
 * @property currentAllClearStreak 当前连续全清天数
 * @property bestAllClearStreak 历史最长连续全清天数
 * @property last7Days 近 7 天节奏单元，按时间升序 [today-6, ..., today]
 */
data class DailyRhythmSummary(
    val completedToday: Int = 0,
    val totalToday: Int = 0,
    val currentAllClearStreak: Int = 0,
    val bestAllClearStreak: Int = 0,
    val last7Days: List<DayRhythmCell> = emptyList(),
) {
    /**
     * 今日进度（0..1）；无项时为 0f
     */
    val progress: Float
        get() =
            if (totalToday == 0) {
                0f
            } else {
                (completedToday.toFloat() / totalToday).coerceIn(0f, 1f)
            }

    /**
     * 今日剩余未完成项数
     */
    val remainingToday: Int
        get() = maxOf(0, totalToday - completedToday)

    /**
     * 今日是否全清（至少有一项且全部完成）
     */
    val isAllClear: Boolean
        get() = totalToday > 0 && completedToday >= totalToday
}

/**
 * 将日期键（yyyyMMdd）解析为 [LocalDate]；非法日期返回 null
 */
fun dateKeyToLocalDate(dateKey: Int): LocalDate? {
    if (dateKey < 10000101 || dateKey > 99991231) return null
    val year = dateKey / 10000
    val month = dateKey / 100 % 100
    val day = dateKey % 100
    return try {
        LocalDate.of(year, month, day)
    } catch (e: DateTimeException) {
        null
    }
}

/**
 * 将 [LocalDate] 格式化为日期键（yyyyMMdd），与 [DayResetTime.dateKey] 一致
 */
fun localDateToDateKey(date: LocalDate): Int = date.year * 10000 + date.monthValue * 100 + date.dayOfMonth

/**
 * 计算相对 [todayDateKey] 往前 [days] 天的日期键；无法解析今日日期键时原样返回
 */
fun dateKeyDaysAgo(
    todayDateKey: Int,
    days: Long,
): Int {
    val today = dateKeyToLocalDate(todayDateKey) ?: return todayDateKey
    return localDateToDateKey(today.minusDays(days))
}

/**
 * 根据历史完成日期集合计算连续打卡历史
 *
 * 宽限规则：今日已完成则从今日往前数；今日未完成但昨日已完成则从昨日往前数
 * （避免早晨刚醒还没打卡时连击归零）；两日都未完成则当前连击为 0。
 *
 * @param completedDates 已完成打卡的日期键集合（非法日期键会被忽略）
 * @param todayDateKey 今日日期键（yyyyMMdd）
 */
fun computeCheckInHistory(
    completedDates: Set<Int>,
    todayDateKey: Int,
): CheckInHistory {
    val today = dateKeyToLocalDate(todayDateKey) ?: return CheckInHistory.EMPTY
    val completed = completedDates.mapNotNull(::dateKeyToLocalDate).toSet()

    val streakStart =
        when {
            today in completed -> today
            today.minusDays(1) in completed -> today.minusDays(1)
            else -> null
        }
    var currentStreak = 0
    var cursor = streakStart
    while (cursor != null && cursor in completed) {
        currentStreak++
        cursor = cursor.minusDays(1)
    }

    var bestStreak = 0
    var run = 0
    var previous: LocalDate? = null
    for (date in completed.sorted()) {
        val prev = previous
        run = if (prev != null && prev.plusDays(1) == date) run + 1 else 1
        if (run > bestStreak) bestStreak = run
        previous = date
    }

    val last7Days =
        (DAYS_IN_WEEK - 1 downTo 0).map { offset ->
            today.minusDays(offset.toLong()) in completed
        }

    return CheckInHistory(
        currentStreak = currentStreak,
        bestStreak = maxOf(bestStreak, currentStreak),
        last7Days = last7Days,
    )
}

/**
 * 根据每日完成项数计算每日打卡节奏汇总与全清连击
 *
 * @param totalItems 当前打卡项总数
 * @param dailyCompletedCounts 日期键 -> 当日完成项数
 * @param todayDateKey 今日日期键（yyyyMMdd）
 */
fun computeDailyRhythmSummary(
    totalItems: Int,
    dailyCompletedCounts: Map<Int, Int>,
    todayDateKey: Int,
): DailyRhythmSummary {
    val normalizedTotal = totalItems.coerceAtLeast(0)
    val today = dateKeyToLocalDate(todayDateKey) ?: return DailyRhythmSummary(totalToday = normalizedTotal)
    val allClearDates =
        if (normalizedTotal > 0) {
            dailyCompletedCounts.filterValues { it >= normalizedTotal }.keys
        } else {
            emptySet()
        }
    val allClearHistory = computeCheckInHistory(allClearDates, todayDateKey)
    val last7Days =
        (DAYS_IN_WEEK - 1 downTo 0).map { offset ->
            val date = today.minusDays(offset.toLong())
            val dateKey = localDateToDateKey(date)
            val count = dailyCompletedCounts[dateKey] ?: 0
            val ratio =
                if (normalizedTotal <= 0) {
                    0f
                } else {
                    (count.toFloat() / normalizedTotal).coerceIn(0f, 1f)
                }
            DayRhythmCell(
                dateKey = dateKey,
                dayOfWeekShort = DAY_OF_WEEK_SHORT[date.dayOfWeek.value - 1],
                completionRatio = ratio,
                isToday = offset == 0,
            )
        }

    return DailyRhythmSummary(
        completedToday = dailyCompletedCounts[todayDateKey] ?: 0,
        totalToday = normalizedTotal,
        currentAllClearStreak = allClearHistory.currentStreak,
        bestAllClearStreak = allClearHistory.bestStreak,
        last7Days = last7Days,
    )
}
