package com.dakala.app.widget

import android.appwidget.AppWidgetManager
import android.content.Context
import android.content.Intent
import android.text.SpannableString
import android.text.Spanned
import android.text.style.StrikethroughSpan
import android.util.Log
import android.view.View
import android.widget.RemoteViews
import android.widget.RemoteViewsService
import com.dakala.app.R
import com.dakala.app.data.local.database.AppUsageDatabase
import com.dakala.app.data.local.entity.AppSetting
import com.dakala.app.data.org.OrgNote
import com.dakala.app.data.org.TodoUrgency
import com.dakala.app.data.org.urgency
import com.dakala.app.data.repository.OrgTodoRepository
import com.dakala.app.domain.model.AppMonitorStatus
import com.dakala.app.domain.usecase.GetIncompleteAppsUseCase
import com.dakala.app.ui.util.AppIconCache
import com.dakala.app.ui.util.PermissionHelper
import kotlinx.coroutines.runBlocking

/**
 * 小部件列表服务
 */
class WidgetService : RemoteViewsService() {
    override fun onGetViewFactory(intent: Intent): RemoteViewsFactory =
        when (intent.getIntExtra("tab_type", 0)) {
            1 -> CustomCheckRemoteViewsFactory(applicationContext, intent)
            2 -> TodoRemoteViewsFactory(applicationContext, intent)
            else -> WidgetRemoteViewsFactory(applicationContext, intent)
        }
}

/**
 * 小部件列表视图工厂 - 应用打卡
 */
class WidgetRemoteViewsFactory(
    private val context: Context,
    private val intent: Intent,
) : RemoteViewsService.RemoteViewsFactory {
    companion object {
        private const val TAG = "WidgetRemoteViewsFactory"
    }

    private var appWidgetId: Int = AppWidgetManager.INVALID_APPWIDGET_ID
    private var apps: List<AppMonitorStatus> = emptyList()

    // 调色板随每次数据刷新重建：factory 实例跨明暗切换存活，
    // lazy 缓存会把深色色值带进浅色模式渲染
    private var palette: WidgetPalette = WidgetPalette.current(context)

    override fun onCreate() {
        appWidgetId =
            intent.getIntExtra(
                AppWidgetManager.EXTRA_APPWIDGET_ID,
                AppWidgetManager.INVALID_APPWIDGET_ID,
            )
        Log.d(TAG, "onCreate: appWidgetId=$appWidgetId")
    }

    override fun onDataSetChanged() {
        Log.d(TAG, "onDataSetChanged: 开始查询数据")
        palette = WidgetPalette.current(context)
        apps =
            runBlocking {
                getIncompleteApps()
            }
        Log.d(TAG, "onDataSetChanged: 查询到 ${apps.size} 个应用")
    }

    override fun onDestroy() {
        apps = emptyList()
    }

    override fun getCount(): Int = apps.size

    override fun getViewAt(position: Int): RemoteViews {
        if (position < 0 || position >= apps.size) {
            return RemoteViews(context.packageName, R.layout.widget_item)
        }

        val app = apps[position]
        val views = RemoteViews(context.packageName, R.layout.widget_item)

        views.setTextViewText(R.id.app_name, app.appItem.appName)
        views.setTextColor(R.id.app_name, palette.onSurface)

        val statusText = formatAppWidgetSubtitle(app, context.getString(R.string.status_not_opened))
        views.setTextViewText(R.id.app_status, statusText)
        views.setTextColor(R.id.app_status, palette.secondary)

        AppIconCache.getAppIcon(context, app.appItem.packageName, grayscale = false)?.let { icon ->
            views.setImageViewBitmap(R.id.app_icon, icon)
        }
        views.setInt(R.id.app_launch_icon, "setColorFilter", palette.secondary)

        val fillInIntent =
            Intent().apply {
                putExtra(UsageWidgetProvider.EXTRA_PACKAGE_NAME, app.appItem.packageName)
            }
        views.setOnClickFillInIntent(R.id.widget_item_root, fillInIntent)

        return views
    }

    override fun getLoadingView(): RemoteViews? = null

    override fun getViewTypeCount(): Int = 1

    override fun getItemId(position: Int): Long = position.toLong()

    override fun hasStableIds(): Boolean = false

    private suspend fun getIncompleteApps(): List<AppMonitorStatus> {
        if (!PermissionHelper.checkUsageStatsPermission(context)) {
            Log.w(TAG, "无使用统计权限")
            return emptyList()
        }
        // 复用 Provider 刚写入的快照，消除列表工厂的第二次 UsageStats 全量查询
        return WidgetDataCache.shared.getOrLoadIncompleteApps { GetIncompleteAppsUseCase(context)() }
    }
}

