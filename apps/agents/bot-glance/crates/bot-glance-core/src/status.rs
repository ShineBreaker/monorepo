use bot_glance_backend_api::progress::{parse_progress, ProgressList};
use serde_json::Value;

/// 六档工作状态（索引对应 `animations.events.workStatus` 数组，不可在中间插档）。
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum WorkState {
    Thinking,
    Working,
    Result,
    Waiting,
    Success,
    Error,
}

impl WorkState {
    /// 档位索引：`thinking=0, working=1, result=2, waiting=3, success=4, error=5`。
    pub fn index(self) -> usize {
        match self {
            Self::Thinking => 0,
            Self::Working => 1,
            Self::Result => 2,
            Self::Waiting => 3,
            Self::Success => 4,
            Self::Error => 5,
        }
    }

    /// 展示优先级：`waiting > error > success > working > thinking > result`。
    pub fn priority(self) -> u8 {
        match self {
            Self::Thinking => 30,
            Self::Working => 40,
            Self::Result => 25,
            Self::Waiting => 60,
            Self::Success => 45,
            Self::Error => 50,
        }
    }

    /// 终态仅 `success` / `error`。
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Success | Self::Error)
    }

    /// 解析档位字符串；未知值返回 `None`。
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "thinking" => Some(Self::Thinking),
            "working" => Some(Self::Working),
            "result" => Some(Self::Result),
            "waiting" => Some(Self::Waiting),
            "success" => Some(Self::Success),
            "error" => Some(Self::Error),
            _ => None,
        }
    }

    /// 档位字符串（快照键、日志与 `parse` 互逆）。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Thinking => "thinking",
            Self::Working => "working",
            Self::Result => "result",
            Self::Waiting => "waiting",
            Self::Success => "success",
            Self::Error => "error",
        }
    }
}

/// 每会话聚合条目。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SessionEntry {
    pub state: WorkState,
    pub seq: u64,
    pub task: Option<String>,
    pub session_id: String,
    /// 该会话当前生效的只读任务清单；`None` = 没有清单或已清空。
    pub progress: Option<ProgressList>,
}

/// 展示快照（`ts` 仅在 state/task/sessionId/progress 任一变化时更新）。
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct WorkStatusSnapshot {
    pub state: Option<WorkState>,
    pub task: Option<String>,
    pub session_id: Option<String>,
    /// 清单跟着展示条目的会话走，不跨会话复用；只在 UI 内部消费，不进外发 payload。
    pub progress: Option<ProgressList>,
    pub ts: u64,
}

impl WorkStatusSnapshot {
    /// 面向外部（桥/日志）的发布 payload：只含 `state` / `task` / `sessionId` 三字段，不含内部 `ts`。
    pub fn publish_payload(&self) -> Value {
        let mut object = serde_json::Map::new();
        object.insert(
            "state".to_owned(),
            match self.state {
                Some(state) => Value::String(state.as_str().to_owned()),
                None => Value::Null,
            },
        );
        object.insert(
            "task".to_owned(),
            self.task
                .as_ref()
                .map_or(Value::Null, |task| Value::String(task.clone())),
        );
        object.insert(
            "sessionId".to_owned(),
            self.session_id
                .as_ref()
                .map_or(Value::Null, |id| Value::String(id.clone())),
        );
        Value::Object(object)
    }
}

/// 展示用条目：优先级最高者；同优先级取 `seq` 更大者；仍相同保持先出现者。
pub fn pick_displayed<'a>(
    entries: impl Iterator<Item = &'a SessionEntry>,
) -> Option<&'a SessionEntry> {
    let mut best: Option<&SessionEntry> = None;
    for entry in entries {
        let replace = match best {
            None => true,
            Some(current) => {
                entry.state.priority() > current.state.priority()
                    || (entry.state.priority() == current.state.priority()
                        && entry.seq > current.seq)
            }
        };
        if replace {
            best = Some(entry);
        }
    }
    best
}

