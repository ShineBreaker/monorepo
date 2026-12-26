package com.dakala.app.data.org

import java.time.LocalDate
import java.time.temporal.ChronoUnit

/** 待办日期紧迫度（仅对未完成条目有意义；已完成条目一律 Normal） */
sealed interface TodoUrgency {
    /** 已逾期，[days] 为逾期天数（正数） */
    data class Overdue(
        val days: Int,
    ) : TodoUrgency

    /** 今天截止 */
    data object DueToday : TodoUrgency

    /** 未来 1..3 天内截止，[days] 为距截止天数 */
    data class DueSoon(
        val days: Int,
    ) : TodoUrgency

    /** 今日计划（SCHEDULED 日期 <= 今天且无更紧迫的截止） */
    data object ScheduledToday : TodoUrgency

    /** 无紧迫度或已完成 */
    data object Normal : TodoUrgency
}

/** 待办筛选模式 */
enum class TodoFilter {
    ALL,
    INCOMPLETE,
    TODAY_OR_OVERDUE,
    HIGH_PRIORITY,
}

/**
 * 计算条目的日期紧迫度
 *
 * 已完成条目返回 [TodoUrgency.Normal]；否则优先看 DEADLINE：逾期、今天、
 * 1..3 天内依次对应三种截止紧迫度；其余情况看 SCHEDULED 是否 <= 今天。
 */
fun OrgNote.urgency(today: LocalDate = LocalDate.now()): TodoUrgency {
    if (isDone) return TodoUrgency.Normal

    val deadlineDate = deadline?.let { parseOrgTimestamp(it)?.first }
    if (deadlineDate != null) {
        val daysPast = ChronoUnit.DAYS.between(deadlineDate, today).toInt()
        when {
            daysPast > 0 -> return TodoUrgency.Overdue(daysPast)
            daysPast == 0 -> return TodoUrgency.DueToday
            daysPast in -3..-1 -> return TodoUrgency.DueSoon(-daysPast)
        }
    }

    val scheduledDate = scheduled?.let { parseOrgTimestamp(it)?.first }
    if (scheduledDate != null && !scheduledDate.isAfter(today)) return TodoUrgency.ScheduledToday

    return TodoUrgency.Normal
}

/**
 * 按筛选模式、标签与搜索词过滤待办，输出按列表显示顺序排序
 *
 * - [TodoFilter.ALL] 保留全部（含已完成）
 * - [TodoFilter.INCOMPLETE] 仅未完成
 * - [TodoFilter.TODAY_OR_OVERDUE] 仅未完成且紧迫度为逾期 / 今天截止 / 今日计划
 * - [TodoFilter.HIGH_PRIORITY] 仅未完成且优先级为 A
 * - [selectedTag] 非空时要求条目包含该标签
 * - [query] 去首尾空白后非空时，忽略大小写匹配标题、标签或状态
 */
fun filterOrgNotes(
    notes: List<OrgNote>,
    filter: TodoFilter,
    selectedTag: String?,
    query: String,
    today: LocalDate = LocalDate.now(),
): List<OrgNote> {
    val keyword = query.trim()
    return notes
        .asSequence()
        .filter { note ->
            when (filter) {
                TodoFilter.ALL -> true
                TodoFilter.INCOMPLETE -> !note.isDone
                TodoFilter.TODAY_OR_OVERDUE -> !note.isDone && note.urgency(today).isTodayOrOverdue()
                TodoFilter.HIGH_PRIORITY -> !note.isDone && note.priority == "A"
            }
        }.filter { note -> selectedTag == null || selectedTag in note.tags }
        .filter { note ->
            keyword.isEmpty() ||
                note.title.contains(keyword, ignoreCase = true) ||
                note.tags.any { it.contains(keyword, ignoreCase = true) } ||
                note.state.contains(keyword, ignoreCase = true)
        }.toList()
        .sortedForDisplay()
}

/** 紧迫度是否属于「今日/逾期」筛选范围 */
private fun TodoUrgency.isTodayOrOverdue(): Boolean =
    this is TodoUrgency.Overdue || this == TodoUrgency.DueToday || this == TodoUrgency.ScheduledToday

/**
 * 提取已有标签供筛选与创建时快速点选
 *
 * 排序：出现在未完成条目中的标签优先，其次出现频次降序，同频按字母序；
 * 截取前 [limit] 个（limit <= 0 时返回空列表）。
 */
fun extractTopTags(
    notes: List<OrgNote>,
    limit: Int = 8,
): List<String> {
    if (limit <= 0) return emptyList()
    val unfinishedTags =
        notes
            .asSequence()
            .filter { !it.isDone }
            .flatMap { it.tags.asSequence() }
            .toSet()
    val counts = mutableMapOf<String, Int>()
    notes.forEach { note ->
        note.tags.forEach { tag -> counts[tag] = (counts[tag] ?: 0) + 1 }
    }
    return counts.entries
        .sortedWith(
            compareByDescending<Map.Entry<String, Int>> { it.key in unfinishedTags }
                .thenByDescending { it.value }
                .thenBy { it.key },
        ).take(limit)
        .map { it.key }
}
