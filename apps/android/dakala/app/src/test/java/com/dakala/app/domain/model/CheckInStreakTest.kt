package com.dakala.app.domain.model

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.time.LocalDate

class CheckInStreakTest {
    // ==================== 日期键工具 ====================

    @Test
    fun dateKeyConversions_roundTrip_validDate() {
        val date = LocalDate.of(2024, 2, 29)

        assertEquals(20240229, localDateToDateKey(date))
        assertEquals(date, dateKeyToLocalDate(20240229))
    }

    @Test
    fun dateKeyToLocalDate_returns_null_for_invalid_keys() {
        assertNull(dateKeyToLocalDate(20250230))
        assertNull(dateKeyToLocalDate(20251301))
        assertNull(dateKeyToLocalDate(2025010))
        assertNull(dateKeyToLocalDate(0))
        assertNull(dateKeyToLocalDate(-1))
    }

    @Test
    fun dateKeyDaysAgo_handles_month_and_year_boundaries() {
        assertEquals(20251231, dateKeyDaysAgo(20260102, 2))
        assertEquals(20240229, dateKeyDaysAgo(20240301, 1))
        assertEquals(20260115, dateKeyDaysAgo(20260115, 0))
    }

    // ==================== computeCheckInHistory ====================

    @Test
    fun empty_history_has_zero_streak_and_seven_empty_days() {
        val history = computeCheckInHistory(emptySet(), 20260115)

        assertEquals(0, history.currentStreak)
        assertEquals(0, history.bestStreak)
        assertEquals(List(7) { false }, history.last7Days)
    }

    @Test
    fun today_only_counts_as_one_day_streak() {
        val history = computeCheckInHistory(setOf(20260115), 20260115)

        assertEquals(1, history.currentStreak)
        assertEquals(1, history.bestStreak)
        assertEquals(listOf(false, false, false, false, false, false, true), history.last7Days)
    }

    @Test
    fun yesterday_completed_today_pending_keeps_streak_with_grace_rule() {
        val history = computeCheckInHistory(setOf(20260112, 20260113, 20260114), 20260115)

        assertEquals(3, history.currentStreak)
        assertEquals(3, history.bestStreak)
        assertEquals(listOf(false, false, false, true, true, true, false), history.last7Days)
    }

    @Test
    fun broken_streak_resets_current_while_keeping_best() {
        val history = computeCheckInHistory(setOf(20260101, 20260102, 20260103), 20260115)

        assertEquals(0, history.currentStreak)
        assertEquals(3, history.bestStreak)
        assertEquals(List(7) { false }, history.last7Days)
    }

    @Test
    fun cross_year_streak_is_continuous() {
        val history = computeCheckInHistory(setOf(20251230, 20251231, 20260101), 20260101)

        assertEquals(3, history.currentStreak)
        assertEquals(3, history.bestStreak)
        assertEquals(listOf(false, false, false, false, true, true, true), history.last7Days)
    }

    @Test
    fun leap_day_is_counted_in_streak() {
        val history = computeCheckInHistory(setOf(20240228, 20240229, 20240301), 20240301)

        assertEquals(3, history.currentStreak)
        assertEquals(3, history.bestStreak)
    }

    @Test
    fun best_streak_exceeds_current_streak() {
        val history =
            computeCheckInHistory(
                setOf(20260101, 20260102, 20260103, 20260104, 20260110),
                20260111,
            )

        assertEquals(1, history.currentStreak)
        assertEquals(4, history.bestStreak)
        assertEquals(listOf(false, false, false, false, false, true, false), history.last7Days)
    }

    @Test
    fun last7Days_is_ascending_and_length_seven() {
        val today = 20260115
        val history =
            computeCheckInHistory(
                setOf(dateKeyDaysAgo(today, 6), dateKeyDaysAgo(today, 3), today),
                today,
            )

        assertEquals(7, history.last7Days.size)
        assertEquals(listOf(true, false, false, true, false, false, true), history.last7Days)
    }

    @Test
    fun invalid_dates_are_ignored() {
        val history =
            computeCheckInHistory(
                setOf(20250230, 20251301, 2025010, 0, -1, 20260114),
                20260115,
            )

        assertEquals(1, history.currentStreak)
        assertEquals(1, history.bestStreak)
        assertEquals(listOf(false, false, false, false, false, true, false), history.last7Days)
    }

