package com.dakala.app.ui.components

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Check
import androidx.compose.material.icons.rounded.CheckCircle
import androidx.compose.material.icons.rounded.LocalFireDepartment
import androidx.compose.material3.*
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.drawscope.rotate
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import com.dakala.app.R
import com.dakala.app.domain.model.CheckInHistory
import com.dakala.app.domain.model.DailyRhythmSummary
import com.dakala.app.ui.theme.DakalaColors
import kotlin.math.PI
import kotlin.math.cos
import kotlin.math.sin

/** 全清庆祝粒子数量 */
private const val CELEBRATION_PARTICLE_COUNT = 16

/**
 * 每日打卡节奏汇总卡片
 *
 * 顶行展示今日完成数 / 总数与全清连击徽章，中段为平滑波浪进度条，
 * 底段为近 7 天节律条（今日格描边聚焦）。
 *
 * @param summary 每日节奏汇总
 * @param subtitlePrefix 未完成时副标题结尾的 Tab 名称（如「应用打卡」）
 * @param modifier 修饰符
 */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun DailyRhythmSummaryCard(
    summary: DailyRhythmSummary,
    subtitlePrefix: String,
    modifier: Modifier = Modifier,
) {
    val animatedProgress by animateFloatAsState(
        targetValue = summary.progress,
        animationSpec = tween(durationMillis = 220),
        label = "dailyRhythmProgress",
    )
    val progressColor = if (summary.isAllClear) DakalaColors.success() else MaterialTheme.colorScheme.primary

    Card(
        modifier = modifier.fillMaxWidth(),
        shape = RoundedCornerShape(20.dp),
        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainerLow),
        elevation = CardDefaults.cardElevation(defaultElevation = 0.dp),
    ) {
        Column(
            modifier =
                Modifier
                    .fillMaxWidth()
                    .padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.Top,
            ) {
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        text = "${summary.completedToday} / ${summary.totalToday}",
                        style = MaterialTheme.typography.headlineSmall.copy(fontFeatureSettings = "tnum"),
                        color = MaterialTheme.colorScheme.onSurface,
                    )
                    Spacer(modifier = Modifier.height(2.dp))
                    Text(
                        text =
                            if (summary.isAllClear) {
                                stringResource(R.string.daily_rhythm_completed_subtitle)
                            } else {
                                stringResource(
                                    R.string.daily_rhythm_remaining_subtitle,
                                    summary.remainingToday,
                                    subtitlePrefix,
                                )
                            },
                        style = MaterialTheme.typography.labelMedium,
                        color =
                            if (summary.isAllClear) {
                                DakalaColors.success()
                            } else {
                                MaterialTheme.colorScheme.onSurfaceVariant
                            },
                    )
                }

                if (summary.currentAllClearStreak > 0) {
                    Column(horizontalAlignment = Alignment.End) {
                        Surface(
                            color = MaterialTheme.colorScheme.surfaceContainerHigh,
                            shape = RoundedCornerShape(50),
                        ) {
                            Row(
                                modifier = Modifier.padding(horizontal = 10.dp, vertical = 6.dp),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Icon(
                                    imageVector = Icons.Rounded.LocalFireDepartment,
                                    contentDescription = null,
                                    tint = MaterialTheme.colorScheme.primary,
                                    modifier = Modifier.size(16.dp),
                                )
                                Spacer(modifier = Modifier.width(4.dp))
                                Text(
                                    text =
                                        stringResource(
                                            R.string.daily_rhythm_all_clear_streak,
                                            summary.currentAllClearStreak,
                                        ),
                                    style =
                                        MaterialTheme.typography.labelMedium.copy(
                                            fontFeatureSettings = "tnum",
                                        ),
                                    color = MaterialTheme.colorScheme.onSurface,
                                )
                            }
                        }
                        if (summary.bestAllClearStreak > summary.currentAllClearStreak) {
                            Spacer(modifier = Modifier.height(2.dp))
                            Text(
                                text =
                                    stringResource(
                                        R.string.daily_rhythm_best_streak,
                                        summary.bestAllClearStreak,
                                    ),
                                style =
                                    MaterialTheme.typography.labelSmall.copy(
                                        fontFeatureSettings = "tnum",
                                    ),
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                    }
                }
            }

            LinearWavyProgressIndicator(
                progress = { animatedProgress },
                modifier = Modifier.fillMaxWidth(),
                color = progressColor,
                trackColor = MaterialTheme.colorScheme.surfaceContainerHighest,
            )

            if (summary.last7Days.isNotEmpty()) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    summary.last7Days.forEach { cell ->
                        val cellColor =
                            when {
                                cell.completionRatio <= 0f -> MaterialTheme.colorScheme.surfaceContainerHighest
                                cell.completionRatio < 1f -> MaterialTheme.colorScheme.primaryContainer
                                else -> DakalaColors.success()
                            }
                        val cellShape = RoundedCornerShape(8.dp)
                        Column(
                            modifier = Modifier.weight(1f),
                            horizontalAlignment = Alignment.CenterHorizontally,
                        ) {
                            Box(
                                modifier =
                                    Modifier
                                        .fillMaxWidth()
                                        .height(24.dp)
                                        .clip(cellShape)
                                        .background(cellColor)
                                        .then(
                                            if (cell.isToday) {
                                                Modifier.border(
                                                    1.5.dp,
                                                    MaterialTheme.colorScheme.primary,
                                                    cellShape,
                                                )
                                            } else {
                                                Modifier
                                            },
                                        ),
                                contentAlignment = Alignment.Center,
                            ) {
                                if (cell.completionRatio >= 1f) {
                                    Icon(
                                        imageVector = Icons.Rounded.Check,
                                        contentDescription = null,
                                        tint = DakalaColors.successContainer(),
                                        modifier = Modifier.size(12.dp),
                                    )
                                }
                            }
                            Spacer(modifier = Modifier.height(4.dp))
                            Text(
                                text = cell.dayOfWeekShort,
                                style = MaterialTheme.typography.labelSmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                    }
                }
            }
        }
    }
}

