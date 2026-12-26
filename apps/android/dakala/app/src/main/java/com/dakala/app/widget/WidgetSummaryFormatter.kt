package com.dakala.app.widget

import com.dakala.app.data.org.OrgNote
import com.dakala.app.data.org.sortedForDisplay
import com.dakala.app.domain.model.AppMonitorStatus

/**
 * 小部件顶部进度标题
 *
 * @property titleText 标题文案（含完成计数或全清标记）
 * @property progress 当前进度值
 * @property max 进度上限
 * @property isAllClear 是否已全部完成（至少有一项且没有未完成项）
 */
data class WidgetHeaderProgress(
    val titleText: String,
    val progress: Int,
    val max: Int,
    val isAllClear: Boolean,
)

/**
 * 应用打卡 Tab 的顶部进度
 */
fun headerProgressForApps(
    total: Int,
    incomplete: Int,
): WidgetHeaderProgress {
    val completed = (total - incomplete).coerceAtLeast(0)
    return when {
        total <= 0 -> WidgetHeaderProgress("应用打卡", 0, 1, false)
        incomplete <= 0 -> WidgetHeaderProgress("应用 $total/$total ✓", total, total, true)
        else -> WidgetHeaderProgress("应用 $completed/$total", completed, total, false)
    }
}

/**
 * 自定义打卡 Tab 的顶部进度
 */
fun headerProgressForCustom(
    total: Int,
    incomplete: Int,
): WidgetHeaderProgress {
    val completed = (total - incomplete).coerceAtLeast(0)
    return when {
        total <= 0 -> WidgetHeaderProgress("自定义打卡", 0, 1, false)
        incomplete <= 0 -> WidgetHeaderProgress("打卡 $total/$total ✓", total, total, true)
        else -> WidgetHeaderProgress("打卡 $completed/$total", completed, total, false)
    }
}

/**
 * Org 待办 Tab 的顶部进度
 */
fun headerProgressForTodos(
    total: Int,
    done: Int,
): WidgetHeaderProgress {
    val normalizedDone = done.coerceIn(0, total)
    return when {
        total <= 0 -> WidgetHeaderProgress("待办", 0, 1, false)
        normalizedDone >= total -> WidgetHeaderProgress("待办 $total/$total ✓", total, total, true)
        else -> WidgetHeaderProgress("待办 $normalizedDone/$total", normalizedDone, total, false)
    }
}

/**
 * 应用小部件副标题：未打开显示占位文案，已打开未达标显示已用时长与还差时长
 */
fun formatAppWidgetSubtitle(
    status: AppMonitorStatus,
    notOpenedLabel: String,
): String {
    if (!status.isOpenedToday) return notOpenedLabel
    return "已用 ${status.todayDurationFormatted} · 还差 ${AppMonitorStatus.formatDuration(status.remainingSeconds)}"
}

/**
 * 小部件待办列表过滤：默认仅未完成（保持文件顺序），显示全部时按展示顺序排序
 */
fun filterWidgetTodos(
    all: List<OrgNote>,
    showAll: Boolean,
): List<OrgNote> = if (showAll) all.sortedForDisplay() else all.filter { !it.isDone }

/**
 * Tab 名称带剩余未完成数；剩余为 0 时只显示基础名称
 */
fun formatWidgetTabLabel(
    base: String,
    remainingCount: Int,
): String = if (remainingCount > 0) "$base $remainingCount" else base
