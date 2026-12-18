package com.brokenshine.crossinbox

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** 目录分流与文件名净化是最容易出错的纯逻辑，钉住它们。 */
class SavePlanTest {

    @Test
    fun `图片进 Pictures`() {
        assertEquals(SaveCategory.IMAGE, categoryFor("image/png"))
        assertEquals(SavePlan.IMAGE_DIR, relativePathFor(SaveCategory.IMAGE))
    }

    @Test
    fun `视频进 Movies`() {
        assertEquals(SaveCategory.VIDEO, categoryFor("video/mp4"))
        assertEquals(SavePlan.VIDEO_DIR, relativePathFor(SaveCategory.VIDEO))
    }

    @Test
    fun `其余一切进 Download`() {
        assertEquals(SaveCategory.OTHER, categoryFor("application/zip"))
        assertEquals(SaveCategory.OTHER, categoryFor("application/pdf"))
        assertEquals(SaveCategory.OTHER, categoryFor("audio/mpeg"))
        assertEquals(SavePlan.OTHER_DIR, relativePathFor(SaveCategory.OTHER))
    }

    @Test
    fun `文件名的路径分隔符被替换掉`() {
        assertEquals(".._.._etc_passwd", sanitizeName("../../etc/passwd"))
        assertEquals("a_b", sanitizeName("a/b"))
        assertEquals("a_b", sanitizeName("a\\b"))
    }

    @Test
    fun `空名和纯点号被拒绝`() {
        assertNull(sanitizeName(null))
        assertNull(sanitizeName(""))
        assertNull(sanitizeName("   "))
        assertNull(sanitizeName("."))
        assertNull(sanitizeName(".."))
    }

    @Test
    fun `普通文件名原样保留`() {
        assertEquals("photo.jpg", sanitizeName("photo.jpg"))
        assertEquals("报告 2026.pdf", sanitizeName("报告 2026.pdf"))
    }

    @Test
    fun `兜底文件名带扩展名`() {
        assertEquals("crossinbox_100.jpg", fallbackName(100L, ".jpg"))
        assertEquals("crossinbox_100", fallbackName(100L, ""))
    }
}
