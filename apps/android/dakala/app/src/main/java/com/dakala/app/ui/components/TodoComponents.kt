package com.dakala.app.ui.components

import android.app.DatePickerDialog
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.outlined.CheckCircle
import androidx.compose.material.icons.outlined.RadioButtonUnchecked
import androidx.compose.material.icons.outlined.Search
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.unit.dp
import com.dakala.app.R
import com.dakala.app.data.org.OrgNote
import com.dakala.app.data.org.OrgWriter
import com.dakala.app.data.org.TodoFilter
import com.dakala.app.data.org.TodoUrgency
import com.dakala.app.data.org.extractTopTags
import com.dakala.app.data.org.filterOrgNotes
import com.dakala.app.data.org.parseOrgTimestamp
import com.dakala.app.data.org.urgency
import java.time.LocalDate

/**
 * Org 待办列表组件
 *
 * 顶部为紧凑筛选条（模式 + 热门标签 + 搜索），列表按完成状态分两组展示：
 * 未完成在前（保持文件内顺序），已完成在后（按 CLOSED 完成时间从晚到早）。
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun TodoList(
    notes: List<OrgNote>,
    filter: TodoFilter,
    selectedTag: String?,
    searchQuery: String,
    onFilterChange: (TodoFilter) -> Unit,
    onTagChange: (String?) -> Unit,
    onSearchQueryChange: (String) -> Unit,
    onClearFilters: () -> Unit,
    onToggle: (OrgNote) -> Unit,
    onEdit: (OrgNote) -> Unit,
    modifier: Modifier = Modifier,
) {
    val filteredNotes =
        remember(notes, filter, selectedTag, searchQuery) {
            filterOrgNotes(notes, filter, selectedTag, searchQuery)
        }
    val (incomplete, done) = remember(filteredNotes) { filteredNotes.partition { !it.isDone } }
    val hotTags = remember(notes) { extractTopTags(notes) }
    val hasActiveFilter = filter != TodoFilter.ALL || selectedTag != null || searchQuery.isNotBlank()

    Column(modifier = modifier.fillMaxSize()) {
        TodoFilterBar(
            filter = filter,
            selectedTag = selectedTag,
            searchQuery = searchQuery,
            hotTags = hotTags,
            onFilterChange = onFilterChange,
            onTagChange = onTagChange,
            onSearchQueryChange = onSearchQueryChange,
        )

        if (filteredNotes.isEmpty()) {
            Column(
                modifier =
                    Modifier
                        .fillMaxSize()
                        .padding(32.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.Center,
            ) {
                Text(
                    text = stringResource(R.string.todo_filter_empty),
                    style = MaterialTheme.typography.bodyLarge,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                Spacer(modifier = Modifier.height(16.dp))
                OutlinedButton(
                    onClick = onClearFilters,
                    enabled = hasActiveFilter,
                ) {
                    Text(stringResource(R.string.todo_clear_filters))
                }
            }
        } else {
            LazyColumn(
                modifier =
                    Modifier
                        .fillMaxWidth()
                        .weight(1f),
                contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = 8.dp, bottom = 88.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                if (incomplete.isNotEmpty()) {
                    item {
                        SectionHeader(
                            title = stringResource(R.string.incomplete_section),
                            count = incomplete.size,
                        )
                    }
                    items(incomplete, key = { it.lineIndex }) { note ->
                        TodoCard(
                            note = note,
                            onToggle = { onToggle(note) },
                            onClick = { onEdit(note) },
                            modifier = Modifier.animateItem(),
                        )
                    }
                }

                if (done.isNotEmpty()) {
                    item {
                        Spacer(modifier = Modifier.height(16.dp))
                        SectionHeader(
                            title = stringResource(R.string.completed_section),
                            count = done.size,
                        )
                    }
                    items(done, key = { it.lineIndex }) { note ->
                        TodoCard(
                            note = note,
                            onToggle = { onToggle(note) },
                            onClick = { onEdit(note) },
                            modifier = Modifier.animateItem(),
                        )
                    }
                }
            }
        }
    }
}

/** 筛选模式与文案资源 id 的固定映射 */
private val FILTER_MODES =
    listOf(
        TodoFilter.ALL to R.string.todo_filter_all,
        TodoFilter.INCOMPLETE to R.string.todo_filter_incomplete,
        TodoFilter.TODAY_OR_OVERDUE to R.string.todo_filter_today,
        TodoFilter.HIGH_PRIORITY to R.string.todo_filter_high_priority,
    )

