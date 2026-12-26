package com.dakala.app.ui.viewmodel

import android.app.Application
import android.net.Uri
import android.util.Log
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import com.dakala.app.data.org.OrgNote
import com.dakala.app.data.org.OrgTodoStates
import com.dakala.app.data.org.TodoFilter
import com.dakala.app.data.org.identity
import com.dakala.app.data.repository.OrgTodoRepository
import com.dakala.app.widget.UsageWidgetProvider
import com.dakala.app.widget.WidgetDataCache
import dagger.hilt.android.lifecycle.HiltViewModel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import javax.inject.Inject

/**
 * Org 待办界面状态
 */
sealed interface TodoUiState {
    /** 加载中 */
    data object Loading : TodoUiState

    /** 未选择 org 文件 */
    data object NoFile : TodoUiState

    /** 正常显示 */
    data class Ready(
        val notes: List<OrgNote>,
        val states: OrgTodoStates,
        val fileName: String?,
    ) : TodoUiState

    /** 读取失败；permissionError=true 时提示重新选择文件 */
    data class Error(
        val message: String,
        val permissionError: Boolean,
    ) : TodoUiState
}

/**
 * Org 待办 ViewModel
 *
 * 管理用户指定的 org 文件的待办列表读取、状态切换和新增。
 */
