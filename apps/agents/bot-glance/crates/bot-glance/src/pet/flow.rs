//! 动画流：随机链掷骰、播完分支、睡觉联动、说话与点击回应。
//!
//! 纯判定（`decide_ended_cue` / `decide_next_animation`）与宿主状态操作分离：所有可变动作经
//! [`FlowPort`] 交给实例，随机入口显式接受 RNG。工作状态输入在 M9.4 接入，这里先保留
//! [`WorkState`] / [`WorkStatusSnapshot`] 与恢复逻辑。

use super::config::{Animations, EventSlot, Facing, Weights};
use super::lines::WorkLine;
use super::pickers::{
    is_event_anim, next_work_status_anim, pick, pick_category_action, pick_event_slot, pick_slot,
    pool_includes, roll_kind, RollKind,
};
use super::sleep::{SleepCmd, SleepMachine, SleepPhase, SleepState};
use std::cell::RefCell;

pub use super::status::{WorkState, WorkStatusSnapshot};

/// 播完之后该做什么（6 种 cue；`ignore` 由适配层用 `None` 表示）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EndedCue {
    WorkRotate(String),
    WorkReplay,
    EventDone,
    Turn,
    InteractionDone,
    Random,
}

/// 走位尝试结果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MoveOutcome {
    Busy,
    Unreachable,
    Ok(String),
}

/// 一次自播的决策结果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NextAnimation {
    pub kind: String,
    pub anim: Option<String>,
    pub play: bool,
}

/// 缺省随机源（仅给不带 rng 的规格接口用；运行时与确定性测试走 `_with_rng`）。
///
/// 实现放在 [`pickers::default_random`]，与用户台词包共用同一个进程内掷骰。
pub fn default_random() -> f64 {
    super::pickers::default_random()
}

/// 决定播完之后进哪条分支（§3.2.2 签名；随机轮换使用缺省随机源）。
pub fn decide_ended_cue(
    anims: &Animations,
    current: &str,
    work_state: Option<WorkState>,
) -> EndedCue {
    let mut rng = default_random;
    decide_ended_cue_with_rng(anims, current, work_state, &mut rng)
}

/// 同 [`decide_ended_cue`]，随机源显式注入。
pub fn decide_ended_cue_with_rng(
    anims: &Animations,
    current: &str,
    work_state: Option<WorkState>,
    rng: &mut dyn FnMut() -> f64,
) -> EndedCue {
    let is_event = is_event_anim(&anims.events, current);
    if is_event {
        if work_state.is_some_and(|state| !state.is_terminal()) {
            let pool = anims
                .events
                .get("workStatus")
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            if let Some(next) = next_work_status_anim(pool, current, rng) {
                return EndedCue::WorkRotate(next);
            }
            if pool_includes(pool, current) {
                return EndedCue::WorkReplay;
            }
        }
        return EndedCue::EventDone;
    }
    if anims.turn.iter().any(|name| name == current) {
        return EndedCue::Turn;
    }
    if anims.drag.iter().any(|name| name == current)
        || anims.clicks.iter().any(|name| name == current)
        || anims.impacts.iter().any(|name| name == current)
    {
        return EndedCue::InteractionDone;
    }
    EndedCue::Random
}

/// 决定下一个自播动画（§3.2.2 签名；随机选择使用缺省随机源）。
pub fn decide_next_animation(
    kind: RollKind,
    anims: &Animations,
    facing: Facing,
    current: &str,
    mov: Option<&MoveOutcome>,
) -> NextAnimation {
    let mut rng = default_random;
    decide_next_animation_with_rng(kind, anims, facing, current, mov, &mut rng)
}

/// 同 [`decide_next_animation`]，随机源显式注入。
pub fn decide_next_animation_with_rng(
    kind: RollKind,
    anims: &Animations,
    facing: Facing,
    current: &str,
    mov: Option<&MoveOutcome>,
    rng: &mut dyn FnMut() -> f64,
) -> NextAnimation {
    match kind {
        RollKind::Idle => NextAnimation {
            kind: "IDLE".to_owned(),
            anim: pick(&anims.idle, Some(current), rng).map(str::to_owned),
            play: true,
        },
        RollKind::Turn => NextAnimation {
            kind: "TURN".to_owned(),
            anim: pick(&anims.turn, Some(current), rng).map(str::to_owned),
            play: true,
        },
        RollKind::Move => match mov {
            Some(MoveOutcome::Busy) => NextAnimation {
                kind: "MOVES".to_owned(),
                anim: None,
                play: false,
            },
            Some(MoveOutcome::Ok(name)) => NextAnimation {
                kind: "MOVES".to_owned(),
                anim: Some(name.clone()),
                play: false,
            },
            Some(MoveOutcome::Unreachable) | None => category_decision(anims, facing, current, rng),
        },
        RollKind::Action => category_decision(anims, facing, current, rng),
    }
}

fn category_decision(
    anims: &Animations,
    facing: Facing,
    current: &str,
    rng: &mut dyn FnMut() -> f64,
) -> NextAnimation {
    match pick_category_action(&anims.categories, &anims.idle, facing, current, rng) {
        Some((id, name)) => NextAnimation {
            kind: id,
            anim: Some(name),
            play: true,
        },
        None => NextAnimation {
            kind: "FALLBACK".to_owned(),
            anim: None,
            play: true,
        },
    }
}

/// 动画流对宿主实例的访问口（§3.2.2 方法清单的唯一来源；`on_front_ready` 不属于本 trait）。
pub trait FlowPort {
    fn is_frozen(&self) -> bool;
    fn sleeping(&self) -> bool;
    fn sleep_phase(&self) -> Option<SleepPhase>;
    fn anims(&self) -> &Animations;
    fn weights(&self) -> &Weights;
    fn fixed_enabled(&self) -> bool;
    fn work_status(&self) -> Option<&WorkStatusSnapshot>;
    fn current_anim(&self) -> &str;
    fn facing(&self) -> Facing;
    fn set_facing(&mut self, facing: Facing);
    fn set_anim(&mut self, name: &str);
    fn set_once(&mut self, once: bool);
    fn bump_seq(&mut self);
    fn stop_motion(&mut self);
    fn try_walk(&mut self) -> MoveOutcome;
    fn show_whisper(
        &mut self,
        text: &str,
        image: Option<&str>,
        url: Option<&str>,
        duration_ms: Option<u64>,
    );
    fn hide_work(&mut self);
    fn log(&self, message: &str);
    fn report(&mut self, message: &str);
    /// 工作状态气泡开关（`pets[].workStatusEnabled`）；关闭时整拍跳过。
    fn work_status_enabled(&self) -> bool;
    /// 条目级 `workStatusTexts`（外层索引 = 档位，每档多句候选）。
    fn work_texts(&self) -> &[Vec<String>];
    /// 用户台词包对该档位的覆盖；缺省读全局词库，测试可注入固定词库。
    fn work_line(&self, state: WorkState) -> WorkLine {
        super::lines::work_line(state)
    }
    /// 更新工作气泡文本（显隐不动）。
    fn update_work_text(&mut self, text: Option<String>);
    /// 可用于工作气泡配图的本地表情包名称（缺图/未配置时为空）。
    fn work_memes(&self) -> Vec<String>;
    /// 设置/清空工作气泡配图（表情包名称）；`None` 只显示文字。
    fn update_work_image(&mut self, image: Option<String>);
    /// 点亮工作气泡；终态带 10s 停留计时。
    fn light_work(&mut self, terminal: bool);
    /// 回空闲：收起工作气泡并清空文本。
    fn reset_work(&mut self);
    /// `stopLoopingFront`：把当前循环中的工作动画改成播完即停。
    fn stop_looping_front(&mut self);
}

/// 点击挤压标记的独立端口（不进入 §3.2.2 的 [`FlowPort`] 方法清单）。
pub trait SquashPort {
    fn mark_squash(&mut self);
}

/// 点击在睡觉状态下的分支（原生统一采用桌面端顺序）。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClickDispatch {
    /// 醒着：普通点击回应。
    Normal,
    /// 入睡过渡（Start）：取消这次入睡，再按普通点击处理（不播 end）。
    CancelSleepThenNormal,
    /// 真睡着（Loop）或醒来过渡（End）：挤压 + 叫醒，不播点击回应。
    WakeAndSquash,
}

/// 按睡觉阶段把一次点击分流。
pub fn click_dispatch(phase: Option<SleepPhase>) -> ClickDispatch {
    match phase {
        None => ClickDispatch::Normal,
        Some(SleepPhase::Start) => ClickDispatch::CancelSleepThenNormal,
        Some(SleepPhase::Loop | SleepPhase::End) => ClickDispatch::WakeAndSquash,
    }
}

/// 睡眠时拖拽动画池为空（只拖不换源，位置照常跟随）。
pub fn drag_pool(anims: &Animations, sleeping: bool) -> &[String] {
    if sleeping {
        &[]
    } else {
        &anims.drag
    }
}

/// 睡眠时松手回 idle 的动画池为空。
pub fn idle_pool(anims: &Animations, sleeping: bool) -> &[String] {
    if sleeping {
        &[]
    } else {
        &anims.idle
    }
}

/// 撞击动画开关：配置关掉或睡着时整段不播。
pub fn impact_enabled(configured_enabled: bool, sleeping: bool) -> bool {
    configured_enabled && !sleeping
}

/// 运动端口使用的动画池选择（`MotionCtx` 接线与单测共用）。
#[derive(Clone, Copy, Debug)]
pub struct MotionPools<'a> {
    pub drag: &'a [String],
    pub idle: &'a [String],
    pub click: &'a [String],
    pub impact_enabled: bool,
}