/**
 * 小部件列表视图工厂 - 自定义打卡
 */
class CustomCheckRemoteViewsFactory(
    private val context: Context,
    private val intent: Intent,
) : RemoteViewsService.RemoteViewsFactory {
    companion object {
        private const val TAG = "CustomCheckRemoteViewsFactory"

        // 图标目标尺寸上限（px）：26dp 容器在最高密度下也只需约 104px
        private const val ICON_TARGET_SIZE = 144
    }

    private var appWidgetId: Int = AppWidgetManager.INVALID_APPWIDGET_ID
    private var items: List<UsageWidgetProvider.CustomCheckItemWithStatus> = emptyList()

    // 调色板随每次数据刷新重建，避免跨明暗切换后用旧色值渲染
    private var palette: WidgetPalette = WidgetPalette.current(context)

    override fun onCreate() {
        appWidgetId =
            intent.getIntExtra(
                AppWidgetManager.EXTRA_APPWIDGET_ID,
                AppWidgetManager.INVALID_APPWIDGET_ID,
            )
        Log.d(TAG, "onCreate: appWidgetId=$appWidgetId")
    }

    override fun onDataSetChanged() {
        Log.d(TAG, "onDataSetChanged: 开始查询数据")
        palette = WidgetPalette.current(context)
        items =
            runBlocking {
                try {
                    WidgetDataCache.shared.getOrLoadCustomCheckItems {
                        UsageWidgetProvider.loadCustomCheckItems(context)
                    }
                } catch (e: Exception) {
                    Log.e(TAG, "获取自定义打卡项失败", e)
                    emptyList()
                }
            }
        Log.d(TAG, "onDataSetChanged: 查询到 ${items.size} 个自定义打卡项")
    }

    override fun onDestroy() {
        items = emptyList()
    }

    override fun getCount(): Int = items.size

    override fun getViewAt(position: Int): RemoteViews {
        if (position < 0 || position >= items.size) {
            return RemoteViews(context.packageName, R.layout.widget_custom_check_item)
        }

        val item = items[position]
        val views = RemoteViews(context.packageName, R.layout.widget_custom_check_item)

        // 设置图标
        if (item.item.iconType == "image") {
            val bitmap =
                AppIconCache.getCustomCheckIcon(
                    context,
                    item.item.iconData,
                    ICON_TARGET_SIZE,
                    rounded = true,
                )
            if (bitmap != null) {
                views.setViewVisibility(R.id.item_icon, View.GONE)
                views.setViewVisibility(R.id.item_icon_image, View.VISIBLE)
                views.setImageViewBitmap(R.id.item_icon_image, bitmap)
            } else {
                // 加载失败，显示首字母
                views.setViewVisibility(R.id.item_icon, View.VISIBLE)
                views.setViewVisibility(R.id.item_icon_image, View.GONE)
                views.setTextViewText(
                    R.id.item_icon,
                    item.item.name
                        .firstOrNull()
                        ?.toString() ?: "?",
                )
            }
        } else {
            // Emoji 类型 - 显示 TextView，隐藏 ImageView
            views.setViewVisibility(R.id.item_icon, View.VISIBLE)
            views.setViewVisibility(R.id.item_icon_image, View.GONE)
            views.setTextViewText(R.id.item_icon, item.item.iconData)
        }
        views.setTextColor(R.id.item_icon, palette.onSurface)

        // 设置名称
        views.setTextViewText(R.id.item_name, item.item.name)
        views.setTextColor(R.id.item_name, palette.onSurface)

        // 连击小标：当前连续天数大于 0 时显示
        if (item.currentStreak > 0) {
            views.setTextViewText(
                R.id.item_streak,
                context.getString(R.string.widget_streak_days, item.currentStreak),
            )
            views.setTextColor(R.id.item_streak, palette.accent)
            views.setViewVisibility(R.id.item_streak, View.VISIBLE)
        } else {
            views.setViewVisibility(R.id.item_streak, View.GONE)
        }

        // 设置打钩状态 - 未完成显示空心圆，已完成显示实心勾
        views.setImageViewResource(
            R.id.item_check,
            if (item.isCompleted) R.drawable.ic_check_filled else R.drawable.ic_check_outline,
        )
        views.setInt(
            R.id.item_check,
            "setColorFilter",
            if (item.isCompleted) palette.success else palette.secondary,
        )

        // 设置点击事件
        val fillInIntent =
            Intent().apply {
                putExtra(UsageWidgetProvider.EXTRA_ITEM_ID, item.item.id)
                putExtra(UsageWidgetProvider.EXTRA_IS_COMPLETED, item.isCompleted)
            }
        views.setOnClickFillInIntent(R.id.widget_item_root, fillInIntent)

        return views
    }

    override fun getLoadingView(): RemoteViews? = null

    override fun getViewTypeCount(): Int = 1

    override fun getItemId(position: Int): Long = position.toLong()

    override fun hasStableIds(): Boolean = false
}

