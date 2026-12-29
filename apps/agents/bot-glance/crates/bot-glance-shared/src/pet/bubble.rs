//! 气泡单槽、说话气泡保持状态机与气泡状态/计时（dsh-pet `client/pet/card/bubble-slots.ts`、
//! `shared/bubble-hold.ts` 纯状态移植）。
//!
//! 槽位优先级与判定是纯函数；[`BubbleState`] 持有显隐、文本与停留定时器，时间点全部由调用方注入
//! [`Instant`]。各变更方法的通知事件先排队，由 [`BubbleState::tick`] 统一取出，驱动 GTK 气泡控件
//! 刷新/收起。

pub mod progress;

use super::pickers::pick;
use std::time::{Duration, Instant};

/// 气泡默认展示时长（ms）：余额、环境、终态工作与默认说话共用。
pub const BUBBLE_DURATION_MS: u64 = 10_000;
/// 说话气泡语音播完后再留的尾巴（ms）。
pub const BUBBLE_HOLD_TAIL_MS: u64 = 1_500;
/// 说话气泡被语音挂起时的等待上限（ms）。
pub const BUBBLE_HOLD_MAX_MS: u64 = 50_000;

/// 当前该挂哪个气泡；`None` 表示条件都不成立。
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum BubbleSlot {
    Note,
    Todo,
    WorkTerminal,
    Whisper,
    Balance,
    Env,
    Work,
    None,
}

/// 优先级判定的输入：全部是判定期的既成事实。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BubbleSlotInput {
    pub note_on: bool,
    pub todo_on: bool,
    pub work_terminal: bool,
    pub work_on: bool,
    pub work_text: Option<String>,
    pub work_status_enabled: bool,
    pub whisper_on: bool,
    pub whisper_text: Option<String>,
    pub balance_on: bool,
    pub balance_available: bool,
    pub balance_enabled: bool,
    pub balance_manual: bool,
    pub env_on: bool,
    pub env_available: bool,
}

impl Default for BubbleSlotInput {
    fn default() -> Self {
        Self {
            note_on: false,
            todo_on: false,
            work_terminal: false,
            work_on: false,
            work_text: None,
            work_status_enabled: true,
            whisper_on: false,
            whisper_text: None,
            balance_on: false,
            balance_available: true,
            balance_enabled: true,
            balance_manual: false,
            env_on: false,
            env_available: true,
        }
    }
}

/// JS 真值口径的 `string | null`：`None` 与空串为假，空白串为真。
fn non_empty_text(value: &Option<String>) -> bool {
    matches!(value.as_deref(), Some(text) if !text.is_empty())
}

/// 决定当前挂哪个气泡：`note > todo > work-terminal > whisper > balance > env > work > none`。
pub fn decide_bubble_slot(input: &BubbleSlotInput) -> BubbleSlot {
    if input.note_on {
        return BubbleSlot::Note;
    }
    if input.todo_on {
        return BubbleSlot::Todo;
    }
    if input.work_terminal
        && input.work_on
        && non_empty_text(&input.work_text)
        && input.work_status_enabled
    {
        return BubbleSlot::WorkTerminal;
    }
    if input.whisper_on && non_empty_text(&input.whisper_text) {
        return BubbleSlot::Whisper;
    }
    if input.balance_on
        && input.balance_available
        && (input.balance_enabled || input.balance_manual)
    {
        return BubbleSlot::Balance;
    }
    if input.env_on && input.env_available {
        return BubbleSlot::Env;
    }
    if input.work_on && non_empty_text(&input.work_text) && input.work_status_enabled {
        return BubbleSlot::Work;
    }
    BubbleSlot::None
}

/// 工作气泡文本：`task` 优先（`Some("")` 也照 `??` 语义保留），否则从 `texts[idx]` 随机抽一句。
pub fn pick_work_text(
    task: Option<&str>,
    texts: &[Vec<String>],
    idx: usize,
    rng: &mut dyn FnMut() -> f64,
) -> Option<String> {
    if let Some(task) = task {
        return Some(task.to_owned());
    }
    let group = texts.get(idx)?;
    pick(group, None, rng).map(str::to_owned)
}

/// 说话气泡的计时状态；`delay_ms` 为 `None` 表示不设自动收起。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BubbleHoldState {
    pub on: bool,
    /// 正在等的播报序号；`None` = 没在等语音。
    pub hold_seq: Option<u32>,
    /// 下一次自动收起还要等多久（ms）。
    pub delay_ms: Option<u64>,
}

/// 收起状态的初值。
pub const BUBBLE_HOLD_IDLE: BubbleHoldState = BubbleHoldState {
    on: false,
    hold_seq: None,
    delay_ms: None,
};

/// 收起计划的事件。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BubbleHoldEvent {
    Show { duration_ms: u64 },
    Hold { seq: u32 },
    Release { seq: u32 },
    Hide,
    Clear,
}

/// 推进一步收起计划；无事发生时返回原状态。
///
/// `duration_ms` 为 `u64`，上游 `Math.max(0, duration)` 的非负夹取已由类型保证。
pub fn reduce_bubble_hold(state: BubbleHoldState, event: BubbleHoldEvent) -> BubbleHoldState {
    match event {
        BubbleHoldEvent::Show { duration_ms } => BubbleHoldState {
            on: true,
            hold_seq: None,
            delay_ms: Some(duration_ms),
        },
        BubbleHoldEvent::Clear => BUBBLE_HOLD_IDLE,
        BubbleHoldEvent::Hide => {
            if state.on {
                BUBBLE_HOLD_IDLE
            } else {
                state
            }
        }
        BubbleHoldEvent::Hold { seq } => {
            if !state.on || state.hold_seq == Some(seq) {
                state
            } else {
                BubbleHoldState {
                    on: true,
                    hold_seq: Some(seq),
                    delay_ms: Some(BUBBLE_HOLD_MAX_MS),
                }
            }
        }
        BubbleHoldEvent::Release { seq } => {
            if !state.on || state.hold_seq != Some(seq) {
                state
            } else {
                BubbleHoldState {
                    on: true,
                    hold_seq: None,
                    delay_ms: Some(BUBBLE_HOLD_TAIL_MS),
                }
            }
        }
    }
}