/// 睡眠中只抑制拖拽/回待机/撞击动画，点击回应池保留给睡眠点击分支判断。
pub fn motion_pools<'a>(
    anims: &'a Animations,
    configured_impact_enabled: bool,
    sleeping: bool,
) -> MotionPools<'a> {
    MotionPools {
        drag: drag_pool(anims, sleeping),
        idle: idle_pool(anims, sleeping),
        click: &anims.clicks,
        impact_enabled: impact_enabled(configured_impact_enabled, sleeping),
    }
}

/// idle 稳态下每隔多少段播完插播一次随机链（默认 6，约每分钟一次）。
pub const DEFAULT_IDLE_INTERLUDE_COOLDOWN: u32 = 6;

/// 动画流控制器：随机链本身无状态，只记录工作状态消费进度（tick 与上一档位）
/// 与 idle 稳态已连续播放的段数。
#[derive(Clone, Debug)]
pub struct AnimationFlow {
    prev_work_tick: Option<u64>,
    prev_work_state: Option<WorkState>,
    idle_streak: u32,
    cooldown: u32,
}

impl Default for AnimationFlow {
    fn default() -> Self {
        Self::new()
    }
}

impl AnimationFlow {
    /// 新建动画流控制器，插播冷却取默认值。
    pub fn new() -> Self {
        Self::new_with_cooldown(DEFAULT_IDLE_INTERLUDE_COOLDOWN)
    }

    /// 以指定插播冷却新建（`0` 等价于每段都掷随机链，供测试使用）。
    pub fn new_with_cooldown(cooldown: u32) -> Self {
        Self {
            prev_work_tick: None,
            prev_work_state: None,
            idle_streak: 0,
            cooldown,
        }
    }

    /// 冷却未到：继续在 idle 池内换源（排除当前），保持 once=true + bump_seq。
    /// idle 必须 Once：Loop 的 EOS 返回 Seek 不置 ended，会永久停在单段 idle。
    fn resume_idle_steady(&mut self, port: &mut dyn FlowPort, rng: &mut dyn FnMut() -> f64) {
        let Some(name) =
            pick(&port.anims().idle, Some(port.current_anim()), rng).map(str::to_owned)
        else {
            // 空 idle 池无可续播目标：不 bump_seq，避免空转推进序号。
            return;
        };
        port.set_anim(&name);
        port.set_once(true);
        port.bump_seq();
    }

    /// 消费工作状态快照：档位变化换动画并点亮气泡，同档更新文本，回空闲收起并
    /// `stopLoopingFront`。`tick` 未变、冻结/睡觉、配置关闭时跳过（tick 仍记已消费）。
    pub fn consume_work_status(
        &mut self,
        port: &mut dyn FlowPort,
        snapshot: &WorkStatusSnapshot,
        tick: u64,
        rng: &mut dyn FnMut() -> f64,
    ) {
        if self.prev_work_tick == Some(tick) {
            return;
        }
        self.prev_work_tick = Some(tick);
        if port.is_frozen() || port.sleeping() {
            return;
        }
        if !port.work_status_enabled() {
            return;
        }
        let Some(state) = snapshot.state else {
            let pool = port
                .anims()
                .events
                .get("workStatus")
                .cloned()
                .unwrap_or_default();
            if pool_includes(&pool, port.current_anim()) {
                port.stop_looping_front();
            }
            port.log(&format!(
                "workStatus {}->null 播完即停（回待机，收起气泡）",
                self.prev_work_state
                    .map_or("null".to_owned(), |state| state.as_str().to_owned())
            ));
            self.prev_work_state = None;
            port.reset_work();
            return;
        };
        let pool = port
            .anims()
            .events
            .get("workStatus")
            .cloned()
            .unwrap_or_default();
        if pool.is_empty() {
            port.report("配置缺少 animations.events.workStatus，无法播放工作状态动画");
            return;
        }
        let idx = state.index();
        let Some(slot) = pool.get(idx).cloned() else {
            port.report(&format!(
                "work-status 档位索引越界：state={} idx={idx}",
                state.as_str()
            ));
            return;
        };
        let current = port.current_anim().to_owned();
        let Some(name) = pick_slot(&slot, Some(&current), rng) else {
            port.report("work-status 档位动画池为空，无法播放工作状态动画");
            return;
        };
        let state_changed = self.prev_work_state != Some(state);
        port.log(&format!(
            "workStatus {}->{}    {}",
            self.prev_work_state
                .map_or("null".to_owned(), |state| state.as_str().to_owned()),
            state.as_str(),
            name
        ));
        self.prev_work_state = Some(state);
        port.stop_motion();
        // 同档位且没有新的任务详情时保留当前气泡文字：工具调用之间（call → result → call）
        // 不再反复回落到随机气氛台词，避免气泡文字来回闪动。
        // 用户台词包覆盖了这个档位就只用用户句子，不与素材包/内置台词混合；空数组静默到
        // 连配图也不发。
        let mut silent = false;
        if state_changed || snapshot.task.is_some() {
            let text = match port.work_line(state) {
                WorkLine::Custom(text) => Some(text),
                WorkLine::Silent => {
                    silent = true;
                    None
                }
                WorkLine::Default => {
                    // 台词取池规则与 Alma 路径共用：中文优先素材包台词，英文或素材缺失回退内置台词。
                    let pool = crate::backend_runtime::work_phrase_pool(state, port.work_texts());
                    super::bubble::pick_work_text(snapshot.task.as_deref(), &[pool], 0, rng)
                }
            };
            port.update_work_text(text);
        }
        // 完成/出错/等待档位切换时随机配一张表情包；同档位的后续事件不重抽，避免每帧换图。
        if state_changed {
            let image = if silent {
                None
            } else {
                super::memes::random_name_for_state(&port.work_memes(), state, rng)
            };
            port.update_work_image(image);
        }
        let terminal = state.is_terminal();
        if state_changed {
            port.light_work(terminal);
        }
        let rotating = !terminal && matches!(slot, EventSlot::Many(ref names) if names.len() > 1);
        port.set_once(terminal || rotating);
        port.set_anim(&name);
    }

    fn apply_sleep_cmd(port: &mut dyn FlowPort, command: SleepCmd) {
        match command {
            SleepCmd::StopMotion => port.stop_motion(),
            SleepCmd::HideWork => port.hide_work(),
            SleepCmd::Play { anim, once } => {
                port.set_once(once);
                port.set_anim(&anim);
                port.bump_seq();
            }
        }
    }

    /// 按权重掷骰选择下一段自播动画；无论 `play` 真假都 `once=true` + `bump_seq`。
    pub fn pick_next(&mut self, port: &mut dyn FlowPort, rng: &mut dyn FnMut() -> f64) {
        if port.is_frozen() || port.sleeping() {
            return;
        }
        let roll = rng();
        let kind = roll_kind(roll, port.weights(), port.fixed_enabled());
        let mov = if kind == RollKind::Move {
            Some(port.try_walk())
        } else {
            None
        };
        let facing = port.facing();
        let current = port.current_anim().to_owned();
        let decision =
            decide_next_animation_with_rng(kind, port.anims(), facing, &current, mov.as_ref(), rng);
        let target = decision.anim.as_deref().unwrap_or("移动进行中(不重播)");
        port.log(&format!(
            "facing={} roll={roll:.4} -> [{}] {target}",
            match facing {
                Facing::Left => "left",
                Facing::Right => "right",
            },
            decision.kind
        ));
        if decision.play {
            if let Some(anim) = decision.anim {
                port.set_anim(&anim);
            }
        }
        port.set_once(true);
        port.bump_seq();
    }

    /// 按播完判定改状态；先消费睡觉状态机的 ended，再看 cue（`None` = ignore）。
    pub fn apply_ended_cue(
        &mut self,
        cue: Option<EndedCue>,
        sleep: &RefCell<SleepMachine>,
        port: &mut dyn FlowPort,
        rng: &mut dyn FnMut() -> f64,
    ) {
        let ended = sleep.borrow_mut().consume_ended();
        if ended.handled {
            if let Some(command) = ended.play {
                Self::apply_sleep_cmd(port, command);
            }
            if ended.hand_back_random {
                self.pick_next(port, rng);
            }
            return;
        }
        let Some(cue) = cue else {
            return;
        };
        match cue {
            EndedCue::WorkRotate(anim) => {
                port.set_once(true);
                port.set_anim(&anim);
                port.bump_seq();
            }
            EndedCue::WorkReplay => {
                port.set_once(false);
                port.bump_seq();
            }
            EndedCue::EventDone | EndedCue::InteractionDone => {
                if self.resume_work_status_anim(port, rng) {
                    return;
                }
                // 互动/事件结束后回到 idle 稳态：重置冷却计数，避免跨交互残留导致过早插播。
                self.idle_streak = 0;
                let next =
                    pick(&port.anims().idle, Some(port.current_anim()), rng).map(str::to_owned);
                if let Some(name) = next {
                    port.set_anim(&name);
                }
                port.set_once(true);
                port.bump_seq();
            }
            EndedCue::Turn => {
                let next = port.facing().flipped();
                port.set_facing(next);
                self.pick_next(port, rng);
            }
            EndedCue::Random => {
                // idle 播完默认续播 idle 稳态；只有冷却走满才掷随机链插播动作/转头/走位。
                // idle 必须 Once（见 resume_idle_steady），EOS 是唯一的换源驱动。
                if self.idle_streak >= self.cooldown {
                    self.idle_streak = 0;
                    self.pick_next(port, rng);
                } else {
                    self.idle_streak += 1;
                    self.resume_idle_steady(port, rng);
                }
            }
        }
    }