/// 按会话维护 `state` / `task`，对外只暴露一个展示快照。
#[derive(Clone, Debug, Default)]
pub struct WorkStatusStore {
    // 保序容器：对应 JS Map 的插入顺序，更新已有键保持原位置。
    entries: Vec<SessionEntry>,
    snapshot: WorkStatusSnapshot,
}

impl WorkStatusStore {
    /// 该会话当前是否有活动条目。
    pub fn has(&self, id: &str) -> bool {
        self.entries.iter().any(|entry| entry.session_id == id)
    }

    /// 该会话当前档位。
    pub fn state_of(&self, id: &str) -> Option<WorkState> {
        self.entries
            .iter()
            .find(|entry| entry.session_id == id)
            .map(|entry| entry.state)
    }

    /// 该会话当前任务详情。
    pub fn task_of(&self, id: &str) -> Option<&str> {
        self.entries
            .iter()
            .find(|entry| entry.session_id == id)
            .and_then(|entry| entry.task.as_deref())
    }

    /// 该会话当前任务清单。
    pub fn progress_of(&self, id: &str) -> Option<&ProgressList> {
        self.entries
            .iter()
            .find(|entry| entry.session_id == id)
            .and_then(|entry| entry.progress.as_ref())
    }

    /// 写会话状态（保留该会话已有的 `task`）；同状态且 `seq` 不更新则拒绝并返回 `false`。
    pub fn set_state(&mut self, id: &str, state: WorkState, seq: u64, now_ms: u64) -> bool {
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.session_id == id) {
            if entry.state == state && entry.seq >= seq {
                return false;
            }
            entry.state = state;
            entry.seq = seq;
        } else {
            self.entries.push(SessionEntry {
                state,
                seq,
                task: None,
                session_id: id.to_owned(),
                progress: None,
            });
        }
        self.refresh(now_ms);
        true
    }

    /// 写该会话的任务清单（`None` = 清空）；会话无活动条目 → 不生效并返回 `false`。
    pub fn set_progress(
        &mut self,
        id: &str,
        progress: Option<ProgressList>,
        now_ms: u64,
    ) -> bool {
        let Some(entry) = self.entries.iter_mut().find(|entry| entry.session_id == id) else {
            return false;
        };
        if entry.progress == progress {
            return false;
        }
        entry.progress = progress;
        self.refresh(now_ms);
        true
    }

    /// 写该会话的任务详情（`None` = 清空）；会话无活动条目 → 不生效并返回 `false`。
    pub fn set_task(&mut self, id: &str, task: Option<String>, now_ms: u64) -> bool {
        let Some(entry) = self.entries.iter_mut().find(|entry| entry.session_id == id) else {
            return false;
        };
        if entry.task == task {
            return false;
        }
        entry.task = task;
        self.refresh(now_ms);
        true
    }

    /// 清掉某会话条目（连同任务详情）。
    pub fn clear(&mut self, id: &str, now_ms: u64) -> bool {
        let Some(pos) = self.entries.iter().position(|entry| entry.session_id == id) else {
            return false;
        };
        self.entries.remove(pos);
        self.refresh(now_ms);
        true
    }

    /// 当前展示快照。
    pub fn snapshot(&self) -> &WorkStatusSnapshot {
        &self.snapshot
    }

    /// 重算展示：状态、任务、会话与清单任一变化才更新 `ts`。
    fn refresh(&mut self, now_ms: u64) {
        let best = pick_displayed(self.entries.iter());
        let next_state = best.map(|entry| entry.state);
        let next_task = best.and_then(|entry| entry.task.clone());
        let next_session = best.map(|entry| entry.session_id.clone());
        let next_progress = best.and_then(|entry| entry.progress.clone());
        if next_state == self.snapshot.state
            && next_task == self.snapshot.task
            && next_session == self.snapshot.session_id
            && next_progress == self.snapshot.progress
        {
            return;
        }
        self.snapshot.state = next_state;
        self.snapshot.task = next_task;
        self.snapshot.session_id = next_session;
        self.snapshot.progress = next_progress;
        self.snapshot.ts = now_ms;
    }
}