/// 与 [`reduce_bubble_hold`] 相同，并给出「是否需要重排计时器」的变化标志。
///
/// 对应上游「无事发生返回同一引用」：`Show` 总是产生新状态（即使数值恰好相同也需重排定时器），
/// 其余事件按状态值是否变化判定。
pub fn reduce_bubble_hold_changed(
    state: BubbleHoldState,
    event: BubbleHoldEvent,
) -> (BubbleHoldState, bool) {
    let next = reduce_bubble_hold(state, event);
    let changed = matches!(event, BubbleHoldEvent::Show { .. }) || next != state;
    (next, changed)
}

/// 本地 `say` 输入（`image` 与 `url` 允许同时存在，渲染时 `url` 优先）。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LocalSay {
    pub text: String,
    pub image: Option<String>,
    pub url: Option<String>,
    pub duration: Option<u64>,
    pub anim: Option<bool>,
}

/// 驱动 GTK 气泡控件刷新/收起的状态变化事件。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BubbleEvent {
    HideWhisper,
    ShowWhisper,
    HideWork,
    /// 按内部状态重新评估/渲染当前槽位（调用方仍应以 `decide(input)` 为准）。
    RenderSlot(BubbleSlot),
}

/// 气泡状态：显隐、文本、说话保持状态机与各停留定时器。
#[derive(Clone, Debug)]
pub struct BubbleState {
    work_on: bool,
    work_terminal: bool,
    work_text: Option<String>,
    /// 工作气泡配的表情包名称（`None` = 只显示文字）。
    work_image: Option<String>,
    whisper_text: Option<String>,
    whisper_image: Option<String>,
    whisper_url: Option<String>,
    hold: BubbleHoldState,
    balance_on: bool,
    balance_text: Option<String>,
    env_on: bool,
    whisper_deadline: Option<Instant>,
    work_deadline: Option<Instant>,
    balance_deadline: Option<Instant>,
    env_deadline: Option<Instant>,
    pending: Vec<BubbleEvent>,
}

impl Default for BubbleState {
    fn default() -> Self {
        Self::new()
    }
}

impl BubbleState {
    pub fn new() -> Self {
        Self {
            work_on: false,
            work_terminal: false,
            work_text: None,
            work_image: None,
            whisper_text: None,
            whisper_image: None,
            whisper_url: None,
            hold: BUBBLE_HOLD_IDLE,
            balance_on: false,
            balance_text: None,
            env_on: false,
            whisper_deadline: None,
            work_deadline: None,
            balance_deadline: None,
            env_deadline: None,
            pending: Vec::new(),
        }
    }

    /// 点亮说话气泡；`duration == Some(0)` 直接返回（只联动动画，不碰气泡）。
    pub fn show_whisper(&mut self, say: &LocalSay, now: Instant) {
        if say.duration == Some(0) {
            return;
        }
        self.whisper_text = Some(say.text.clone());
        self.whisper_image = say.image.clone();
        self.whisper_url = say.url.clone();
        let duration_ms = say.duration.unwrap_or(BUBBLE_DURATION_MS);
        let next = reduce_bubble_hold(self.hold, BubbleHoldEvent::Show { duration_ms });
        self.hold = next;
        self.whisper_deadline = Some(now + Duration::from_millis(duration_ms));
        self.pending.push(BubbleEvent::ShowWhisper);
    }

    /// 当前说话气泡的文案与表情包（驱动协议 `state` 快照用）。
    pub fn whisper_content(&self) -> (Option<String>, Option<String>) {
        (self.whisper_text.clone(), self.whisper_image.clone())
    }

    /// 当前工作气泡文字（驱动协议 `state` 快照用）。
    pub fn work_content(&self) -> Option<String> {
        self.work_text.clone()
    }

    /// 收起说话气泡：清空文本/配图/链接并清掉保持状态与计时器。
    pub fn clear_whisper(&mut self) {
        self.whisper_text = None;
        self.whisper_image = None;
        self.whisper_url = None;
        self.hold = reduce_bubble_hold(self.hold, BubbleHoldEvent::Clear);
        self.whisper_deadline = None;
        self.pending.push(BubbleEvent::HideWhisper);
    }

    /// 更新工作气泡文本，显隐不动。
    pub fn update_work_text(&mut self, text: Option<String>) {
        if self.work_text == text {
            return;
        }
        self.work_text = text;
        if self.work_on {
            let slot = self.current_slot();
            self.pending.push(BubbleEvent::RenderSlot(slot));
        }
    }

    /// 设置/清空工作气泡的配图（表情包名称）；文字保持不动，配图缺失时调用方仍显示文字。
    pub fn update_work_image(&mut self, image: Option<String>) {
        if self.work_image == image {
            return;
        }
        self.work_image = image;
        if self.work_on {
            let slot = self.current_slot();
            self.pending.push(BubbleEvent::RenderSlot(slot));
        }
    }

    /// 点亮工作气泡：终态 10s 后自动收起，非终态常驻；重复调用先清旧定时器。
    pub fn light_work(&mut self, terminal: bool, now: Instant) {
        self.work_on = true;
        self.work_terminal = terminal;
        self.work_deadline = if terminal {
            Some(now + Duration::from_millis(BUBBLE_DURATION_MS))
        } else {
            None
        };
        let slot = self.current_slot();
        self.pending.push(BubbleEvent::RenderSlot(slot));
    }

    /// 收起工作气泡但保留文本。
    pub fn hide_work(&mut self) {
        self.work_deadline = None;
        self.work_on = false;
        self.pending.push(BubbleEvent::HideWork);
    }

    /// 回空闲：收起工作气泡并清空文本与配图。
    pub fn reset_work(&mut self) {
        self.work_deadline = None;
        self.work_on = false;
        self.work_terminal = false;
        self.work_text = None;
        self.work_image = None;
        self.pending.push(BubbleEvent::HideWork);
    }

