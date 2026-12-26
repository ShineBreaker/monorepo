package com.dakala.app.widget

import com.dakala.app.data.local.entity.AppItem
import com.dakala.app.data.local.entity.CustomCheckItem
import com.dakala.app.data.repository.OrgTodoRepository
import com.dakala.app.domain.model.AppMonitorStatus
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertSame
import org.junit.Test

class WidgetDataCacheTest {
    @Test
    fun cache_hit_returns_cached_result_without_reloading() =
        runBlocking {
            var now = 0L
            val cache = WidgetDataCache(ttlMs = 5_000L, nowMs = { now })
            var loads = 0
            val expected = listOf(appStatus("com.example.app"))

            val first =
                cache.getOrLoadIncompleteApps {
                    loads++
                    expected
                }
            now = 4_999L
            val second =
                cache.getOrLoadIncompleteApps {
                    loads++
                    listOf(appStatus("com.example.other"))
                }

            assertEquals(1, loads)
            assertSame(expected, first)
            assertSame(expected, second)
        }

    @Test
    fun cache_expires_after_ttl_and_reloads() =
        runBlocking {
            var now = 0L
            val cache = WidgetDataCache(ttlMs = 5_000L, nowMs = { now })
            var loads = 0
            val first = listOf(appStatus("com.example.first"))
            val second = listOf(appStatus("com.example.second"))

            val initial =
                cache.getOrLoadIncompleteApps {
                    loads++
                    first
                }
            now = 5_000L
            val reloaded =
                cache.getOrLoadIncompleteApps {
                    loads++
                    second
                }

            assertEquals(2, loads)
            assertSame(first, initial)
            assertSame(second, reloaded)
        }

    @Test
    fun invalidate_single_category_reloads_only_that_category() =
        runBlocking {
            var now = 0L
            val cache = WidgetDataCache(ttlMs = 5_000L, nowMs = { now })
            var appLoads = 0
            var customLoads = 0
            var todoLoads = 0
            val app = appStatus("com.example.app")
            val customItem =
                UsageWidgetProvider.CustomCheckItemWithStatus(
                    item = CustomCheckItem(id = 1, name = "喝水"),
                    isCompleted = false,
                )
            val todo = OrgTodoRepository.ReadResult.NoFile
            val appLoader: suspend () -> List<AppMonitorStatus> = {
                appLoads++
                listOf(app)
            }
            val customLoader: suspend () -> List<UsageWidgetProvider.CustomCheckItemWithStatus> = {
                customLoads++
                listOf(customItem)
            }
            val todoLoader: suspend () -> OrgTodoRepository.ReadResult = {
                todoLoads++
                todo
            }

            // 首次加载三个分类
            cache.getOrLoadIncompleteApps(appLoader)
            cache.getOrLoadCustomCheckItems(customLoader)
            cache.getOrLoadTodoResult(todoLoader)

            // TTL 内命中缓存，不重复加载
            now = 1_000L
            cache.getOrLoadIncompleteApps(appLoader)
            cache.getOrLoadCustomCheckItems(customLoader)
            cache.getOrLoadTodoResult(todoLoader)
            assertEquals(1, appLoads)
            assertEquals(1, customLoads)
            assertEquals(1, todoLoads)

            // 只失效应用分类
            cache.invalidateApps()
            cache.getOrLoadIncompleteApps(appLoader)
            cache.getOrLoadCustomCheckItems(customLoader)
            cache.getOrLoadTodoResult(todoLoader)
            assertEquals(2, appLoads)
            assertEquals(1, customLoads)
            assertEquals(1, todoLoads)

            // 只失效自定义打卡分类
            cache.invalidateCustom()
            cache.getOrLoadIncompleteApps(appLoader)
            cache.getOrLoadCustomCheckItems(customLoader)
            cache.getOrLoadTodoResult(todoLoader)
            assertEquals(2, appLoads)
            assertEquals(2, customLoads)
            assertEquals(1, todoLoads)

            // 只失效待办分类
            cache.invalidateTodos()
            cache.getOrLoadIncompleteApps(appLoader)
            cache.getOrLoadCustomCheckItems(customLoader)
            cache.getOrLoadTodoResult(todoLoader)
            assertEquals(2, appLoads)
            assertEquals(2, customLoads)
            assertEquals(2, todoLoads)
        }

    @Test
    fun invalidate_all_clears_every_category() =
        runBlocking {
            val cache = WidgetDataCache(ttlMs = 5_000L, nowMs = { 0L })
            var appLoads = 0
            var customLoads = 0
            var todoLoads = 0
            val appLoader: suspend () -> List<AppMonitorStatus> = {
                appLoads++
                listOf(appStatus("com.example.app"))
            }
            val customLoader: suspend () -> List<UsageWidgetProvider.CustomCheckItemWithStatus> = {
                customLoads++
                listOf(
                    UsageWidgetProvider.CustomCheckItemWithStatus(
                        item = CustomCheckItem(id = 1, name = "喝水"),
                        isCompleted = false,
                    ),
                )
            }
            val todoLoader: suspend () -> OrgTodoRepository.ReadResult = {
                todoLoads++
                OrgTodoRepository.ReadResult.NoFile
            }

            cache.getOrLoadIncompleteApps(appLoader)
            cache.getOrLoadCustomCheckItems(customLoader)
            cache.getOrLoadTodoResult(todoLoader)
            cache.invalidateAll()
            cache.getOrLoadIncompleteApps(appLoader)
            cache.getOrLoadCustomCheckItems(customLoader)
            cache.getOrLoadTodoResult(todoLoader)

            assertEquals(2, appLoads)
            assertEquals(2, customLoads)
            assertEquals(2, todoLoads)
        }

    @Test
    fun invalidation_during_load_does_not_cache_stale_result() =
        runBlocking {
            val cache = WidgetDataCache(ttlMs = 5_000L, nowMs = { 0L })
            var loads = 0

            cache.getOrLoadIncompleteApps {
                loads++
                cache.invalidateApps()
                listOf(appStatus("com.example.stale"))
            }
            val reloaded =
                cache.getOrLoadIncompleteApps {
                    loads++
                    listOf(appStatus("com.example.fresh"))
                }

            assertEquals(2, loads)
            assertEquals("com.example.fresh", reloaded.single().appItem.packageName)
        }
}

private fun appStatus(packageName: String): AppMonitorStatus =
    AppMonitorStatus(
        appItem =
            AppItem(
                packageName = packageName,
                appName = packageName,
            ),
    )
