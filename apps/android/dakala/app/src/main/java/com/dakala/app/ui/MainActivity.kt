package com.dakala.app.ui

import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Apps
import androidx.compose.material.icons.filled.Checklist
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material3.*
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.hilt.lifecycle.viewmodel.compose.hiltViewModel
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.dakala.app.R
import com.dakala.app.data.local.entity.CustomCheckItem
import com.dakala.app.data.org.OrgNote
import com.dakala.app.data.org.TodoUrgency
import com.dakala.app.data.org.urgency
import com.dakala.app.domain.model.DayResetTime
import com.dakala.app.ui.components.*
import com.dakala.app.ui.theme.DakalaColors
import com.dakala.app.ui.theme.DakalaTheme
import com.dakala.app.ui.util.PermissionHelper
import com.dakala.app.ui.viewmodel.MainViewModel
import com.dakala.app.ui.viewmodel.TodoUiState
import com.dakala.app.ui.viewmodel.TodoViewModel
import dagger.hilt.android.AndroidEntryPoint
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/**
 * 主Activity
 *
 * 应用的主界面，显示被监控应用的打卡状态和自定义打卡项。
 *
 * 主要功能：
 * 1. 显示已选应用列表，分为"未完成"和"已完成"两个区域
 * 2. 显示自定义打卡项列表
 * 3. 提供设置监控应用的入口
 * 4. 提供设置通知时间的入口
 * 5. 刷新应用使用统计
 *
 * 权限处理：
 * - 启动时检查PACKAGE_USAGE_STATS权限
 * - 未授权时引导用户到系统设置开启
 */
@AndroidEntryPoint
class MainActivity : ComponentActivity() {
    companion object {
        const val EXTRA_INITIAL_TAB = "extra_initial_tab"
        const val EXTRA_QUICK_ACTION = "extra_quick_action"
        const val QUICK_ACTION_ADD_TODO = "add_todo"
        const val QUICK_ACTION_ADD_CUSTOM = "add_custom"
    }

    private var initialTab by mutableStateOf<Int?>(null)
    private var quickAction by mutableStateOf<String?>(null)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (savedInstanceState == null) {
            consumeIntent(intent)
        }
        enableEdgeToEdge()