    /// 非终态工作状态回到档位循环；只 setOnce + setAnim，不 bumpSeq。
    pub fn resume_work_status_anim(
        &mut self,
        port: &mut dyn FlowPort,
        rng: &mut dyn FnMut() -> f64,
    ) -> bool {
        if port.is_frozen() || port.sleeping() {
            return false;
        }
        let Some(state) = port.work_status().and_then(|snapshot| snapshot.state) else {
            return false;
        };
        if state.is_terminal() {
            return false;
        }
        let pool = match port.anims().events.get("workStatus") {
            Some(pool) if !pool.is_empty() => pool.clone(),
            _ => return false,
        };
        let Some(slot) = pool.get(state.index()) else {
            return false;
        };
        let current = port.current_anim().to_owned();
        let Some(name) = pick_slot(slot, Some(&current), rng) else {
            return false;
        };
        let rotating = matches!(slot, EventSlot::Many(names) if names.len() > 1);
        port.log(&format!("互动结束恢复状态动画: {name}"));
        port.set_once(rotating);
        port.set_anim(&name);
        true
    }

    /// 说一句：抽碎碎念动画并弹气泡；睡着或 `anim == Some(false)` 只弹气泡。
    /// whisper 池缺失且需要动画时直接返回（连气泡也不弹，保持上游兼容边界）。
    #[allow(
        clippy::too_many_arguments,
        reason = "speak wires the flow ports, optional payload fields, and rng in one call"
    )]
    pub fn speak(
        &mut self,
        text: &str,
        image: Option<&str>,
        url: Option<&str>,
        duration_ms: Option<u64>,
        anim: Option<bool>,
        port: &mut dyn FlowPort,
        rng: &mut dyn FnMut() -> f64,
    ) {
        let mut name: Option<String> = None;
        if anim != Some(false) && !port.sleeping() {
            let pool = port
                .anims()
                .events
                .get("whisper")
                .cloned()
                .unwrap_or_default();
            if pool.is_empty() {
                port.log("配置缺少 animations.events.whisper，无法播放碎碎念动画");
                return;
            }
            let current = port.current_anim().to_owned();
            let slot = pick_event_slot(&pool, Some(&current), rng).cloned();
            if let Some(slot) = slot {
                name = pick_slot(&slot, Some(&current), rng);
            }
        }
        let _ = text;
        port.log(&format!(
            "whisper{}",
            match &name {
                Some(name) => format!(" -> [{name}]"),
                None => " （不联动动画）".to_owned(),
            }
        ));
        if let Some(name) = &name {
            port.stop_motion();
            port.set_once(true);
            port.set_anim(name);
        }
        port.show_whisper(text, image, url, duration_ms);
    }

    /// 应用睡觉叶子并执行状态机产出的命令。
    pub fn apply_sleep(
        &mut self,
        state: &SleepState,
        sleep: &RefCell<SleepMachine>,
        port: &mut dyn FlowPort,
    ) {
        let commands = sleep.borrow_mut().apply(state);
        for command in commands {
            Self::apply_sleep_cmd(port, command);
        }
    }

    /// 普通点击回应：停走位 → `once=true` → 空池直接返回 → 抽 clicks → 挤压 → bump → 换源。
    pub fn on_click<P>(&mut self, port: &mut P, rng: &mut dyn FnMut() -> f64) -> Option<String>
    where
        P: FlowPort + SquashPort + ?Sized,
    {
        port.stop_motion();
        port.set_once(true);
        let clicks = port.anims().clicks.clone();
        if clicks.is_empty() {
            return None;
        }
        let name = pick(&clicks, None, rng)?.to_owned();
        port.log(&format!("-> [CLICK] {name}"));
        port.mark_squash();
        port.bump_seq();
        port.set_anim(&name);
        Some(name)
    }

    /// 解冻恢复：睡觉时原生显式拦截（保持睡姿），否则先恢复工作档位循环，再退回 idle 一次。
    pub fn on_resume(&mut self, port: &mut dyn FlowPort, rng: &mut dyn FnMut() -> f64) -> bool {
        if port.sleeping() {
            return false;
        }
        if self.resume_work_status_anim(port, rng) {
            return true;
        }
        let next = pick(&port.anims().idle, Some(port.current_anim()), rng).map(str::to_owned);
        if let Some(name) = next {
            port.set_anim(&name);
            port.set_once(true);
            port.bump_seq();
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pet::config::{Category, MoveSpec, MovesConfig, SleepSet};
    use crate::pet::sleep::SleepMachine;
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::rc::Rc;

    fn animations() -> Animations {
        Animations {
            idle: vec!["idle1".to_owned(), "idle2".to_owned()],
            turn: vec!["turn1".to_owned()],
            drag: vec!["drag1".to_owned()],
            clicks: vec!["click1".to_owned(), "click2".to_owned()],
            impacts: vec!["impact1".to_owned()],
            moves: MovesConfig {
                default: BTreeMap::new(),
                actions: vec![MoveSpec {
                    name: "walk1".to_owned(),
                    params: BTreeMap::new(),
                }],
            },
            categories: vec![Category {
                id: "wave".to_owned(),
                weight: 1.0,
                no_mirror: false,
                actions: vec!["wave1".to_owned()],
            }],
            events: BTreeMap::from([
                (
                    "workStatus".to_owned(),
                    vec![
                        EventSlot::Many(vec!["ws-a".to_owned(), "ws-b".to_owned()]),
                        EventSlot::One("ws-working".to_owned()),
                        EventSlot::One("ws-result".to_owned()),
                        EventSlot::One("ws-waiting".to_owned()),
                        EventSlot::One("ws-success".to_owned()),
                        EventSlot::One("ws-error".to_owned()),
                    ],
                ),
                (
                    "balance".to_owned(),
                    vec![EventSlot::One("bal1".to_owned())],
                ),
                (
                    "whisper".to_owned(),
                    vec![EventSlot::Many(vec![
                        "whisper-a".to_owned(),
                        "whisper-b".to_owned(),
                    ])],
                ),
            ]),
            sleep: Some(vec![SleepSet {
                start: vec!["sleep-start".to_owned()],
                loop_names: vec!["sleep-loop".to_owned()],
                end: vec!["sleep-end".to_owned()],
            }]),
            baifan: None,
        }
    }

    fn weights() -> Weights {
        Weights {
            idle: 10.0,
            turn: 5.0,
            move_anim: 5.0,
        }
    }

    type WhisperCall = (String, Option<String>, Option<String>, Option<u64>);

    struct FakePort {
        anims: Animations,
        weights: Weights,
        fixed: bool,
        frozen: bool,
        anim: String,
        once: bool,
        seq: u64,
        facing: Facing,
        sleep: Rc<RefCell<SleepMachine>>,
        work_status: Option<WorkStatusSnapshot>,
        work_status_enabled: bool,
        work_texts: Vec<Vec<String>>,
        work_line: WorkLine,
        work_text: Option<String>,
        work_memes: Vec<String>,
        work_image: Option<String>,
        light_work_calls: Vec<bool>,
        reset_work_calls: u32,
        stop_looping_calls: u32,
        walk_outcome: MoveOutcome,
        walk_play_on_ok: bool,
        trail: Vec<String>,
        whispers: Vec<WhisperCall>,
        logs: Vec<String>,
        squash_marks: u32,
    }

    impl FakePort {
        fn new(anims: Animations) -> Self {
            Self {
                anims,
                weights: weights(),
                fixed: false,
                frozen: false,
                anim: "idle2".to_owned(),
                once: true,
                seq: 0,
                facing: Facing::Left,
                sleep: Rc::new(RefCell::new(SleepMachine::new())),
                work_status: None,
                work_status_enabled: true,
                work_texts: Vec::new(),
                work_line: WorkLine::Default,
                work_text: None,
                work_memes: Vec::new(),
                work_image: None,
                light_work_calls: Vec::new(),
                reset_work_calls: 0,
                stop_looping_calls: 0,
                walk_outcome: MoveOutcome::Unreachable,
                walk_play_on_ok: true,
                trail: Vec::new(),
                whispers: Vec::new(),
                logs: Vec::new(),
                squash_marks: 0,
            }
        }
    }

    fn rng_values(values: &[f64]) -> impl FnMut() -> f64 + '_ {
        let mut index = 0;
        move || {
            let value = values.get(index).copied().unwrap_or(0.0);
            index += 1;
            value
        }
    }

    fn apply_ended(
        flow: &AnimationFlow,
        cue: Option<EndedCue>,
        port: &mut FakePort,
        rng: &mut dyn FnMut() -> f64,
    ) {
        let sleep = Rc::clone(&port.sleep);
        flow.clone().apply_ended_cue(cue, &sleep, port, rng);
    }

    fn apply_sleep_state(flow: &AnimationFlow, state: &SleepState, port: &mut FakePort) {
        let sleep = Rc::clone(&port.sleep);
        flow.clone().apply_sleep(state, &sleep, port);
    }

    impl FlowPort for FakePort {
        fn is_frozen(&self) -> bool {
            self.frozen
        }
        fn sleeping(&self) -> bool {
            self.sleep.borrow().sleeping()
        }
        fn sleep_phase(&self) -> Option<SleepPhase> {
            self.sleep.borrow().phase()
        }
        fn anims(&self) -> &Animations {
            &self.anims
        }
        fn weights(&self) -> &Weights {
            &self.weights
        }
        fn fixed_enabled(&self) -> bool {
            self.fixed
        }
        fn work_status(&self) -> Option<&WorkStatusSnapshot> {
            self.work_status.as_ref()
        }
        fn current_anim(&self) -> &str {
            &self.anim
        }
        fn facing(&self) -> Facing {
            self.facing
        }
        fn set_facing(&mut self, facing: Facing) {
            self.facing = facing;
            self.trail.push(format!(
                "facing:{}",
                match facing {
                    Facing::Left => "left",
                    Facing::Right => "right",
                }
            ));
        }
        fn set_anim(&mut self, name: &str) {
            self.anim = name.to_owned();
            self.trail.push(format!("anim:{name}"));
        }
        fn set_once(&mut self, once: bool) {
            self.once = once;
            self.trail.push(format!("once:{once}"));
        }
        fn bump_seq(&mut self) {
            self.seq += 1;
            self.trail.push("seq".to_owned());
        }
        fn stop_motion(&mut self) {
            self.trail.push("stopMotion".to_owned());
        }
        fn try_walk(&mut self) -> MoveOutcome {
            self.trail.push("tryWalk".to_owned());
            if let MoveOutcome::Ok(name) = self.walk_outcome.clone() {
                if self.walk_play_on_ok {
                    self.once = true;
                    self.anim = name.clone();
                    self.trail.push(format!("play:{name}"));
                }
            }
            self.walk_outcome.clone()
        }
        fn show_whisper(
            &mut self,
            text: &str,
            image: Option<&str>,
            url: Option<&str>,
            duration_ms: Option<u64>,
        ) {
            self.whispers.push((
                text.to_owned(),
                image.map(str::to_owned),
                url.map(str::to_owned),
                duration_ms,
            ));
        }
        fn hide_work(&mut self) {
            self.trail.push("hideWork".to_owned());
        }
        fn log(&self, message: &str) {
            let _ = message;
        }
        fn report(&mut self, message: &str) {
            self.logs.push(message.to_owned());
        }
        fn work_status_enabled(&self) -> bool {
            self.work_status_enabled
        }
        fn work_texts(&self) -> &[Vec<String>] {
            &self.work_texts
        }
        fn work_line(&self, _state: WorkState) -> WorkLine {
            self.work_line.clone()
        }
        fn update_work_text(&mut self, text: Option<String>) {
            self.work_text = text;
            self.trail.push(format!("workText:{:?}", self.work_text));
        }
        fn work_memes(&self) -> Vec<String> {
            self.work_memes.clone()
        }
        fn update_work_image(&mut self, image: Option<String>) {
            self.work_image = image;
            self.trail.push(format!("workImage:{:?}", self.work_image));
        }
        fn light_work(&mut self, terminal: bool) {
            self.light_work_calls.push(terminal);
            self.trail.push(format!("lightWork:{terminal}"));
        }
        fn reset_work(&mut self) {
            self.reset_work_calls += 1;
            self.trail.push("resetWork".to_owned());
        }
        fn stop_looping_front(&mut self) {
            self.stop_looping_calls += 1;
            self.trail.push("stopLoopingFront".to_owned());
        }
    }

    impl SquashPort for FakePort {
        fn mark_squash(&mut self) {
            self.squash_marks += 1;
            self.trail.push("squash".to_owned());
        }
    }

    #[test]
    fn decide_next_animation_matches_next_animation_cases() {
        let anims = animations();
        let mut rng = || 0.0;
        let idle = decide_next_animation_with_rng(
            RollKind::Idle,
            &anims,
            Facing::Left,
            "idle2",
            None,
            &mut rng,
        );
        assert_eq!(idle.kind, "IDLE");
        assert_eq!(idle.anim.as_deref(), Some("idle1"));
        assert!(idle.play);

        let mut single = animations();
        single.idle = vec!["only".to_owned()];
        let mut rng = || 0.0;
        let decision = decide_next_animation_with_rng(
            RollKind::Idle,
            &single,
            Facing::Left,
            "only",
            None,
            &mut rng,
        );
        assert_eq!(decision.anim.as_deref(), Some("only"));

        let mut rng = || 0.0;
        let turn = decide_next_animation_with_rng(
            RollKind::Turn,
            &anims,
            Facing::Left,
            "idle2",
            None,
            &mut rng,
        );
        assert_eq!(turn.kind, "TURN");
        assert_eq!(turn.anim.as_deref(), Some("turn1"));
        assert!(turn.play);

        let mut rng = || 0.0;
        let busy = decide_next_animation_with_rng(
            RollKind::Move,
            &anims,
            Facing::Left,
            "idle2",
            Some(&MoveOutcome::Busy),
            &mut rng,
        );
        assert_eq!(
            busy,
            NextAnimation {
                kind: "MOVES".to_owned(),
                anim: None,
                play: false
            }
        );
        let ok = decide_next_animation_with_rng(
            RollKind::Move,
            &anims,
            Facing::Left,
            "idle2",
            Some(&MoveOutcome::Ok("walk2".to_owned())),
            &mut rng,
        );
        assert_eq!(
            ok,
            NextAnimation {
                kind: "MOVES".to_owned(),
                anim: Some("walk2".to_owned()),
                play: false
            }
        );
        let failed = decide_next_animation_with_rng(
            RollKind::Move,
            &anims,
            Facing::Left,
            "idle2",
            Some(&MoveOutcome::Unreachable),
            &mut rng,
        );
        assert_eq!(
            failed,
            NextAnimation {
                kind: "wave".to_owned(),
                anim: Some("wave1".to_owned()),
                play: true
            }
        );

        let mut rng = || 0.0;
        let action = decide_next_animation_with_rng(
            RollKind::Action,
            &anims,
            Facing::Left,
            "idle2",
            None,
            &mut rng,
        );
        assert_eq!(action.kind, "wave");
        assert_eq!(action.anim.as_deref(), Some("wave1"));

        let mut no_categories = animations();
        no_categories.categories.clear();
        let mut rng = || 0.0;
        let fallback = decide_next_animation_with_rng(
            RollKind::Action,
            &no_categories,
            Facing::Left,
            "idle2",
            None,
            &mut rng,
        );
        assert_eq!(fallback.kind, "FALLBACK");
        assert_eq!(fallback.anim.as_deref(), Some("idle1"));
        assert!(fallback.play);

        let mut empty_idle = animations();
        empty_idle.categories.clear();
        empty_idle.idle.clear();
        let mut rng = || 0.0;
        let empty = decide_next_animation_with_rng(
            RollKind::Action,
            &empty_idle,
            Facing::Left,
            "idle2",
            None,
            &mut rng,
        );
        assert_eq!(empty.kind, "FALLBACK");
        assert_eq!(empty.anim, None);
    }

    #[test]
    fn decide_ended_cue_matches_cues_cases_and_new_corrections() {
        let anims = animations();
        let mut rng = || 0.999;
        assert_eq!(
            decide_ended_cue_with_rng(&anims, "idle1", None, &mut rng),
            EndedCue::Random
        );
        assert_eq!(
            decide_ended_cue_with_rng(&anims, "turn1", None, &mut rng),
            EndedCue::Turn
        );
        for interaction in ["drag1", "click1", "impact1"] {
            assert_eq!(
                decide_ended_cue_with_rng(&anims, interaction, None, &mut rng),
                EndedCue::InteractionDone
            );
        }
        assert_eq!(
            decide_ended_cue_with_rng(&anims, "ws-a", Some(WorkState::Working), &mut rng),
            EndedCue::WorkRotate("ws-b".to_owned())
        );
        // 新增：终态/空闲对多候选都回 EventDone
        for state in [None, Some(WorkState::Success), Some(WorkState::Error)] {
            assert_eq!(
                decide_ended_cue_with_rng(&anims, "ws-a", state, &mut rng),
                EndedCue::EventDone,
                "state={state:?}"
            );
        }
        // 新增：单候选 workStatus + 非终态 → WorkReplay
        assert_eq!(
            decide_ended_cue_with_rng(&anims, "ws-working", Some(WorkState::Working), &mut rng),
            EndedCue::WorkReplay
        );
        assert_eq!(
            decide_ended_cue_with_rng(&anims, "bal1", Some(WorkState::Working), &mut rng),
            EndedCue::EventDone
        );
    }

    #[test]
    fn spec_signature_defaults_delegate_to_injected_rng_variants() {
        let anims = animations();
        assert_eq!(decide_ended_cue(&anims, "turn1", None), EndedCue::Turn);
        assert_eq!(decide_ended_cue(&anims, "idle1", None), EndedCue::Random);
        assert_eq!(
            decide_ended_cue(&anims, "ws-working", Some(WorkState::Working)),
            EndedCue::WorkReplay
        );
        assert_eq!(
            decide_ended_cue(&anims, "ws-a", Some(WorkState::Error)),
            EndedCue::EventDone
        );

        assert_eq!(
            decide_next_animation(
                RollKind::Move,
                &anims,
                Facing::Left,
                "idle2",
                Some(&MoveOutcome::Busy)
            ),
            NextAnimation {
                kind: "MOVES".to_owned(),
                anim: None,
                play: false
            }
        );
        assert_eq!(
            decide_next_animation(
                RollKind::Move,
                &anims,
                Facing::Left,
                "idle2",
                Some(&MoveOutcome::Ok("walk2".to_owned()))
            ),
            NextAnimation {
                kind: "MOVES".to_owned(),
                anim: Some("walk2".to_owned()),
                play: false
            }
        );
        assert_eq!(
            decide_next_animation(RollKind::Turn, &anims, Facing::Left, "idle2", None),
            NextAnimation {
                kind: "TURN".to_owned(),
                anim: Some("turn1".to_owned()),
                play: true
            }
        );
        assert_eq!(
            decide_next_animation(RollKind::Action, &anims, Facing::Left, "idle2", None),
            NextAnimation {
                kind: "wave".to_owned(),
                anim: Some("wave1".to_owned()),
                play: true
            }
        );
    }

    #[test]
    fn pick_next_guards_frozen_sleeping_and_bumps_seq_even_on_busy_move() {
        let flow = AnimationFlow::new();
        let mut port = FakePort::new(animations());
        let calls = std::cell::Cell::new(0u32);
        let mut rng = || {
            calls.set(calls.get() + 1);
            0.0
        };
        port.frozen = true;
        flow.clone().pick_next(&mut port, &mut rng);
        assert_eq!(calls.get(), 0);
        port.frozen = false;
        port.sleep
            .borrow_mut()
            .apply(&SleepState::Asleep(crate::pet::sleep::SleepSetNames {
                start: "sleep-start".to_owned(),
                loop_anim: "sleep-loop".to_owned(),
                end: "sleep-end".to_owned(),
            }));
        flow.clone().pick_next(&mut port, &mut rng);
        assert_eq!(calls.get(), 0);

        // move 档占用中：仍 once=true + bumpSeq，且不切动画
        let mut port = FakePort::new(animations());
        port.weights = Weights {
            idle: 0.0,
            turn: 0.0,
            move_anim: 100.0,
        };
        port.walk_outcome = MoveOutcome::Busy;
        port.trail.clear();
        let mut rng = rng_values(&[0.0]);
        flow.clone().pick_next(&mut port, &mut rng);
        assert_eq!(
            port.trail,
            vec![
                "tryWalk".to_owned(),
                "once:true".to_owned(),
                "seq".to_owned()
            ]
        );
        assert_eq!(port.anim, "idle2");
        assert_eq!(port.seq, 1);

        // move 成功：walk 先 play，随后 flow 只补 once+seq
        let mut port = FakePort::new(animations());
        port.weights = Weights {
            idle: 0.0,
            turn: 0.0,
            move_anim: 100.0,
        };
        port.walk_outcome = MoveOutcome::Ok("walk1".to_owned());
        port.trail.clear();
        let mut rng = rng_values(&[0.0]);
        flow.clone().pick_next(&mut port, &mut rng);
        assert_eq!(
            port.trail,
            vec![
                "tryWalk".to_owned(),
                "play:walk1".to_owned(),
                "once:true".to_owned(),
                "seq".to_owned()
            ]
        );
        assert_eq!(port.anim, "walk1");
        assert_eq!(port.seq, 1);
    }

    #[test]
    fn pick_next_handles_idle_action_and_empty_pool() {
        let flow = AnimationFlow::new();
        let mut port = FakePort::new(animations());
        port.weights = Weights {
            idle: 100.0,
            turn: 0.0,
            move_anim: 0.0,
        };
        port.trail.clear();
        let mut rng = rng_values(&[0.5, 0.0]);
        flow.clone().pick_next(&mut port, &mut rng);
        assert_eq!(
            port.trail,
            vec![
                "anim:idle1".to_owned(),
                "once:true".to_owned(),
                "seq".to_owned()
            ]
        );
        assert_eq!(port.anim, "idle1");

        // 空池：返回 None 不换源，但仍 once+seq
        let mut anims = animations();
        anims.idle.clear();
        anims.turn.clear();
        anims.drag.clear();
        anims.clicks.clear();
        anims.impacts.clear();
        anims.categories.clear();
        anims.events.clear();
        let mut port = FakePort::new(anims);
        port.weights = Weights {
            idle: 100.0,
            turn: 0.0,
            move_anim: 0.0,
        };
        port.trail.clear();
        let mut rng = rng_values(&[0.5, 0.0]);
        flow.clone().pick_next(&mut port, &mut rng);
        assert_eq!(port.trail, vec!["once:true".to_owned(), "seq".to_owned()]);
    }

    #[test]
    fn apply_ended_cue_consumes_sleep_before_ignore_and_handles_turn_and_work() {
        let flow = AnimationFlow::new();
        let mut port = FakePort::new(animations());
        let asleep = SleepState::Asleep(crate::pet::sleep::SleepSetNames {
            start: "sleep-start".to_owned(),
            loop_anim: "sleep-loop".to_owned(),
            end: "sleep-end".to_owned(),
        });
        let _ = port.sleep.borrow_mut().apply(&asleep);
        port.trail.clear();
        let mut rng = rng_values(&[0.0]);
        // cue = None（拖拽/冻结 ignore），但 sleep Start 仍推进到 Loop
        apply_ended(&flow, None, &mut port, &mut rng);
        assert_eq!(
            port.trail,
            vec![
                "once:false".to_owned(),
                "anim:sleep-loop".to_owned(),
                "seq".to_owned()
            ]
        );
        assert_eq!(port.sleep.borrow().phase(), Some(SleepPhase::Loop));

        // work-rotate
        let mut port = FakePort::new(animations());
        port.work_status = Some(WorkStatusSnapshot {
            state: Some(WorkState::Working),
            ..Default::default()
        });
        port.anim = "ws-a".to_owned();
        port.trail.clear();
        let mut rng = rng_values(&[0.0]);
        apply_ended(
            &flow,
            Some(EndedCue::WorkRotate("ws-b".to_owned())),
            &mut port,
            &mut rng,
        );
        assert_eq!(
            port.trail,
            vec![
                "once:true".to_owned(),
                "anim:ws-b".to_owned(),
                "seq".to_owned()
            ]
        );

        // work-replay：只 setOnce(false)+bumpSeq
        let mut port = FakePort::new(animations());
        port.trail.clear();
        apply_ended(&flow, Some(EndedCue::WorkReplay), &mut port, &mut rng);
        assert_eq!(port.trail, vec!["once:false".to_owned(), "seq".to_owned()]);

        // event-done：先 resumeWork 成功 → setOnce+setAnim，不 bumpSeq
        let mut port = FakePort::new(animations());
        port.work_status = Some(WorkStatusSnapshot {
            state: Some(WorkState::Thinking),
            ..Default::default()
        });
        port.anim = "ws-a".to_owned();
        port.trail.clear();
        let mut rng = rng_values(&[0.999]);
        apply_ended(&flow, Some(EndedCue::EventDone), &mut port, &mut rng);
        assert_eq!(
            port.trail,
            vec!["once:true".to_owned(), "anim:ws-b".to_owned()]
        );
        assert_eq!(port.seq, 0);

        // event-done / interaction-done：resume 失败 → idle + once + bumpSeq
        for cue in [EndedCue::EventDone, EndedCue::InteractionDone] {
            let mut port = FakePort::new(animations());
            port.work_status = Some(WorkStatusSnapshot {
                state: Some(WorkState::Success),
                ..Default::default()
            });
            port.anim = "click1".to_owned();
            port.trail.clear();
            let mut rng = rng_values(&[0.0]);
            apply_ended(&flow, Some(cue), &mut port, &mut rng);
            assert_eq!(
                port.trail,
                vec![
                    "anim:idle1".to_owned(),
                    "once:true".to_owned(),
                    "seq".to_owned()
                ]
            );
        }

        // turn：翻面后立即 pickNext，不额外换源（pickNext 自己 set）
        let mut port = FakePort::new(animations());
        port.anim = "turn1".to_owned();
        port.facing = Facing::Left;
        port.weights = Weights {
            idle: 100.0,
            turn: 0.0,
            move_anim: 0.0,
        };
        port.trail.clear();
        let mut rng = rng_values(&[0.0, 0.0]);
        apply_ended(&flow, Some(EndedCue::Turn), &mut port, &mut rng);
        assert_eq!(port.facing, Facing::Right);
        assert_eq!(
            port.trail,
            vec![
                "facing:right".to_owned(),
                "anim:idle1".to_owned(),
                "once:true".to_owned(),
                "seq".to_owned()
            ]
        );

        // 醒着时 ignore cue 什么也不做
        let mut port = FakePort::new(animations());
        port.trail.clear();
        apply_ended(&flow, None, &mut port, &mut rng);
        assert!(port.trail.is_empty());
    }

    /// 连续喂 `Random` cue，返回每段的动画名并断言 `once`（固定 RNG 使结果可判定）。
    /// 全程保留同一个 `AnimationFlow` 的可变实例，让 `idle_streak` 在段间累积。
    fn feed_random_cues(
        flow: &mut AnimationFlow,
        port: &mut FakePort,
        rolls: &[f64],
    ) -> Vec<String> {
        let sleep = Rc::clone(&port.sleep);
        let mut names = Vec::new();
        for &roll in rolls {
            port.trail.clear();
            let values = [roll, 0.0, 0.0];
            let mut rng = rng_values(&values);
            flow.apply_ended_cue(Some(EndedCue::Random), &sleep, port, &mut rng);
            assert!(port.once, "每段 idle 续播都必须 Once");
            names.push(port.anim.clone());
        }
        names
    }

    #[test]
    fn random_cue_stays_in_idle_pool_until_cooldown_then_interludes() {
        // cooldown=3：前 3 段只在 idle 池换源（排除当前），第 4 段才掷随机链插播。
        let mut flow = AnimationFlow::new_with_cooldown(3);
        let mut port = FakePort::new(animations());
        port.anim = "idle2".to_owned(); // 当前 idle2，稳态应换到 idle1
        port.trail.clear();
        let names = feed_random_cues(&mut flow, &mut port, &[0.0, 0.0, 0.0, 0.5, 0.0, 0.0, 0.0]);
        assert_eq!(
            names,
            vec!["idle1", "idle2", "idle1", "wave1", "idle1", "idle2", "idle1"],
            "前 3 段在 idle 池交替，第 4 段掷到动作，随后回 idle 稳态（排除当前 wave1）"
        );
        // 7 段里插播 1 次，其余 6 次都是 idle 稳态续播；seq 每段递增一次。
        assert_eq!(port.seq, 7);
    }

    #[test]
    fn new_uses_six_segment_idle_interlude_cooldown() {
        // 默认构造（生产路径）：冷却为 6，前 6 段稳态、第 7 段才插播，绝非每段插播。
        let mut flow = AnimationFlow::new();
        let mut port = FakePort::new(animations());
        port.anim = "idle2".to_owned();
        port.trail.clear();
        let names = feed_random_cues(&mut flow, &mut port, &[0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        assert_eq!(
            names,
            vec!["idle1", "idle2", "idle1", "idle2", "idle1", "idle2"],
            "默认冷却下前 6 段都留在 idle 池"
        );
        let names = feed_random_cues(&mut flow, &mut port, &[0.5]);
        assert_eq!(names, vec!["wave1"], "第 7 段才掷随机链插播动作");
    }

    #[test]
    fn zero_cooldown_keeps_legacy_every_segment_random_behavior() {
        // 兼容：冷却为 0 时每段都走随机链（旧行为），供需要原语义的场景显式启用。
        let mut flow = AnimationFlow::new_with_cooldown(0);
        let mut port = FakePort::new(animations());
        port.anim = "idle2".to_owned();
        port.trail.clear();
        let names = feed_random_cues(&mut flow, &mut port, &[0.5, 0.5, 0.5]);
        assert_eq!(names, vec!["wave1", "wave1", "wave1"]);
    }

    #[test]
    fn event_and_work_cues_do_not_advance_idle_streak() {
        // 事件/工作/转头 cue 仍走原分支，且不推进 idle 冷却计数。
        let mut flow = AnimationFlow::new_with_cooldown(3);
        let mut port = FakePort::new(animations());
        port.anim = "idle2".to_owned();
        port.work_status = Some(WorkStatusSnapshot {
            state: Some(WorkState::Working),
            ..Default::default()
        });
        let sleep = Rc::clone(&port.sleep);
        let first = [0.0];
        let mut rng = rng_values(&first);
        // 两段 idle 稳态后 streak=2
        flow.apply_ended_cue(Some(EndedCue::Random), &sleep, &mut port, &mut rng);
        flow.apply_ended_cue(Some(EndedCue::Random), &sleep, &mut port, &mut rng);
        // 工作事件 cue：轮换到 ws-b，不影响 streak
        port.anim = "ws-a".to_owned();
        port.trail.clear();
        flow.apply_ended_cue(
            Some(EndedCue::WorkRotate("ws-b".to_owned())),
            &sleep,
            &mut port,
            &mut rng,
        );
        assert_eq!(port.anim, "ws-b");
        // 再一段 idle 仍是稳态（若工作 cue 误推进 streak 会在此插播）
        port.anim = "idle1".to_owned();
        port.trail.clear();
        let values = [0.0, 0.0, 0.0];
        let mut rng = rng_values(&values);
        flow.apply_ended_cue(Some(EndedCue::Random), &sleep, &mut port, &mut rng);
        assert_eq!(port.anim, "idle2");
    }

    #[test]
    fn interaction_done_resets_idle_streak_before_returning_to_idle() {
        // 点击/拖拽等互动结束回 idle 时重置冷却，避免跨交互残留导致过早插播。
        let mut flow = AnimationFlow::new_with_cooldown(3);
        let mut port = FakePort::new(animations());
        port.anim = "idle2".to_owned();
        let sleep = Rc::clone(&port.sleep);
        let zeros = [0.0, 0.0, 0.0, 0.0, 0.0];
        let mut rng = rng_values(&zeros);
        // 两段 idle 稳态后 streak=2
        flow.apply_ended_cue(Some(EndedCue::Random), &sleep, &mut port, &mut rng);
        flow.apply_ended_cue(Some(EndedCue::Random), &sleep, &mut port, &mut rng);
        // 互动结束：回 idle 并清零 streak（当前 click1 不在 idle 池，rng=0 选中 idle1）。
        port.anim = "click1".to_owned();
        flow.apply_ended_cue(Some(EndedCue::InteractionDone), &sleep, &mut port, &mut rng);
        assert_eq!(port.anim, "idle1");
        // 后续前 3 段仍应是稳态 idle（从 idle1 开始交替续播），而不是因残留 streak 立即插播。
        let names = feed_random_cues(&mut flow, &mut port, &[0.0, 0.0, 0.0]);
        assert_eq!(names, vec!["idle2", "idle1", "idle2"]);
    }

    #[test]
    fn resume_idle_steady_skips_when_idle_pool_is_empty() {
        // 空 idle 池时不应空转 bump_seq（复核 finding）。
        let mut flow = AnimationFlow::new_with_cooldown(3);
        let mut anims = animations();
        anims.idle.clear();
        let mut port = FakePort::new(anims);
        port.anim = "wave1".to_owned();
        port.trail.clear();
        let sleep = Rc::clone(&port.sleep);
        let mut rng = rng_values(&[0.0]);
        flow.apply_ended_cue(Some(EndedCue::Random), &sleep, &mut port, &mut rng);
        assert_eq!(port.anim, "wave1", "空池时不应切换到不存在的 idle");
        assert_eq!(port.seq, 0, "空池时不应 bump_seq");
        assert!(
            port.trail.is_empty(),
            "空池时不应产生副作用（含 once/bump_seq）"
        );
    }

    #[test]
    fn resume_work_status_anim_guards_and_set_once_without_bump() {
        let flow = AnimationFlow::new();
        // 多候选：setOnce(true)，不 bumpSeq
        let mut port = FakePort::new(animations());
        port.work_status = Some(WorkStatusSnapshot {
            state: Some(WorkState::Thinking),
            ..Default::default()
        });
        port.anim = "ws-a".to_owned();
        port.trail.clear();
        let mut rng = rng_values(&[0.999]);
        assert!(flow.clone().resume_work_status_anim(&mut port, &mut rng));
        assert_eq!(
            port.trail,
            vec!["once:true".to_owned(), "anim:ws-b".to_owned()]
        );
        assert_eq!(port.seq, 0, "resume 不 bumpSeq");

        // 单候选：setOnce(false)
        let mut port = FakePort::new(animations());
        port.work_status = Some(WorkStatusSnapshot {
            state: Some(WorkState::Working),
            ..Default::default()
        });
        port.anim = "other".to_owned();
        port.trail.clear();
        let mut rng = rng_values(&[0.0]);
        assert!(flow.clone().resume_work_status_anim(&mut port, &mut rng));
        assert_eq!(
            port.trail,
            vec!["once:false".to_owned(), "anim:ws-working".to_owned()]
        );

        // 各守卫：冻结 / 睡觉 / 空闲 / 终态 / 池缺失 / 越界
        for setup in 0..6 {
            let mut port = FakePort::new(animations());
            match setup {
                0 => {
                    port.work_status = Some(WorkStatusSnapshot {
                        state: Some(WorkState::Thinking),
                        ..Default::default()
                    });
                    port.frozen = true;
                }
                1 => {
                    port.work_status = Some(WorkStatusSnapshot {
                        state: Some(WorkState::Thinking),
                        ..Default::default()
                    });
                    let _ = port.sleep.borrow_mut().apply(&SleepState::Asleep(
                        crate::pet::sleep::SleepSetNames {
                            start: "sleep-start".to_owned(),
                            loop_anim: "sleep-loop".to_owned(),
                            end: "sleep-end".to_owned(),
                        },
                    ));
                }
                2 => port.work_status = None,
                3 => {
                    port.work_status = Some(WorkStatusSnapshot {
                        state: Some(WorkState::Error),
                        ..Default::default()
                    })
                }
                4 => {
                    port.work_status = Some(WorkStatusSnapshot {
                        state: Some(WorkState::Thinking),
                        ..Default::default()
                    });
                    port.anims.events.remove("workStatus");
                }
                _ => {
                    port.work_status = Some(WorkStatusSnapshot {
                        state: Some(WorkState::Thinking),
                        ..Default::default()
                    });
                    port.anims.events.insert(
                        "workStatus".to_owned(),
                        vec![EventSlot::One("only".to_owned())],
                    );
                    // index 0 exists — use waiting index 3 out of range instead
                    port.work_status = Some(WorkStatusSnapshot {
                        state: Some(WorkState::Waiting),
                        ..Default::default()
                    });
                }
            }
            let mut rng = rng_values(&[0.0]);
            assert!(
                !flow.clone().resume_work_status_anim(&mut port, &mut rng),
                "setup={setup}"
            );
        }
    }

    #[test]
    fn speak_whisper_pool_missing_sleep_and_anim_false_boundaries() {
        let flow = AnimationFlow::new();
        // whisper 池缺失且醒着要动画：直接返回，不弹气泡
        let mut anims = animations();
        anims.events.remove("whisper");
        let mut port = FakePort::new(anims.clone());
        port.trail.clear();
        let mut rng = rng_values(&[0.0]);
        flow.clone()
            .speak("hi", None, None, None, None, &mut port, &mut rng);
        assert!(port.whispers.is_empty());
        assert!(port.trail.is_empty());

        // 睡着：跳过池检查与动画，只弹气泡
        let mut port = FakePort::new(anims.clone());
        let _ =
            port.sleep
                .borrow_mut()
                .apply(&SleepState::Asleep(crate::pet::sleep::SleepSetNames {
                    start: "sleep-start".to_owned(),
                    loop_anim: "sleep-loop".to_owned(),
                    end: "sleep-end".to_owned(),
                }));
        port.trail.clear();
        let mut rng = rng_values(&[0.0]);
        flow.clone()
            .speak("梦话", None, None, Some(1000), None, &mut port, &mut rng);
        assert_eq!(port.trail, Vec::<String>::new());
        assert_eq!(port.whispers.len(), 1);
        assert_eq!(port.whispers[0].0, "梦话");

        // anim=false：跳过池检查（即使池缺失）且不播动画，只弹气泡
        let mut port = FakePort::new(anims.clone());
        port.trail.clear();
        let mut rng = rng_values(&[0.0]);
        flow.clone()
            .speak("台词", None, None, None, Some(false), &mut port, &mut rng);
        assert!(port.trail.is_empty());
        assert_eq!(port.whispers.len(), 1);
        assert_eq!(port.whispers[0].0, "台词");

        // 正常：抽 whisper 槽 → pickSlot → stopMotion + once + setAnim（不 bumpSeq）+ 气泡
        let mut port = FakePort::new(animations());
        port.anim = "whisper-a".to_owned();
        port.trail.clear();
        let mut rng = rng_values(&[0.0, 0.999]);
        flow.clone().speak(
            "你好",
            Some("img"),
            Some("http://u"),
            Some(2500),
            None,
            &mut port,
            &mut rng,
        );
        assert_eq!(
            port.trail,
            vec![
                "stopMotion".to_owned(),
                "once:true".to_owned(),
                "anim:whisper-b".to_owned()
            ]
        );
        assert_eq!(port.seq, 0);
        assert_eq!(
            port.whispers[0],
            (
                "你好".to_owned(),
                Some("img".to_owned()),
                Some("http://u".to_owned()),
                Some(2500)
            )
        );
    }

    #[test]
    fn on_click_and_sleep_click_gates() {
        let flow = AnimationFlow::new();
        let mut port = FakePort::new(animations());
        port.trail.clear();
        let mut rng = rng_values(&[0.0]);
        let clicked = flow.clone().on_click(&mut port, &mut rng);
        assert_eq!(clicked.as_deref(), Some("click1"));
        assert_eq!(
            port.trail,
            vec![
                "stopMotion".to_owned(),
                "once:true".to_owned(),
                "squash".to_owned(),
                "seq".to_owned(),
                "anim:click1".to_owned()
            ]
        );
        assert_eq!(port.squash_marks, 1);
        assert_eq!(port.seq, 1);

        // 点击不排除当前（单动画点击仍重播）
        let mut single = animations();
        single.clicks = vec!["only-click".to_owned()];
        let mut port = FakePort::new(single);
        port.anim = "only-click".to_owned();
        port.trail.clear();
        let mut rng = rng_values(&[0.0]);
        assert_eq!(
            flow.clone().on_click(&mut port, &mut rng).as_deref(),
            Some("only-click")
        );

        // 空池：仍 once=true；不 squash、不 bump、不换源
        let mut empty = animations();
        empty.clicks.clear();
        let mut port = FakePort::new(empty);
        port.trail.clear();
        let mut rng = rng_values(&[0.0]);
        assert_eq!(flow.clone().on_click(&mut port, &mut rng), None);
        assert_eq!(
            port.trail,
            vec!["stopMotion".to_owned(), "once:true".to_owned()]
        );
        assert_eq!(port.squash_marks, 0);
        assert_eq!(port.seq, 0);

        assert_eq!(click_dispatch(None), ClickDispatch::Normal);
        assert_eq!(
            click_dispatch(Some(SleepPhase::Start)),
            ClickDispatch::CancelSleepThenNormal
        );
        assert_eq!(
            click_dispatch(Some(SleepPhase::Loop)),
            ClickDispatch::WakeAndSquash
        );
        assert_eq!(
            click_dispatch(Some(SleepPhase::End)),
            ClickDispatch::WakeAndSquash
        );
        let anims = animations();
        assert!(drag_pool(&anims, true).is_empty());
        assert_eq!(drag_pool(&anims, false).len(), 1);
        assert!(idle_pool(&anims, true).is_empty());
        assert_eq!(idle_pool(&anims, false).len(), 2);
        assert!(impact_enabled(true, false));
        assert!(!impact_enabled(true, true));
        assert!(!impact_enabled(false, false));
    }

    #[test]
    fn motion_pools_disable_drag_idle_and_impact_but_keep_clicks_while_sleeping() {
        let anims = animations();
        let awake = motion_pools(&anims, true, false);
        assert_eq!(awake.drag.len(), 1);
        assert_eq!(awake.idle.len(), 2);
        assert_eq!(awake.click.len(), 2);
        assert!(awake.impact_enabled);

        let sleeping = motion_pools(&anims, true, true);
        assert!(sleeping.drag.is_empty());
        assert!(sleeping.idle.is_empty());
        assert_eq!(
            sleeping.click.len(),
            2,
            "click pool stays for sleep dispatch"
        );
        assert!(!sleeping.impact_enabled, "sleeping suppresses impact anim");

        let configured_off = motion_pools(&anims, false, false);
        assert!(!configured_off.impact_enabled);
    }

    #[test]
    fn consume_work_status_guards_tick_changes_and_null_resets() {
        let mut flow = AnimationFlow::new();
        let mut port = FakePort::new(animations());
        port.work_texts = vec![vec!["想".to_owned()], vec!["干".to_owned()]];
        let snapshot = WorkStatusSnapshot {
            state: Some(WorkState::Thinking),
            ..Default::default()
        };
        port.trail.clear();
        let mut rng = rng_values(&[0.0]);
        flow.consume_work_status(&mut port, &snapshot, 1, &mut rng);
        assert_eq!(port.anim, "ws-a");
        assert!(port.once, "多候选轮换 once=true");
        assert_eq!(port.work_text.as_deref(), Some("想"));
        assert_eq!(port.light_work_calls, vec![false]);
        assert_eq!(port.seq, 0, "工作状态 setAnim 不 bumpSeq");
        assert!(port.trail.contains(&"stopMotion".to_owned()));

        // 同一 tick 不再处理
        port.trail.clear();
        port.anim = "other".to_owned();
        flow.consume_work_status(&mut port, &snapshot, 1, &mut rng);
        assert!(port.trail.is_empty());

        // 同档任务变化：更新文本但不重新点亮、不换源
        let with_task = WorkStatusSnapshot {
            state: Some(WorkState::Thinking),
            task: Some("新任务".to_owned()),
            ..Default::default()
        };
        port.trail.clear();
        flow.consume_work_status(&mut port, &with_task, 2, &mut rng);
        assert_eq!(port.work_text.as_deref(), Some("新任务"));
        assert!(port.light_work_calls.len() == 1);
        assert_eq!(port.anim, "ws-a");

        // frozen / sleeping / disabled 都消费 tick 但不动作
        for setup in 0..3 {
            let mut flow = AnimationFlow::new();
            let mut port = FakePort::new(animations());
            match setup {
                0 => port.frozen = true,
                1 => {
                    let _ = port.sleep.borrow_mut().apply(&SleepState::Asleep(
                        crate::pet::sleep::SleepSetNames {
                            start: "sleep-start".to_owned(),
                            loop_anim: "sleep-loop".to_owned(),
                            end: "sleep-end".to_owned(),
                        },
                    ));
                }
                _ => port.work_status_enabled = false,
            }
            port.trail.clear();
            flow.consume_work_status(&mut port, &snapshot, 1, &mut rng);
            assert!(port.trail.is_empty(), "setup={setup}");
            // tick 已消费，同一 tick 即使状态恢复也不再处理
            port.frozen = false;
            port.work_status_enabled = true;
            flow.consume_work_status(&mut port, &snapshot, 1, &mut rng);
            assert!(port.trail.is_empty(), "tick consumed for setup={setup}");
        }

        // 回空闲：当前在 workStatus 池时 stopLoopingFront，并 resetWork；prev 状态清零
        let mut flow = AnimationFlow::new();
        let mut port = FakePort::new(animations());
        port.work_texts = vec![vec!["想".to_owned()]];
        let mut rng = rng_values(&[0.0]);
        flow.consume_work_status(&mut port, &snapshot, 1, &mut rng);
        port.anim = "ws-a".to_owned();
        port.trail.clear();
        let idle = WorkStatusSnapshot::default();
        flow.consume_work_status(&mut port, &idle, 2, &mut rng);
        assert_eq!(
            port.trail,
            vec!["stopLoopingFront".to_owned(), "resetWork".to_owned()]
        );

        // 当前不在池中时不调 stopLoopingFront，但仍 resetWork
        let mut port = FakePort::new(animations());
        port.anim = "idle1".to_owned();
        let mut flow = AnimationFlow::new();
        flow.consume_work_status(&mut port, &snapshot, 1, &mut rng);
        port.anim = "idle1".to_owned();
        port.trail.clear();
        flow.consume_work_status(&mut port, &idle, 2, &mut rng);
        assert_eq!(port.trail, vec!["resetWork".to_owned()]);

        // 池缺失 / 档位越界：不 panic、不改动画
        let mut anims = animations();
        anims.events.remove("workStatus");
        let mut port = FakePort::new(anims);
        let mut flow = AnimationFlow::new();
        flow.consume_work_status(&mut port, &snapshot, 1, &mut rng);
        assert!(port.trail.is_empty());
        let mut anims = animations();
        anims.events.insert(
            "workStatus".to_owned(),
            vec![EventSlot::One("only".to_owned())],
        );
        let mut port = FakePort::new(anims);
        let waiting = WorkStatusSnapshot {
            state: Some(WorkState::Waiting),
            ..Default::default()
        };
        let mut flow = AnimationFlow::new();
        flow.consume_work_status(&mut port, &waiting, 1, &mut rng);
        assert!(port.trail.is_empty());
    }

    #[test]
    fn consume_work_status_once_loop_semantics_and_state_change_lighting() {
        let mut flow = AnimationFlow::new();
        let mut port = FakePort::new(animations());
        port.work_texts = vec![
            vec!["想".to_owned()],
            vec!["干".to_owned()],
            vec!["果".to_owned()],
            vec!["等".to_owned()],
            vec!["成".to_owned()],
            vec!["错".to_owned()],
        ];
        let mut rng = rng_values(&[0.0]);
        // thinking 多候选：once=true
        flow.consume_work_status(
            &mut port,
            &WorkStatusSnapshot {
                state: Some(WorkState::Thinking),
                ..Default::default()
            },
            1,
            &mut rng,
        );
        assert!(port.once);
        assert_eq!(port.light_work_calls, vec![false]);
        assert_eq!(port.work_text.as_deref(), Some("想"));
        // working 单候选非终态：once=false 无限循环；状态变化点亮
        flow.consume_work_status(
            &mut port,
            &WorkStatusSnapshot {
                state: Some(WorkState::Working),
                ..Default::default()
            },
            2,
            &mut rng,
        );
        assert!(!port.once);
        assert_eq!(port.anim, "ws-working");
        assert_eq!(port.light_work_calls, vec![false, false]);
        assert_eq!(port.work_text.as_deref(), Some("干"));
        // success 终态：once=true，任务优先于配置文案
        flow.consume_work_status(
            &mut port,
            &WorkStatusSnapshot {
                state: Some(WorkState::Success),
                task: Some("任务完成".to_owned()),
                ..Default::default()
            },
            3,
            &mut rng,
        );
        assert!(port.once);
        assert_eq!(port.anim, "ws-success");
        assert_eq!(port.work_text.as_deref(), Some("任务完成"));
        assert_eq!(port.light_work_calls, vec![false, false, true]);
        // 同状态仅 task 变化：不重新点亮
        flow.consume_work_status(
            &mut port,
            &WorkStatusSnapshot {
                state: Some(WorkState::Success),
                task: Some("新文案".to_owned()),
                ..Default::default()
            },
            4,
            &mut rng,
        );
        assert_eq!(port.work_text.as_deref(), Some("新文案"));
        assert_eq!(port.light_work_calls, vec![false, false, true]);
        // 空 task 串按 ?? 语义保留
        flow.consume_work_status(
            &mut port,
            &WorkStatusSnapshot {
                state: Some(WorkState::Working),
                task: Some(String::new()),
                ..Default::default()
            },
            5,
            &mut rng,
        );
        assert_eq!(port.work_text.as_deref(), Some(""));
        // error 终态；素材包缺该档台词时回退内置本地化台词池（不再留空气泡）
        port.work_texts.clear();
        flow.consume_work_status(
            &mut port,
            &WorkStatusSnapshot {
                state: Some(WorkState::Error),
                ..Default::default()
            },
            6,
            &mut rng,
        );
        assert!(port.once);
        assert_eq!(port.anim, "ws-error");
        let fallback = port.work_text.clone().expect("fallback phrase");
        assert!(
            crate::backend_runtime::humanized_work_phrases(WorkState::Error).contains(&fallback),
            "unexpected fallback phrase: {fallback}"
        );
    }

    #[test]
    fn consume_work_status_picks_one_meme_per_state_change_only() {
        let mut flow = AnimationFlow::new();
        let mut port = FakePort::new(animations());
        port.work_memes = vec!["可爱".to_owned(), "深度睡眠".to_owned()];
        let mut rng = rng_values(&[0.0, 0.0, 0.0]);
        flow.consume_work_status(
            &mut port,
            &WorkStatusSnapshot {
                state: Some(WorkState::Working),
                task: Some("翻翻代码".to_owned()),
                ..Default::default()
            },
            1,
            &mut rng,
        );
        assert_eq!(
            port.work_image, None,
            "干活中的档位不配图，且没有配图时不消耗随机数"
        );
        // 进入成功档位：抽一张图。
        flow.consume_work_status(
            &mut port,
            &WorkStatusSnapshot {
                state: Some(WorkState::Success),
                ..Default::default()
            },
            2,
            &mut rng,
        );
        assert_eq!(port.work_image.as_deref(), Some("可爱"));
        // 同档位后续事件（新 task / 重复快照）不重新抽图，也不每帧换图。
        for tick in 3..6 {
            flow.consume_work_status(
                &mut port,
                &WorkStatusSnapshot {
                    state: Some(WorkState::Success),
                    task: Some(format!("任务 {tick}")),
                    ..Default::default()
                },
                tick,
                &mut rng,
            );
            assert_eq!(port.work_image.as_deref(), Some("可爱"));
        }
        // 回到干活态清掉配图。
        flow.consume_work_status(
            &mut port,
            &WorkStatusSnapshot {
                state: Some(WorkState::Working),
                ..Default::default()
            },
            6,
            &mut rng,
        );
        assert_eq!(port.work_image, None);
        // 等待档位也随机配图。
        flow.consume_work_status(
            &mut port,
            &WorkStatusSnapshot {
                state: Some(WorkState::Waiting),
                ..Default::default()
            },
            7,
            &mut rng,
        );
        assert_eq!(port.work_image.as_deref(), Some("可爱"));
    }

    #[test]
    fn consume_work_status_keeps_the_phrase_when_a_same_slot_task_is_missing() {
        let mut flow = AnimationFlow::new();
        let mut port = FakePort::new(animations());
        port.work_texts = vec![vec!["想".to_owned()], vec!["干".to_owned()]];
        let mut rng = rng_values(&[0.0]);
        // 进入 working 时抽一句气氛台词。
        flow.consume_work_status(
            &mut port,
            &WorkStatusSnapshot {
                state: Some(WorkState::Working),
                ..Default::default()
            },
            1,
            &mut rng,
        );
        assert_eq!(port.work_text.as_deref(), Some("干"));
        // 工具详情覆盖文字。
        flow.consume_work_status(
            &mut port,
            &WorkStatusSnapshot {
                state: Some(WorkState::Working),
                task: Some("翻翻 main.rs 看看嘛".to_owned()),
                ..Default::default()
            },
            2,
            &mut rng,
        );
        assert_eq!(port.work_text.as_deref(), Some("翻翻 main.rs 看看嘛"));
        // 同档位 task 缺失（如 tool/result 后）：保留当前文字，不回落到随机台词。
        flow.consume_work_status(
            &mut port,
            &WorkStatusSnapshot {
                state: Some(WorkState::Working),
                ..Default::default()
            },
            3,
            &mut rng,
        );
        assert_eq!(port.work_text.as_deref(), Some("翻翻 main.rs 看看嘛"));
    }

    #[test]
    fn consume_work_status_uses_user_lines_over_pack_phrases_and_tool_detail() {
        let mut flow = AnimationFlow::new();
        let mut port = FakePort::new(animations());
        port.work_texts = vec![vec!["想".to_owned()], vec!["干".to_owned()]];
        port.work_memes = vec!["可爱".to_owned()];
        port.work_line = WorkLine::Custom("用户自己的干活台词".to_owned());
        let mut rng = rng_values(&[0.0, 0.0, 0.0]);
        // 素材包有台词、事件还带工具摘要：用户台词包优先，两条都不掺进来。
        flow.consume_work_status(
            &mut port,
            &WorkStatusSnapshot {
                state: Some(WorkState::Working),
                task: Some("翻翻 main.rs 看看嘛".to_owned()),
                ..Default::default()
            },
            1,
            &mut rng,
        );
        assert_eq!(port.work_text.as_deref(), Some("用户自己的干活台词"));
        assert_eq!(port.anim, "ws-working");
        assert_eq!(port.light_work_calls, vec![false]);

        // 换档但用户没覆盖这个场景：回落到素材包/内置逻辑，不受其它场景影响。
        port.work_line = WorkLine::Default;
        flow.consume_work_status(
            &mut port,
            &WorkStatusSnapshot {
                state: Some(WorkState::Thinking),
                ..Default::default()
            },
            2,
            &mut rng,
        );
        assert_eq!(port.work_text.as_deref(), Some("想"));
    }

    #[test]
    fn consume_work_status_silences_the_work_bubble_and_its_meme() {
        let mut flow = AnimationFlow::new();
        let mut port = FakePort::new(animations());
        port.work_texts = vec![vec!["干".to_owned()]];
        port.work_memes = vec!["可爱".to_owned()];
        port.work_line = WorkLine::Silent;
        let mut rng = rng_values(&[0.0, 0.0]);
        // 终态本来会点亮气泡并配图；空数组静默后既不出文字也不配图。
        flow.consume_work_status(
            &mut port,
            &WorkStatusSnapshot {
                state: Some(WorkState::Success),
                task: Some("任务完成".to_owned()),
                ..Default::default()
            },
            1,
            &mut rng,
        );
        assert_eq!(port.work_text, None, "静默档位不发文字");
        assert_eq!(port.work_image, None, "静默档位连图也不发");
        assert_eq!(port.anim, "ws-success");
        assert_eq!(port.light_work_calls, vec![true]);
    }

    #[test]
    fn apply_sleep_translates_commands_and_on_resume_respects_sleeping() {
        let flow = AnimationFlow::new();
        let mut port = FakePort::new(animations());
        let assets = crate::pet::sleep::SleepSetNames {
            start: "sleep-start".to_owned(),
            loop_anim: "sleep-loop".to_owned(),
            end: "sleep-end".to_owned(),
        };
        let asleep = SleepState::Asleep(assets.clone());
        apply_sleep_state(&flow, &asleep, &mut port);
        assert_eq!(
            port.trail,
            vec![
                "stopMotion".to_owned(),
                "hideWork".to_owned(),
                "once:true".to_owned(),
                "anim:sleep-start".to_owned(),
                "seq".to_owned()
            ]
        );
        port.trail.clear();
        let mut rng = rng_values(&[0.0]);
        apply_ended(&flow, None, &mut port, &mut rng);
        assert_eq!(port.sleep.borrow().phase(), Some(SleepPhase::Loop));

        // 睡着时 on_resume 显式拦截，不播 idle
        let mut port2 = FakePort::new(animations());
        let _ = port2.sleep.borrow_mut().apply(&asleep);
        port2.trail.clear();
        let mut rng = rng_values(&[0.0]);
        assert!(!flow.clone().on_resume(&mut port2, &mut rng));
        assert!(port2.trail.is_empty());

        // 醒着无工作状态：idle 一次 + bumpSeq
        let mut port3 = FakePort::new(animations());
        port3.anim = "idle1".to_owned();
        port3.trail.clear();
        let mut rng = rng_values(&[0.0]);
        assert!(!flow.clone().on_resume(&mut port3, &mut rng));
        assert_eq!(
            port3.trail,
            vec![
                "anim:idle2".to_owned(),
                "once:true".to_owned(),
                "seq".to_owned()
            ]
        );
    }
}
