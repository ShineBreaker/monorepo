package com.dakala.app.widget

import com.dakala.app.data.local.entity.AppItem
import com.dakala.app.data.org.OrgNote
import com.dakala.app.domain.model.AppMonitorStatus
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class WidgetSummaryFormatterTest {
    private fun appStatus(
        thresholdSeconds: Int = 600,
        todaySeconds: Int = 0,
    ): AppMonitorStatus =
        AppMonitorStatus(
            appItem =
                AppItem(
                    packageName = "com.example.app",
                    appName = "示例应用",
                    durationThreshold = thresholdSeconds,
                ),
            todayDurationSeconds = todaySeconds,
        )

    private fun note(
        lineIndex: Int,
        isDone: Boolean,
        closed: String? = null,
    ): OrgNote =
        OrgNote(
            lineIndex = lineIndex,
            level = 1,
            state = if (isDone) "DONE" else "TODO",
            isDone = isDone,
            priority = null,
            title = "note-$lineIndex",
            closed = closed,
        )

    @Test
    fun `app header covers empty partial and all clear`() {
        assertEquals(WidgetHeaderProgress("应用打卡", 0, 1, false), headerProgressForApps(total = 0, incomplete = 0))
        assertEquals(WidgetHeaderProgress("应用 3/4", 3, 4, false), headerProgressForApps(total = 4, incomplete = 1))
        assertEquals(WidgetHeaderProgress("应用 4/4 ✓", 4, 4, true), headerProgressForApps(total = 4, incomplete = 0))
    }

    @Test
    fun `custom header covers empty partial and all clear`() {
        assertEquals(WidgetHeaderProgress("自定义打卡", 0, 1, false), headerProgressForCustom(total = 0, incomplete = 0))
        assertEquals(
            WidgetHeaderProgress("打卡 1/3", 1, 3, false),
            headerProgressForCustom(total = 3, incomplete = 2),
        )
        assertEquals(
            WidgetHeaderProgress("打卡 3/3 ✓", 3, 3, true),
            headerProgressForCustom(total = 3, incomplete = 0),
        )
    }

    @Test
    fun `todo header covers empty partial and all clear`() {
        assertEquals(WidgetHeaderProgress("待办", 0, 1, false), headerProgressForTodos(total = 0, done = 0))
        assertEquals(WidgetHeaderProgress("待办 1/3", 1, 3, false), headerProgressForTodos(total = 3, done = 1))
        assertEquals(WidgetHeaderProgress("待办 3/3 ✓", 3, 3, true), headerProgressForTodos(total = 3, done = 3))
    }

    @Test
    fun `app subtitle shows not opened label`() {
        assertEquals("未打开", formatAppWidgetSubtitle(appStatus(todaySeconds = 0), "未打开"))
    }

    @Test
    fun `app subtitle shows used and remaining duration when opened`() {
        val subtitle = formatAppWidgetSubtitle(appStatus(thresholdSeconds = 600, todaySeconds = 120), "未打开")
        assertEquals("已用 2分钟 · 还差 8分钟", subtitle)
    }

    @Test
    fun `filter widget todos returns only incomplete in file order by default`() {
        val notes =
            listOf(
                note(0, isDone = true, closed = "[2026-10-21 Wed 10:00]"),
                note(1, isDone = false),
                note(2, isDone = false),
                note(3, isDone = true, closed = "[2026-10-19 Mon 08:00]"),
            )

        assertEquals(listOf(1, 2), filterWidgetTodos(notes, showAll = false).map { it.lineIndex })
    }

    @Test
    fun `filter widget todos keeps ordered full list when show all`() {
        val notes =
            listOf(
                note(0, isDone = true, closed = "[2026-10-21 Wed 10:00]"),
                note(1, isDone = false),
                note(2, isDone = true, closed = "[2026-10-19 Mon 08:00]"),
            )

        assertEquals(listOf(1, 0, 2), filterWidgetTodos(notes, showAll = true).map { it.lineIndex })
    }

    @Test
    fun `tab label appends remaining count only when positive`() {
        assertEquals("待办", formatWidgetTabLabel("待办", 0))
        assertEquals("待办 3", formatWidgetTabLabel("待办", 3))
        assertFalse(formatWidgetTabLabel("待办", 0).contains(" 0"))
        assertTrue(formatWidgetTabLabel("应用打卡", 2).startsWith("应用打卡"))
    }
}