/// 解析宿主/外部写入的工作状态快照（`sections.workStatus`）。
///
/// 非对象（含 null）→ `None`（消费端跳过整拍）；`state` 只接受 `null` 或六档字符串，其余归一
/// `None`；`task` 非字符串归一 `None`；`sessionId` 仅保留非空且非 `"unknown"` 的字符串；
/// `progress` 只在解析出有效清单时保留（空清单等于清空）。
pub fn to_work_status(raw: &Value) -> Option<WorkStatusSnapshot> {
    let object = raw.as_object()?;
    let state = match object.get("state") {
        None | Some(Value::Null) => None,
        Some(Value::String(value)) => WorkState::parse(value),
        Some(_) => None,
    };
    let task = object
        .get("task")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let session_id = object
        .get("sessionId")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty() && *value != "unknown")
        .map(str::to_owned);
    let progress = object.get("progress").and_then(parse_progress);
    Some(WorkStatusSnapshot {
        state,
        task,
        session_id,
        progress,
        ts: 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn progress_list(items: &[(&str, &str)]) -> ProgressList {
        parse_progress(&json!({
            "todos": items
                .iter()
                .map(|(status, content)| json!({ "status": status, "content": content }))
                .collect::<Vec<_>>()
        }))
        .expect("测试清单可解析")
    }

    #[test]
    fn work_state_index_priority_and_terminal() {
        let all = [
            (WorkState::Thinking, 0, 30),
            (WorkState::Working, 1, 40),
            (WorkState::Result, 2, 25),
            (WorkState::Waiting, 3, 60),
            (WorkState::Success, 4, 45),
            (WorkState::Error, 5, 50),
        ];
        for (state, index, priority) in all {
            assert_eq!(state.index(), index);
            assert_eq!(state.priority(), priority);
            assert_eq!(WorkState::parse(state.as_str()), Some(state));
        }
        let order = [
            WorkState::Waiting,
            WorkState::Error,
            WorkState::Success,
            WorkState::Working,
            WorkState::Thinking,
            WorkState::Result,
        ];
        for pair in order.windows(2) {
            assert!(pair[0].priority() > pair[1].priority());
        }
        assert!(!WorkState::Thinking.is_terminal());
        assert!(!WorkState::Working.is_terminal());
        assert!(!WorkState::Result.is_terminal());
        assert!(!WorkState::Waiting.is_terminal());
        assert!(WorkState::Success.is_terminal());
        assert!(WorkState::Error.is_terminal());
        assert_eq!(WorkState::parse("unknown"), None);
        assert_eq!(WorkState::parse(""), None);
    }

    #[test]
    fn publish_payload_contains_only_three_fields_without_ts() {
        let snap = WorkStatusSnapshot {
            state: Some(WorkState::Working),
            task: Some("改文件".to_owned()),
            session_id: Some("s1".to_owned()),
            progress: Some(progress_list(&[("in_progress", "改渲染")])),
            ts: 12345,
        };
        let payload = snap.publish_payload();
        let object = payload.as_object().unwrap();
        assert_eq!(object.len(), 3);
        assert!(!object.contains_key("ts"));
        assert_eq!(payload["state"], json!("working"));
        assert_eq!(payload["task"], json!("改文件"));
        assert_eq!(payload["sessionId"], json!("s1"));
        assert_eq!(
            WorkStatusSnapshot::default().publish_payload(),
            json!({ "state": null, "task": null, "sessionId": null })
        );
    }

    #[test]
    fn store_updates_ts_only_when_displayed_triple_changes() {
        let mut store = WorkStatusStore::default();
        assert!(store.set_state("a", WorkState::Thinking, 1, 100));
        let ts1 = store.snapshot().ts;
        assert_eq!(ts1, 100);
        assert!(!store.set_state("a", WorkState::Thinking, 1, 200));
        assert_eq!(store.snapshot().ts, ts1);
        assert!(!store.set_state("a", WorkState::Thinking, 0, 300));
        assert_eq!(store.snapshot().ts, ts1);
        // 同状态递增 seq 会写入但展示三元组不变，ts 不动
        assert!(store.set_state("a", WorkState::Thinking, 2, 400));
        assert_eq!(store.snapshot().ts, ts1);

        assert!(store.set_state("a", WorkState::Working, 3, 500));
        assert_eq!(store.snapshot().state, Some(WorkState::Working));
        assert_eq!(store.snapshot().ts, 500);
        assert_eq!(store.state_of("a"), Some(WorkState::Working));
    }

    #[test]
    fn store_task_is_tied_to_session_entry() {
        let mut store = WorkStatusStore::default();
        assert!(!store.set_task("a", Some("x".to_owned()), 10));
        assert!(!store.has("ghost"));
        assert_eq!(store.task_of("ghost"), None);

        store.set_state("a", WorkState::Working, 1, 10);
        assert!(store.has("a"));
        assert!(store.set_task("a", Some("正在执行 phase1".to_owned()), 20));
        assert_eq!(store.task_of("a"), Some("正在执行 phase1"));
        assert_eq!(store.snapshot().task.as_deref(), Some("正在执行 phase1"));
        assert_eq!(store.snapshot().ts, 20);
        // 同文案不写也不改 ts
        assert!(!store.set_task("a", Some("正在执行 phase1".to_owned()), 30));
        assert_eq!(store.snapshot().ts, 20);
        // 状态更新保留已有 task
        store.set_state("a", WorkState::Result, 2, 40);
        assert_eq!(store.task_of("a"), Some("正在执行 phase1"));
        // set_task(None) 清空文案
        assert!(store.set_task("a", None, 50));
        assert_eq!(store.snapshot().task, None);
        assert_eq!(store.snapshot().ts, 50);
    }

    #[test]
    fn store_snapshot_session_id_and_cross_session_priority() {
        let mut store = WorkStatusStore::default();
        assert_eq!(
            store.snapshot(),
            &WorkStatusSnapshot::default(),
            "空 store 快照全 None"
        );
        store.set_state("alpha", WorkState::Thinking, 1, 10);
        assert_eq!(store.snapshot().session_id.as_deref(), Some("alpha"));
        store.set_state("beta", WorkState::Waiting, 2, 20);
        assert_eq!(store.snapshot().state, Some(WorkState::Waiting));
        assert_eq!(store.snapshot().session_id.as_deref(), Some("beta"));
        assert!(store.clear("beta", 30));
        assert_eq!(store.snapshot().state, Some(WorkState::Thinking));
        assert_eq!(store.snapshot().session_id.as_deref(), Some("alpha"));
        assert!(!store.clear("beta", 40));

        // 多会话：展示取优先级最高者，task 跟同一条目走
        let mut store = WorkStatusStore::default();
        store.set_state("a", WorkState::Thinking, 1, 10);
        store.set_task("a", Some("A 的任务".to_owned()), 10);
        store.set_state("b", WorkState::Working, 2, 20);
        assert_eq!(store.snapshot().task, None, "b 无详情 → 不显示 a 的文案");
        store.set_task("b", Some("B 的任务".to_owned()), 20);
        assert_eq!(store.snapshot().task.as_deref(), Some("B 的任务"));
        store.clear("b", 30);
        assert_eq!(store.snapshot().state, Some(WorkState::Thinking));
        assert_eq!(store.snapshot().task.as_deref(), Some("A 的任务"));
        assert_eq!(store.snapshot().session_id.as_deref(), Some("a"));
    }

    #[test]
    fn store_same_priority_prefers_larger_seq_then_earlier_entry() {
        let mut store = WorkStatusStore::default();
        store.set_state("a", WorkState::Working, 1, 10);
        store.set_task("a", Some("A".to_owned()), 10);
        store.set_state("b", WorkState::Working, 2, 20);
        store.set_task("b", Some("B".to_owned()), 20);
        assert_eq!(store.snapshot().task.as_deref(), Some("B"));

        let mut tie = WorkStatusStore::default();
        tie.set_state("a", WorkState::Working, 5, 10);
        tie.set_task("a", Some("先出现".to_owned()), 10);
        tie.set_state("b", WorkState::Working, 5, 20);
        tie.set_task("b", Some("后出现".to_owned()), 20);
        assert_eq!(tie.snapshot().session_id.as_deref(), Some("a"));
    }

    #[test]
    fn store_full_priority_order() {
        let order = [
            WorkState::Waiting,
            WorkState::Error,
            WorkState::Success,
            WorkState::Working,
            WorkState::Thinking,
            WorkState::Result,
        ];
        for pair in order.windows(2) {
            let mut store = WorkStatusStore::default();
            store.set_state("low", pair[1], 10, 10);
            store.set_state("high", pair[0], 1, 20);
            assert_eq!(
                store.snapshot().state,
                Some(pair[0]),
                "{:?} 应压过 {:?}",
                pair[0],
                pair[1]
            );
        }
        // 六档全序检查：
        assert!(WorkState::Waiting.priority() > WorkState::Error.priority());
        assert!(WorkState::Error.priority() > WorkState::Success.priority());
        assert!(WorkState::Success.priority() > WorkState::Working.priority());
        assert!(WorkState::Working.priority() > WorkState::Thinking.priority());
        assert!(WorkState::Thinking.priority() > WorkState::Result.priority());
    }

    #[test]
    fn store_progress_follows_its_session_and_updates_ts() {
        let mut store = WorkStatusStore::default();
        let first = progress_list(&[("completed", "读代码"), ("in_progress", "改渲染")]);
        let other = progress_list(&[("pending", "别的会话")]);
        assert!(!store.set_progress("a", Some(first.clone()), 10), "无条目时不生效");

        store.set_state("a", WorkState::Working, 1, 10);
        assert!(store.set_progress("a", Some(first.clone()), 20));
        assert_eq!(store.progress_of("a"), Some(&first));
        assert_eq!(store.snapshot().progress.as_ref(), Some(&first));
        assert_eq!(store.snapshot().ts, 20);
        // 相同清单不重写
        assert!(!store.set_progress("a", Some(first.clone()), 30));
        assert_eq!(store.snapshot().ts, 20);

        // 别的会话优先级更高时，展示的清单跟着它走，不串会话
        store.set_state("b", WorkState::Waiting, 2, 40);
        assert_eq!(store.snapshot().progress, None, "b 还没清单");
        assert!(store.set_progress("b", Some(other.clone()), 50));
        assert_eq!(store.snapshot().progress.as_ref(), Some(&other));
        assert!(store.clear("b", 60));
        assert_eq!(store.snapshot().progress.as_ref(), Some(&first));

        // 清空清单回到无进度
        assert!(store.set_progress("a", None, 70));
        assert_eq!(store.snapshot().progress, None);
        assert_eq!(store.progress_of("a"), None);
        assert_eq!(store.snapshot().ts, 70);
    }

    #[test]
    fn new_entry_starts_without_progress_and_clear_drops_it() {
        let mut store = WorkStatusStore::default();
        store.set_state("a", WorkState::Working, 1, 10);
        assert_eq!(store.progress_of("a"), None);
        store.set_progress("a", Some(progress_list(&[("pending", "x")])), 20);
        assert!(store.clear("a", 30));
        assert_eq!(store.snapshot().progress, None);
        store.set_state("a", WorkState::Working, 1, 40);
        assert_eq!(store.progress_of("a"), None, "重建条目不带旧清单");
    }

    #[test]
    fn store_clear_removes_task_and_updates_ts() {
        let mut store = WorkStatusStore::default();
        store.set_state("a", WorkState::Success, 1, 10);
        store.set_task("a", Some("已经做完的旧任务".to_owned()), 20);
        assert!(store.clear("a", 30));
        assert_eq!(store.snapshot().state, None);
        assert_eq!(store.snapshot().task, None);
        assert_eq!(store.snapshot().session_id, None);
        assert_eq!(store.snapshot().ts, 30);
        assert!(!store.has("a"));
    }

    #[test]
    fn pick_displayed_direct() {
        let entries = [
            SessionEntry {
                state: WorkState::Result,
                seq: 10,
                task: None,
                session_id: "a".to_owned(),
                progress: None,
            },
            SessionEntry {
                state: WorkState::Result,
                seq: 3,
                task: None,
                session_id: "b".to_owned(),
                progress: None,
            },
        ];
        let best = pick_displayed(entries.iter()).unwrap();
        assert_eq!(best.session_id, "a");
        assert!(pick_displayed(std::iter::empty::<&SessionEntry>()).is_none());
    }

    #[test]
    fn to_work_status_parses_boundaries() {
        let snap = to_work_status(&json!({
            "state": "working",
            "task": "改文件",
            "sessionId": "session-abc"
        }))
        .unwrap();
        assert_eq!(snap.state, Some(WorkState::Working));
        assert_eq!(snap.task.as_deref(), Some("改文件"));
        assert_eq!(snap.session_id.as_deref(), Some("session-abc"));
        assert_eq!(snap.ts, 0);

        let snap = to_work_status(&json!({ "state": "working", "task": null })).unwrap();
        assert_eq!(snap.task, None);
        assert_eq!(snap.session_id, None);

        for session_id in [
            json!(""),
            json!("unknown"),
            json!(42),
            json!({}),
            json!(true),
        ] {
            let snap = to_work_status(&json!({
                "state": "working",
                "task": null,
                "sessionId": session_id
            }))
            .unwrap();
            assert_eq!(snap.session_id, None);
        }
        let snap =
            to_work_status(&json!({ "state": null, "task": null, "sessionId": null })).unwrap();
        assert_eq!(
            snap,
            WorkStatusSnapshot {
                state: None,
                task: None,
                session_id: None,
                progress: None,
                ts: 0
            }
        );
        // 空对象是合法对象，全部归一 None
        assert_eq!(
            to_work_status(&json!({})).unwrap(),
            WorkStatusSnapshot::default()
        );
        // 未知/非字符串 state 归一 None，合法 task 空串保留（JS typeof string）
        let snap = to_work_status(&json!({ "state": "bogus", "task": "" })).unwrap();
        assert_eq!(snap.state, None);
        assert_eq!(snap.task.as_deref(), Some(""));
        let snap = to_work_status(&json!({ "state": 42, "task": 7 })).unwrap();
        assert_eq!(snap.state, None);
        assert_eq!(snap.task, None);
        // 非对象 raw → None
        for raw in [json!(null), json!(42), json!("x"), json!([]), json!(true)] {
            assert!(to_work_status(&raw).is_none());
        }
        // 清单只在有效时保留；空清单等于清空
        let snap = to_work_status(&json!({
            "state": "working",
            "progress": [{ "content": "改渲染", "status": "in_progress" }]
        }))
        .unwrap();
        assert_eq!(
            snap.progress.as_ref().map(ProgressList::total),
            Some(1)
        );
        for raw in [
            json!([]),
            json!("x"),
            json!([{ "status": "pending" }]),
        ] {
            let snap = to_work_status(&json!({ "state": "working", "progress": raw })).unwrap();
            assert_eq!(snap.progress, None);
        }
    }
}
