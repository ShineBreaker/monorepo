package com.dakala.app.ui.components

import android.content.Intent
import android.graphics.Bitmap
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Checklist
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.Edit
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material.icons.outlined.CheckCircle
import androidx.compose.material.icons.outlined.RadioButtonUnchecked
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.scale
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.net.toUri
import com.dakala.app.R
import com.dakala.app.data.local.entity.CustomCheckItem
import com.dakala.app.domain.model.CustomCheckStatus
import com.dakala.app.domain.model.DailyRhythmSummary
import com.dakala.app.domain.model.StatusGroup
import com.dakala.app.ui.util.AppIconCache
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** 卡片图标解码目标边长（px）：48dp 容器按 4x 密度上限 */
private const val CARD_ICON_TARGET_PX = 192

/** 对话框预览解码目标边长（px）：80dp 容器按 4x 密度上限 */
private const val PREVIEW_ICON_TARGET_PX = 320

/**
 * 自定义打卡列表组件
 *
 * 空态给出建设性引导与「添加自定义打卡」按钮；非空时顶部展示每日节奏汇总，
 * 今日全清时展示庆祝横幅。
 */
@Composable
fun CustomCheckList(
    statusGroup: StatusGroup<CustomCheckStatus>,
    summary: DailyRhythmSummary,
    celebrationKey: Int,
    onCheckToggle: (Int, Boolean) -> Unit,
    onEdit: (CustomCheckItem) -> Unit,
    onDelete: (Int) -> Unit,
    onAddClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    if (statusGroup.isEmpty) {
        LazyColumn(modifier = modifier.fillMaxSize()) {
            item {
                ConstructiveEmptyState(
                    icon = Icons.Default.Checklist,
                    title = stringResource(R.string.no_custom_check_items),
                    description = stringResource(R.string.empty_custom_description),
                    actionLabel = stringResource(R.string.add_custom_check),
                    onAction = onAddClick,
                    modifier = Modifier.fillParentMaxSize(),
                )
            }
        }
    } else {
        val subtitlePrefix = stringResource(R.string.tab_custom_check)
        LazyColumn(
            modifier = modifier.fillMaxSize(),
            contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = 12.dp, bottom = 88.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            if (summary.isAllClear) {
                item(key = "custom_all_clear") {
                    AllClearCelebrationBanner(
                        streak = summary.currentAllClearStreak,
                        celebrationKey = celebrationKey,
                    )
                }
            }
            if (summary.totalToday > 0) {
                item(key = "custom_rhythm_summary") {
                    DailyRhythmSummaryCard(
                        summary = summary,
                        subtitlePrefix = subtitlePrefix,
                    )
                }
            }

            // 未完成区域
            if (statusGroup.hasIncomplete) {
                item(key = "custom_incomplete_header") {
                    SectionHeader(
                        title = stringResource(R.string.incomplete_section),
                        count = statusGroup.incomplete.size,
                    )
                }
                items(
                    items = statusGroup.incomplete,
                    key = { it.item.id },
                ) { status ->
                    CustomCheckCard(
                        status = status,
                        onCheckToggle = { onCheckToggle(status.item.id, true) },
                        onEdit = { onEdit(status.item) },
                        onDelete = { onDelete(status.item.id) },
                        modifier = Modifier.animateItem(),
                    )
                }
            }

            // 已完成区域
            if (statusGroup.hasCompleted) {
                item(key = "custom_completed_header") {
                    Spacer(modifier = Modifier.height(16.dp))
                    SectionHeader(
                        title = stringResource(R.string.completed_section),
                        count = statusGroup.completed.size,
                    )
                }
                items(
                    items = statusGroup.completed,
                    key = { it.item.id },
                ) { status ->
                    CustomCheckCard(
                        status = status,
                        onCheckToggle = { onCheckToggle(status.item.id, false) },
                        onEdit = { onEdit(status.item) },
                        onDelete = { onDelete(status.item.id) },
                        modifier = Modifier.animateItem(),
                    )
                }
            }
        }
    }
}

