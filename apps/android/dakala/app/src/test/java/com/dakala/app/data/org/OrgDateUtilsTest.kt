package com.dakala.app.data.org

import org.junit.Assert.assertEquals
import org.junit.Test
import java.time.LocalDate

class OrgDateUtilsTest {
    private val today = LocalDate.of(2026, 10, 19)

    private fun note(
        lineIndex: Int = 0,
        title: String = "note",
        state: String = "TODO",
        priority: String? = null,
        tags: List<String> = emptyList(),
        scheduled: String? = null,
        deadline: String? = null,
        closed: String? = null,
    ) = OrgNote(
        lineIndex = lineIndex,
        level = 1,
        state = state,
        isDone = state == "DONE",
        priority = priority,
        title = title,
        tags = tags,
        scheduled = scheduled,
        deadline = deadline,
        closed = closed,
    )

    @Test
    fun `done note is always normal`() {
        val done =
            note(
                state = "DONE",
                deadline = "<2026-10-01 Thu>",
                scheduled = "<2026-10-01 Thu>",
                closed = "[2026-10-02 Fri 10:00]",
            )
        assertEquals(TodoUrgency.Normal, done.urgency(today))
    }

    @Test
    fun `overdue deadline reports days past`() {
        assertEquals(TodoUrgency.Overdue(5), note(deadline = "<2026-10-14 Wed>").urgency(today))
        assertEquals(TodoUrgency.Overdue(1), note(deadline = "<2026-10-18 Sun>").urgency(today))
    }

    @Test
    fun `deadline today is due today`() {
        assertEquals(TodoUrgency.DueToday, note(deadline = "<2026-10-19 Mon>").urgency(today))
        assertEquals(TodoUrgency.DueToday, note(deadline = "[2026-10-19 Mon]").urgency(today))
    }

    @Test
    fun `deadline within three days is due soon`() {
        assertEquals(TodoUrgency.DueSoon(1), note(deadline = "<2026-10-20 Tue>").urgency(today))
        assertEquals(TodoUrgency.DueSoon(3), note(deadline = "<2026-10-22 Thu>").urgency(today))
    }

    @Test
    fun `deadline beyond three days is normal without scheduled`() {
        assertEquals(TodoUrgency.Normal, note(deadline = "<2026-10-23 Fri>").urgency(today))
    }

    @Test
    fun `scheduled today or earlier is scheduled today`() {
        assertEquals(TodoUrgency.ScheduledToday, note(scheduled = "<2026-10-19 Mon>").urgency(today))
        assertEquals(TodoUrgency.ScheduledToday, note(scheduled = "<2026-10-10 Sat>").urgency(today))
    }

    @Test
    fun `scheduled in future is normal`() {
        assertEquals(TodoUrgency.Normal, note(scheduled = "<2026-10-20 Tue>").urgency(today))
    }

    @Test
    fun `deadline takes precedence over scheduled`() {
        assertEquals(
            TodoUrgency.Overdue(2),
            note(scheduled = "<2026-10-19 Mon>", deadline = "<2026-10-17 Sat>").urgency(today),
        )
    }

    @Test
    fun `unparseable timestamps fall back to normal`() {
        assertEquals(TodoUrgency.Normal, note(deadline = "<not-a-date>", scheduled = "bad").urgency(today))
    }

    @Test
    fun `filter all returns all notes sorted for display`() {
        val notes =
            listOf(
                note(lineIndex = 0, state = "DONE", closed = "[2026-10-18 Sun 10:00]"),
                note(lineIndex = 1, title = "未完成"),
                note(lineIndex = 2, state = "DONE", closed = "[2026-10-19 Mon 10:00]"),
                note(lineIndex = 3, title = "未完成2"),
            )
        assertEquals(
            listOf(1, 3, 2, 0),
            filterOrgNotes(notes, TodoFilter.ALL, null, "", today).map { it.lineIndex },
        )
    }

    @Test
    fun `filter incomplete excludes done notes`() {
        val notes =
            listOf(
                note(lineIndex = 0, state = "DONE"),
                note(lineIndex = 1),
                note(lineIndex = 2),
            )
        assertEquals(
            listOf(1, 2),
            filterOrgNotes(notes, TodoFilter.INCOMPLETE, null, "", today).map { it.lineIndex },
        )
    }