/** 紧凑筛选条：单行横滑模式 Chip + 按需展开搜索框 + 横滑热门标签 Chip */
@Composable
private fun TodoFilterBar(
    filter: TodoFilter,
    selectedTag: String?,
    searchQuery: String,
    hotTags: List<String>,
    onFilterChange: (TodoFilter) -> Unit,
    onTagChange: (String?) -> Unit,
    onSearchQueryChange: (String) -> Unit,
) {
    var searchExpanded by remember { mutableStateOf(searchQuery.isNotEmpty()) }

    Column(
        modifier =
            Modifier
                .fillMaxWidth()
                .padding(top = 6.dp),
        verticalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        Row(
            modifier =
                Modifier
                    .fillMaxWidth()
                    .padding(start = 16.dp, end = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Row(
                modifier =
                    Modifier
                        .weight(1f)
                        .horizontalScroll(rememberScrollState()),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                FILTER_MODES.forEach { (mode, labelRes) ->
                    FilterChip(
                        selected = filter == mode,
                        onClick = { onFilterChange(mode) },
                        label = { Text(stringResource(labelRes)) },
                    )
                }
            }
            IconButton(
                onClick = {
                    if (searchExpanded) {
                        onSearchQueryChange("")
                        searchExpanded = false
                    } else {
                        searchExpanded = true
                    }
                },
            ) {
                Icon(
                    imageVector = if (searchExpanded) Icons.Default.Close else Icons.Outlined.Search,
                    contentDescription = stringResource(R.string.todo_search_hint),
                )
            }
        }

        if (searchExpanded || searchQuery.isNotEmpty()) {
            OutlinedTextField(
                value = searchQuery,
                onValueChange = onSearchQueryChange,
                placeholder = { Text(stringResource(R.string.todo_search_hint)) },
                leadingIcon = { Icon(Icons.Outlined.Search, contentDescription = null) },
                trailingIcon = {
                    if (searchQuery.isNotEmpty()) {
                        IconButton(onClick = { onSearchQueryChange("") }) {
                            Icon(Icons.Default.Close, contentDescription = stringResource(R.string.clear))
                        }
                    }
                },
                singleLine = true,
                modifier =
                    Modifier
                        .fillMaxWidth()
                        .padding(horizontal = 16.dp),
            )
        }

        if (hotTags.isNotEmpty()) {
            Row(
                modifier =
                    Modifier
                        .fillMaxWidth()
                        .horizontalScroll(rememberScrollState())
                        .padding(horizontal = 16.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                hotTags.forEach { tag ->
                    FilterChip(
                        selected = selectedTag == tag,
                        onClick = { onTagChange(if (selectedTag == tag) null else tag) },
                        label = { Text("#$tag") },
                    )
                }
            }
        }
    }
}

/**
 * 单个待办条目卡片
 *
 * 采用实心层级（未完成 surfaceContainerLow，已完成 surfaceContainerLowest），
 * 无阴影；未完成条目展示日期紧迫度标签。
 */
@Composable
fun TodoCard(
    note: OrgNote,
    onToggle: () -> Unit,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val haptic = LocalHapticFeedback.current
    val urgency = note.urgency()
    val urgencyText =
        when (urgency) {
            is TodoUrgency.Overdue -> stringResource(R.string.todo_urgency_overdue, urgency.days)
            TodoUrgency.DueToday -> stringResource(R.string.todo_urgency_due_today)
            is TodoUrgency.DueSoon -> stringResource(R.string.todo_urgency_due_soon, urgency.days)
            TodoUrgency.ScheduledToday -> stringResource(R.string.todo_urgency_scheduled_today)
            TodoUrgency.Normal -> null
        }
    val urgencyColor =
        when (urgency) {
            is TodoUrgency.Overdue -> MaterialTheme.colorScheme.error
            TodoUrgency.DueToday -> MaterialTheme.colorScheme.primary
            is TodoUrgency.DueSoon -> MaterialTheme.colorScheme.secondary
            TodoUrgency.ScheduledToday -> MaterialTheme.colorScheme.secondary
            TodoUrgency.Normal -> null
        }

    Card(
        onClick = onClick,
        modifier = modifier.fillMaxWidth(),
        shape = RoundedCornerShape(16.dp),
        colors =
            CardDefaults.cardColors(
                containerColor =
                    if (note.isDone) {
                        MaterialTheme.colorScheme.surfaceContainerLowest
                    } else {
                        MaterialTheme.colorScheme.surfaceContainerLow
                    },
            ),
        elevation = CardDefaults.cardElevation(defaultElevation = 0.dp),
    ) {
        Row(
            modifier =
                Modifier
                    .fillMaxWidth()
                    .padding(
                        start = 16.dp + ((note.level - 1).coerceAtLeast(0) * 12).dp,
                        end = 8.dp,
                        top = 12.dp,
                        bottom = 12.dp,
                    ),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(modifier = Modifier.weight(1f)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    // 状态关键字
                    Text(
                        text = note.state,
                        style = MaterialTheme.typography.labelMedium,
                        color =
                            if (note.isDone) {
                                MaterialTheme.colorScheme.tertiary
                            } else {
                                MaterialTheme.colorScheme.error
                            },
                    )
                    // 优先级
                    note.priority?.let { priority ->
                        Spacer(modifier = Modifier.width(6.dp))
                        Text(
                            text = "#$priority",
                            style = MaterialTheme.typography.labelMedium,
                            color =
                                when (priority) {
                                    "A" -> MaterialTheme.colorScheme.error
                                    "B" -> MaterialTheme.colorScheme.tertiary
                                    else -> MaterialTheme.colorScheme.onSurfaceVariant
                                },
                        )
                    }
                    Spacer(modifier = Modifier.width(8.dp))
                    // 标题
                    Text(
                        text = note.title.ifEmpty { stringResource(R.string.todo_untitled) },
                        style = MaterialTheme.typography.titleMedium,
                        textDecoration = if (note.isDone) TextDecoration.LineThrough else null,
                        color =
                            if (note.isDone) {
                                MaterialTheme.colorScheme.onSurfaceVariant
                            } else {
                                MaterialTheme.colorScheme.onSurface
                            },
                        modifier = Modifier.weight(1f),
                    )
                }

                // 日期紧迫度标签
                if (urgencyText != null && urgencyColor != null) {
                    Spacer(modifier = Modifier.height(2.dp))
                    Text(
                        text = urgencyText,
                        style = MaterialTheme.typography.labelMedium,
                        color = urgencyColor,
                    )
                }

                // tags 与 planning 信息
                val meta =
                    buildList {
                        if (note.tags.isNotEmpty()) add(note.tags.joinToString(" ") { ":$it:" })
                        note.scheduled?.let { add("S: " + formatOrgTimestamp(it)) }
                        note.deadline?.let { add("D: " + formatOrgTimestamp(it)) }
                        note.closed?.let { add("C: " + formatOrgTimestamp(it)) }
                    }
                if (meta.isNotEmpty()) {
                    Spacer(modifier = Modifier.height(4.dp))
                    Text(
                        text = meta.joinToString("  "),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }

            // 打钩按钮（带触感反馈）
            IconToggleButton(
                checked = note.isDone,
                onCheckedChange = {
                    haptic.performHapticFeedback(HapticFeedbackType.LongPress)
                    onToggle()
                },
            ) {
                Icon(
                    imageVector =
                        if (note.isDone) {
                            Icons.Outlined.CheckCircle
                        } else {
                            Icons.Outlined.RadioButtonUnchecked
                        },
                    contentDescription =
                        if (note.isDone) {
                            stringResource(R.string.todo_mark_undone)
                        } else {
                            stringResource(R.string.todo_mark_done)
                        },
                    tint =
                        if (note.isDone) {
                            MaterialTheme.colorScheme.primary
                        } else {
                            MaterialTheme.colorScheme.onSurfaceVariant
                        },
                    modifier = Modifier.size(28.dp),
                )
            }
        }
    }
}

/**
 * 待办创建 / 编辑统一对话框
 *
 * - 创建模式：note == null，主按钮「创建待办」，状态默认 defaultState
 * - 编辑模式：note != null，主按钮「保存待办」，左下提供警示红「删除待办」入口
 *
 * 可编辑字段：标题、状态、优先级（无/A/B/C）、标签（输入 + 已有标签快捷点选）、
 * SCHEDULED / DEADLINE（快捷今天/明天/下周 + 自定义日期 + 清除）。
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun TodoEditorDialog(
    allStates: List<String>,
    defaultState: String,
    existingTags: List<String>,
    note: OrgNote? = null,
    onConfirm: (
        title: String,
        state: String,
        priority: String,
        tags: List<String>,
        scheduled: String,
        deadline: String,
    ) -> Unit,
    onDelete: (() -> Unit)? = null,
    onDismiss: () -> Unit,
) {
    val context = LocalContext.current
    val isEdit = note != null
    var title by remember(note) { mutableStateOf(note?.title ?: "") }
    var state by remember(note) { mutableStateOf(note?.state ?: defaultState) }
    var priority by remember(note) { mutableStateOf(note?.priority ?: "") }
    var tagsText by remember(note) { mutableStateOf(note?.tags?.joinToString(" ") ?: "") }
    var scheduled by remember(note) { mutableStateOf(note?.scheduled ?: "") }
    var deadline by remember(note) { mutableStateOf(note?.deadline ?: "") }
    val parsedTags = parseTagInput(tagsText)

    /** 弹出日期选择器；选中后保留原时间分量（若有），产出 org 主动时间戳 */
    fun pickDate(
        current: String,
        onPicked: (String) -> Unit,
    ) {
        val parsed = if (current.isNotEmpty()) parseOrgTimestamp(current) else null
        val init = parsed?.first ?: LocalDate.now()
        DatePickerDialog(
            context,
            { _, year, month, day ->
                onPicked(
                    OrgWriter.formatTimestamp(
                        LocalDate.of(year, month + 1, day),
                        parsed?.second,
                    ),
                )
            },
            init.year,
            init.monthValue - 1,
            init.dayOfMonth,
        ).show()
    }

    /** 快捷日期：保留原时间分量，替换日期 */
    fun setDate(
        current: String,
        date: LocalDate,
        onPicked: (String) -> Unit,
    ) {
        val time = if (current.isNotEmpty()) parseOrgTimestamp(current)?.second else null
        onPicked(OrgWriter.formatTimestamp(date, time))
    }

    AlertDialog(
        onDismissRequest = onDismiss,
        title = {
            Text(stringResource(if (isEdit) R.string.todo_edit else R.string.todo_add_title))
        },
        text = {
            Column(modifier = Modifier.verticalScroll(rememberScrollState())) {
                OutlinedTextField(
                    value = title,
                    onValueChange = { title = it },
                    label = { Text(stringResource(R.string.todo_title_label)) },
                    placeholder = {
                        if (!isEdit) {
                            Text(stringResource(R.string.todo_title_hint))
                        }
                    },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                )
                Spacer(modifier = Modifier.height(12.dp))

                DialogFieldLabel(stringResource(R.string.todo_state_label))
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    allStates.forEach { keyword ->
                        FilterChip(
                            selected = keyword == state,
                            onClick = { state = keyword },
                            label = { Text(keyword) },
                        )
                    }
                }
                Spacer(modifier = Modifier.height(8.dp))

                DialogFieldLabel(stringResource(R.string.todo_priority_label))
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    listOf("", "A", "B", "C").forEach { p ->
                        FilterChip(
                            selected = priority == p,
                            onClick = { priority = p },
                            label = {
                                Text(
                                    if (p.isEmpty()) {
                                        stringResource(R.string.todo_priority_none)
                                    } else {
                                        p
                                    },
                                )
                            },
                        )
                    }
                }
                Spacer(modifier = Modifier.height(8.dp))

                OutlinedTextField(
                    value = tagsText,
                    onValueChange = { tagsText = it },
                    label = { Text(stringResource(R.string.todo_tags_label)) },
                    placeholder = { Text(stringResource(R.string.todo_tags_hint)) },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                )
                if (existingTags.isNotEmpty()) {
                    Spacer(modifier = Modifier.height(4.dp))
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        existingTags.forEach { tag ->
                            val selected = tag in parsedTags
                            FilterChip(
                                selected = selected,
                                onClick = {
                                    tagsText =
                                        if (selected) {
                                            (parsedTags - tag).joinToString(" ")
                                        } else {
                                            (parsedTags + tag).joinToString(" ")
                                        }
                                },
                                label = { Text(tag) },
                            )
                        }
                    }
                }
                Spacer(modifier = Modifier.height(8.dp))

                PlanningRow(
                    label = stringResource(R.string.todo_scheduled),
                    value = scheduled,
                    onPick = { pickDate(scheduled) { scheduled = it } },
                    onClear = { scheduled = "" },
                )
                QuickDateRow(
                    onPick = { date -> setDate(scheduled, date) { scheduled = it } },
                )
                PlanningRow(
                    label = stringResource(R.string.todo_deadline),
                    value = deadline,
                    onPick = { pickDate(deadline) { deadline = it } },
                    onClear = { deadline = "" },
                )
                QuickDateRow(
                    onPick = { date -> setDate(deadline, date) { deadline = it } },
                )

                if (isEdit && onDelete != null) {
                    Spacer(modifier = Modifier.height(8.dp))
                    TextButton(
                        onClick = onDelete,
                        modifier = Modifier.align(Alignment.Start),
                    ) {
                        Text(
                            text = stringResource(R.string.todo_delete),
                            color = MaterialTheme.colorScheme.error,
                        )
                    }
                }
            }
        },
        confirmButton = {
            Button(
                onClick = {
                    onConfirm(
                        title.trim(),
                        state,
                        priority,
                        parseTagInput(tagsText),
                        scheduled,
                        deadline,
                    )
                },
                enabled = title.isNotBlank(),
            ) {
                Text(stringResource(if (isEdit) R.string.todo_save else R.string.todo_create))
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) {
                Text(stringResource(R.string.cancel))
            }
        },
    )
}