/**
 * 卡片内嵌微节律条
 *
 * 7 个 8dp 小方块展示近 7 天打卡情况，连击大于 0 时在右侧显示「连打 X 天」。
 *
 * @param history 连续打卡历史
 * @param modifier 修饰符
 */
@Composable
fun MiniRhythmDots(
    history: CheckInHistory,
    modifier: Modifier = Modifier,
) {
    Row(modifier = modifier, verticalAlignment = Alignment.CenterVertically) {
        Row(horizontalArrangement = Arrangement.spacedBy(3.dp)) {
            history.last7Days.forEach { completed ->
                Box(
                    modifier =
                        Modifier
                            .size(8.dp)
                            .clip(RoundedCornerShape(2.dp))
                            .background(
                                if (completed) {
                                    DakalaColors.success()
                                } else {
                                    MaterialTheme.colorScheme.surfaceContainerHighest
                                },
                            ),
                )
            }
        }
        if (history.currentStreak > 0) {
            Spacer(modifier = Modifier.width(8.dp))
            Text(
                text = stringResource(R.string.rhythm_streak_days, history.currentStreak),
                style = MaterialTheme.typography.labelMedium.copy(fontFeatureSettings = "tnum"),
                color = MaterialTheme.colorScheme.primary,
            )
        }
    }
}

/**
 * 今日全清庆祝横幅
 *
 * 列表非空且未完成数为 0 时展示；[celebrationKey] 变化时播放一次 700ms 的
 * 克制粒子爆发（16 枚主题色几何微粒），结束即清零，绝不循环。
 *
 * @param streak 当前连续全清天数
 * @param celebrationKey 庆祝触发键；仅当其大于 0 且发生变化时播放粒子动画
 * @param modifier 修饰符
 */