    @Test
    fun `filter today or overdue keeps urgent incomplete notes only`() {
        val notes =
            listOf(
                note(lineIndex = 0, deadline = "<2026-10-18 Sun>"),
                note(lineIndex = 1, deadline = "<2026-10-19 Mon>"),
                note(lineIndex = 2, deadline = "<2026-10-21 Wed>"),
                note(lineIndex = 3, scheduled = "<2026-10-19 Mon>"),
                note(lineIndex = 4),
                note(lineIndex = 5, state = "DONE", deadline = "<2026-10-18 Sun>"),
                note(lineIndex = 6, deadline = "<2026-10-23 Fri>"),
            )
        assertEquals(
            listOf(0, 1, 3),
            filterOrgNotes(notes, TodoFilter.TODAY_OR_OVERDUE, null, "", today).map { it.lineIndex },
        )
    }

    @Test
    fun `filter high priority keeps incomplete priority a`() {
        val notes =
            listOf(
                note(lineIndex = 0, priority = "A"),
                note(lineIndex = 1, priority = "B"),
                note(lineIndex = 2, priority = "A", state = "DONE"),
                note(lineIndex = 3, priority = null),
            )
        assertEquals(
            listOf(0),
            filterOrgNotes(notes, TodoFilter.HIGH_PRIORITY, null, "", today).map { it.lineIndex },
        )
    }

    @Test
    fun `filter by selected tag`() {
        val notes =
            listOf(
                note(lineIndex = 0, tags = listOf("work", "home")),
                note(lineIndex = 1, tags = listOf("home")),
                note(lineIndex = 2, tags = emptyList()),
            )
        assertEquals(
            listOf(0, 1),
            filterOrgNotes(notes, TodoFilter.ALL, "home", "", today).map { it.lineIndex },
        )
        assertEquals(
            listOf(0),
            filterOrgNotes(notes, TodoFilter.ALL, "work", "", today).map { it.lineIndex },
        )
        assertEquals(
            emptyList<Int>(),
            filterOrgNotes(notes, TodoFilter.ALL, "missing", "", today).map { it.lineIndex },
        )
    }

    @Test
    fun `search matches title tags or state ignoring case`() {
        val notes =
            listOf(
                note(lineIndex = 0, title = "Write Report"),
                note(lineIndex = 1, title = "其他", tags = listOf("Report")),
                note(lineIndex = 2, title = "其他", state = "NEXT"),
                note(lineIndex = 3, title = "无关"),
            )
        assertEquals(
            listOf(0, 1),
            filterOrgNotes(notes, TodoFilter.ALL, null, "  report ", today).map { it.lineIndex },
        )
        assertEquals(
            listOf(2),
            filterOrgNotes(notes, TodoFilter.ALL, null, "next", today).map { it.lineIndex },
        )
        assertEquals(
            listOf(3),
            filterOrgNotes(notes, TodoFilter.ALL, null, "无关", today).map { it.lineIndex },
        )
    }

    @Test
    fun `filter combines mode tag and query`() {
        val notes =
            listOf(
                note(
                    lineIndex = 0,
                    title = "Report A",
                    priority = "A",
                    tags = listOf("work"),
                    deadline = "<2026-10-18 Sun>",
                ),
                note(lineIndex = 1, title = "Report B", priority = "A", tags = listOf("work")),
                note(
                    lineIndex = 2,
                    title = "Report C",
                    priority = "B",
                    tags = listOf("work"),
                    deadline = "<2026-10-18 Sun>",
                ),
                note(
                    lineIndex = 3,
                    title = "Report D",
                    priority = "A",
                    tags = listOf("home"),
                    deadline = "<2026-10-18 Sun>",
                ),
            )
        assertEquals(
            listOf(0, 2),
            filterOrgNotes(notes, TodoFilter.TODAY_OR_OVERDUE, "work", "report", today)
                .map { it.lineIndex },
        )
    }

    @Test
    fun `extract top tags prioritizes incomplete then frequency then alphabetical`() {
        val notes =
            listOf(
                note(lineIndex = 0, tags = listOf("shared", "zeta")),
                note(lineIndex = 1, state = "DONE", tags = listOf("doneOnly", "doneOnly")),
                note(lineIndex = 2, tags = listOf("shared", "alpha")),
                note(lineIndex = 3, state = "DONE", tags = listOf("doneOnly")),
            )
        assertEquals(
            listOf("shared", "alpha", "zeta", "doneOnly"),
            extractTopTags(notes),
        )
    }

    @Test
    fun `extract top tags respects limit`() {
        val notes = listOf(note(tags = listOf("a", "b", "c")))
        assertEquals(listOf("a", "b"), extractTopTags(notes, limit = 2))
        assertEquals(emptyList<String>(), extractTopTags(notes, limit = 0))
    }
}
