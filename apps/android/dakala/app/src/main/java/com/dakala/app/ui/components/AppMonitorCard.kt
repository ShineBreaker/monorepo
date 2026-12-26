package com.dakala.app.ui.components

import android.graphics.Bitmap
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Image
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material3.*
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.dakala.app.R
import com.dakala.app.domain.model.AppMonitorStatus
import com.dakala.app.ui.theme.DakalaColors
import com.dakala.app.ui.util.AppIconCache
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/**
 * 应用监控项卡片组件
 *
 * 显示单个应用的监控状态，包括：
 * - 应用图标（已完成则灰度处理）
 * - 应用名称
 * - 今日打开状态
 * - 今日使用时长
 * - 完成进度
 *
 * @param status 应用监控状态
 * @param onAppClick 点击应用时的回调
 * @param onSettingsClick 点击设置按钮时的回调
 * @param modifier 修饰符
 */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun AppMonitorCard(
    status: AppMonitorStatus,
    onAppClick: (String) -> Unit,
    onSettingsClick: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    val context = LocalContext.current
    val isCompleted = status.isCompleted

    // 图标经 AppIconCache 复用并统一做完成态灰度，避免滚动时重复解码
    val displayIcon by produceState<Bitmap?>(
        initialValue = null,
        status.appItem.packageName,
        isCompleted,
    ) {
        value =
            withContext(Dispatchers.IO) {
                AppIconCache.getAppIcon(
                    context = context,
                    packageName = status.appItem.packageName,
                    grayscale = isCompleted,
                )
            }
    }
    val animatedProgress by animateFloatAsState(
        targetValue = status.progress,
        animationSpec = tween(durationMillis = 220),
        label = "appMonitorProgress",
    )
    val statusText =
        when {
            isCompleted -> stringResource(R.string.app_status_achieved, status.todayDurationFormatted)
            status.isOpenedToday ->
                stringResource(
                    R.string.app_status_opened,
                    status.todayDurationFormatted,
                    AppMonitorStatus.formatDuration(status.remainingSeconds),
                )
            else -> stringResource(R.string.app_status_not_opened, status.thresholdFormatted)
        }
    val statusColor =
        when {
            isCompleted -> DakalaColors.success()
            status.isOpenedToday -> MaterialTheme.colorScheme.onSurfaceVariant
            else -> MaterialTheme.colorScheme.error
        }
    val progressColor = if (isCompleted) DakalaColors.success() else MaterialTheme.colorScheme.primary

    Card(
        modifier =
            modifier
                .fillMaxWidth()
                .clickable { onAppClick(status.appItem.packageName) },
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
        border = null,
    ) {
        Row(
            modifier =
                Modifier
                    .fillMaxWidth()
                    .padding(16.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            // 应用图标：固定占位，解码完成前不挤压布局
            Box(modifier = Modifier.size(48.dp)) {
                displayIcon?.let { bitmap ->
                    Image(
                        bitmap = bitmap.asImageBitmap(),
                        contentDescription = status.appItem.appName,
                        modifier =
                            Modifier
                                .fillMaxSize()
                                .clip(RoundedCornerShape(12.dp)),
                    )
                }
            }

            Spacer(modifier = Modifier.width(16.dp))

            // 应用信息
            Column(
                modifier = Modifier.weight(1f),
                verticalArrangement = Arrangement.Center,
            ) {
                Text(
                    text = status.appItem.appName,
                    style = MaterialTheme.typography.titleMedium,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )

                Spacer(modifier = Modifier.height(4.dp))

                // 行动导向状态文案，等宽数字避免刷新跳动
                Text(
                    text = statusText,
                    style = MaterialTheme.typography.bodySmall.copy(fontFeatureSettings = "tnum"),
                    color = statusColor,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )

                Spacer(modifier = Modifier.height(8.dp))

                // 进度条（M3 Expressive 波浪指示器）
                LinearWavyProgressIndicator(
                    progress = { animatedProgress },
                    modifier = Modifier.fillMaxWidth(),
                    color = progressColor,
                    trackColor = MaterialTheme.colorScheme.surfaceContainerHighest,
                )

                Spacer(modifier = Modifier.height(6.dp))

                MiniRhythmDots(history = status.history)
            }

            // 设置按钮：保持 Material 默认可点击热区（48dp）
            IconButton(
                onClick = { onSettingsClick(status.appItem.packageName) },
            ) {
                Icon(
                    imageVector = Icons.Default.Settings,
                    contentDescription = "设置时长",
                    tint = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
    }
}

/**
 * 分组标题组件
 *
 * @param title 标题
 * @param count 数量
 * @param modifier 修饰符
 */
@Composable
fun SectionHeader(
    title: String,
    count: Int,
    modifier: Modifier = Modifier,
) {
    Row(
        modifier =
            modifier
                .fillMaxWidth()
                .padding(vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            text = title,
            style = MaterialTheme.typography.titleMedium,
            color = MaterialTheme.colorScheme.primary,
        )
        Spacer(modifier = Modifier.width(8.dp))
        Badge(
            containerColor = MaterialTheme.colorScheme.primaryContainer,
            contentColor = MaterialTheme.colorScheme.onPrimaryContainer,
        ) {
            Text(
                text = count.toString(),
                style = MaterialTheme.typography.labelMedium,
            )
        }
    }
}