/** 解析标签输入文本：按空白/逗号/冒号切分，去空并去重 */
private fun parseTagInput(raw: String): List<String> =
    raw
        .split(Regex("[\\s,，:]+"))
        .map { it.trim() }
        .filter { it.isNotEmpty() }
        .distinct()

/** 对话框内的小字段标签 */
@Composable
private fun DialogFieldLabel(text: String) {
    Text(
        text = text,
        style = MaterialTheme.typography.labelMedium,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
    Spacer(modifier = Modifier.height(4.dp))
}

/** SCHEDULED / DEADLINE 行：标签 + 当前日期（可点开重选）+ 清除 */
@Composable
private fun PlanningRow(
    label: String,
    value: String,
    onPick: () -> Unit,
    onClear: () -> Unit,
) {
    Row(
        modifier = Modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            text = label,
            style = MaterialTheme.typography.labelMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.weight(1f),
        )
        TextButton(onClick = onPick) {
            Text(
                if (value.isEmpty()) {
                    stringResource(R.string.not_set)
                } else {
                    formatOrgTimestamp(value)
                },
            )
        }
        if (value.isNotEmpty()) {
            TextButton(onClick = onClear) {
                Text(stringResource(R.string.clear))
            }
        }
    }
}

/** 日期快捷选择行：今天 / 明天 / 下周 */
@Composable
private fun QuickDateRow(onPick: (LocalDate) -> Unit) {
    Row(
        modifier = Modifier.horizontalScroll(rememberScrollState()),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        AssistChip(
            onClick = { onPick(LocalDate.now()) },
            label = { Text(stringResource(R.string.todo_date_today)) },
        )
        AssistChip(
            onClick = { onPick(LocalDate.now().plusDays(1)) },
            label = { Text(stringResource(R.string.todo_date_tomorrow)) },
        )
        AssistChip(
            onClick = { onPick(LocalDate.now().plusDays(7)) },
            label = { Text(stringResource(R.string.todo_date_next_week)) },
        )
    }
}

