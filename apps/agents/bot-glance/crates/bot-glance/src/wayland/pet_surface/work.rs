//! 工作数据独立于当前气泡。静默和临时发言只影响展示，不改变清单归属。
use super::*;
use bot_glance_core::status::WorkStatusSnapshot;
use bot_glance_shared::pet::watch::ActivityProbe;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct WorkTarget {
    pub backend: BackendId,
    pub bot_id: Option<String>,
    pub conversation: Option<String>,
    pub watch: bool,
}

impl WorkTarget {
    pub fn bot(backend: BackendId, bot_id: &str, conversation: Option<String>) -> Self {
        Self {
            backend,
            bot_id: Some(bot_id.to_owned()),
            conversation,
            watch: false,
        }
    }

    pub fn matches_stream(&self, backend: BackendId, session: &str) -> bool {
        self.backend == backend
            && self.conversation.as_deref().or(self.bot_id.as_deref()) == Some(session)
    }
}

/// Tick 与事件使用同一出口，活动检查的返回值仍需经过状态机的代际校验。
pub(super) fn watch_snapshot(
    machine: &mut WorkStatusMachine,
    input: WatchInput,
    now: Instant,
) -> Option<WorkStatusSnapshot> {
    let mut outputs = machine
        .on_input(input)
        .into_iter()
        .collect::<std::collections::VecDeque<_>>();
    let mut result = None;
    while let Some(output) = outputs.pop_front() {
        match output {
            WatchOutput::Publish(snapshot) => result = Some(snapshot),
            WatchOutput::FallbackReset => result = Some(WorkStatusSnapshot::default()),
            WatchOutput::RequestActivityCheck {
                session_id,
                generation,
            } => {
                let running = NoActivityProbe
                    .has_running_work(&session_id)
                    .unwrap_or(false);
                outputs.extend(machine.on_input(WatchInput::ActivityChecked {
                    session_id,
                    generation,
                    running,
                    now,
                }));
            }
        }
    }
    result
}

fn ordinary(state: WorkState) -> bool {
    matches!(
        state,
        WorkState::Thinking | WorkState::Working | WorkState::Result
    )
}

#[derive(Default, Eq, PartialEq)]
enum Presentation {
    #[default]
    Refresh,
    Deferred,
    Shown,
    Silent,
}

#[derive(Default)]
pub(super) struct WorkDisplay {
    pub state: Option<WorkState>,
    pub target: Option<WorkTarget>,
    progress: Option<ProgressList>,
    task: Option<String>,
    cursor: usize,
    shown_at: Option<Instant>,
    presentation: Presentation,
}

impl WorkDisplay {
    pub fn update(
        &mut self,
        target: WorkTarget,
        state: Option<WorkState>,
        task: Option<&str>,
        progress: Option<ProgressList>,
    ) -> bool {
        let changed = self.target.as_ref() != Some(&target);
        let Some(next) = state else {
            // watch 清空时没有 session_id，不能误清仍在运行的 Bot。
            if changed && !(target.watch && self.target.as_ref().is_some_and(|t| t.watch)) {
                return false;
            }
            *self = Self::default();
            return true;
        };
        // 普通工作档位之间切换会话也要换清单；仅等待和终态需要保护。
        if !target.watch
            && !self.state.is_some_and(ordinary)
            && should_ignore_bot_work_update(self.state.is_some(), self.state, changed, next)
        {
            return false;
        }
        // Bot 事件是增量（None 保留），watch 每次都是完整快照（None 清空）。
        let had_progress = self.progress.is_some();
        if changed || target.watch || next.is_terminal() || progress.is_some() {
            self.progress = progress.filter(|list| !list.is_empty() && !next.is_terminal());
        }
        if !ordinary(next)
            || !self.state.is_some_and(ordinary)
            || had_progress
            || self.progress.is_some()
        {
            self.shown_at = None;
        }
        self.target = Some(target);
        self.state = state;
        self.task = task
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| compact_bubble_text(s, 72));
        self.refresh_lines();
        true
    }

    pub fn refresh_lines(&mut self) {
        if self.presentation == Presentation::Silent {
            self.shown_at = None;
        }
        self.presentation = Presentation::Refresh;
    }

    /// 最近一个需要再次推进展示状态的时刻；静默、无期限状态不唤醒主循环。
    pub fn next_deadline(&self) -> Option<Instant> {
        let state = self.state?;
        let shown = self.shown_at?;
        if state.is_terminal() {
            Some(shown + Duration::from_millis(BUBBLE_DURATION_MS))
        } else if ordinary(state)
            && self.progress.is_none()
            && self.task.is_none()
            && self.presentation == Presentation::Shown
        {
            Some(shown + WORK_PHRASE_INTERVAL)
        } else {
            None
        }
    }

    /// None 表示保持当前气泡；空内容表示明确收起工作气泡。
    pub fn present(
        &mut self,
        now: Instant,
        shown: &BubbleContent,
        pack: &[Vec<String>],
        memes: &[MemeEntry],
    ) -> Option<BubbleContent> {
        let state = self.state?;
        let target = self.target.as_ref()?;
        let elapsed = self.shown_at.map(|t| now.saturating_duration_since(t));
        if state.is_terminal()
            && elapsed.is_some_and(|age| age >= Duration::from_millis(BUBBLE_DURATION_MS))
        {
            *self = Self::default();
            return Some(BubbleContent::default());
        }
        let paced = ordinary(state) && self.progress.is_none();
        let within = elapsed.is_some_and(|age| age < WORK_PHRASE_INTERVAL);
        // 临时发言或额度气泡到期后恢复同一会话的清单。
        let restore_progress = ordinary(state) && self.progress.is_some() && !shown.is_visible();
        let rotate = paced && !within && self.task.is_none();
        match self.presentation {
            Presentation::Silent => return None,
            Presentation::Shown if !rotate && !restore_progress => return None,
            Presentation::Deferred if within => return None,
            _ => {}
        }
        let line = lines::work_line(state);
        if line == WorkLine::Silent {
            self.presentation = Presentation::Silent;
            self.shown_at = Some(now);
            return Some(BubbleContent::default());
        }
        // 仅延迟普通台词，点击目标与显示内容一起切换。清单、等待和终态立即展示。
        if paced && within {
            self.presentation = Presentation::Deferred;
            return None;
        }
        self.presentation = Presentation::Shown;
        self.shown_at = Some(now);
        let progress = self.progress.as_ref().filter(|_| ordinary(state));
        let text = if let Some(list) = progress {
            progress::summary(list)
        } else if let Some(task) = &self.task {
            task.clone()
        } else if let WorkLine::Custom(text) = line {
            text
        } else {
            let phrase = next_rotating_work_phrase(state, pack, Some(&shown.text), self.cursor);
            self.cursor = self.cursor.wrapping_add(1);
            phrase
        };
        let image_name = memes::random_for_state(memes, state, &mut default_random);
        let image_path = image_name
            .as_deref()
            .and_then(|n| memes::lookup(memes, n))
            .map(|m| m.path.clone());
        let progress_page = shown
            .progress_page
            .filter(|_| shown.work_target.as_ref() == Some(target))
            .zip(progress)
            .map(|(page, list)| page.min((list.total() - 1) / STEPS_PER_PAGE));
        Some(BubbleContent {
            text,
            progress: progress.cloned(),
            progress_page,
            work_target: Some(target.clone()),
            image_name,
            image_path,
            ..Default::default()
        })
    }
}