    @Test
    fun invalid_today_key_returns_empty_history() {
        assertEquals(CheckInHistory.EMPTY, computeCheckInHistory(setOf(20260115), 20250230))
    }

    // ==================== computeDailyRhythmSummary ====================

    @Test
    fun daily_rhythm_summary_computes_all_clear_streak_and_ratios() {
        val today = 20260115
        val counts =
            mapOf(
                dateKeyDaysAgo(today, 10) to 4,
                dateKeyDaysAgo(today, 9) to 4,
                dateKeyDaysAgo(today, 8) to 4,
                dateKeyDaysAgo(today, 7) to 4,
                dateKeyDaysAgo(today, 5) to 1,
                dateKeyDaysAgo(today, 4) to 2,
                dateKeyDaysAgo(today, 3) to 4,
                dateKeyDaysAgo(today, 2) to 3,
                dateKeyDaysAgo(today, 1) to 4,
                today to 4,
            )

        val summary = computeDailyRhythmSummary(4, counts, today)

        assertEquals(4, summary.completedToday)
        assertEquals(4, summary.totalToday)
        assertEquals(1f, summary.progress)
        assertEquals(0, summary.remainingToday)
        assertTrue(summary.isAllClear)
        assertEquals(2, summary.currentAllClearStreak)
        assertEquals(4, summary.bestAllClearStreak)
        assertEquals(7, summary.last7Days.size)
        assertEquals(
            listOf(
                dateKeyDaysAgo(today, 6),
                dateKeyDaysAgo(today, 5),
                dateKeyDaysAgo(today, 4),
                dateKeyDaysAgo(today, 3),
                dateKeyDaysAgo(today, 2),
                dateKeyDaysAgo(today, 1),
                today,
            ),
            summary.last7Days.map { it.dateKey },
        )
        assertEquals(
            listOf("五", "六", "日", "一", "二", "三", "四"),
            summary.last7Days.map { it.dayOfWeekShort },
        )
        assertEquals(
            listOf(0f, 0.25f, 0.5f, 1f, 0.75f, 1f, 1f),
            summary.last7Days.map { it.completionRatio },
        )
        assertEquals(
            listOf(false, false, false, false, false, false, true),
            summary.last7Days.map { it.isToday },
        )
    }

    @Test
    fun daily_rhythm_summary_grace_rule_applies_before_today_clear() {
        val today = 20260115
        val summary =
            computeDailyRhythmSummary(
                totalItems = 2,
                dailyCompletedCounts =
                    mapOf(
                        dateKeyDaysAgo(today, 1) to 2,
                        dateKeyDaysAgo(today, 2) to 2,
                    ),
                todayDateKey = today,
            )

        assertEquals(0, summary.completedToday)
        assertEquals(2, summary.currentAllClearStreak)
        assertEquals(2, summary.bestAllClearStreak)
    }

    @Test
    fun daily_rhythm_summary_partial_progress() {
        val today = 20260115
        val summary = computeDailyRhythmSummary(4, mapOf(today to 2), today)

        assertEquals(2, summary.completedToday)
        assertEquals(4, summary.totalToday)
        assertEquals(0.5f, summary.progress)
        assertEquals(2, summary.remainingToday)
        assertFalse(summary.isAllClear)
        assertEquals(0, summary.currentAllClearStreak)
        assertEquals(0, summary.bestAllClearStreak)
    }

    @Test
    fun daily_rhythm_summary_clamps_ratio_to_one() {
        val today = 20260115
        val summary = computeDailyRhythmSummary(2, mapOf(today to 5), today)

        assertEquals(1f, summary.progress)
        assertEquals(1f, summary.last7Days.last().completionRatio)
        assertTrue(summary.isAllClear)
    }

    @Test
    fun daily_rhythm_summary_with_no_items_has_zero_progress_and_ratios() {
        val today = 20260115
        val summary = computeDailyRhythmSummary(0, emptyMap(), today)

        assertEquals(0, summary.completedToday)
        assertEquals(0, summary.totalToday)
        assertEquals(0f, summary.progress)
        assertFalse(summary.isAllClear)
        assertEquals(7, summary.last7Days.size)
        assertTrue(summary.last7Days.all { it.completionRatio == 0f })
    }
}