/**
 * 删除待办二次确认对话框
 */
@Composable
fun DeleteTodoDialog(
    note: OrgNote,
    onConfirm: () -> Unit,
    onDismiss: () -> Unit,
) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.todo_delete)) },
        text = {
            Text(
                stringResource(
                    R.string.todo_delete_confirm,
                    note.title.ifEmpty { stringResource(R.string.todo_untitled) },
                ),
            )
        },
        confirmButton = {
            TextButton(onClick = onConfirm) {
                Text(
                    text = stringResource(R.string.delete),
                    color = MaterialTheme.colorScheme.error,
                )
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) {
                Text(stringResource(R.string.cancel))
            }
        },
    )
}

/**
 * 未选择 org 文件的空状态
 */
@Composable
fun TodoNoFileState(
    onPickFile: () -> Unit,
    onCreateFile: () -> Unit,
    modifier: Modifier = Modifier,
) {
    Column(
        modifier = modifier.padding(32.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center,
    ) {
        Text(
            text = stringResource(R.string.todo_no_file),
            style = MaterialTheme.typography.bodyLarge,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        Spacer(modifier = Modifier.height(16.dp))
        Button(onClick = onPickFile) {
            Text(stringResource(R.string.todo_pick_file))
        }
        Spacer(modifier = Modifier.height(8.dp))
        OutlinedButton(onClick = onCreateFile) {
            Text(stringResource(R.string.todo_create_file))
        }
    }
}

/**
 * 错误状态（含权限失效时重新选择文件入口）
 */
@Composable
fun TodoErrorState(
    message: String,
    showPickFile: Boolean,
    onPickFile: () -> Unit,
    modifier: Modifier = Modifier,
) {
    Column(
        modifier = modifier.padding(32.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center,
    ) {
        Text(
            text = message,
            style = MaterialTheme.typography.bodyLarge,
            color = MaterialTheme.colorScheme.error,
        )
        if (showPickFile) {
            Spacer(modifier = Modifier.height(16.dp))
            Button(onClick = onPickFile) {
                Text(stringResource(R.string.todo_pick_file))
            }
        }
    }
}

/**
 * 将 org 时间戳原文转为简洁显示
 *
 * `<2026-10-20 Tue 14:30 +1w>` → `2026-10-20 14:30`
 * `[2026-10-20 Tue]` → `2026-10-20`
 */
private fun formatOrgTimestamp(raw: String): String {
    val inner =
        raw
            .removePrefix("<")
            .removePrefix("[")
            .removeSuffix(">")
            .removeSuffix("]")
    val parts = inner.split(Regex("\\s+"))
    // 丢弃星期缩写（第二个 token）与 repeater/警告标记，保留日期与时间
    return parts
        .filterIndexed { index, part ->
            when {
                index == 0 -> true // 日期
                part.matches(Regex("\\d{1,2}:\\d{2}(-\\d{1,2}:\\d{2})?")) -> true // 时间或时间段
                else -> false
            }
        }.joinToString(" ")
}