@Composable
fun AllClearCelebrationBanner(
    streak: Int,
    celebrationKey: Int,
    modifier: Modifier = Modifier,
) {
    val progress = remember { Animatable(0f) }
    LaunchedEffect(celebrationKey) {
        if (celebrationKey > 0) {
            progress.snapTo(0f)
            try {
                progress.animateTo(
                    targetValue = 1f,
                    animationSpec = tween(durationMillis = 700, easing = FastOutSlowInEasing),
                )
            } finally {
                progress.snapTo(0f)
            }
        }
    }
    val bannerColor = DakalaColors.successContainer()
    val contentColor = DakalaColors.onSuccessContainer()
    val particleColors =
        listOf(
            MaterialTheme.colorScheme.primary,
            DakalaColors.success(),
            MaterialTheme.colorScheme.tertiary,
            MaterialTheme.colorScheme.secondary,
        )

    Box(modifier = modifier.fillMaxWidth()) {
        Surface(
            color = bannerColor,
            shape = RoundedCornerShape(16.dp),
        ) {
            Row(
                modifier =
                    Modifier
                        .fillMaxWidth()
                        .padding(16.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Icon(
                    imageVector = Icons.Rounded.CheckCircle,
                    contentDescription = null,
                    tint = contentColor,
                    modifier = Modifier.size(24.dp),
                )
                Spacer(modifier = Modifier.width(12.dp))
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        text = stringResource(R.string.all_clear_banner_title),
                        style = MaterialTheme.typography.titleSmall,
                        color = contentColor,
                    )
                    Spacer(modifier = Modifier.height(2.dp))
                    Text(
                        text =
                            if (streak > 0) {
                                stringResource(R.string.all_clear_banner_subtitle_streak, streak)
                            } else {
                                stringResource(R.string.all_clear_banner_subtitle_single)
                            },
                        style = MaterialTheme.typography.bodySmall,
                        color = contentColor,
                    )
                }
            }
        }
        Canvas(modifier = Modifier.matchParentSize()) {
            val p = progress.value
            if (p <= 0f) return@Canvas
            val center = Offset(size.width / 2f, size.height / 2f)
            val maxRadius = size.height * 0.85f
            val alpha = (1f - p).coerceIn(0f, 1f)
            val particleRadius = 2.5.dp.toPx() * (1f - p * 0.4f)
            repeat(CELEBRATION_PARTICLE_COUNT) { index ->
                val angle = (index.toFloat() / CELEBRATION_PARTICLE_COUNT) * 2f * PI.toFloat()
                val distance = maxRadius * (0.35f + 0.65f * p)
                val x = center.x + cos(angle) * distance
                val y = center.y + sin(angle) * distance
                val color = particleColors[index % particleColors.size].copy(alpha = alpha)
                if (index % 2 == 0) {
                    drawCircle(color = color, radius = particleRadius, center = Offset(x, y))
                } else {
                    rotate(degrees = index * 15f + p * 90f, pivot = Offset(x, y)) {
                        drawRect(
                            color = color,
                            topLeft = Offset(x - particleRadius, y - particleRadius),
                            size = Size(particleRadius * 2, particleRadius * 2),
                        )
                    }
                }
            }
        }
    }
}

/**
 * 建设性空态
 *
 * 圆形实心容器包裹矢量图标，辅以标题、一句说明与唯一主操作按钮。
 *
 * @param icon 矢量图标
 * @param title 空态标题
 * @param description 一句说明
 * @param actionLabel 主操作按钮文案；与 [onAction] 均为非空时展示
 * @param onAction 主操作回调
 * @param modifier 修饰符
 */
@Composable
fun ConstructiveEmptyState(
    icon: ImageVector,
    title: String,
    description: String,
    actionLabel: String? = null,
    onAction: (() -> Unit)? = null,
    modifier: Modifier = Modifier,
) {
    Column(
        modifier =
            modifier
                .fillMaxWidth()
                .padding(32.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center,
    ) {
        Box(
            modifier =
                Modifier
                    .size(72.dp)
                    .clip(CircleShape)
                    .background(MaterialTheme.colorScheme.surfaceContainerHigh),
            contentAlignment = Alignment.Center,
        ) {
            Icon(
                imageVector = icon,
                contentDescription = null,
                tint = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.size(32.dp),
            )
        }
        Spacer(modifier = Modifier.height(16.dp))
        Text(
            text = title,
            style = MaterialTheme.typography.titleMedium,
            color = MaterialTheme.colorScheme.onSurface,
            textAlign = TextAlign.Center,
        )
        Spacer(modifier = Modifier.height(8.dp))
        Text(
            text = description,
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            textAlign = TextAlign.Center,
        )
        if (actionLabel != null && onAction != null) {
            Spacer(modifier = Modifier.height(20.dp))
            Button(onClick = onAction) {
                Text(actionLabel)
            }
        }
    }
}