    /// 数据源、套餐或提醒规则改变时，上一条额度提示不应再次露出。
    pub fn clear_balance(&mut self) {
        self.balance_on = false;
        self.balance_text = None;
        self.balance_deadline = None;
    }

    /// 点亮余额气泡并重置 10s 停留计时。
    pub fn show_balance(&mut self, text: &str, now: Instant) {
        self.balance_on = true;
        self.balance_text = Some(text.to_owned());
        self.balance_deadline = Some(now + Duration::from_millis(BUBBLE_DURATION_MS));
        let slot = self.current_slot();
        self.pending.push(BubbleEvent::RenderSlot(slot));
    }

    /// 点亮环境气泡并重置 10s 停留计时（原生输入恒 false，纯状态保留）。
    pub fn show_env(&mut self, now: Instant) {
        self.env_on = true;
        self.env_deadline = Some(now + Duration::from_millis(BUBBLE_DURATION_MS));
        let slot = self.current_slot();
        self.pending.push(BubbleEvent::RenderSlot(slot));
    }

    /// 推进计时器并取出待处理事件；过期只关闭显隐，不清文本。
    pub fn tick(&mut self, now: Instant) -> Vec<BubbleEvent> {
        let mut events = std::mem::take(&mut self.pending);

        if self
            .whisper_deadline
            .is_some_and(|deadline| now >= deadline)
        {
            self.whisper_deadline = None;
            let next = reduce_bubble_hold(self.hold, BubbleHoldEvent::Hide);
            if next != self.hold {
                self.hold = next;
                events.push(BubbleEvent::HideWhisper);
            }
        }

        if self.work_deadline.is_some_and(|deadline| now >= deadline) {
            self.work_deadline = None;
            if self.work_on {
                self.work_on = false;
                events.push(BubbleEvent::HideWork);
            }
        }

        let mut slot_dirty = false;
        if self
            .balance_deadline
            .is_some_and(|deadline| now >= deadline)
        {
            self.balance_deadline = None;
            if self.balance_on {
                self.balance_on = false;
                slot_dirty = true;
            }
        }
        if self.env_deadline.is_some_and(|deadline| now >= deadline) {
            self.env_deadline = None;
            if self.env_on {
                self.env_on = false;
                slot_dirty = true;
            }
        }
        if slot_dirty {
            let slot = self.current_slot();
            events.push(BubbleEvent::RenderSlot(slot));
        }

        events
    }

    /// 最近一个未到期定时器的截止时间；没有则 `None`。
    pub fn next_deadline(&self) -> Option<Instant> {
        self.whisper_deadline
            .into_iter()
            .chain(self.work_deadline)
            .chain(self.balance_deadline)
            .chain(self.env_deadline)
            .min()
    }

    /// 用内部状态覆盖输入里的显隐/文本/说话字段后决定当前槽位。
    ///
    /// `input` 提供面板开关、工作状态开关与余额/环境可用性；`work_terminal` 取输入与
    /// 最近一次 `light_work(terminal)` 的逻辑或。
    pub fn decide(&self, input: &BubbleSlotInput) -> BubbleSlot {
        decide_bubble_slot(&BubbleSlotInput {
            note_on: input.note_on,
            todo_on: input.todo_on,
            work_terminal: input.work_terminal || self.work_terminal,
            work_on: self.work_on,
            work_text: self.work_text.clone(),
            work_status_enabled: input.work_status_enabled,
            whisper_on: self.hold.on,
            whisper_text: self.whisper_text.clone(),
            balance_on: self.balance_on,
            balance_available: input.balance_available,
            balance_enabled: input.balance_enabled,
            balance_manual: input.balance_manual,
            env_on: self.env_on,
            env_available: input.env_available,
        })
    }

    /// 仅依据内部状态（外部面板关闭、余额/环境可用）估算当前槽位，用于事件提示与点击判定。
    fn current_slot(&self) -> BubbleSlot {
        self.decide(&BubbleSlotInput::default())
    }

    /// 工作气泡的会话跳转目标：仅当前挂的是 work/work-terminal、会话 id 合法且可聚焦时返回。
    pub fn click_target(
        &self,
        work_session_id: Option<&str>,
        focus_enabled: bool,
    ) -> Option<String> {
        if !focus_enabled {
            return None;
        }
        if !matches!(
            self.current_slot(),
            BubbleSlot::Work | BubbleSlot::WorkTerminal
        ) {
            return None;
        }
        let session_id = work_session_id?;
        if session_id.is_empty() || session_id == "unknown" {
            return None;
        }
        Some(session_id.to_owned())
    }

    pub fn work_on(&self) -> bool {
        self.work_on
    }

    pub fn work_terminal(&self) -> bool {
        self.work_terminal
    }

    pub fn work_text(&self) -> Option<&str> {
        self.work_text.as_deref()
    }

    pub fn work_image(&self) -> Option<&str> {
        self.work_image.as_deref()
    }

    pub fn whisper_on(&self) -> bool {
        self.hold.on
    }

    pub fn whisper_text(&self) -> Option<&str> {
        self.whisper_text.as_deref()
    }

    pub fn whisper_image(&self) -> Option<&str> {
        self.whisper_image.as_deref()
    }

    pub fn whisper_url(&self) -> Option<&str> {
        self.whisper_url.as_deref()
    }

    pub fn hold(&self) -> BubbleHoldState {
        self.hold
    }

    pub fn balance_on(&self) -> bool {
        self.balance_on
    }