@HiltViewModel
class TodoViewModel
    @Inject
    constructor(
        application: Application,
        private val orgRepository: OrgTodoRepository,
    ) : AndroidViewModel(application) {
        companion object {
            private const val TAG = "TodoViewModel"
        }

        private val _uiState = MutableStateFlow<TodoUiState>(TodoUiState.Loading)
        val uiState: StateFlow<TodoUiState> = _uiState.asStateFlow()

        private val _orgFileUri = MutableStateFlow<String?>(null)
        val orgFileUri: StateFlow<String?> = _orgFileUri.asStateFlow()

        private val _isWriting = MutableStateFlow(false)
        val isWriting: StateFlow<Boolean> = _isWriting.asStateFlow()

        private val _isRefreshing = MutableStateFlow(false)
        val isRefreshing: StateFlow<Boolean> = _isRefreshing.asStateFlow()

        private val _filter = MutableStateFlow(TodoFilter.ALL)
        val filter: StateFlow<TodoFilter> = _filter.asStateFlow()

        private val _selectedTag = MutableStateFlow<String?>(null)
        val selectedTag: StateFlow<String?> = _selectedTag.asStateFlow()

        private val _searchQuery = MutableStateFlow("")
        val searchQuery: StateFlow<String> = _searchQuery.asStateFlow()

        /** 切换筛选模式（切 Tab 不丢失） */
        fun setFilter(filter: TodoFilter) {
            _filter.value = filter
        }

        /** 切换标签筛选；null 表示不限标签 */
        fun setSelectedTag(tag: String?) {
            _selectedTag.value = tag
        }

        /** 更新搜索词 */
        fun setSearchQuery(query: String) {
            _searchQuery.value = query
        }

        /** 清除全部筛选条件 */
        fun clearFilters() {
            _filter.value = TodoFilter.ALL
            _selectedTag.value = null
            _searchQuery.value = ""
        }

        /**
         * 重新读取 org 文件
         *
         * 首次进入待办 Tab 时由界面触发；不在主界面启动时预读，
         * 避免用户从不看待办也被 SAF 读文件与全量解析拖慢启动。
         */
        fun refresh() {
            viewModelScope.launch {
                _isRefreshing.value = true
                try {
                    _orgFileUri.value = orgRepository.getOrgFileUri()
                    when (val result = orgRepository.readTodos()) {
                        is OrgTodoRepository.ReadResult.Success ->
                            _uiState.value =
                                TodoUiState.Ready(
                                    notes = result.file.notes,
                                    states = result.file.states,
                                    fileName = result.fileName,
                                )
                        OrgTodoRepository.ReadResult.NoFile ->
                            _uiState.value = TodoUiState.NoFile
                        is OrgTodoRepository.ReadResult.Error ->
                            _uiState.value = TodoUiState.Error(result.message, result.permissionError)
                    }
                } finally {
                    _isRefreshing.value = false
                }
            }
        }

        /**
         * 设置 org 文件（SAF 选择结果）
         */
        fun setOrgFile(uri: Uri) {
            viewModelScope.launch {
                orgRepository.setOrgFile(uri)
                _orgFileUri.value = uri.toString()
                refresh()
            }
        }

        /**
         * 切换条目完成状态
         */
        fun toggleNote(note: OrgNote) {
            if (_isWriting.value) return
            viewModelScope.launch {
                _isWriting.value = true
                try {
                    val ok = orgRepository.toggleNoteAtLine(note.lineIndex, note.identity)
                    if (!ok) {
                        Log.w(TAG, "条目行已失效: line=${note.lineIndex}")
                    }
                } catch (e: Exception) {
                    Log.e(TAG, "切换待办状态失败", e)
                    _uiState.value = TodoUiState.Error(e.message ?: "写入失败", e is SecurityException)
                } finally {
                    _isWriting.value = false
                }
                reloadAfterWrite()
            }
        }

        /**
         * 按行号撤销刚才的完成状态切换（切回原状态后自动重载）
         */
        fun undoToggleAtLine(lineIndex: Int) {
            if (_isWriting.value) return
            viewModelScope.launch {
                _isWriting.value = true
                try {
                    val ok = orgRepository.toggleNoteAtLine(lineIndex)
                    if (!ok) {
                        Log.w(TAG, "撤销切换失败，条目行已失效: line=$lineIndex")
                    }
                } catch (e: Exception) {
                    Log.e(TAG, "撤销切换失败", e)
                    _uiState.value = TodoUiState.Error(e.message ?: "写入失败", e is SecurityException)
                } finally {
                    _isWriting.value = false
                }
                reloadAfterWrite()
            }
        }

        /**
         * 追加新待办到文件末尾（全字段）
         *
         * @param state 状态关键字；null 时由仓库使用文件默认未完成状态
         * @param priority 优先级字母；null 或空串时不写
         * @param tags 标签列表
         * @param scheduled SCHEDULED 时间戳；null 或空白时不写
         * @param deadline DEADLINE 时间戳；null 或空白时不写
         */
        fun addTodo(
            title: String,
            state: String? = null,
            priority: String? = null,
            tags: List<String> = emptyList(),
            scheduled: String? = null,
            deadline: String? = null,
        ) {
            if (_isWriting.value || title.isBlank()) return
            viewModelScope.launch {
                _isWriting.value = true
                try {
                    orgRepository.appendTodo(
                        title = title.trim(),
                        state = state,
                        priority = priority?.takeIf { it.isNotBlank() },
                        tags = tags,
                        scheduled = scheduled?.takeIf { it.isNotBlank() },
                        deadline = deadline?.takeIf { it.isNotBlank() },
                    )
                } catch (e: Exception) {
                    Log.e(TAG, "追加待办失败", e)
                    _uiState.value = TodoUiState.Error(e.message ?: "写入失败", e is SecurityException)
                } finally {
                    _isWriting.value = false
                }
                reloadAfterWrite()
            }
        }

        /**
         * 更新条目可编辑字段（标题/状态/优先级/tags/SCHEDULED/DEADLINE）
         *
         * @param title 新标题；null 表示不修改
         * @param state 新状态关键字；null 表示不修改
         * @param priority 新优先级；null 保持、"" 清除
         * @param tags 新 tags；null 保持、空表清除
         * @param scheduled 新 SCHEDULED 时间戳；null 保持、"" 清除
         * @param deadline 新 DEADLINE 时间戳；null 保持、"" 清除
         */
        fun updateTodo(
            note: OrgNote,
            title: String?,
            state: String?,
            priority: String? = null,
            tags: List<String>? = null,
            scheduled: String? = null,
            deadline: String? = null,
        ) {
            if (_isWriting.value) return
            viewModelScope.launch {
                _isWriting.value = true
                try {
                    val ok =
                        orgRepository.updateTodo(
                            note.lineIndex,
                            title,
                            state,
                            priority,
                            tags,
                            scheduled,
                            deadline,
                        )
                    if (!ok) {
                        Log.w(TAG, "条目行已失效: line=${note.lineIndex}")
                    }
                } catch (e: Exception) {
                    Log.e(TAG, "更新待办失败", e)
                    _uiState.value = TodoUiState.Error(e.message ?: "写入失败", e is SecurityException)
                } finally {
                    _isWriting.value = false
                }
                reloadAfterWrite()
            }
        }

        /**
         * 删除条目（标题 + planning + 正文，直到下一个标题）
         */
        fun deleteTodo(note: OrgNote) {
            if (_isWriting.value) return
            viewModelScope.launch {
                _isWriting.value = true
                try {
                    val ok = orgRepository.deleteTodo(note.lineIndex)
                    if (!ok) {
                        Log.w(TAG, "条目行已失效: line=${note.lineIndex}")
                    }
                } catch (e: Exception) {
                    Log.e(TAG, "删除待办失败", e)
                    _uiState.value = TodoUiState.Error(e.message ?: "写入失败", e is SecurityException)
                } finally {
                    _isWriting.value = false
                }
                reloadAfterWrite()
            }
        }

        /**
         * 写操作后统一收口：重读文件 + 失效小部件缓存 + 通知小部件重绘
         */
        private fun reloadAfterWrite() {
            refresh()
            WidgetDataCache.shared.invalidateTodos()
            UsageWidgetProvider.updateWidget(getApplication())
        }
    }