/**
 * 自定义打卡卡片组件
 *
 * 实心层级（未完成 surfaceContainerLow，已完成 surfaceContainerLowest），
 * 整卡点击进入编辑；勾选按钮带触感反馈与轻弹簧缩放。
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun CustomCheckCard(
    status: CustomCheckStatus,
    onCheckToggle: () -> Unit,
    onEdit: () -> Unit,
    onDelete: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val isCompleted = status.isCompleted
    val context = LocalContext.current
    val haptic = LocalHapticFeedback.current

    // 展开菜单状态
    var expanded by remember { mutableStateOf(false) }
    // 勾选瞬间轻弹一下后回落到 1f，避免已完成态图标长期偏大
    val checkScale = remember { Animatable(1f) }
    var initialized by remember { mutableStateOf(false) }
    LaunchedEffect(isCompleted) {
        if (!initialized) {
            initialized = true
            return@LaunchedEffect
        }
        if (isCompleted) {
            checkScale.animateTo(1.22f, animationSpec = tween(durationMillis = 90))
            checkScale.animateTo(
                1f,
                animationSpec =
                    spring(
                        dampingRatio = Spring.DampingRatioMediumBouncy,
                        stiffness = Spring.StiffnessMedium,
                    ),
            )
        } else {
            checkScale.snapTo(1f)
        }
    }

    Card(
        onClick = onEdit,
        modifier = modifier.fillMaxWidth(),
        shape = RoundedCornerShape(16.dp),
        colors =
            CardDefaults.cardColors(
                containerColor =
                    if (isCompleted) {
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
                    .padding(16.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            // 图标
            Box(
                modifier =
                    Modifier
                        .size(48.dp)
                        .clip(RoundedCornerShape(12.dp))
                        .background(MaterialTheme.colorScheme.surfaceVariant),
                contentAlignment = Alignment.Center,
            ) {
                if (status.item.iconType == "image") {
                    // 图片图标经进程内缓存复用，解码移出组合线程
                    val bitmap by produceState<Bitmap?>(initialValue = null, status.item.iconData) {
                        value =
                            withContext(Dispatchers.IO) {
                                AppIconCache.getCustomCheckIcon(
                                    context = context,
                                    uriString = status.item.iconData,
                                    targetPx = CARD_ICON_TARGET_PX,
                                    rounded = false,
                                )
                            }
                    }
                    bitmap?.let {
                        Image(
                            bitmap = it.asImageBitmap(),
                            contentDescription = status.item.name,
                            modifier = Modifier.fillMaxSize(),
                            contentScale = ContentScale.Crop,
                        )
                    } ?: Text(
                        text =
                            status.item.name
                                .firstOrNull()
                                ?.toString() ?: "?",
                        style = MaterialTheme.typography.headlineMedium,
                    )
                } else {
                    // 显示emoji图标
                    Text(
                        text = status.item.iconData,
                        style = MaterialTheme.typography.headlineMedium,
                    )
                }
            }

            Spacer(modifier = Modifier.width(16.dp))

            // 名称与近 7 天微节律
            Column(modifier = Modifier.weight(1f)) {
                Text(
                    text = status.item.name,
                    style = MaterialTheme.typography.titleMedium,
                    textDecoration = if (isCompleted) TextDecoration.LineThrough else null,
                    color =
                        if (isCompleted) {
                            MaterialTheme.colorScheme.onSurfaceVariant
                        } else {
                            MaterialTheme.colorScheme.onSurface
                        },
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Spacer(modifier = Modifier.height(4.dp))
                MiniRhythmDots(history = status.history)
            }

            // 打钩按钮 - 未完成显示空心圆，已完成显示实心勾
            IconToggleButton(
                checked = isCompleted,
                onCheckedChange = {
                    haptic.performHapticFeedback(HapticFeedbackType.LongPress)
                    onCheckToggle()
                },
            ) {
                Icon(
                    imageVector =
                        if (isCompleted) {
                            Icons.Outlined.CheckCircle
                        } else {
                            Icons.Outlined.RadioButtonUnchecked
                        },
                    contentDescription = if (isCompleted) "取消完成" else "标记完成",
                    tint =
                        if (isCompleted) {
                            MaterialTheme.colorScheme.primary
                        } else {
                            MaterialTheme.colorScheme.onSurfaceVariant
                        },
                    modifier =
                        Modifier
                            .size(28.dp)
                            .scale(checkScale.value),
                )
            }

            // 更多操作菜单
            Box {
                IconButton(onClick = { expanded = true }) {
                    Icon(
                        imageVector = Icons.Default.MoreVert,
                        contentDescription = "更多操作",
                    )
                }
                DropdownMenu(
                    expanded = expanded,
                    onDismissRequest = { expanded = false },
                ) {
                    DropdownMenuItem(
                        text = { Text("编辑") },
                        onClick = {
                            expanded = false
                            onEdit()
                        },
                        leadingIcon = {
                            Icon(Icons.Default.Edit, contentDescription = null)
                        },
                    )
                    DropdownMenuItem(
                        text = { Text("删除") },
                        onClick = {
                            expanded = false
                            onDelete()
                        },
                        leadingIcon = {
                            Icon(Icons.Default.Delete, contentDescription = null)
                        },
                    )
                }
            }
        }
    }
}

/**
 * 添加/编辑自定义打卡项对话框
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun AddCustomCheckDialog(
    item: CustomCheckItem? = null,
    onConfirm: (String, String, String) -> Unit, // name, iconType, iconData
    onDismiss: () -> Unit,
) {
    val context = LocalContext.current

    var name by remember { mutableStateOf(item?.name ?: "") }
    var iconType by remember { mutableStateOf(item?.iconType ?: "emoji") }
    var iconData by remember { mutableStateOf(item?.iconData ?: "✅") }
    var customEmoji by remember { mutableStateOf("") }

    // 图片选择器
    var selectedImageUri by remember { mutableStateOf<Uri?>(null) }
    if (item?.iconType == "image" && selectedImageUri == null) {
        selectedImageUri =
            try {
                item.iconData.toUri()
            } catch (e: Exception) {
                null
            }
    }

    // 图片选择器：OpenDocument 可取得持久读授权，应用重启后图标不再失效；
    // 存量临时授权 URI 不迁移，读取失败照旧回退首字母
    val imagePickerLauncher =
        rememberLauncherForActivityResult(
            contract = ActivityResultContracts.OpenDocument(),
        ) { uri: Uri? ->
            uri?.let {
                try {
                    context.contentResolver.takePersistableUriPermission(
                        it,
                        Intent.FLAG_GRANT_READ_URI_PERMISSION,
                    )
                } catch (e: SecurityException) {
                    // 个别 provider 不发持久授权：本次会话可用，重启后回退首字母
                }
                selectedImageUri = it
                iconType = "image"
                iconData = it.toString()
            }
        }

    // 预设emoji列表
    val presetEmojis =
        listOf(
            "✅",
            "⭐",
            "🎯",
            "💪",
            "📚",
            "🏃",
            "💧",
            "🍎",
            "🧘",
            "💤",
            "📝",
            "🎵",
            "🎨",
            "💊",
            "🥗",
            "🏋️",
            "🚴",
            "🏊",
            "🧹",
            "🌱",
            "☀️",
            "🌙",
            "❤️",
            "🔥",
            "⏰",
            "📱",
            "💻",
            "📖",
            "✏️",
            "🎮",
        )

    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(if (item == null) "添加自定义打卡" else "编辑自定义打卡") },
        text = {
            Column(
                verticalArrangement = Arrangement.spacedBy(16.dp),
            ) {
                // 名称输入
                OutlinedTextField(
                    value = name,
                    onValueChange = { name = it },
                    label = { Text("名称") },
                    placeholder = { Text("例如：喝水、运动、阅读") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                )

                // 图标类型选择
                Text(
                    text = "选择图标类型",
                    style = MaterialTheme.typography.bodyMedium,
                )

                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    FilterChip(
                        selected = iconType == "emoji",
                        onClick = { iconType = "emoji" },
                        label = { Text("Emoji") },
                        modifier = Modifier.weight(1f),
                    )
                    FilterChip(
                        selected = iconType == "image",
                        onClick = { iconType = "image" },
                        label = { Text("图片") },
                        modifier = Modifier.weight(1f),
                    )
                }

                // 根据类型显示不同的选择界面
                if (iconType == "emoji") {
                    // 自定义emoji输入
                    OutlinedTextField(
                        value = customEmoji,
                        onValueChange = {
                            if (it.length <= 2) { // 限制emoji输入长度
                                customEmoji = it
                                if (it.isNotEmpty()) {
                                    iconData = it
                                }
                            }
                        },
                        label = { Text("自定义Emoji") },
                        placeholder = { Text("输入任意emoji") },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth(),
                    )

                    // 预设emoji网格
                    Text(
                        text = "或选择预设图标",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )

                    LazyVerticalGrid(
                        columns = GridCells.Fixed(6),
                        modifier = Modifier.height(120.dp),
                        verticalArrangement = Arrangement.spacedBy(4.dp),
                        horizontalArrangement = Arrangement.spacedBy(4.dp),
                    ) {
                        items(presetEmojis) { emoji ->
                            Box(
                                modifier =
                                    Modifier
                                        .size(40.dp)
                                        .clip(RoundedCornerShape(8.dp))
                                        .background(
                                            if (iconData == emoji && iconType == "emoji") {
                                                MaterialTheme.colorScheme.primaryContainer
                                            } else {
                                                MaterialTheme.colorScheme.surfaceVariant
                                            },
                                        ).clickable {
                                            iconData = emoji
                                            iconType = "emoji"
                                            customEmoji = ""
                                        },
                                contentAlignment = Alignment.Center,
                            ) {
                                Text(
                                    text = emoji,
                                    fontSize = 20.sp,
                                )
                            }
                        }
                    }
                } else {
                    // 图片选择
                    Column(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalAlignment = Alignment.CenterHorizontally,
                    ) {
                        // 显示已选择的图片预览
                        selectedImageUri?.let { uri ->
                            val bitmap by produceState<Bitmap?>(initialValue = null, uri) {
                                value =
                                    withContext(Dispatchers.IO) {
                                        AppIconCache.getCustomCheckIcon(
                                            context = context,
                                            uriString = uri.toString(),
                                            targetPx = PREVIEW_ICON_TARGET_PX,
                                            rounded = false,
                                        )
                                    }
                            }
                            bitmap?.let {
                                Image(
                                    bitmap = it.asImageBitmap(),
                                    contentDescription = "已选图片",
                                    modifier =
                                        Modifier
                                            .size(80.dp)
                                            .clip(RoundedCornerShape(16.dp))
                                            .border(
                                                2.dp,
                                                MaterialTheme.colorScheme.primary,
                                                RoundedCornerShape(16.dp),
                                            ),
                                    contentScale = ContentScale.Crop,
                                )
                            }
                        }

                        Spacer(modifier = Modifier.height(8.dp))

                        OutlinedButton(
                            onClick = { imagePickerLauncher.launch(arrayOf("image/*")) },
                            modifier = Modifier.fillMaxWidth(),
                        ) {
                            Text(if (selectedImageUri != null) "更换图片" else "选择图片")
                        }

                        if (selectedImageUri != null) {
                            TextButton(
                                onClick = {
                                    selectedImageUri = null
                                    iconData = "✅"
                                    iconType = "emoji"
                                },
                            ) {
                                Text("移除图片")
                            }
                        }
                    }
                }
            }
        },
        confirmButton = {
            Button(
                onClick = {
                    if (name.isNotBlank() && iconData.isNotBlank()) {
                        onConfirm(name, iconType, iconData)
                    }
                },
                enabled = name.isNotBlank() && iconData.isNotBlank(),
            ) {
                Text(
                    stringResource(
                        if (item == null) {
                            R.string.custom_check_add_confirm
                        } else {
                            R.string.custom_check_save_changes
                        },
                    ),
                )
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) {
                Text("取消")
            }
        },
    )
}

/**
 * 删除确认对话框
 */
@Composable
fun DeleteConfirmDialog(
    itemName: String,
    onConfirm: () -> Unit,
    onDismiss: () -> Unit,
) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("确认删除") },
        text = { Text("确定要删除「$itemName」吗？") },
        confirmButton = {
            TextButton(onClick = onConfirm) {
                Text("删除", color = MaterialTheme.colorScheme.error)
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) {
                Text("取消")
            }
        },
    )
}