    pub fn balance_text(&self) -> Option<&str> {
        self.balance_text.as_deref()
    }
    pub fn env_on(&self) -> bool {
        self.env_on
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(base: Instant, offset: u64) -> Instant {
        base + Duration::from_millis(offset)
    }

    fn say(text: &str, duration: Option<u64>) -> LocalSay {
        LocalSay {
            text: text.to_owned(),
            image: None,
            url: None,
            duration,
            anim: None,
        }
    }

    #[test]
    fn decide_priority_and_exact_conditions() {
        let default = BubbleSlotInput::default();
        assert_eq!(decide_bubble_slot(&default), BubbleSlot::None);

        // note > todo > 其余全部点亮
        let everything_on = BubbleSlotInput {
            note_on: true,
            todo_on: true,
            work_terminal: true,
            work_on: true,
            work_text: Some("跑完了".to_owned()),
            work_status_enabled: true,
            whisper_on: true,
            whisper_text: Some("在".to_owned()),
            balance_on: true,
            balance_available: true,
            balance_enabled: true,
            balance_manual: true,
            env_on: true,
            env_available: true,
        };
        assert_eq!(decide_bubble_slot(&everything_on), BubbleSlot::Note);
        assert_eq!(
            decide_bubble_slot(&BubbleSlotInput {
                note_on: false,
                ..everything_on.clone()
            }),
            BubbleSlot::Todo
        );

        // work-terminal 压过 whisper/balance/env，但四个条件缺一不可
        let terminal = BubbleSlotInput {
            work_terminal: true,
            work_on: true,
            work_text: Some("跑完了".to_owned()),
            ..Default::default()
        };
        assert_eq!(decide_bubble_slot(&terminal), BubbleSlot::WorkTerminal);
        assert_eq!(
            decide_bubble_slot(&BubbleSlotInput {
                whisper_on: true,
                whisper_text: Some("在".to_owned()),
                balance_on: true,
                env_on: true,
                ..terminal.clone()
            }),
            BubbleSlot::WorkTerminal
        );
        // workTerminal 关闭时仍可能落到普通 work 槽（非终态常驻）
        assert_eq!(
            decide_bubble_slot(&BubbleSlotInput {
                work_terminal: false,
                ..terminal.clone()
            }),
            BubbleSlot::Work
        );
        for broken in [
            BubbleSlotInput {
                work_on: false,
                ..terminal.clone()
            },
            BubbleSlotInput {
                work_text: None,
                ..terminal.clone()
            },
            BubbleSlotInput {
                work_text: Some(String::new()),
                ..terminal.clone()
            },
            BubbleSlotInput {
                work_status_enabled: false,
                ..terminal.clone()
            },
        ] {
            assert_eq!(decide_bubble_slot(&broken), BubbleSlot::None);
        }

        // whisper 压过 balance/env/work；空串与 None 视为无气泡
        let whisper = BubbleSlotInput {
            whisper_on: true,
            whisper_text: Some("在".to_owned()),
            ..Default::default()
        };
        assert_eq!(decide_bubble_slot(&whisper), BubbleSlot::Whisper);
        let lower = BubbleSlotInput {
            balance_on: true,
            env_on: true,
            work_on: true,
            work_text: Some("干活中".to_owned()),
            ..Default::default()
        };
        assert_eq!(
            decide_bubble_slot(&BubbleSlotInput {
                whisper_on: true,
                whisper_text: Some("在".to_owned()),
                ..lower.clone()
            }),
            BubbleSlot::Whisper
        );
        assert_eq!(
            decide_bubble_slot(&BubbleSlotInput {
                whisper_on: true,
                whisper_text: Some(String::new()),
                ..lower.clone()
            }),
            BubbleSlot::Balance
        );
        assert_eq!(
            decide_bubble_slot(&BubbleSlotInput {
                whisper_on: false,
                whisper_text: Some("在".to_owned()),
                ..Default::default()
            }),
            BubbleSlot::None
        );

        // balance 压过 env/work；需要可用数据且开关或手动请求
        let balance = BubbleSlotInput {
            balance_on: true,
            ..Default::default()
        };
        assert_eq!(decide_bubble_slot(&balance), BubbleSlot::Balance);
        assert_eq!(
            decide_bubble_slot(&BubbleSlotInput {
                balance_enabled: false,
                ..balance.clone()
            }),
            BubbleSlot::None
        );
        assert_eq!(
            decide_bubble_slot(&BubbleSlotInput {
                balance_enabled: false,
                balance_manual: true,
                ..balance.clone()
            }),
            BubbleSlot::Balance
        );
        assert_eq!(
            decide_bubble_slot(&BubbleSlotInput {
                balance_available: false,
                ..balance.clone()
            }),
            BubbleSlot::None
        );
        assert_eq!(
            decide_bubble_slot(&BubbleSlotInput {
                balance_on: true,
                env_on: true,
                work_on: true,
                work_text: Some("干活中".to_owned()),
                ..Default::default()
            }),
            BubbleSlot::Balance
        );

        // env 压过非终态 work；无数据时不成立
        let env = BubbleSlotInput {
            env_on: true,
            work_on: true,
            work_text: Some("干活中".to_owned()),
            ..Default::default()
        };
        assert_eq!(decide_bubble_slot(&env), BubbleSlot::Env);
        assert_eq!(
            decide_bubble_slot(&BubbleSlotInput {
                env_available: false,
                ..env
            }),
            BubbleSlot::Work
        );

        // work 需要 workOn + workText 非空 + workStatusEnabled；空白串为真值
        assert_eq!(
            decide_bubble_slot(&BubbleSlotInput {
                work_on: true,
                work_text: Some("干活中".to_owned()),
                ..Default::default()
            }),
            BubbleSlot::Work
        );
        assert_eq!(
            decide_bubble_slot(&BubbleSlotInput {
                work_on: true,
                work_text: Some(" ".to_owned()),
                ..Default::default()
            }),
            BubbleSlot::Work
        );
        for broken in [
            BubbleSlotInput {
                work_on: true,
                work_text: Some("干活中".to_owned()),
                work_status_enabled: false,
                ..Default::default()
            },
            BubbleSlotInput {
                work_on: true,
                work_text: Some(String::new()),
                ..Default::default()
            },
            BubbleSlotInput {
                work_on: true,
                work_text: None,
                ..Default::default()
            },
            BubbleSlotInput {
                work_on: false,
                work_text: Some("干活中".to_owned()),
                ..Default::default()
            },
        ] {
            assert_eq!(decide_bubble_slot(&broken), BubbleSlot::None);
        }
    }

    #[test]
    fn pick_work_text_prefers_task_and_uses_injected_rng() {
        let calls = std::cell::Cell::new(0u32);
        let mut rng = || {
            calls.set(calls.get() + 1);
            0.0
        };
        let texts = vec![vec!["甲".to_owned(), "乙".to_owned()], vec![]];
        assert_eq!(
            pick_work_text(Some("任务"), &texts, 0, &mut rng),
            Some("任务".to_owned())
        );
        // task 为空串也按 ?? 语义保留，且不取随机组
        assert_eq!(
            pick_work_text(Some(""), &texts, 0, &mut rng),
            Some(String::new())
        );
        assert_eq!(calls.get(), 0);

        // 空组与越界索引不消耗随机数
        assert_eq!(pick_work_text(None, &texts, 1, &mut rng), None);
        assert_eq!(pick_work_text(None, &texts, 9, &mut rng), None);
        assert_eq!(pick_work_text(None, &[], 0, &mut rng), None);
        assert_eq!(calls.get(), 0);

        let mut half = || 0.5;
        assert_eq!(
            pick_work_text(None, &texts, 0, &mut half),
            Some("乙".to_owned())
        );
        let mut zero = || 0.0;
        assert_eq!(
            pick_work_text(None, &texts, 0, &mut zero),
            Some("甲".to_owned())
        );
        let mut near_one = || 0.999_999;
        assert_eq!(
            pick_work_text(None, &texts, 0, &mut near_one),
            Some("乙".to_owned())
        );
        // 越界随机值夹到最后一项而不是 panic
        let mut one = || 1.0;
        assert_eq!(
            pick_work_text(None, &texts, 0, &mut one),
            Some("乙".to_owned())
        );
    }

    #[test]
    fn bubble_hold_state_machine_no_op_and_changed_flag() {
        let idle = BUBBLE_HOLD_IDLE;
        assert!(!idle.on);
        assert_eq!(idle.hold_seq, None);
        assert_eq!(idle.delay_ms, None);

        let shown = reduce_bubble_hold(
            BUBBLE_HOLD_IDLE,
            BubbleHoldEvent::Show {
                duration_ms: 10_000,
            },
        );
        assert_eq!(
            shown,
            BubbleHoldState {
                on: true,
                hold_seq: None,
                delay_ms: Some(10_000),
            }
        );
        assert_eq!(
            reduce_bubble_hold(BUBBLE_HOLD_IDLE, BubbleHoldEvent::Show { duration_ms: 0 }).delay_ms,
            Some(0)
        );

        // hide：点亮 → IDLE；未点亮原样
        assert_eq!(
            reduce_bubble_hold(shown, BubbleHoldEvent::Hide),
            BUBBLE_HOLD_IDLE
        );
        assert_eq!(
            reduce_bubble_hold(BUBBLE_HOLD_IDLE, BubbleHoldEvent::Hide),
            BUBBLE_HOLD_IDLE
        );
        assert_eq!(
            reduce_bubble_hold_changed(BUBBLE_HOLD_IDLE, BubbleHoldEvent::Hide),
            (BUBBLE_HOLD_IDLE, false)
        );

        // clear：无论此前在等什么一律回到 IDLE
        let held = reduce_bubble_hold(shown, BubbleHoldEvent::Hold { seq: 1 });
        assert_eq!(
            reduce_bubble_hold(held, BubbleHoldEvent::Clear),
            BUBBLE_HOLD_IDLE
        );
        assert_eq!(
            reduce_bubble_hold_changed(BUBBLE_HOLD_IDLE, BubbleHoldEvent::Clear),
            (BUBBLE_HOLD_IDLE, false)
        );
        assert!(reduce_bubble_hold_changed(shown, BubbleHoldEvent::Clear).1);

        // hold：挂起改等上限；同 seq 重复通知不重置
        assert_eq!(
            held,
            BubbleHoldState {
                on: true,
                hold_seq: Some(1),
                delay_ms: Some(BUBBLE_HOLD_MAX_MS),
            }
        );
        assert_eq!(
            reduce_bubble_hold_changed(held, BubbleHoldEvent::Hold { seq: 1 }),
            (held, false)
        );
        assert_eq!(
            reduce_bubble_hold_changed(shown, BubbleHoldEvent::Hold { seq: 1 }),
            (held, true)
        );

        // release：同 seq 留尾巴；旧 seq 不生效
        let released = reduce_bubble_hold(held, BubbleHoldEvent::Release { seq: 1 });
        assert_eq!(
            released,
            BubbleHoldState {
                on: true,
                hold_seq: None,
                delay_ms: Some(BUBBLE_HOLD_TAIL_MS),
            }
        );
        assert_eq!(
            reduce_bubble_hold_changed(held, BubbleHoldEvent::Release { seq: 1 }),
            (released, true)
        );
        assert_eq!(
            reduce_bubble_hold_changed(held, BubbleHoldEvent::Release { seq: 2 }),
            (held, false)
        );

        // 未点亮时的 hold / release 忽略，绝不凭空点亮
        assert_eq!(
            reduce_bubble_hold_changed(BUBBLE_HOLD_IDLE, BubbleHoldEvent::Hold { seq: 1 }),
            (BUBBLE_HOLD_IDLE, false)
        );
        assert_eq!(
            reduce_bubble_hold_changed(BUBBLE_HOLD_IDLE, BubbleHoldEvent::Release { seq: 1 }),
            (BUBBLE_HOLD_IDLE, false)
        );

        // show 清掉上一句挂起；即使数值相同也视为需要重排计时器
        assert_eq!(
            reduce_bubble_hold(held, BubbleHoldEvent::Show { duration_ms: 3_000 }),
            BubbleHoldState {
                on: true,
                hold_seq: None,
                delay_ms: Some(3_000),
            }
        );
        let (next, changed) = reduce_bubble_hold_changed(
            shown,
            BubbleHoldEvent::Show {
                duration_ms: 10_000,
            },
        );
        assert_eq!(next, shown);
        assert!(changed);
    }

    #[test]
    fn whisper_timer_and_clear() {
        let base = Instant::now();
        let mut state = BubbleState::default();
        assert_eq!(state.decide(&BubbleSlotInput::default()), BubbleSlot::None);
        assert_eq!(state.next_deadline(), None);

        state.show_whisper(
            &LocalSay {
                text: "嗨".to_owned(),
                image: Some("smile".to_owned()),
                url: Some("https://example.test/a.png".to_owned()),
                duration: None,
                anim: None,
            },
            base,
        );
        assert_eq!(state.whisper_text(), Some("嗨"));
        assert_eq!(state.whisper_image(), Some("smile"));
        assert_eq!(state.whisper_url(), Some("https://example.test/a.png"));
        assert_eq!(
            state.hold(),
            BubbleHoldState {
                on: true,
                hold_seq: None,
                delay_ms: Some(BUBBLE_DURATION_MS),
            }
        );
        assert_eq!(state.next_deadline(), Some(ms(base, 10_000)));
        assert_eq!(
            state.decide(&BubbleSlotInput::default()),
            BubbleSlot::Whisper
        );
        assert_eq!(state.tick(base), vec![BubbleEvent::ShowWhisper]);
        assert!(state.tick(ms(base, 9_999)).is_empty());
        assert_eq!(
            state.decide(&BubbleSlotInput::default()),
            BubbleSlot::Whisper
        );
        assert_eq!(state.tick(ms(base, 10_000)), vec![BubbleEvent::HideWhisper]);
        assert!(!state.whisper_on());
        assert_eq!(state.hold(), BUBBLE_HOLD_IDLE);
        // 定时期满只关闭，不清文本与配图
        assert_eq!(state.whisper_text(), Some("嗨"));
        assert_eq!(state.whisper_image(), Some("smile"));
        assert_eq!(state.whisper_url(), Some("https://example.test/a.png"));
        assert_eq!(state.next_deadline(), None);
        assert_eq!(state.decide(&BubbleSlotInput::default()), BubbleSlot::None);
        assert!(state.tick(ms(base, 20_000)).is_empty());

        // clear 清文本并回 IDLE
        let mut state = BubbleState::default();
        state.show_whisper(&say("要清了", None), base);
        let _ = state.tick(base);
        state.clear_whisper();
        assert_eq!(state.whisper_text(), None);
        assert_eq!(state.whisper_image(), None);
        assert_eq!(state.whisper_url(), None);
        assert_eq!(state.hold(), BUBBLE_HOLD_IDLE);
        assert_eq!(state.next_deadline(), None);
        assert_eq!(state.tick(ms(base, 1_000)), vec![BubbleEvent::HideWhisper]);
        assert_eq!(state.decide(&BubbleSlotInput::default()), BubbleSlot::None);
    }

    #[test]
    fn whisper_zero_duration_and_custom_duration_reset() {
        let base = Instant::now();
        let mut state = BubbleState::default();
        state.show_whisper(&say("只联动", Some(0)), base);
        assert_eq!(state.whisper_text(), None);
        assert_eq!(state.hold(), BUBBLE_HOLD_IDLE);
        assert_eq!(state.next_deadline(), None);
        assert!(state.tick(base).is_empty());

        // 已有说话气泡时 duration=0 不覆盖文本、配图，也不重置计时
        let mut state = BubbleState::default();
        state.show_whisper(&say("旧台词", Some(5_000)), base);
        let _ = state.tick(base);
        state.show_whisper(
            &LocalSay {
                text: "只联动".to_owned(),
                image: Some("new".to_owned()),
                url: None,
                duration: Some(0),
                anim: Some(false),
            },
            ms(base, 1_000),
        );
        assert_eq!(state.whisper_text(), Some("旧台词"));
        assert_eq!(state.whisper_image(), None);
        assert_eq!(state.next_deadline(), Some(ms(base, 5_000)));
        assert!(state.tick(ms(base, 1_000)).is_empty());
        assert_eq!(state.tick(ms(base, 5_000)), vec![BubbleEvent::HideWhisper]);

        // 自定义时长重触发：旧定时器被清，新计时从 now 起算
        let mut state = BubbleState::default();
        state.show_whisper(&say("一", Some(5_000)), base);
        let _ = state.tick(base);
        state.show_whisper(&say("二", Some(5_000)), ms(base, 3_000));
        assert_eq!(state.whisper_text(), Some("二"));
        assert_eq!(state.next_deadline(), Some(ms(base, 8_000)));
        let _ = state.tick(ms(base, 3_000));
        assert!(state.tick(ms(base, 5_000)).is_empty());
        assert_eq!(state.tick(ms(base, 8_000)), vec![BubbleEvent::HideWhisper]);
    }

    #[test]
    fn work_bubble_lifecycle_and_terminal_timeout() {
        let base = Instant::now();
        let mut state = BubbleState::default();

        // 非终态常驻，无定时器
        state.update_work_text(Some("干活中".to_owned()));
        assert!(state.tick(base).is_empty());
        state.light_work(false, base);
        assert!(state.work_on());
        assert!(!state.work_terminal());
        assert_eq!(state.next_deadline(), None);
        assert_eq!(
            state.tick(base),
            vec![BubbleEvent::RenderSlot(BubbleSlot::Work)]
        );
        assert_eq!(state.decide(&BubbleSlotInput::default()), BubbleSlot::Work);
        assert_eq!(
            state.decide(&BubbleSlotInput {
                work_status_enabled: false,
                ..Default::default()
            }),
            BubbleSlot::None
        );
        assert!(state.tick(ms(base, 60_000)).is_empty());
        assert_eq!(state.decide(&BubbleSlotInput::default()), BubbleSlot::Work);

        // 终态 10s 后仅关闭、不清文本
        let mut state = BubbleState::default();
        state.update_work_text(Some("跑完了".to_owned()));
        state.light_work(true, base);
        assert_eq!(
            state.tick(base),
            vec![BubbleEvent::RenderSlot(BubbleSlot::WorkTerminal)]
        );
        assert_eq!(state.next_deadline(), Some(ms(base, 10_000)));
        assert_eq!(
            state.decide(&BubbleSlotInput::default()),
            BubbleSlot::WorkTerminal
        );
        assert_eq!(
            state.decide(&BubbleSlotInput {
                work_terminal: false,
                ..Default::default()
            }),
            BubbleSlot::WorkTerminal
        );
        assert!(state.tick(ms(base, 9_999)).is_empty());
        assert_eq!(state.tick(ms(base, 10_000)), vec![BubbleEvent::HideWork]);
        assert!(!state.work_on());
        assert_eq!(state.work_text(), Some("跑完了"));
        assert!(state.work_terminal());
        assert_eq!(state.next_deadline(), None);
        assert_eq!(state.decide(&BubbleSlotInput::default()), BubbleSlot::None);
        // 同状态后续 tick 只更新文本，不重新点亮
        state.update_work_text(Some("跑完了（新）".to_owned()));
        assert_eq!(state.work_text(), Some("跑完了（新）"));
        assert!(state.tick(ms(base, 12_000)).is_empty());
        assert_eq!(state.decide(&BubbleSlotInput::default()), BubbleSlot::None);
    }

    #[test]
    fn work_image_follows_work_bubble_and_clears_on_reset() {
        let base = Instant::now();
        let mut state = BubbleState::default();
        state.update_work_text(Some("跑完了".to_owned()));
        state.light_work(true, base);
        assert_eq!(
            state.tick(base),
            vec![BubbleEvent::RenderSlot(BubbleSlot::WorkTerminal)]
        );
        assert_eq!(state.work_image(), None);

        // 配图变化只在可见时重新渲染；文字保持不变。
        state.update_work_image(Some("可爱".to_owned()));
        assert_eq!(state.work_image(), Some("可爱"));
        assert_eq!(state.work_text(), Some("跑完了"));
        assert_eq!(
            state.tick(base),
            vec![BubbleEvent::RenderSlot(BubbleSlot::WorkTerminal)]
        );
        // 同值不重复排队。
        state.update_work_image(Some("可爱".to_owned()));
        assert!(state.tick(base).is_empty());
        assert_eq!(
            state.decide(&BubbleSlotInput::default()),
            BubbleSlot::WorkTerminal,
            "配图不改变槽位判定"
        );
        // 收起只关显隐，配图时间到期后保留；回空闲才清空配图。
        assert_eq!(state.tick(ms(base, 10_000)), vec![BubbleEvent::HideWork]);
        assert_eq!(state.work_image(), Some("可爱"));
        state.reset_work();
        assert_eq!(state.work_image(), None);
        assert_eq!(state.work_text(), None);
    }

    #[test]
    fn light_work_clears_old_timer_and_hide_reset_semantics() {
        let base = Instant::now();
        let mut state = BubbleState::default();
        state.update_work_text(Some("跑完了".to_owned()));
        state.light_work(true, base);
        let _ = state.tick(base);
        state.light_work(true, ms(base, 5_000));
        let _ = state.tick(ms(base, 5_000));
        assert_eq!(state.next_deadline(), Some(ms(base, 15_000)));
        assert!(state.tick(ms(base, 10_000)).is_empty());
        assert_eq!(state.tick(ms(base, 15_000)), vec![BubbleEvent::HideWork]);

        // 非终态点亮会清掉旧终态定时器
        let mut state = BubbleState::default();
        state.update_work_text(Some("干活中".to_owned()));
        state.light_work(true, base);
        let _ = state.tick(base);
        state.light_work(false, ms(base, 2_000));
        assert_eq!(state.next_deadline(), None);
        let _ = state.tick(ms(base, 2_000));
        assert!(state.tick(ms(base, 30_000)).is_empty());
        assert!(state.work_on());

        // hideWork：清定时器并 off，保留文本
        let mut state = BubbleState::default();
        state.update_work_text(Some("跑完了".to_owned()));
        state.light_work(true, base);
        let _ = state.tick(base);
        state.hide_work();
        assert!(!state.work_on());
        assert_eq!(state.work_text(), Some("跑完了"));
        assert_eq!(state.next_deadline(), None);
        assert_eq!(state.tick(ms(base, 1_000)), vec![BubbleEvent::HideWork]);
        assert_eq!(state.decide(&BubbleSlotInput::default()), BubbleSlot::None);

        // resetWork = hideWork + 清文本
        let mut state = BubbleState::default();
        state.update_work_text(Some("跑完了".to_owned()));
        state.light_work(true, base);
        let _ = state.tick(base);
        state.reset_work();
        assert!(!state.work_on());
        assert!(!state.work_terminal());
        assert_eq!(state.work_text(), None);
        assert_eq!(state.next_deadline(), None);
        assert_eq!(state.tick(ms(base, 1_000)), vec![BubbleEvent::HideWork]);
        assert_eq!(state.decide(&BubbleSlotInput::default()), BubbleSlot::None);
    }

    #[test]
    fn update_work_text_refreshes_only_when_visible_and_changed() {
        let base = Instant::now();
        let mut state = BubbleState::default();
        state.update_work_text(Some("一".to_owned()));
        assert!(state.tick(base).is_empty());
        state.light_work(false, base);
        assert_eq!(
            state.tick(base),
            vec![BubbleEvent::RenderSlot(BubbleSlot::Work)]
        );
        state.update_work_text(Some("二".to_owned()));
        assert_eq!(state.work_text(), Some("二"));
        assert_eq!(
            state.tick(ms(base, 1)),
            vec![BubbleEvent::RenderSlot(BubbleSlot::Work)]
        );
        state.update_work_text(Some("二".to_owned()));
        assert!(state.tick(ms(base, 2)).is_empty());
    }

    #[test]
    fn balance_and_env_timers_retrigger_and_priority() {
        let base = Instant::now();
        let mut state = BubbleState::default();
        state.show_balance("余额 80%", base);
        assert!(state.balance_on());
        assert_eq!(state.balance_text(), Some("余额 80%"));
        assert_eq!(state.next_deadline(), Some(ms(base, 10_000)));
        assert_eq!(
            state.decide(&BubbleSlotInput::default()),
            BubbleSlot::Balance
        );
        assert_eq!(
            state.decide(&BubbleSlotInput {
                balance_available: false,
                ..Default::default()
            }),
            BubbleSlot::None
        );
        assert_eq!(
            state.decide(&BubbleSlotInput {
                balance_enabled: false,
                ..Default::default()
            }),
            BubbleSlot::None
        );
        assert_eq!(
            state.decide(&BubbleSlotInput {
                balance_enabled: false,
                balance_manual: true,
                ..Default::default()
            }),
            BubbleSlot::Balance
        );
        assert_eq!(
            state.tick(base),
            vec![BubbleEvent::RenderSlot(BubbleSlot::Balance)]
        );

        // 重触发重置 10s
        state.show_balance("余额 90%", ms(base, 5_000));
        let _ = state.tick(ms(base, 5_000));
        assert_eq!(state.next_deadline(), Some(ms(base, 15_000)));
        assert!(state.tick(ms(base, 14_999)).is_empty());
        assert_eq!(
            state.tick(ms(base, 15_000)),
            vec![BubbleEvent::RenderSlot(BubbleSlot::None)]
        );
        assert!(!state.balance_on());
        assert_eq!(state.next_deadline(), None);

        let mut state = BubbleState::default();
        state.show_env(base);
        assert!(state.env_on());
        assert_eq!(state.decide(&BubbleSlotInput::default()), BubbleSlot::Env);
        assert_eq!(
            state.tick(base),
            vec![BubbleEvent::RenderSlot(BubbleSlot::Env)]
        );
        state.show_env(ms(base, 2_000));
        let _ = state.tick(ms(base, 2_000));
        assert_eq!(state.next_deadline(), Some(ms(base, 12_000)));
        assert!(state.tick(ms(base, 11_999)).is_empty());
        assert_eq!(
            state.tick(ms(base, 12_000)),
            vec![BubbleEvent::RenderSlot(BubbleSlot::None)]
        );
        assert!(!state.env_on());

        // balance 压过 env；whisper 压过 balance
        let mut state = BubbleState::default();
        state.show_balance("余额 80%", base);
        state.show_env(base);
        let _ = state.tick(base);
        assert_eq!(
            state.decide(&BubbleSlotInput::default()),
            BubbleSlot::Balance
        );
        state.show_whisper(&say("在", None), base);
        let _ = state.tick(base);
        assert_eq!(
            state.decide(&BubbleSlotInput::default()),
            BubbleSlot::Whisper
        );
    }

    #[test]
    fn tick_handles_earliest_deadline_first() {
        let base = Instant::now();
        let mut state = BubbleState::default();
        state.show_whisper(&say("嗨", Some(3_000)), base);
        state.update_work_text(Some("跑完了".to_owned()));
        state.light_work(true, base);
        state.show_env(base);
        let _ = state.tick(base);
        assert_eq!(state.next_deadline(), Some(ms(base, 3_000)));

        assert_eq!(state.tick(ms(base, 3_000)), vec![BubbleEvent::HideWhisper]);
        assert_eq!(state.next_deadline(), Some(ms(base, 10_000)));

        assert_eq!(
            state.tick(ms(base, 10_000)),
            vec![
                BubbleEvent::HideWork,
                BubbleEvent::RenderSlot(BubbleSlot::None)
            ]
        );
        assert_eq!(state.next_deadline(), None);
    }

    #[test]
    fn state_decide_overrides_dynamic_input_fields() {
        let base = Instant::now();
        let mut state = BubbleState::default();
        assert_eq!(
            state.decide(&BubbleSlotInput {
                note_on: true,
                ..Default::default()
            }),
            BubbleSlot::Note
        );
        state.update_work_text(Some("干活中".to_owned()));
        state.light_work(false, base);
        assert_eq!(
            state.decide(&BubbleSlotInput {
                work_on: false,
                work_text: None,
                work_status_enabled: true,
                ..Default::default()
            }),
            BubbleSlot::Work
        );
        state.show_whisper(&say("在", None), base);
        assert_eq!(
            state.decide(&BubbleSlotInput {
                whisper_on: false,
                whisper_text: None,
                ..Default::default()
            }),
            BubbleSlot::Whisper
        );
        assert_eq!(
            state.decide(&BubbleSlotInput {
                note_on: true,
                todo_on: true,
                ..Default::default()
            }),
            BubbleSlot::Note
        );
        assert_eq!(
            state.decide(&BubbleSlotInput {
                todo_on: true,
                ..Default::default()
            }),
            BubbleSlot::Todo
        );
    }

    #[test]
    fn click_target_checks_slot_session_and_focus() {
        let base = Instant::now();
        let mut state = BubbleState::default();
        assert_eq!(state.click_target(Some("s1"), true), None);

        state.update_work_text(Some("干活中".to_owned()));
        state.light_work(false, base);
        assert_eq!(state.click_target(Some("s1"), true), Some("s1".to_owned()));
        assert_eq!(state.click_target(Some("s1"), false), None);
        assert_eq!(state.click_target(None, true), None);
        assert_eq!(state.click_target(Some(""), true), None);
        assert_eq!(state.click_target(Some("unknown"), true), None);

        // 说话气泡压过非终态工作：当前不可跳会话
        state.show_whisper(&say("在", None), base);
        assert_eq!(
            state.decide(&BubbleSlotInput::default()),
            BubbleSlot::Whisper
        );
        assert_eq!(state.click_target(Some("s1"), true), None);

        // 终态工作压过说话：仍可跳会话
        let mut state = BubbleState::default();
        state.update_work_text(Some("跑完了".to_owned()));
        state.light_work(true, base);
        state.show_whisper(&say("在", None), base);
        assert_eq!(
            state.decide(&BubbleSlotInput::default()),
            BubbleSlot::WorkTerminal
        );
        assert_eq!(state.click_target(Some("s2"), true), Some("s2".to_owned()));

        // 无文本即使 work_on 也不构成工作气泡
        let mut state = BubbleState::default();
        state.light_work(false, base);
        assert_eq!(state.click_target(Some("s1"), true), None);
    }
}