        setContent {
            DakalaTheme {
                MainScreen(
                    onNavigateToAppSelection = {
                        startActivity(Intent(this, AppSelectionActivity::class.java))
                    },
                    initialTab = initialTab,
                    quickAction = quickAction,
                    onInitialTabConsumed = { initialTab = null },
                    onQuickActionConsumed = { quickAction = null },
                )
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        consumeIntent(intent)
    }

    private fun consumeIntent(intent: Intent) {
        val tabIndex = intent.getIntExtra(EXTRA_INITIAL_TAB, -1)
        if (tabIndex in CheckTab.entries.indices) {
            initialTab = tabIndex
        }
        val action = intent.getStringExtra(EXTRA_QUICK_ACTION)
        if (action == QUICK_ACTION_ADD_TODO || action == QUICK_ACTION_ADD_CUSTOM) {
            quickAction = action
        }
    }
}

/**
 * Tab 类型枚举
 */
enum class CheckTab(
    val title: String,
) {
    APP_CHECK("应用打卡"),
    CUSTOM_CHECK("自定义打卡"),
    ORG_TODO("待办"),
}

/**
 * 主界面Composable
 *
 * @param onNavigateToAppSelection 导航到应用选择界面的回调
 * @param viewModel MainViewModel
 */
@OptIn(ExperimentalMaterial3Api::class, ExperimentalMaterial3ExpressiveApi::class)
@Composable
fun MainScreen(
    onNavigateToAppSelection: () -> Unit,
    initialTab: Int? = null,
    quickAction: String? = null,
    onInitialTabConsumed: () -> Unit = {},
    onQuickActionConsumed: () -> Unit = {},
    viewModel: MainViewModel = hiltViewModel(),
    todoViewModel: TodoViewModel = hiltViewModel(),
) {
    val context = LocalContext.current
    val monitorStatusGroup by viewModel.monitorStatusGroup.collectAsStateWithLifecycle()
    val customCheckStatusGroup by viewModel.customCheckStatusGroup.collectAsStateWithLifecycle()
    val isLoading by viewModel.isLoading.collectAsStateWithLifecycle()
    val todoUiState by todoViewModel.uiState.collectAsStateWithLifecycle()
    val todoFilter by todoViewModel.filter.collectAsStateWithLifecycle()
    val todoSelectedTag by todoViewModel.selectedTag.collectAsStateWithLifecycle()
    val todoSearchQuery by todoViewModel.searchQuery.collectAsStateWithLifecycle()
    val existingTodoTags =
        remember(todoUiState) {
            (todoUiState as? TodoUiState.Ready)
                ?.notes
                ?.flatMap { it.tags }
                ?.distinct()
                ?.sorted()
                ?: emptyList()
        }
    val defaultResetTime by viewModel.defaultResetTime.collectAsStateWithLifecycle()
    val appRhythmSummary by viewModel.appRhythmSummary.collectAsStateWithLifecycle()
    val customRhythmSummary by viewModel.customRhythmSummary.collectAsStateWithLifecycle()
    val todoRefreshing by todoViewModel.isRefreshing.collectAsStateWithLifecycle()

    // 当前选中的Tab
    var selectedTab by remember { mutableStateOf(CheckTab.APP_CHECK) }
    val currentTab by rememberUpdatedState(selectedTab)

    // 乐观撤销 Snackbar 与全清庆祝状态
    val haptic = LocalHapticFeedback.current
    val snackbarHostState = remember { SnackbarHostState() }
    val scope = rememberCoroutineScope()
    val undoLabel = stringResource(R.string.undo)
    var appCelebrationKey by remember { mutableStateOf(0) }
    var customCelebrationKey by remember { mutableStateOf(0) }
    var lastAppIncomplete by remember { mutableStateOf<Int?>(null) }
    var lastCustomIncomplete by remember { mutableStateOf<Int?>(null) }

    // 权限检查状态
    var hasPermission by remember { mutableStateOf(false) }

    // 应用打卡设置对话框状态（包名 + 正在编辑的子项）
    var settingsAppPackage by remember { mutableStateOf<String?>(null) }
    var showDurationDialog by remember { mutableStateOf(false) }
    var showResetDialog by remember { mutableStateOf(false) }

    // 自定义打卡对话框状态
    var showAddCustomCheckDialog by remember { mutableStateOf(false) }
    var editingItem by remember { mutableStateOf<CustomCheckItem?>(null) }
    var showDeleteConfirmDialog by remember { mutableStateOf(false) }
    var deletingItem by remember { mutableStateOf<CustomCheckItem?>(null) }

    // 待办对话框状态
    var showAddTodoDialog by remember { mutableStateOf(false) }
    var editingTodo by remember { mutableStateOf<OrgNote?>(null) }
    var deletingTodo by remember { mutableStateOf<OrgNote?>(null) }

    // 小部件标题/空态直达对应 Tab；消费后清空一次性参数
    LaunchedEffect(initialTab) {
        val tabIndex = initialTab ?: return@LaunchedEffect
        CheckTab.entries.getOrNull(tabIndex)?.let { selectedTab = it }
        onInitialTabConsumed()
    }

    // 小部件快捷新建：待办需等文件状态就绪后再弹全量编辑器
    LaunchedEffect(quickAction, todoUiState) {
        when (quickAction) {
            MainActivity.QUICK_ACTION_ADD_CUSTOM -> {
                selectedTab = CheckTab.CUSTOM_CHECK
                showAddCustomCheckDialog = true
                onQuickActionConsumed()
            }
            MainActivity.QUICK_ACTION_ADD_TODO -> {
                selectedTab = CheckTab.ORG_TODO
                when (todoUiState) {
                    is TodoUiState.Ready -> {
                        showAddTodoDialog = true
                        onQuickActionConsumed()
                    }
                    TodoUiState.NoFile,
                    is TodoUiState.Error,
                    -> onQuickActionConsumed()
                    TodoUiState.Loading -> Unit
                }
            }
        }
    }

    // Org 文件选择器
    val openOrgLauncher =
        rememberLauncherForActivityResult(
            contract = ActivityResultContracts.OpenDocument(),
        ) { uri ->
            uri?.let { todoViewModel.setOrgFile(it) }
        }

    // Org 文件新建器
    val createOrgLauncher =
        rememberLauncherForActivityResult(
            contract = ActivityResultContracts.CreateDocument("text/plain"),
        ) { uri ->
            uri?.let { todoViewModel.setOrgFile(it) }
        }

    val pickOrgFile: () -> Unit = { openOrgLauncher.launch(arrayOf("*/*")) }
    val createOrgFile: () -> Unit = { createOrgLauncher.launch("todo.org") }

    // 权限请求启动器
    val permissionLauncher =
        rememberLauncherForActivityResult(
            contract = ActivityResultContracts.StartActivityForResult(),
        ) {
            // 从设置返回后重新检查权限
            hasPermission = PermissionHelper.checkUsageStatsPermission(context)
            if (hasPermission) {
                viewModel.refreshUsageStats()
            }
        }

    // 初始化时检查权限
    LaunchedEffect(Unit) {
        hasPermission = PermissionHelper.checkUsageStatsPermission(context)
        if (!hasPermission) {
            PermissionHelper.showPermissionGuide(context)
            permissionLauncher.launch(
                Intent(android.provider.Settings.ACTION_USAGE_ACCESS_SETTINGS),
            )
        }
    }

    // 检测日期变更（跨天后自动刷新数据），同时刷新待办（捕获外部修改）
    LifecycleResumeEffect(Unit) {
        viewModel.checkDateAndRefresh()
        // 未停留在待办页时不读 SAF 文件；切到待办页的 LaunchedEffect 会负责首次加载
        if (currentTab == CheckTab.ORG_TODO) {
            todoViewModel.refresh()
        }
        onPauseOrDispose { }
    }

    // 切换到待办 Tab 时刷新文件内容
    LaunchedEffect(selectedTab) {
        if (selectedTab == CheckTab.ORG_TODO) {
            todoViewModel.refresh()
        }
    }

    // 应用打卡 / 自定义打卡从「有未完成」变为「全清」的瞬间触发庆祝（首次打开即全清不播）
    LaunchedEffect(monitorStatusGroup) {
        val current = monitorStatusGroup.incomplete.size
        val previous = lastAppIncomplete
        if (previous != null && previous > 0 && current == 0 && !monitorStatusGroup.isEmpty) {
            appCelebrationKey++
            haptic.performHapticFeedback(HapticFeedbackType.LongPress)
        }
        lastAppIncomplete = current
    }
    LaunchedEffect(customCheckStatusGroup) {
        val current = customCheckStatusGroup.incomplete.size
        val previous = lastCustomIncomplete
        if (previous != null && previous > 0 && current == 0 && !customCheckStatusGroup.isEmpty) {
            customCelebrationKey++
            haptic.performHapticFeedback(HapticFeedbackType.LongPress)
        }
        lastCustomIncomplete = current
    }

    // 庆祝动画只播一次：动画结束后将触发键归零，滚动或切 Tab 返回不重播
    LaunchedEffect(appCelebrationKey) {
        if (appCelebrationKey > 0) {
            delay(800)
            appCelebrationKey = 0
        }
    }
    LaunchedEffect(customCelebrationKey) {
        if (customCelebrationKey > 0) {
            delay(800)
            customCelebrationKey = 0
        }
    }

    // 乐观撤销：新 Snackbar 展示前先关掉旧的，防止连续操作堆积
    val showUndoSnackbar: (String, () -> Unit) -> Unit = { message, onUndo ->
        snackbarHostState.currentSnackbarData?.dismiss()
        scope.launch {
            val result =
                snackbarHostState.showSnackbar(
                    message = message,
                    actionLabel = undoLabel,
                    duration = SnackbarDuration.Long,
                )
            if (result == SnackbarResult.ActionPerformed) onUndo()
        }
    }

    Scaffold(
        snackbarHost = { SnackbarHost(snackbarHostState) },
        topBar = {
            Column {
                TopAppBar(
                    title = {
                        Text(stringResource(R.string.app_name))
                    },
                    actions = {
                        // 刷新按钮
                        IconButton(
                            onClick = {
                                when (selectedTab) {
                                    CheckTab.APP_CHECK,
                                    CheckTab.CUSTOM_CHECK,
                                    -> viewModel.refreshUsageStats()
                                    CheckTab.ORG_TODO -> todoViewModel.refresh()
                                }
                            },
                        ) {
                            Icon(
                                imageVector = Icons.Default.Refresh,
                                contentDescription = "刷新",
                            )
                        }
                        // 设置页入口
                        IconButton(
                            onClick = {
                                context.startActivity(Intent(context, SettingsActivity::class.java))
                            },
                        ) {
                            Icon(
                                imageVector = Icons.Default.Settings,
                                contentDescription = "设置",
                            )
                        }
                    },
                    colors =
                        TopAppBarDefaults.topAppBarColors(
                            containerColor = MaterialTheme.colorScheme.background,
                        ),
                )
                // Tab Row（M3 Expressive 主 Tab 行）
                PrimaryTabRow(
                    selectedTabIndex = selectedTab.ordinal,
                    containerColor = MaterialTheme.colorScheme.background,
                    contentColor = MaterialTheme.colorScheme.primary,
                ) {
                    val todoIncompleteCount =
                        (todoUiState as? TodoUiState.Ready)?.notes?.count { !it.isDone } ?: 0
                    val badgeCounts =
                        mapOf(
                            CheckTab.APP_CHECK to monitorStatusGroup.incomplete.size,
                            CheckTab.CUSTOM_CHECK to customCheckStatusGroup.incomplete.size,
                            CheckTab.ORG_TODO to todoIncompleteCount,
                        )
                    CheckTab.entries.forEach { tab ->
                        val incompleteCount = badgeCounts[tab] ?: 0
                        Tab(
                            selected = selectedTab == tab,
                            onClick = { selectedTab = tab },
                            text = {
                                Row(verticalAlignment = Alignment.CenterVertically) {
                                    Text(tab.title)
                                    if (incompleteCount > 0) {
                                        Spacer(modifier = Modifier.width(4.dp))
                                        Badge {
                                            Text(
                                                text = incompleteCount.toString(),
                                                style =
                                                    MaterialTheme.typography.labelSmall.copy(
                                                        fontFeatureSettings = "tnum",
                                                    ),
                                            )
                                        }
                                    }
                                }
                            },
                        )
                    }
                }
            }
        },
        floatingActionButton = {
            ExtendedFloatingActionButton(
                onClick = {
                    when (selectedTab) {
                        CheckTab.APP_CHECK -> onNavigateToAppSelection()
                        CheckTab.CUSTOM_CHECK -> showAddCustomCheckDialog = true
                        CheckTab.ORG_TODO -> {
                            if (todoUiState is TodoUiState.Ready) {
                                showAddTodoDialog = true
                            } else {
                                pickOrgFile()
                            }
                        }
                    }
                },
                icon = { Icon(Icons.Default.Add, contentDescription = null) },
                text = {
                    Text(
                        when (selectedTab) {
                            CheckTab.APP_CHECK -> stringResource(R.string.settings_monitor_apps)
                            CheckTab.CUSTOM_CHECK -> stringResource(R.string.add_custom_check)
                            CheckTab.ORG_TODO -> {
                                if (todoUiState is TodoUiState.Ready) {
                                    stringResource(R.string.todo_add)
                                } else {
                                    stringResource(R.string.todo_pick_file)
                                }
                            }
                        },
                    )
                },
                containerColor = MaterialTheme.colorScheme.primary,
                contentColor = MaterialTheme.colorScheme.onPrimary,
            )
        },
    ) { paddingValues ->
        Box(
            modifier =
                Modifier
                    .fillMaxSize()
                    .padding(paddingValues),
        ) {
            when (selectedTab) {
                CheckTab.APP_CHECK -> {
                    val appSubtitlePrefix = stringResource(R.string.tab_app_check)
                    PullToRefreshBox(
                        isRefreshing = isLoading && !monitorStatusGroup.isEmpty,
                        onRefresh = { viewModel.refreshUsageStats() },
                        modifier = Modifier.fillMaxSize(),
                    ) {
                        when {
                            isLoading && monitorStatusGroup.isEmpty -> {
                                LoadingIndicator(
                                    modifier = Modifier.align(Alignment.Center),
                                )
                            }
                            monitorStatusGroup.isEmpty -> {
                                LazyColumn(modifier = Modifier.fillMaxSize()) {
                                    item {
                                        ConstructiveEmptyState(
                                            icon = Icons.Default.Apps,
                                            title = stringResource(R.string.empty_apps_title),
                                            description = stringResource(R.string.empty_apps_description),
                                            actionLabel = stringResource(R.string.empty_apps_action),
                                            onAction = onNavigateToAppSelection,
                                            modifier = Modifier.fillParentMaxSize(),
                                        )
                                    }
                                }
                            }
                            else -> {
                                LazyColumn(
                                    modifier = Modifier.fillMaxSize(),
                                    contentPadding =
                                        PaddingValues(
                                            start = 16.dp,
                                            end = 16.dp,
                                            top = 12.dp,
                                            bottom = 88.dp,
                                        ),
                                    verticalArrangement = Arrangement.spacedBy(8.dp),
                                ) {
                                    if (appRhythmSummary.isAllClear) {
                                        item(key = "app_all_clear") {
                                            AllClearCelebrationBanner(
                                                streak = appRhythmSummary.currentAllClearStreak,
                                                celebrationKey = appCelebrationKey,
                                            )
                                        }
                                    }
                                    if (appRhythmSummary.totalToday > 0) {
                                        item(key = "app_rhythm_summary") {
                                            DailyRhythmSummaryCard(
                                                summary = appRhythmSummary,
                                                subtitlePrefix = appSubtitlePrefix,
                                            )
                                        }
                                    }
                                    // 未完成区域
                                    if (monitorStatusGroup.hasIncomplete) {
                                        item(key = "app_incomplete_header") {
                                            SectionHeader(
                                                title = stringResource(R.string.incomplete_section),
                                                count = monitorStatusGroup.incomplete.size,
                                            )
                                        }
                                        items(
                                            items = monitorStatusGroup.incomplete,
                                            key = { it.appItem.packageName },
                                        ) { status ->
                                            AppMonitorCard(
                                                status = status,
                                                onAppClick = { packageName ->
                                                    openApp(context, packageName)
                                                },
                                                onSettingsClick = { packageName ->
                                                    settingsAppPackage = packageName
                                                },
                                                modifier = Modifier.animateItem(),
                                            )
                                        }
                                    }

                                    // 已完成区域
                                    if (monitorStatusGroup.hasCompleted) {
                                        item(key = "app_completed_header") {
                                            Spacer(modifier = Modifier.height(16.dp))
                                            SectionHeader(
                                                title = stringResource(R.string.completed_section),
                                                count = monitorStatusGroup.completed.size,
                                            )
                                        }
                                        items(
                                            items = monitorStatusGroup.completed,
                                            key = { it.appItem.packageName },
                                        ) { status ->
                                            AppMonitorCard(
                                                status = status,
                                                onAppClick = { packageName ->
                                                    openApp(context, packageName)
                                                },
                                                onSettingsClick = { packageName ->
                                                    settingsAppPackage = packageName
                                                },
                                                modifier = Modifier.animateItem(),
                                            )
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                CheckTab.CUSTOM_CHECK -> {
                    PullToRefreshBox(
                        isRefreshing = isLoading && !customCheckStatusGroup.isEmpty,
                        onRefresh = { viewModel.refreshUsageStats() },
                        modifier = Modifier.fillMaxSize(),
                    ) {
                        CustomCheckList(
                            statusGroup = customCheckStatusGroup,
                            summary = customRhythmSummary,
                            celebrationKey = customCelebrationKey,
                            onCheckToggle = { itemId, isCompleted ->
                                val itemName =
                                    (
                                        customCheckStatusGroup.incomplete +
                                            customCheckStatusGroup.completed
                                    ).find { it.item.id == itemId }
                                        ?.item
                                        ?.name
                                        .orEmpty()
                                viewModel.toggleCustomCheckStatus(itemId, isCompleted)
                                val message =
                                    context.getString(
                                        if (isCompleted) {
                                            R.string.snackbar_custom_checked
                                        } else {
                                            R.string.snackbar_custom_unchecked
                                        },
                                        itemName,
                                    )
                                showUndoSnackbar(message) {
                                    viewModel.toggleCustomCheckStatus(itemId, !isCompleted)
                                }
                            },
                            onEdit = { item ->
                                editingItem = item
                            },
                            onDelete = { itemId ->
                                deletingItem =
                                    (
                                        customCheckStatusGroup.incomplete +
                                            customCheckStatusGroup.completed
                                    ).find { it.item.id == itemId }
                                        ?.item
                                showDeleteConfirmDialog = true
                            },
                            onAddClick = { showAddCustomCheckDialog = true },
                            modifier = Modifier.fillMaxSize(),
                        )
                    }
                }
                CheckTab.ORG_TODO -> {
                    PullToRefreshBox(
                        isRefreshing = todoRefreshing && todoUiState is TodoUiState.Ready,
                        onRefresh = { todoViewModel.refresh() },
                        modifier = Modifier.fillMaxSize(),
                    ) {
                        when (val state = todoUiState) {
                            TodoUiState.Loading -> {
                                LoadingIndicator(
                                    modifier = Modifier.align(Alignment.Center),
                                )
                            }
                            TodoUiState.NoFile -> {
                                TodoNoFileState(
                                    onPickFile = pickOrgFile,
                                    onCreateFile = createOrgFile,
                                    modifier = Modifier.align(Alignment.Center),
                                )
                            }
                            is TodoUiState.Error -> {
                                TodoErrorState(
                                    message = state.message,
                                    showPickFile = state.permissionError,
                                    onPickFile = pickOrgFile,
                                    modifier = Modifier.align(Alignment.Center),
                                )
                            }
                            is TodoUiState.Ready -> {
                                if (state.notes.isEmpty()) {
                                    LazyColumn(modifier = Modifier.fillMaxSize()) {
                                        item {
                                            ConstructiveEmptyState(
                                                icon = Icons.Default.Checklist,
                                                title = stringResource(R.string.todo_empty),
                                                description =
                                                    stringResource(R.string.empty_todo_description),
                                                actionLabel = stringResource(R.string.todo_create),
                                                onAction = { showAddTodoDialog = true },
                                                modifier = Modifier.fillParentMaxSize(),
                                            )
                                        }
                                    }
                                } else {
                                    Column(modifier = Modifier.fillMaxSize()) {
                                        TodoProgressSummary(
                                            notes = state.notes,
                                            modifier =
                                                Modifier.padding(
                                                    start = 16.dp,
                                                    end = 16.dp,
                                                    top = 12.dp,
                                                ),
                                        )
                                        TodoList(
                                            notes = state.notes,
                                            filter = todoFilter,
                                            selectedTag = todoSelectedTag,
                                            searchQuery = todoSearchQuery,
                                            onFilterChange = todoViewModel::setFilter,
                                            onTagChange = todoViewModel::setSelectedTag,
                                            onSearchQueryChange = todoViewModel::setSearchQuery,
                                            onClearFilters = todoViewModel::clearFilters,
                                            onToggle = { note ->
                                                val nowDone = !note.isDone
                                                val title =
                                                    note.title.ifEmpty {
                                                        context.getString(R.string.todo_untitled)
                                                    }
                                                todoViewModel.toggleNote(note)
                                                val message =
                                                    context.getString(
                                                        if (nowDone) {
                                                            R.string.snackbar_todo_done
                                                        } else {
                                                            R.string.snackbar_todo_undone
                                                        },
                                                        title,
                                                    )
                                                showUndoSnackbar(message) {
                                                    todoViewModel.undoToggleAtLine(note.lineIndex)
                                                }
                                            },
                                            onEdit = { note -> editingTodo = note },
                                            modifier =
                                                Modifier
                                                    .fillMaxWidth()
                                                    .weight(1f),
                                        )
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // 应用打卡设置：按包名实时解析状态，阈值/重置改动后立即反映新值
    val settingsStatus =
        settingsAppPackage?.let { packageName ->
            (monitorStatusGroup.incomplete + monitorStatusGroup.completed)
                .find { it.appItem.packageName == packageName }
        }

    if (settingsStatus != null && !showDurationDialog && !showResetDialog) {
        val appItem = settingsStatus.appItem
        AppCheckSettingsDialog(
            appName = appItem.appName,
            durationLabel = settingsStatus.thresholdFormatted,
            resetLabel =
                appItem.resetTimeMinutes?.let { DayResetTime.ofMinutes(it).format() }
                    ?: stringResource(R.string.reset_time_follow_global, defaultResetTime.format()),
            onEditDuration = { showDurationDialog = true },
            onEditReset = { showResetDialog = true },
            onDismiss = { settingsAppPackage = null },
        )
    }

    // 目标时长滚轮对话框
    if (showDurationDialog && settingsStatus != null) {
        DurationThresholdDialog(
            currentThreshold = settingsStatus.appItem.durationThreshold,
            onThresholdSelected = { seconds ->
                viewModel.updateDurationThreshold(
                    settingsStatus.appItem.packageName,
                    seconds,
                )
                showDurationDialog = false
            },
            onDismiss = { showDurationDialog = false },
        )
    }

    // 重置时间滚轮对话框
    if (showResetDialog && settingsStatus != null) {
        ResetTimeDialog(
            currentMinutes = settingsStatus.appItem.resetTimeMinutes,
            followGlobalLabel =
                stringResource(
                    R.string.reset_time_follow_global,
                    defaultResetTime.format(),
                ),
            showFollowOption = true,
            onSelected = { minutes ->
                viewModel.updateResetTime(
                    settingsStatus.appItem.packageName,
                    minutes?.let { DayResetTime.ofMinutes(it) },
                )
                showResetDialog = false
            },
            onDismiss = { showResetDialog = false },
        )
    }

    // 添加自定义打卡对话框
    if (showAddCustomCheckDialog) {
        AddCustomCheckDialog(
            onConfirm = { name, iconType, iconData ->
                viewModel.addCustomCheckItem(name, iconType, iconData)
                showAddCustomCheckDialog = false
            },
            onDismiss = { showAddCustomCheckDialog = false },
        )
    }

    // 编辑自定义打卡对话框
    if (editingItem != null) {
        AddCustomCheckDialog(
            item = editingItem,
            onConfirm = { name, iconType, iconData ->
                viewModel.updateCustomCheckItem(
                    editingItem!!.copy(name = name, iconType = iconType, iconData = iconData),
                )
                editingItem = null
            },
            onDismiss = { editingItem = null },
        )
    }

    // 添加待办对话框
    if (showAddTodoDialog) {
        val readyState = todoUiState as? TodoUiState.Ready
        TodoEditorDialog(
            allStates = readyState?.states?.allKeywords ?: listOf("TODO", "DONE"),
            defaultState = readyState?.states?.defaultTodo ?: "TODO",
            existingTags = existingTodoTags,
            onConfirm = { title, state, priority, tags, scheduled, deadline ->
                todoViewModel.addTodo(title, state, priority, tags, scheduled, deadline)
                showAddTodoDialog = false
            },
            onDismiss = { showAddTodoDialog = false },
        )
    }

    // 编辑待办对话框（点卡片进入；删除在其中触发二次确认）
    editingTodo?.let { note ->
        val readyState = todoUiState as? TodoUiState.Ready
        TodoEditorDialog(
            note = note,
            allStates = readyState?.states?.allKeywords ?: listOf("TODO", "DONE"),
            defaultState = readyState?.states?.defaultTodo ?: "TODO",
            existingTags = existingTodoTags,
            onConfirm = { title, state, priority, tags, scheduled, deadline ->
                todoViewModel.updateTodo(note, title, state, priority, tags, scheduled, deadline)
                editingTodo = null
            },
            onDelete = {
                deletingTodo = note
                editingTodo = null
            },
            onDismiss = { editingTodo = null },
        )
    }

    // 删除待办确认对话框
    deletingTodo?.let { note ->
        DeleteTodoDialog(
            note = note,
            onConfirm = {
                todoViewModel.deleteTodo(note)
                deletingTodo = null
            },
            onDismiss = { deletingTodo = null },
        )
    }

    // 删除确认对话框
    if (showDeleteConfirmDialog && deletingItem != null) {
        DeleteConfirmDialog(
            itemName = deletingItem!!.name,
            onConfirm = {
                viewModel.deleteCustomCheckItem(deletingItem!!.id)
                showDeleteConfirmDialog = false
                deletingItem = null
            },
            onDismiss = {
                showDeleteConfirmDialog = false
                deletingItem = null
            },
        )
    }
}

/**
 * 打开指定应用
 *
 * @param context 上下文
 * @param packageName 应用包名
 */
private fun openApp(
    context: android.content.Context,
    packageName: String,
) {
    try {
        val intent = context.packageManager.getLaunchIntentForPackage(packageName)
        if (intent != null) {
            context.startActivity(intent)
        }
    } catch (_: Exception) {
        // 应用无法打开
    }
}

/**
 * 今日待办轻量进度摘要：已完成 X / Y、逾期提示与波浪进度条
 */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun TodoProgressSummary(
    notes: List<OrgNote>,
    modifier: Modifier = Modifier,
) {
    val total = notes.size
    val done = notes.count { it.isDone }
    val overdue = notes.count { !it.isDone && it.urgency() is TodoUrgency.Overdue }
    val progress by animateFloatAsState(
        targetValue = if (total > 0) done.toFloat() / total else 0f,
        animationSpec = tween(durationMillis = 220),
        label = "todoProgress",
    )
    val allDone = total > 0 && done == total
    Column(
        modifier =
            modifier
                .fillMaxWidth()
                .clip(RoundedCornerShape(16.dp))
                .background(MaterialTheme.colorScheme.surfaceContainerLow)
                .padding(horizontal = 16.dp, vertical = 12.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(
                text = stringResource(R.string.todo_progress_summary, done, total),
                style = MaterialTheme.typography.labelLarge.copy(fontFeatureSettings = "tnum"),
                color = MaterialTheme.colorScheme.onSurface,
            )
            if (overdue > 0) {
                Spacer(modifier = Modifier.width(4.dp))
                Text(
                    text = stringResource(R.string.todo_progress_overdue_suffix, overdue),
                    style = MaterialTheme.typography.labelLarge.copy(fontFeatureSettings = "tnum"),
                    color = MaterialTheme.colorScheme.error,
                )
            }
        }
        Spacer(modifier = Modifier.height(8.dp))
        LinearWavyProgressIndicator(
            progress = { progress },
            modifier = Modifier.fillMaxWidth(),
            color = if (allDone) DakalaColors.success() else MaterialTheme.colorScheme.primary,
            trackColor = MaterialTheme.colorScheme.surfaceContainerHighest,
        )
    }
}