/**
 * 小部件列表视图工厂 - Org 待办
 */
class TodoRemoteViewsFactory(
    private val context: Context,
    private val intent: Intent,
) : RemoteViewsService.RemoteViewsFactory {
    companion object {
        private const val TAG = "TodoRemoteViewsFactory"
    }

    private var appWidgetId: Int = AppWidgetManager.INVALID_APPWIDGET_ID
    private var notes: List<OrgNote> = emptyList()

    // 调色板随每次数据刷新重建，避免跨明暗切换后用旧色值渲染
    private var palette: WidgetPalette = WidgetPalette.current(context)

    override fun onCreate() {
        appWidgetId =
            intent.getIntExtra(
                AppWidgetManager.EXTRA_APPWIDGET_ID,
                AppWidgetManager.INVALID_APPWIDGET_ID,
            )
        Log.d(TAG, "onCreate: appWidgetId=$appWidgetId")
    }

    override fun onDataSetChanged() {
        Log.d(TAG, "onDataSetChanged: 开始读取 org 待办")
        palette = WidgetPalette.current(context)
        notes = runBlocking { loadTodoNotes() }
        Log.d(TAG, "onDataSetChanged: 读取到 ${notes.size} 个待办")
    }

    override fun onDestroy() {
        notes = emptyList()
    }

    override fun getCount(): Int = notes.size

    override fun getViewAt(position: Int): RemoteViews {
        if (position < 0 || position >= notes.size) {
            return RemoteViews(context.packageName, R.layout.widget_todo_item)
        }

        val note = notes[position]
        val views = RemoteViews(context.packageName, R.layout.widget_todo_item)

        // 完成状态图标
        views.setImageViewResource(
            R.id.item_check,
            if (note.isDone) R.drawable.ic_check_filled else R.drawable.ic_check_outline,
        )
        views.setInt(
            R.id.item_check,
            "setColorFilter",
            if (note.isDone) palette.success else palette.secondary,
        )

        // 状态关键字（附优先级；未完成的用错误色，完成的用成功色）
        val stateText = if (note.priority != null) "${note.state} #${note.priority}" else note.state
        views.setTextViewText(R.id.todo_state, stateText)
        views.setTextColor(
            R.id.todo_state,
            if (note.isDone) palette.success else palette.error,
        )

        // 标题（按层级缩进；完成态删除线 + 次级色，不靠降色保可读）
        val indent = "　".repeat((note.level - 1).coerceAtLeast(0))
        val title = indent + note.title
        views.setTextViewText(
            R.id.todo_title,
            if (note.isDone) {
                SpannableString(title).apply {
                    setSpan(StrikethroughSpan(), 0, length, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
                }
            } else {
                title
            },
        )
        views.setTextColor(
            R.id.todo_title,
            if (note.isDone) palette.secondary else palette.onSurface,
        )

        // meta 行：紧迫度 + tags + planning 时间
        val meta =
            buildList {
                urgencyLabel(note)?.let { add(it) }
                if (note.tags.isNotEmpty()) add(note.tags.joinToString(" ") { ":$it:" })
                note.scheduled?.let { add("S:" + formatOrgTimestamp(it)) }
                note.deadline?.let { add("D:" + formatOrgTimestamp(it)) }
            }
        if (meta.isNotEmpty()) {
            views.setTextViewText(R.id.todo_meta, meta.joinToString(" "))
            views.setTextColor(R.id.todo_meta, palette.secondary)
            views.setViewVisibility(R.id.todo_meta, View.VISIBLE)
        } else {
            views.setViewVisibility(R.id.todo_meta, View.GONE)
        }

        // 点击切换状态：附条目身份指纹，外部修改行号平移后拒绝误写
        val fillInIntent =
            Intent().apply {
                putExtra(UsageWidgetProvider.EXTRA_LINE_INDEX, note.lineIndex)
                putExtra(UsageWidgetProvider.EXTRA_NOTE_STATE, note.state)
                putExtra(UsageWidgetProvider.EXTRA_NOTE_TITLE, note.title)
                note.priority?.let { putExtra(UsageWidgetProvider.EXTRA_NOTE_PRIORITY, it) }
                if (note.tags.isNotEmpty()) {
                    putExtra(UsageWidgetProvider.EXTRA_NOTE_TAGS, note.tags.joinToString(","))
                }
            }
        views.setOnClickFillInIntent(R.id.widget_item_root, fillInIntent)

        return views
    }

    override fun getLoadingView(): RemoteViews? = null

    override fun getViewTypeCount(): Int = 1

    override fun getItemId(position: Int): Long = position.toLong()

    override fun hasStableIds(): Boolean = false

    private suspend fun loadTodoNotes(): List<OrgNote> =
        try {
            val showAll =
                AppUsageDatabase
                    .getInstance(context)
                    .appSettingDao()
                    .getSetting(AppSetting.KEY_WIDGET_TODO_SHOW_ALL)
                    .toBoolean()
            when (
                val result =
                    WidgetDataCache.shared.getOrLoadTodoResult {
                        UsageWidgetProvider.loadTodoResult(context)
                    }
            ) {
                is OrgTodoRepository.ReadResult.Success -> filterWidgetTodos(result.file.notes, showAll)
                else -> emptyList()
            }
        } catch (e: Exception) {
            Log.e(TAG, "读取 org 待办失败", e)
            emptyList()
        }

    /** 紧迫度短标签（逾期/今天截止/即将截止/今日计划） */
    private fun urgencyLabel(note: OrgNote): String? =
        when (val urgency = note.urgency()) {
            is TodoUrgency.Overdue -> context.getString(R.string.todo_urgency_overdue, urgency.days)
            TodoUrgency.DueToday -> context.getString(R.string.todo_urgency_due_today)
            is TodoUrgency.DueSoon -> context.getString(R.string.todo_urgency_due_soon, urgency.days)
            TodoUrgency.ScheduledToday -> context.getString(R.string.todo_urgency_scheduled_today)
            TodoUrgency.Normal -> null
        }

    /** 将 org 时间戳原文转为简洁日期显示 */
    private fun formatOrgTimestamp(raw: String): String {
        val inner =
            raw
                .removePrefix("<")
                .removePrefix("[")
                .removeSuffix(">")
                .removeSuffix("]")
        return inner
            .split(Regex("\\s+"))
            .filterIndexed { index, part ->
                index == 0 || part.matches(Regex("\\d{1,2}:\\d{2}(-\\d{1,2}:\\d{2})?"))
            }.joinToString(" ")
    }
}
