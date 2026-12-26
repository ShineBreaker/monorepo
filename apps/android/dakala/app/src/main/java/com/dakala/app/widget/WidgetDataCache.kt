package com.dakala.app.widget

import com.dakala.app.data.repository.OrgTodoRepository
import com.dakala.app.domain.model.AppMonitorStatus
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

/**
 * 小部件进程内结果快照缓存
 *
 * 桌面小部件刷新与列表工厂可能在极短时间内重复请求同一分类的数据。
 * 这里按 App / 自定义打卡 / Org 待办三类分别缓存结果并设置短 TTL，
 * 数据写入后由 ViewModel 调用对应 invalidate* 主动失效。
 */
class WidgetDataCache(
    private val ttlMs: Long = DEFAULT_TTL_MS,
    private val nowMs: () -> Long = System::currentTimeMillis,
) {
    companion object {
        const val DEFAULT_TTL_MS = 5_000L

        val shared = WidgetDataCache()
    }

    private class Entry<T>(
        val value: T,
        val loadedAtMs: Long,
    )

    private val stateLock = Any()
    private var appsEntry: Entry<List<AppMonitorStatus>>? = null
    private var customEntry: Entry<List<UsageWidgetProvider.CustomCheckItemWithStatus>>? = null
    private var todoEntry: Entry<OrgTodoRepository.ReadResult>? = null
    private var appsEpoch = 0
    private var customEpoch = 0
    private var todoEpoch = 0

    private val appsMutex = Mutex()
    private val customMutex = Mutex()
    private val todoMutex = Mutex()

    /**
     * 获取未完成应用快照；命中且未过期时直接返回缓存
     */
    suspend fun getOrLoadIncompleteApps(loader: suspend () -> List<AppMonitorStatus>): List<AppMonitorStatus> =
        appsMutex.withLock {
            val cached =
                synchronized(stateLock) {
                    appsEntry?.takeIf { isFresh(it.loadedAtMs) }?.value
                }
            if (cached != null) return@withLock cached

            val epoch = synchronized(stateLock) { appsEpoch }
            val loaded = loader()
            synchronized(stateLock) {
                if (appsEpoch == epoch) {
                    appsEntry = Entry(loaded, nowMs())
                }
            }
            loaded
        }

    /**
     * 获取自定义打卡项快照；命中且未过期时直接返回缓存
     */
    suspend fun getOrLoadCustomCheckItems(
        loader: suspend () -> List<UsageWidgetProvider.CustomCheckItemWithStatus>,
    ): List<UsageWidgetProvider.CustomCheckItemWithStatus> =
        customMutex.withLock {
            val cached =
                synchronized(stateLock) {
                    customEntry?.takeIf { isFresh(it.loadedAtMs) }?.value
                }
            if (cached != null) return@withLock cached

            val epoch = synchronized(stateLock) { customEpoch }
            val loaded = loader()
            synchronized(stateLock) {
                if (customEpoch == epoch) {
                    customEntry = Entry(loaded, nowMs())
                }
            }
            loaded
        }

    /**
     * 获取 Org 待办读取结果快照；命中且未过期时直接返回缓存
     */
    suspend fun getOrLoadTodoResult(loader: suspend () -> OrgTodoRepository.ReadResult): OrgTodoRepository.ReadResult =
        todoMutex.withLock {
            val cached =
                synchronized(stateLock) {
                    todoEntry?.takeIf { isFresh(it.loadedAtMs) }?.value
                }
            if (cached != null) return@withLock cached

            val epoch = synchronized(stateLock) { todoEpoch }
            val loaded = loader()
            synchronized(stateLock) {
                if (todoEpoch == epoch) {
                    todoEntry = Entry(loaded, nowMs())
                }
            }
            loaded
        }

    /**
     * 失效应用列表快照
     */
    fun invalidateApps() {
        synchronized(stateLock) {
            appsEntry = null
            appsEpoch++
        }
    }

    /**
     * 失效自定义打卡快照
     */
    fun invalidateCustom() {
        synchronized(stateLock) {
            customEntry = null
            customEpoch++
        }
    }

    /**
     * 失效 Org 待办快照
     */
    fun invalidateTodos() {
        synchronized(stateLock) {
            todoEntry = null
            todoEpoch++
        }
    }

    /**
     * 失效全部快照
     */
    fun invalidateAll() {
        synchronized(stateLock) {
            appsEntry = null
            customEntry = null
            todoEntry = null
            appsEpoch++
            customEpoch++
            todoEpoch++
        }
    }

    private fun isFresh(loadedAtMs: Long): Boolean = nowMs() - loadedAtMs < ttlMs
}
