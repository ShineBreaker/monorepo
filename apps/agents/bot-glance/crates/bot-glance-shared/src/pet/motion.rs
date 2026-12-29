//! GTK 帧驱动：指针拖拽状态机、拖拽弹簧跟随、飞行积分、挤压、飞行倾斜、位置跟随与碰撞站场。
//!
//! 状态全部以 `f64` 记录；窗口 margin 只在写 `set_margin` 时取整。事件处理不直接碰 GTK，
//! 所有副作用经 [`MotionCtx`] 回调交回实例，单测可注入记录用回调与固定时间。

use super::config::Facing;
use super::geometry::PetMetrics;
use super::physics::{
    body_pixel_box, collide_pet, decide_release, ease_tilt_deg, flight_tilt_deg, impact_anim_ready,
    overlap_push, rects_overlap, screen_of_box, spring_step, squash_scale, throw_frame,
    throw_frame_region, trim_trail, ContactEdge, DragSample, PetCollider, PhysicsParams,
    ReleaseDecision, ReleaseInput, ThrowBounds, ThrowHit, ThrowSpace, ThrowState, SQ_DURATION_MS,
    SQ_SQUASH,
};
use super::pickers::pick;
use std::time::{Duration, Instant};

/// 松手后这段时间内的点击视为同一次拖拽尾巴（ms）。
pub const JUST_DRAGGED_MS: u64 = 100;
/// 弹弓双击窗口（ms）：两次左键按下的间隔小于它即弹弓。
pub const SLINGSHOT_DOUBLE_MS: u64 = 200;
/// 弹弓最小拉距（px）：拉距不足的双击按普通放下结算。
pub const SLINGSHOT_MIN_DIST: f64 = 48.0;
/// 抓取瞬间速度得分阈值（px/s）；超过后本次点击不再播点击动画。
pub const SCORE_MIN_SPEED: f64 = 400.0;

/// 指针按键。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PointerButton {
    Left,
    Right,
}

/// 点击计分与按下间隔状态。
#[derive(Clone, Debug, Default)]
pub struct ClickTracker {
    pub last_press_at: Option<Instant>,
    pub press_score_fired: bool,
}

/// 拖拽状态机对外的动作结果（供日志与测试；实际状态副作用经 `MotionCtx` 回调落地）。
#[derive(Clone, Debug, PartialEq)]
pub enum DragEventOut {
    StartDragAnim(String),
    ClickNoAnim,
    ClickAnim(String),
    ImpactAnim(String),
    StartFlight { x: f64, y: f64, vx: f64, vy: f64 },
    Place { x: f64, y: f64 },
    StopMotion,
    WakeRequest,
}

/// 拖拽驱动每次处理事件时取的当帧能力。
pub struct MotionCtx<'a> {
    pub size: f64,
    pub metrics: PetMetrics,
    pub viewport: (f64, f64),
    pub box_pos: (f64, f64),
    pub facing: Facing,
    pub physics: &'a PhysicsParams,
    pub drag_anims: &'a [String],
    pub click_anims: &'a [String],
    pub impact_anims: &'a [String],
    pub idle_anims: &'a [String],
    pub impact_enabled: bool,
    pub sleeping: bool,
    pub frozen: bool,
    pub current_anim: &'a str,
    pub rng: &'a mut dyn FnMut() -> f64,
    pub grab_velocity: &'a mut dyn FnMut() -> Option<(f64, f64)>,
    pub on_wake: &'a mut dyn FnMut(),
    pub resume_work: &'a mut dyn FnMut() -> bool,
    pub stop_flight: &'a mut dyn FnMut(),
    pub stop_autonomy: &'a mut dyn FnMut(),
    pub start_flight: &'a mut dyn FnMut((f64, f64), (f64, f64)),
    pub play_once: &'a mut dyn FnMut(&str),
    pub mark_squash: &'a mut dyn FnMut(),
    pub bump_seq: &'a mut dyn FnMut(),
    pub on_place: &'a mut dyn FnMut((f64, f64)),
    pub on_click_sound: &'a mut dyn FnMut(),
    pub on_set_once: &'a mut dyn FnMut(bool),
    pub on_unfreeze: &'a mut dyn FnMut(),
}

/// 按下状态：阈值判定、弹弓与抓取偏移。
#[derive(Clone, Debug, Default)]
struct PressState {
    active: bool,
    dragging: bool,
    moved_before_long_press: bool,
    sling: bool,
    sx: f64,
    sy: f64,
    off_x: f64,
    off_y: f64,
    anchor_x: f64,
    anchor_y: f64,
}

#[derive(Clone, Debug, Default)]
struct FollowState {
    active: bool,
    target: Option<(f64, f64)>,
}

/// 指针拖拽状态机（含跟随目标、轨迹与点击守卫）。
#[derive(Clone, Debug, Default)]
pub struct DragController {
    press: PressState,
    trail: Vec<DragSample>,
    follow: FollowState,
    origin: Option<Instant>,
    pub just_dragged_until: Option<Instant>,
    pub click_tracker: ClickTracker,
    /// 按住多久之后才进入拖拽；默认 0，保留拖动状态机测试的立即拖拽语义。
    long_press_ms: u64,
}

impl DragController {
    pub fn new() -> Self {
        Self::default()
    }

    /// 配置热重载或启动时设置长按阈值，与悬浮窗共用同一数值。
    pub fn set_long_press_ms(&mut self, ms: u64) {
        self.long_press_ms = ms;
    }

    /// 指针是否按着（含未越过阈值）。
    pub fn is_active(&self) -> bool {
        self.press.active
    }

    /// 是否已越过阈值进入拖拽。
    pub fn is_dragging(&self) -> bool {
        self.press.dragging
    }

    /// 刚拖完的 100ms 窗口内为真。
    pub fn just_dragged(&self, now: Instant) -> bool {
        self.just_dragged_until.is_some_and(|until| now < until)
    }

    /// 右键菜单是否应被拖拽/按压状态拦截（上游 `isActive() || justDragged()`）。
    pub fn menu_blocked(&self, now: Instant) -> bool {
        self.press.active || self.press.dragging || self.just_dragged(now)
    }

    /// 当前轨迹采样（测试与调试用）。
    pub fn trail(&self) -> &[DragSample] {
        &self.trail
    }

    /// 停跟随（不改按下状态）。
    pub fn stop_follow(&mut self) {
        self.follow.active = false;
        self.follow.target = None;
    }

    /// 外部显示器热插拔等原因中止按住手势：清按下与拖拽态并停跟随，返回中止前是否按着。
    pub fn cancel_drag(&mut self) -> bool {
        let was_active = self.press.active;
        self.press = PressState::default();
        self.stop_follow();
        was_active
    }

    fn now_ms(&self, now: Instant) -> f64 {
        self.origin.map_or(0.0, |origin| {
            now.saturating_duration_since(origin).as_secs_f64() * 1000.0
        })
    }

    /// 左键按下：清轨迹、停飞行/弹簧/走位、记录抓取偏移与弹弓判定。
    pub fn pointer_down(
        &mut self,
        button: PointerButton,
        pos: (f64, f64),
        now: Instant,
        ctx: &mut MotionCtx,
    ) -> Vec<DragEventOut> {
        if button != PointerButton::Left {
            return Vec::new();
        }
        if ctx.frozen {
            // 原生没有宿主占用锁，保留接口：冻结时按下先本地解冻。
            (ctx.on_unfreeze)();
        }
        let grab = (ctx.grab_velocity)();
        let speed = grab.map_or(0.0, |(vx, vy)| vx.hypot(vy));
        self.click_tracker.press_score_fired = speed >= SCORE_MIN_SPEED;

        (ctx.stop_flight)();
        self.stop_follow();
        (ctx.stop_autonomy)();
        self.trail.clear();
        self.origin = Some(now);

        let half_w = ctx.metrics.half_w;
        let half_h = ctx.metrics.half_h;
        let center = (ctx.box_pos.0 + half_w, ctx.box_pos.1 + half_h);
        let off = (pos.0 - center.0, pos.1 - center.1);

        let sling = self.click_tracker.last_press_at.is_some_and(|prev| {
            now.saturating_duration_since(prev) < Duration::from_millis(SLINGSHOT_DOUBLE_MS)
        });
        self.click_tracker.last_press_at = if sling { None } else { Some(now) };

        self.press = PressState {
            active: true,
            dragging: false,
            moved_before_long_press: false,
            sling,
            sx: pos.0,
            sy: pos.1,
            off_x: off.0,
            off_y: off.1,
            anchor_x: center.0,
            anchor_y: center.1,
        };
        Vec::new()
    }

    /// 指针移动：<8px 不进入拖拽；≥8px 进入拖拽并播一次拖拽动画，之后才记录轨迹并瞄准弹簧。
    pub fn pointer_move(
        &mut self,
        pos: (f64, f64),
        now: Instant,
        ctx: &mut MotionCtx,
    ) -> Vec<DragEventOut> {
        if !self.press.active {
            return Vec::new();
        }
        let mut events = Vec::new();
        let dx = pos.0 - self.press.sx;
        let dy = pos.1 - self.press.sy;
        if !self.press.dragging {
            let distance = dx.hypot(dy);
            if self.now_ms(now) < self.long_press_ms as f64 {
                if distance >= super::geometry::DRAG_THRESHOLD {
                    self.press.moved_before_long_press = true;
                }
                return Vec::new();
            }
            if distance < super::geometry::DRAG_THRESHOLD {
                return Vec::new();
            }
            self.press.dragging = true;
            (ctx.on_set_once)(true);
            if !ctx.sleeping {
                if let Some(name) = pick(ctx.drag_anims, None, ctx.rng) {
                    let name = name.to_owned();
                    (ctx.play_once)(&name);
                    events.push(DragEventOut::StartDragAnim(name));
                }
            }
        }
        let now_ms = self.now_ms(now);
        self.trail.push(DragSample {
            t: now_ms,
            x: pos.0,
            y: pos.1,
        });
        trim_trail(&mut self.trail, now_ms);
        let target = (
            pos.0 - self.press.off_x - ctx.metrics.half_w,
            pos.1 - self.press.off_y - ctx.metrics.half_h,
        );
        if !self.follow.active {
            self.follow.active = true;
        }
        self.follow.target = Some(target);
        events
    }

    /// 每帧把包围盒刚性贴到拖拽目标：直接跟随指针，不做弹簧加速。
    /// `dragSpring` 仍从 dsh-pet 配置解析（字段保留兼容），但不再影响拖拽手感。
    pub fn step_follow(&mut self, _dt: f64, ctx: &mut MotionCtx) -> Option<(f64, f64)> {
        if !self.follow.active || !self.press.dragging {
            return None;
        }
        let _ = ctx.physics.drag_spring;
        self.follow.target
    }

    /// 松手：未进入拖拽不做落点结算；进入过则设 100ms 点击守卫、恢复工作/待机并结算去向。
    pub fn pointer_up(
        &mut self,
        _pos: (f64, f64),
        now: Instant,
        ctx: &mut MotionCtx,
    ) -> Vec<DragEventOut> {
        let held_long = self.long_press_ms > 0 && self.now_ms(now) >= self.long_press_ms as f64;
        let moved_before = self.press.moved_before_long_press;
        let was_dragging = self.press.dragging;
        self.press.active = false;
        self.press.dragging = false;
        self.press.moved_before_long_press = false;
        self.stop_follow();
        if !was_dragging {
            if held_long || moved_before {
                self.just_dragged_until = Some(now + Duration::from_millis(JUST_DRAGGED_MS));
            }
            return Vec::new();
        }
        self.just_dragged_until = Some(now + Duration::from_millis(JUST_DRAGGED_MS));
        if !(ctx.resume_work)() {
            if !ctx.sleeping {
                if let Some(name) = pick(ctx.idle_anims, Some(ctx.current_anim), ctx.rng) {
                    let name = name.to_owned();
                    (ctx.play_once)(&name);
                }
            }
            (ctx.on_set_once)(true);
        }
        let box_pt = ctx.box_pos;
        let trail = std::mem::take(&mut self.trail);
        let decision = decide_release(ReleaseInput {
            box_pt,
            anchor: (self.press.anchor_x, self.press.anchor_y),
            half: (ctx.metrics.half_w, ctx.metrics.half_h),
            size: ctx.size,
            sling: self.press.sling,
            trail,
            now_ms: self.now_ms(now),
            physics: *ctx.physics,
        });
        let mut events = Vec::new();
        match decision {
            ReleaseDecision::Sling {
                dist,
                power,
                velocity,
            } if dist >= SLINGSHOT_MIN_DIST => {
                log::info!(
                    "pet drag: sling dist={dist:.0} power={power:.2} vx={:.0} vy={:.0}",
                    velocity.0,
                    velocity.1
                );
                (ctx.stop_autonomy)();
                (ctx.start_flight)(box_pt, velocity);
                events.push(DragEventOut::StartFlight {
                    x: box_pt.0,
                    y: box_pt.1,
                    vx: velocity.0,
                    vy: velocity.1,
                });
            }
            ReleaseDecision::Throw { velocity } => {
                log::info!(
                    "pet drag: release vx={:.0} vy={:.0} |v|={:.0}",
                    velocity.0,
                    velocity.1,
                    velocity.0.hypot(velocity.1)
                );
                (ctx.stop_autonomy)();
                (ctx.start_flight)(box_pt, velocity);
                events.push(DragEventOut::StartFlight {
                    x: box_pt.0,
                    y: box_pt.1,
                    vx: velocity.0,
                    vy: velocity.1,
                });
            }
            // 拉距不足的弹弓视为双击误触，按普通放下结算。
            ReleaseDecision::Sling { .. } | ReleaseDecision::Place => {
                (ctx.on_place)(box_pt);
                events.push(DragEventOut::Place {
                    x: box_pt.0,
                    y: box_pt.1,
                });
            }
        }
        events
    }

    /// 点击回应：按下/拖拽/刚拖完窗口内忽略；抓取积分已触发时只停运动；空池仍置 once。
    pub fn on_click(&mut self, now: Instant, ctx: &mut MotionCtx) -> Vec<DragEventOut> {
        if self.press.active || self.press.dragging || self.just_dragged(now) {
            return Vec::new();
        }
        if ctx.sleeping {
            // 睡眠中的点击由叫醒流程接管：调用方收到 WakeRequest 后走唤醒/挤压分支。
            (ctx.on_wake)();
            return vec![DragEventOut::WakeRequest];
        }
        if self.click_tracker.press_score_fired {
            self.click_tracker.press_score_fired = false;
            (ctx.stop_flight)();
            (ctx.stop_autonomy)();
            return Vec::new();
        }
        (ctx.stop_flight)();
        (ctx.stop_autonomy)();
        (ctx.on_click_sound)();
        (ctx.on_set_once)(true);
        if ctx.click_anims.is_empty() {
            return vec![DragEventOut::ClickNoAnim];
        }
        let Some(name) = pick(ctx.click_anims, None, ctx.rng).map(str::to_owned) else {
            return vec![DragEventOut::ClickNoAnim];
        };
        (ctx.mark_squash)();
        (ctx.bump_seq)();
        (ctx.play_once)(&name);
        vec![DragEventOut::ClickAnim(name)]
    }

    /// 撞击动画：开关、池、速度门槛与不打断当前撞击动画都通过时随机播一段。
    pub fn on_impact(&mut self, speed: f64, ctx: &mut MotionCtx) -> Vec<DragEventOut> {
        if ctx.sleeping
            || !impact_anim_ready(
                ctx.impact_anims,
                ctx.impact_enabled,
                ctx.current_anim,
                speed,
            )
        {
            return Vec::new();
        }
        let Some(name) = pick(ctx.impact_anims, None, ctx.rng).map(str::to_owned) else {
            return Vec::new();
        };
        (ctx.on_set_once)(true);
        (ctx.mark_squash)();
        (ctx.bump_seq)();
        (ctx.play_once)(&name);
        vec![DragEventOut::ImpactAnim(name)]
    }
}

/// 飞行每帧推进的结果。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FlightStep {
    pub box_pos: (f64, f64),
    pub velocity: (f64, f64),
    pub hit_floor: bool,
    pub at_rest: bool,
    pub disturbed: bool,
    pub landing_vy: Option<f64>,
    pub impact: Option<ThrowHit>,
}

/// 抛掷飞行驱动：重力积分、细分防穿透、落定判定与地面前后沿状态。
#[derive(Clone, Debug)]
pub struct FlightDriver {
    state: Option<ThrowState>,
    bounds: ThrowBounds,
    physics: PhysicsParams,
    prev_grounded: bool,
    space: Option<ThrowSpace>,
}

impl Default for FlightDriver {
    fn default() -> Self {
        Self {
            state: None,
            bounds: ThrowBounds {
                min_x: 0.0,
                min_y: 0.0,
                max_x: 0.0,
                max_y: 0.0,
            },
            physics: PhysicsParams::default(),
            prev_grounded: false,
            space: None,
        }
    }
}

impl FlightDriver {
    pub fn new() -> Self {
        Self::default()
    }

    /// 起飞：起点一次性快照边界与物理参数，飞行中不随配置变化。
    pub fn start(
        &mut self,
        x: f64,
        y: f64,
        vx: f64,
        vy: f64,
        bounds: &ThrowBounds,
        p: &PhysicsParams,
    ) {
        self.state = Some(ThrowState { x, y, vx, vy });
        self.bounds = *bounds;
        self.physics = *p;
        self.space = None;
        self.prev_grounded = false;
    }

    /// 多屏空间起飞：边界与缝隙跨越按各显示器区域集合逐帧求值。
    pub fn start_in_space(
        &mut self,
        x: f64,
        y: f64,
        vx: f64,
        vy: f64,
        space: &ThrowSpace,
        p: &PhysicsParams,
    ) {
        self.state = Some(ThrowState { x, y, vx, vy });
        self.bounds = region_bounds_at(space, x, y);
        self.physics = *p;
        self.space = Some(space.clone());
        self.prev_grounded = false;
    }

    /// 显示器热插拔后更新多屏空间（保留当前位置与速度，不重置飞行状态）。
    pub fn update_space(&mut self, space: &ThrowSpace) {
        if self.space.is_none() {
            return;
        }
        self.space = Some(space.clone());
        if let Some(state) = self.state {
            self.bounds = region_bounds_at(space, state.x, state.y);
        }
    }
    /// 改写当前绝对速度（碰撞结算用）。
    pub fn set_velocity(&mut self, vx: f64, vy: f64) {
        if let Some(state) = &mut self.state {
            state.vx = vx;
            state.vy = vy;
        }
    }

    /// 当前速度；没在飞时为零。
    pub fn velocity(&self) -> (f64, f64) {
        self.state.map_or((0.0, 0.0), |state| (state.vx, state.vy))
    }

    /// 当前状态快照（碰撞站场读写用）。
    pub fn current_state(&self) -> Option<ThrowState> {
        self.state
    }

    /// 应用碰撞结算后的状态（位置与绝对速度）。
    pub fn apply_state(&mut self, state: ThrowState) {
        if self.state.is_some() {
            self.state = Some(state);
        }
    }

    pub fn bounds(&self) -> ThrowBounds {
        self.bounds
    }

    pub fn is_flying(&self) -> bool {
        self.state.is_some()
    }

    /// 推进一帧；`dt` 由调用方按帧时钟计算（内部按 MAX_STEP_DT 夹取）。
    pub fn step(&mut self, dt: f64) -> FlightStep {
        let Some(state) = self.state else {
            return FlightStep::default();
        };
        let falling_vy = state.vy;
        let (next_state, contacts, at_rest, hit, floor_max_y) =
            if let Some(space) = self.space.as_ref().filter(|s| !s.areas.is_empty()) {
                let res = throw_frame_region(&state, dt, space, &self.physics, -1, None);
                self.bounds = region_bounds_at(space, res.state.x, res.state.y);
                (
                    res.state,
                    res.contacts,
                    res.at_rest,
                    res.hit,
                    self.bounds.max_y,
                )
            } else {
                let res = throw_frame(&state, dt, &self.bounds, &self.physics, None);
                (
                    res.state,
                    res.contacts,
                    res.at_rest,
                    res.hit,
                    self.bounds.max_y,
                )
            };
        self.state = Some(next_state);
        let hit_floor = contacts.contains(&ContactEdge::Floor);
        let near_floor = next_state.y >= floor_max_y - 1.0;
        let landing_vy = if hit_floor && !self.prev_grounded {
            Some(falling_vy)
        } else {
            None
        };
        self.prev_grounded = (hit_floor || self.prev_grounded) && near_floor;
        FlightStep {
            box_pos: (next_state.x, next_state.y),
            velocity: (next_state.vx, next_state.vy),
            hit_floor,
            at_rest,
            disturbed: false,
            landing_vy,
            impact: hit,
        }
    }

    /// 停飞并清状态；返回停飞前速度模长（日志用）。
    pub fn stop(&mut self) -> Option<f64> {
        self.state.take().map(|state| state.vx.hypot(state.vy))
    }
}

fn region_bounds_at(space: &ThrowSpace, x: f64, y: f64) -> ThrowBounds {
    let index = screen_of_box(space, x, y);
    usize::try_from(index)
        .ok()
        .and_then(|i| space.bounds.get(i))
        .or_else(|| space.bounds.first())
        .copied()
        .unwrap_or(ThrowBounds {
            min_x: 0.0,
            min_y: 0.0,
            max_x: 0.0,
            max_y: 0.0,
        })
}

/// 挤压状态：开始时刻与下压幅度。
/// 挤压状态：开始时刻与下压幅度。
#[derive(Clone, Debug)]
pub struct SquashState {
    pub start: Option<Instant>,
    pub depth: f64,
}

impl Default for SquashState {
    fn default() -> Self {
        Self {
            start: None,
            depth: SQ_SQUASH,
        }
    }
}

impl SquashState {
    pub fn new() -> Self {
        Self::default()
    }

    /// 开始一次挤压；新的一次覆盖旧的并重置起点。
    pub fn start(&mut self, now: Instant, depth: f64) {
        self.start = Some(now);
        self.depth = depth;
    }

    pub fn stop(&mut self) {
        self.start = None;
    }

    /// 当前是否在挤压时长内。
    pub fn is_active(&self, now: Instant) -> bool {
        self.start.is_some_and(|start| {
            now.saturating_duration_since(start).as_secs_f64() * 1000.0 < SQ_DURATION_MS
        })
    }

    /// 当前 scaleY；不在挤压时返回 1。
    pub fn scale_y(&self, now: Instant) -> f64 {
        let Some(start) = self.start else {
            return 1.0;
        };
        let elapsed_ms = now.saturating_duration_since(start).as_secs_f64() * 1000.0;
        if elapsed_ms >= SQ_DURATION_MS {
            return 1.0;
        }
        squash_scale(elapsed_ms / SQ_DURATION_MS, self.depth)
    }

    /// 活动挤压的 scaleY；不在挤压时为 `None`（不写 scaleY）。
    pub fn active_scale_y(&self, now: Instant) -> Option<f64> {
        self.is_active(now).then(|| self.scale_y(now))
    }
}

/// 飞行倾斜状态：角度唯一持有者，停飞后缓动回正。
#[derive(Clone, Debug, Default)]
pub struct TiltState {
    pub deg: f64,
    /// `(目标角度, 开始时刻)`；`None` = 未在回正。
    pub recovering: Option<(f64, Instant)>,
}

impl TiltState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn deg(&self) -> f64 {
        self.deg
    }

    pub fn is_recovering(&self) -> bool {
        self.recovering.is_some()
    }

    /// 飞行每帧姿态：开启时严格按速度方向；静止/停飞时朝站直角回正。
    pub fn follow(&mut self, vx: f64, vy: f64, resting: bool, p: &PhysicsParams, now: Instant) {
        if !p.flight_tilt {
            self.deg = 0.0;
            self.recovering = None;
            return;
        }
        if resting {
            self.rest_at(now);
            return;
        }
        self.recovering = None;
        self.deg = flight_tilt_deg(vx, vy);
    }

    /// 开始回正（原生无传感器，站直角恒为 0）。
    pub fn rest(&mut self) {
        self.rest_at(Instant::now());
    }

    /// 同 [`Self::rest`]，使用注入时刻。
    pub fn rest_at(&mut self, now: Instant) {
        if self.recovering.is_some() || self.deg == 0.0 {
            return;
        }
        self.recovering = Some((0.0, now));
    }

    /// 推进一帧回正；角度贴到目标后清掉回正状态。
    pub fn ease(&mut self, dt: f64) {
        let Some((target, _)) = self.recovering else {
            return;
        };
        let dt = dt.clamp(0.0, 0.05);
        self.deg = ease_tilt_deg(self.deg, target, dt);
        if self.deg == target {
            self.recovering = None;
        }
    }

    /// 换源后补写角度（原生每帧统一写 transform，这里保留接口）。
    pub fn refresh(&mut self) {}
}

/// 位置跟随模式（`/position` 协议纯逻辑保留；原生运行时无 HTTP 入口）。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PositionMode {
    Instant,
    Line,
    Spring,
}

/// 位置跟随调用上下文。
pub struct PositionFollowCtx<'a> {
    pub viewport: (f64, f64),
    pub half: (f64, f64),
    pub spring: f64,
    pub is_dragging: bool,
    pub current_box: &'a mut dyn FnMut() -> Option<(f64, f64)>,
    pub take_over: &'a mut dyn FnMut(),
    pub set_box: &'a mut dyn FnMut((f64, f64)),
    pub commit: &'a mut dyn FnMut((f64, f64)),
}

#[derive(Clone, Debug)]
struct PositionRun {
    mode: PositionMode,
    target: (f64, f64),
    rx: f64,
    ry: f64,
    from: (f64, f64),
    t0: Instant,
    duration_ms: f64,
    velocity: (f64, f64),
    last: Instant,
}

/// 位置跟随驱动：instant 一帧到位，line 像素空间线性插值，spring 过阻尼收敛。
#[derive(Clone, Debug, Default)]
pub struct PositionFollow {
    run: Option<PositionRun>,
}

impl PositionFollow {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_active(&self) -> bool {
        self.run.is_some()
    }

    /// 执行一次位置指令；用户按着宠物时整拍丢弃。
    pub fn apply(
        &mut self,
        rx: f64,
        ry: f64,
        mode: PositionMode,
        duration_ms: f64,
        now: Instant,
        ctx: &mut PositionFollowCtx,
    ) {
        if ctx.is_dragging {
            return;
        }
        (ctx.take_over)();
        let half = ctx.half;
        let viewport = ctx.viewport;
        let target = super::geometry::center_to_box((rx, ry), viewport, half);
        let current = (ctx.current_box)();
        if current.is_none()
            || mode == PositionMode::Instant
            || (mode == PositionMode::Line && duration_ms <= 0.0)
        {
            (ctx.set_box)(target);
            (ctx.commit)((rx, ry));
            return;
        }
        let from = current.unwrap_or(target);
        self.run = Some(PositionRun {
            mode,
            target,
            rx,
            ry,
            from,
            t0: now,
            duration_ms,
            velocity: (0.0, 0.0),
            last: now,
        });
    }

    /// 推进一帧；到点/收敛时精确落位并提交。
    pub fn step(&mut self, now: Instant, ctx: &mut PositionFollowCtx) {
        let Some(run) = self.run.clone() else {
            return;
        };
        match run.mode {
            PositionMode::Line => {
                let p = ((now.saturating_duration_since(run.t0).as_secs_f64() * 1000.0)
                    / run.duration_ms)
                    .min(1.0);
                if p >= 1.0 {
                    (ctx.set_box)(run.target);
                    (ctx.commit)((run.rx, run.ry));
                    self.run = None;
                    return;
                }
                (ctx.set_box)((
                    run.from.0 + (run.target.0 - run.from.0) * p,
                    run.from.1 + (run.target.1 - run.from.1) * p,
                ));
            }
            PositionMode::Spring => {
                let mut run = run;
                let dt = now
                    .saturating_duration_since(run.last)
                    .as_secs_f64()
                    .clamp(0.0, 1.0 / 30.0);
                run.last = now;
                let current = (ctx.current_box)().unwrap_or(run.target);
                run.velocity.0 =
                    spring_step(run.velocity.0, current.0, run.target.0, dt, ctx.spring);
                run.velocity.1 =
                    spring_step(run.velocity.1, current.1, run.target.1, dt, ctx.spring);
                let x = current.0 + run.velocity.0 * dt;
                let y = current.1 + run.velocity.1 * dt;
                (ctx.set_box)((x, y));
                if (run.target.0 - x).abs() < 0.5
                    && (run.target.1 - y).abs() < 0.5
                    && run.velocity.0.abs() < 1.0
                    && run.velocity.1.abs() < 1.0
                {
                    (ctx.set_box)(run.target);
                    (ctx.commit)((run.rx, run.ry));
                    self.run = None;
                } else {
                    self.run = Some(run);
                }
            }
            PositionMode::Instant => {
                (ctx.set_box)(run.target);
                (ctx.commit)((run.rx, run.ry));
                self.run = None;
            }
        }
    }

    /// 停止进行中的跟随（不提交）。
    pub fn stop(&mut self) {
        self.run = None;
    }
}

/// 撞击种类。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ImpactKind {
    Edge(ContactEdge),
    Pet,
}

/// 一次撞击或互撞事件。
#[derive(Clone, Debug, PartialEq)]
pub struct ImpactEvent {
    /// 发生撞击（或被撞）的宠物 id。
    pub pet_id: String,
    pub kind: ImpactKind,
    pub speed: f64,
    /// 互撞时被撞方 id 与其新的绝对速度。
    pub victim: Option<String>,
    pub victim_velocity: Option<(f64, f64)>,
}

/// 碰撞站场里的一只宠物。
#[derive(Clone, Debug, PartialEq)]
pub struct CollisionBody {
    pub pet_id: String,
    pub x: f64,
    pub y: f64,
    pub vx: f64,
    pub vy: f64,
    pub size: f64,
    pub flying: bool,
    pub collision_enabled: bool,
    /// 本帧被重叠结算改写（含只推位置的情形）。
    pub disturbed: bool,
}

impl CollisionBody {
    /// 仅位置与速度的测试构造：默认开启互撞。
    pub fn new(pet_id: &str, x: f64, y: f64, vx: f64, vy: f64, size: f64, flying: bool) -> Self {
        Self {
            pet_id: pet_id.to_owned(),
            x,
            y,
            vx,
            vy,
            size,
            flying,
            collision_enabled: true,
            disturbed: false,
        }
    }
}

/// 共享碰撞站场。
#[derive(Clone, Debug, Default)]
pub struct CollisionArena {
    pub bodies: Vec<CollisionBody>,
}

impl CollisionArena {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn find(&self, pet_id: &str) -> Option<&CollisionBody> {
        self.bodies.iter().find(|body| body.pet_id == pet_id)
    }

    pub fn find_mut(&mut self, pet_id: &str) -> Option<&mut CollisionBody> {
        self.bodies.iter_mut().find(|body| body.pet_id == pet_id)
    }
}

/// 单线程结算互撞：飞行方按站场顺序找第一只身体框重叠的宠物，先推位置再算弹性碰撞。
///
/// 被撞方写绝对速度并记入事件的 `victim_velocity`；未飞宠物由调用方据此起飞。
/// `collide_pet` 返回 `None`（正在分离）时仍保留推出后的位置并把飞行方标为 `disturbed`。
pub fn resolve_collisions(arena: &mut CollisionArena, _now: Instant) -> Vec<ImpactEvent> {
    let mut events = Vec::new();
    let mut i = 0;
    while i < arena.bodies.len() {
        let flying = arena.bodies[i].flying && arena.bodies[i].collision_enabled;
        if !flying {
            i += 1;
            continue;
        }
        let my = arena.bodies[i].clone();
        let my_box = body_pixel_box(my.x, my.y, my.size, 0.0);
        for j in 0..arena.bodies.len() {
            if j == i {
                continue;
            }
            let other_box = body_pixel_box(
                arena.bodies[j].x,
                arena.bodies[j].y,
                arena.bodies[j].size,
                0.0,
            );
            if !rects_overlap(&my_box, &other_box) {
                continue;
            }
            let push = overlap_push(&my_box, &other_box).unwrap_or((0.0, 0.0));
            let separated = (my.x + push.0 * 2.0, my.y + push.1 * 2.0);
            let other = arena.bodies[j].clone();
            let hit = collide_pet(
                &PetCollider {
                    x: my.x,
                    y: my.y,
                    vx: my.vx,
                    vy: my.vy,
                    size: my.size,
                },
                &PetCollider {
                    x: other.x,
                    y: other.y,
                    vx: other.vx,
                    vy: other.vy,
                    size: other.size,
                },
            );
            {
                let body_i = &mut arena.bodies[i];
                body_i.x = separated.0;
                body_i.y = separated.1;
                body_i.disturbed = true;
                if let Some(hit) = hit {
                    body_i.vx = hit.fvx;
                    body_i.vy = hit.fvy;
                }
            }
            if let Some(hit) = hit {
                let body_j = &mut arena.bodies[j];
                body_j.vx = hit.hvx;
                body_j.vy = hit.hvy;
                body_j.disturbed = true;
                events.push(ImpactEvent {
                    pet_id: my.pet_id.clone(),
                    kind: ImpactKind::Pet,
                    speed: hit.impact_speed,
                    victim: Some(other.pet_id.clone()),
                    victim_velocity: Some((hit.hvx, hit.hvy)),
                });
            }
            break;
        }
        i += 1;
    }
    events
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pet::geometry::derive_pet_metrics;
    use std::cell::Cell;
    use std::rc::Rc;

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    #[derive(Default)]
    struct Calls {
        stop_flight: u32,
        stop_autonomy: u32,
        release_lock: u32,
        plays: Vec<String>,
        once: Vec<bool>,
        flights: Vec<(f64, f64, f64, f64)>,
        places: Vec<(f64, f64)>,
        clicks: u32,
        squashes: u32,
        seqs: u32,
        resume_calls: u32,
        wake: u32,
    }

    struct Harness {
        drag: DragController,
        calls: Rc<std::cell::RefCell<Calls>>,
        box_pos: Rc<Cell<(f64, f64)>>,
        anim: Rc<std::cell::RefCell<String>>,
        rng_state: Rc<Cell<u64>>,
        grab_velocity: Rc<Cell<Option<(f64, f64)>>>,
        resume_work: Rc<Cell<bool>>,
        physics: PhysicsParams,
        size: f64,
        metrics: PetMetrics,
        viewport: (f64, f64),
        facing: Facing,
        drag_anims: Vec<String>,
        click_anims: Vec<String>,
        impact_anims: Vec<String>,
        idle_anims: Vec<String>,
        impact_enabled: bool,
        sleeping: bool,
        frozen: bool,
    }

    enum Op {
        Down(PointerButton, (f64, f64)),
        Move((f64, f64)),
        Up((f64, f64)),
        Click,
        Impact(f64),
        Follow(f64),
    }

    impl Harness {
        fn new() -> Self {
            let size = 200.0;
            Self {
                drag: DragController::new(),
                calls: Rc::new(std::cell::RefCell::new(Calls::default())),
                box_pos: Rc::new(Cell::new((400.0, 300.0))),
                anim: Rc::new(std::cell::RefCell::new("idle1".to_owned())),
                rng_state: Rc::new(Cell::new(0x1234_5678)),
                grab_velocity: Rc::new(Cell::new(None)),
                resume_work: Rc::new(Cell::new(false)),
                physics: PhysicsParams::default(),
                size,
                metrics: derive_pet_metrics(size),
                viewport: (1000.0, 500.0),
                facing: Facing::Left,
                drag_anims: strings(&["drag1"]),
                click_anims: strings(&["click1"]),
                impact_anims: strings(&["impact1"]),
                idle_anims: strings(&["idle1"]),
                impact_enabled: true,
                sleeping: false,
                frozen: false,
            }
        }

        fn run(&mut self, op: Op, now: Instant) -> Vec<DragEventOut> {
            let calls = Rc::clone(&self.calls);
            let anim = Rc::clone(&self.anim);
            let rng_state = Rc::clone(&self.rng_state);
            let grab_velocity = Rc::clone(&self.grab_velocity);
            let resume_flag = Rc::clone(&self.resume_work);

            let mut rng = move || {
                let mut x = rng_state.get();
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                rng_state.set(x);
                ((x >> 11) as f64) / ((1u64 << 53) as f64)
            };
            let mut grab = move || grab_velocity.get();
            let mut on_wake = {
                let calls = Rc::clone(&calls);
                move || calls.borrow_mut().wake += 1
            };
            let mut resume_work = {
                let calls = Rc::clone(&calls);
                let flag = Rc::clone(&resume_flag);
                move || {
                    calls.borrow_mut().resume_calls += 1;
                    flag.get()
                }
            };
            let mut stop_flight = {
                let calls = Rc::clone(&calls);
                move || calls.borrow_mut().stop_flight += 1
            };
            let mut stop_autonomy = {
                let calls = Rc::clone(&calls);
                move || calls.borrow_mut().stop_autonomy += 1
            };
            let mut start_flight = {
                let calls = Rc::clone(&calls);
                move |(x, y), (vx, vy): (f64, f64)| calls.borrow_mut().flights.push((x, y, vx, vy))
            };
            let mut play_once = {
                let calls = Rc::clone(&calls);
                let anim = Rc::clone(&anim);
                move |name: &str| {
                    calls.borrow_mut().plays.push(name.to_owned());
                    *anim.borrow_mut() = name.to_owned();
                }
            };
            let mut mark_squash = {
                let calls = Rc::clone(&calls);
                move || calls.borrow_mut().squashes += 1
            };
            let mut bump_seq = {
                let calls = Rc::clone(&calls);
                move || calls.borrow_mut().seqs += 1
            };
            let mut on_place = {
                let calls = Rc::clone(&calls);
                move |(x, y): (f64, f64)| calls.borrow_mut().places.push((x, y))
            };
            let mut on_click_sound = {
                let calls = Rc::clone(&calls);
                move || calls.borrow_mut().clicks += 1
            };
            let mut on_set_once = {
                let calls = Rc::clone(&calls);
                move |value: bool| calls.borrow_mut().once.push(value)
            };
            let mut on_unfreeze = {
                let calls = Rc::clone(&calls);
                move || calls.borrow_mut().release_lock += 1
            };

            let current_anim = self.anim.borrow().clone();
            let mut ctx = MotionCtx {
                size: self.size,
                metrics: self.metrics,
                viewport: self.viewport,
                box_pos: self.box_pos.get(),
                facing: self.facing,
                physics: &self.physics,
                drag_anims: &self.drag_anims,
                click_anims: &self.click_anims,
                impact_anims: &self.impact_anims,
                idle_anims: &self.idle_anims,
                impact_enabled: self.impact_enabled,
                sleeping: self.sleeping,
                frozen: self.frozen,
                current_anim: &current_anim,
                rng: &mut rng,
                grab_velocity: &mut grab,
                on_wake: &mut on_wake,
                resume_work: &mut resume_work,
                stop_flight: &mut stop_flight,
                stop_autonomy: &mut stop_autonomy,
                start_flight: &mut start_flight,
                play_once: &mut play_once,
                mark_squash: &mut mark_squash,
                bump_seq: &mut bump_seq,
                on_place: &mut on_place,
                on_click_sound: &mut on_click_sound,
                on_set_once: &mut on_set_once,
                on_unfreeze: &mut on_unfreeze,
            };
            match op {
                Op::Down(button, pos) => self.drag.pointer_down(button, pos, now, &mut ctx),
                Op::Move(pos) => self.drag.pointer_move(pos, now, &mut ctx),
                Op::Up(pos) => self.drag.pointer_up(pos, now, &mut ctx),
                Op::Click => self.drag.on_click(now, &mut ctx),
                Op::Impact(speed) => self.drag.on_impact(speed, &mut ctx),
                Op::Follow(dt) => {
                    if let Some(next_box) = self.drag.step_follow(dt, &mut ctx) {
                        self.box_pos.set(next_box);
                    }
                    Vec::new()
                }
            }
        }
    }

    #[test]
    fn pointer_down_and_threshold_follow_the_source_semantics() {
        let mut h = Harness::new();
        let t0 = Instant::now();
        // 非左键忽略。
        h.run(Op::Down(PointerButton::Right, (500.0, 350.0)), t0);
        assert!(!h.drag.is_active());
        assert_eq!(h.calls.borrow().stop_flight, 0);

        // 左键按下：进入按下态，停飞/停自主各一次；冻结时本地解冻。
        h.frozen = true;
        h.run(Op::Down(PointerButton::Left, (500.0, 350.0)), t0);
        assert!(h.drag.is_active());
        assert_eq!(h.calls.borrow().stop_flight, 1);
        assert_eq!(h.calls.borrow().stop_autonomy, 1);
        assert_eq!(h.calls.borrow().release_lock, 1);

        // <8px 不进入拖拽，不播动画，不记轨迹。
        h.run(Op::Move((502.0, 351.0)), t0 + Duration::from_millis(10));
        assert!(!h.drag.is_dragging());
        assert!(h.calls.borrow().plays.is_empty());
        assert!(h.drag.trail().is_empty());

        // 恰好 8px 进入拖拽并播一次动画；轨迹只从越阈后开始记录。
        h.run(Op::Move((508.0, 350.0)), t0 + Duration::from_millis(20));
        assert!(h.drag.is_dragging());
        assert_eq!(h.calls.borrow().plays, ["drag1"]);
        assert_eq!(h.drag.trail().len(), 1);
        assert_eq!(h.calls.borrow().once, [true]);
        h.run(Op::Move((520.0, 360.0)), t0 + Duration::from_millis(30));
        assert_eq!(h.calls.borrow().plays, ["drag1"], "拖拽动画只播一次");
        assert_eq!(h.drag.trail().len(), 2);
    }

    #[test]
    fn long_press_gates_pet_drag_and_suppresses_short_click() {
        let mut h = Harness::new();
        h.drag.set_long_press_ms(250);
        let t0 = Instant::now();
        h.run(Op::Down(PointerButton::Left, (500.0, 350.0)), t0);
        // 长按时间未到就大幅移动：不进入拖拽，也不再算短按。
        h.run(Op::Move((540.0, 350.0)), t0 + Duration::from_millis(100));
        assert!(!h.drag.is_dragging());
        h.run(Op::Up((540.0, 350.0)), t0 + Duration::from_millis(150));
        h.run(Op::Click, t0 + Duration::from_millis(160));
        assert_eq!(h.calls.borrow().clicks, 0);

        // 按住够长之后再移动，才开始拖拽。
        let mut h = Harness::new();
        h.drag.set_long_press_ms(250);
        let t0 = Instant::now();
        h.run(Op::Down(PointerButton::Left, (500.0, 350.0)), t0);
        h.run(Op::Move((504.0, 350.0)), t0 + Duration::from_millis(100));
        assert!(!h.drag.is_dragging());
        h.run(Op::Move((520.0, 350.0)), t0 + Duration::from_millis(260));
        assert!(h.drag.is_dragging());
        assert_eq!(h.calls.borrow().plays, ["drag1"]);

        // 长按后原地松手同样不是短按点击。
        let mut h = Harness::new();
        h.drag.set_long_press_ms(200);
        let t0 = Instant::now();
        h.run(Op::Down(PointerButton::Left, (500.0, 350.0)), t0);
        h.run(Op::Up((500.0, 350.0)), t0 + Duration::from_millis(250));
        h.run(Op::Click, t0 + Duration::from_millis(260));
        assert_eq!(h.calls.borrow().clicks, 0);
    }

    #[test]
    fn sleeping_ctx_suppresses_drag_idle_impact_and_routes_click_to_wake() {
        // 池保持非空，验证抑制来自 ctx.sleeping（与生产 with_motion_ctx_at 的池禁用互为兜底）。
        let mut h = Harness::new();
        h.sleeping = true;
        let t0 = Instant::now();
        h.run(Op::Down(PointerButton::Left, (500.0, 350.0)), t0);
        h.run(Op::Move((540.0, 350.0)), t0 + Duration::from_millis(10));
        assert!(h.drag.is_dragging());
        assert!(h.calls.borrow().plays.is_empty(), "睡着只拖不换源");
        assert_eq!(h.calls.borrow().once, [true]);
        // 松手后不播 idle，但 once 仍置 true。
        h.run(Op::Up((540.0, 350.0)), t0 + Duration::from_millis(400));
        assert!(h.calls.borrow().plays.is_empty());
        assert_eq!(h.calls.borrow().once.last(), Some(&true));
        // 睡着时撞击动画同样不播（即使池非空、开关开）。
        assert!(h
            .run(Op::Impact(1700.0), t0 + Duration::from_millis(410))
            .is_empty());
        assert!(h.calls.borrow().plays.is_empty());
        // 睡着时点击：交给唤醒分支（on_wake + WakeRequest），不播点击动画。
        let events = h.run(Op::Click, t0 + Duration::from_millis(1000));
        assert_eq!(events, vec![DragEventOut::WakeRequest]);
        assert_eq!(h.calls.borrow().wake, 1);
        assert_eq!(h.calls.borrow().clicks, 0);
        assert_eq!(h.calls.borrow().squashes, 0);
        assert_eq!(h.calls.borrow().seqs, 0);
        assert!(h.calls.borrow().plays.is_empty());
    }

    #[test]
    fn menu_is_blocked_while_pressed_dragging_or_just_dragged() {
        let mut h = Harness::new();
        let t0 = Instant::now();
        assert!(!h.drag.menu_blocked(t0));
        h.run(Op::Down(PointerButton::Left, (500.0, 350.0)), t0);
        assert!(h.drag.menu_blocked(t0 + Duration::from_millis(10)));
        h.run(Op::Up((500.0, 350.0)), t0 + Duration::from_millis(20));
        assert!(!h.drag.menu_blocked(t0 + Duration::from_millis(30)));

        h.run(
            Op::Down(PointerButton::Left, (500.0, 350.0)),
            t0 + Duration::from_millis(40),
        );
        h.run(Op::Move((540.0, 350.0)), t0 + Duration::from_millis(50));
        assert!(h.drag.menu_blocked(t0 + Duration::from_millis(60)));
        h.run(Op::Up((540.0, 350.0)), t0 + Duration::from_millis(100));
        assert!(h.drag.menu_blocked(t0 + Duration::from_millis(150)));
        assert!(!h.drag.menu_blocked(t0 + Duration::from_millis(201)));
    }

    #[test]
    fn drag_release_decisions_cover_place_throw_and_sling() {
        // 没拖动就松手：不落点不飞行。
        let mut h = Harness::new();
        let t0 = Instant::now();
        h.run(Op::Down(PointerButton::Left, (500.0, 350.0)), t0);
        h.run(Op::Up((500.0, 350.0)), t0 + Duration::from_millis(10));
        assert!(h.calls.borrow().places.is_empty());
        assert!(h.calls.borrow().flights.is_empty());

        // 慢慢拖动后松手：原地放下，提交实时包围盒。
        let mut h = Harness::new();
        let t0 = Instant::now();
        h.run(Op::Down(PointerButton::Left, (500.0, 350.0)), t0);
        h.run(Op::Move((540.0, 350.0)), t0 + Duration::from_millis(50));
        h.box_pos.set((440.0, 300.0));
        h.run(Op::Move((560.0, 350.0)), t0 + Duration::from_millis(100));
        h.box_pos.set((450.0, 300.0));
        h.run(Op::Up((560.0, 350.0)), t0 + Duration::from_millis(500));
        assert!(h.calls.borrow().flights.is_empty());
        assert_eq!(h.calls.borrow().places, [(450.0, 300.0)]);
        assert!(h.drag.just_dragged(t0 + Duration::from_millis(550)));
        assert!(!h.drag.just_dragged(t0 + Duration::from_millis(700)));

        // 快速甩动：起飞而不是原地放下。
        let mut h = Harness::new();
        let t0 = Instant::now();
        h.run(Op::Down(PointerButton::Left, (500.0, 350.0)), t0);
        h.run(Op::Move((600.0, 350.0)), t0 + Duration::from_millis(20));
        h.run(Op::Move((700.0, 350.0)), t0 + Duration::from_millis(40));
        h.run(Op::Move((800.0, 350.0)), t0 + Duration::from_millis(60));
        h.run(Op::Up((800.0, 350.0)), t0 + Duration::from_millis(60));
        assert!(h.calls.borrow().places.is_empty());
        let flights = h.calls.borrow().flights.clone();
        assert_eq!(flights.len(), 1);
        assert!(flights[0].2 > 0.0, "应向右飞：{}", flights[0].2);

        // 弹弓：两次按下间隔 <200ms，按拉距反向起飞；三连不双弹。
        let mut h = Harness::new();
        let t0 = Instant::now();
        h.run(Op::Down(PointerButton::Left, (500.0, 350.0)), t0);
        h.run(Op::Up((500.0, 350.0)), t0 + Duration::from_millis(5));
        let t2 = t0 + Duration::from_millis(60);
        h.run(Op::Down(PointerButton::Left, (500.0, 350.0)), t2);
        h.run(Op::Move((420.0, 300.0)), t2 + Duration::from_millis(60));
        h.box_pos.set((340.0, 240.0));
        h.run(Op::Up((420.0, 300.0)), t2 + Duration::from_millis(80));
        let flights = h.calls.borrow().flights.clone();
        assert_eq!(flights.len(), 1);
        assert!(
            flights[0].2 > 0.0 && flights[0].3 > 0.0,
            "拉向左上应往右下飞：vx={} vy={}",
            flights[0].2,
            flights[0].3
        );
        // 第三次按下在前一次弹弓后 <200ms，不应再次弹弓。
        let t3 = t2 + Duration::from_millis(100);
        h.run(Op::Down(PointerButton::Left, (500.0, 350.0)), t3);
        h.run(Op::Move((540.0, 350.0)), t3 + Duration::from_millis(20));
        h.run(Op::Up((540.0, 350.0)), t3 + Duration::from_millis(400));
        assert_eq!(h.calls.borrow().flights.len(), 1, "三连击不应弹两次");
    }

    #[test]
    fn slingshot_requires_minimum_pull_distance() {
        let two_presses = |h: &mut Harness| {
            let t0 = Instant::now();
            h.run(Op::Down(PointerButton::Left, (500.0, 350.0)), t0);
            h.run(Op::Up((500.0, 350.0)), t0 + Duration::from_millis(5));
            let t2 = t0 + Duration::from_millis(60);
            h.run(Op::Down(PointerButton::Left, (500.0, 350.0)), t2);
            h.run(Op::Move((420.0, 300.0)), t2 + Duration::from_millis(60));
            t2 + Duration::from_millis(80)
        };

        // 小拉距 20px：低于 SLINGSHOT_MIN_DIST，双击不弹射，温柔放下。
        let mut h = Harness::new();
        let up_at = two_presses(&mut h);
        h.box_pos.set((380.0, 300.0));
        let events = h.run(Op::Up((420.0, 300.0)), up_at);
        assert!(h.calls.borrow().flights.is_empty());
        assert_eq!(h.calls.borrow().places, [(380.0, 300.0)]);
        assert!(events
            .iter()
            .any(|event| matches!(event, DragEventOut::Place { .. })));

        // 明显拉距 100px：达到 SLINGSHOT_MIN_DIST，向右弹弓起飞。
        let mut h = Harness::new();
        let up_at = two_presses(&mut h);
        h.box_pos.set((300.0, 300.0));
        let events = h.run(Op::Up((420.0, 300.0)), up_at);
        assert!(h.calls.borrow().places.is_empty());
        let flights = h.calls.borrow().flights.clone();
        assert_eq!(flights.len(), 1);
        assert_eq!((flights[0].0, flights[0].1), (300.0, 300.0));
        assert!(
            (flights[0].2 - 1000.0).abs() < 1e-6,
            "vx was {}",
            flights[0].2
        );
        assert!(flights[0].3.abs() < 1e-9, "vy was {}", flights[0].3);
        assert!(events
            .iter()
            .any(|event| matches!(event, DragEventOut::StartFlight { .. })));
    }

    #[test]
    fn long_press_drag_releases_smoothly_for_place_and_fast_fling() {
        // 长按模式：正常缓慢拖动后松手，温柔放下。
        let mut h = Harness::new();
        h.drag.set_long_press_ms(250);
        let t0 = Instant::now();
        h.run(Op::Down(PointerButton::Left, (500.0, 350.0)), t0);
        h.run(Op::Move((540.0, 350.0)), t0 + Duration::from_millis(260));
        assert!(h.drag.is_dragging());
        h.run(Op::Move((580.0, 350.0)), t0 + Duration::from_millis(300));
        h.run(Op::Move((620.0, 350.0)), t0 + Duration::from_millis(340));
        h.box_pos.set((500.0, 300.0));
        h.run(Op::Up((620.0, 350.0)), t0 + Duration::from_millis(345));
        assert!(h.calls.borrow().flights.is_empty());
        assert_eq!(h.calls.borrow().places, [(500.0, 300.0)]);

        // 长按模式：长按后高速甩手仍然爽快飞出。
        let mut h = Harness::new();
        h.drag.set_long_press_ms(250);
        let t0 = Instant::now();
        h.run(Op::Down(PointerButton::Left, (500.0, 350.0)), t0);
        h.run(Op::Move((540.0, 350.0)), t0 + Duration::from_millis(260));
        assert!(h.drag.is_dragging());
        h.run(Op::Move((576.0, 350.0)), t0 + Duration::from_millis(280));
        h.run(Op::Move((612.0, 350.0)), t0 + Duration::from_millis(300));
        h.box_pos.set((532.0, 300.0));
        h.run(Op::Up((612.0, 350.0)), t0 + Duration::from_millis(300));
        assert!(h.calls.borrow().places.is_empty());
        let flights = h.calls.borrow().flights.clone();
        assert_eq!(flights.len(), 1);
        assert!(
            flights[0].2 > 0.0,
            "长按后高速甩动应向右飞：{}",
            flights[0].2
        );
    }

    #[test]
    fn click_guards_empty_pool_and_score_fired_branch() {
        // 单击：音效 + clicks + squash + bumpSeq + once。
        let mut h = Harness::new();
        let t0 = Instant::now();
        h.run(Op::Down(PointerButton::Left, (500.0, 350.0)), t0);
        h.run(Op::Up((500.0, 350.0)), t0 + Duration::from_millis(5));
        h.run(Op::Click, t0 + Duration::from_millis(10));
        assert_eq!(h.calls.borrow().clicks, 1);
        assert_eq!(h.calls.borrow().plays, ["click1"]);
        assert_eq!(h.calls.borrow().squashes, 1);
        assert_eq!(h.calls.borrow().seqs, 1);

        // 刚拖完 100ms 内点击被忽略。
        let mut h = Harness::new();
        let t0 = Instant::now();
        h.run(Op::Down(PointerButton::Left, (500.0, 350.0)), t0);
        h.run(Op::Move((540.0, 350.0)), t0 + Duration::from_millis(10));
        h.run(Op::Up((540.0, 350.0)), t0 + Duration::from_millis(20));
        h.run(Op::Click, t0 + Duration::from_millis(30));
        assert_eq!(h.calls.borrow().clicks, 0);
        h.run(Op::Click, t0 + Duration::from_millis(119));
        assert_eq!(h.calls.borrow().clicks, 0);
        h.run(Op::Click, t0 + Duration::from_millis(120));
        assert_eq!(h.calls.borrow().clicks, 1);

        // 空点击池：仍置 once=true 并出声，但不动 squash/seq/动画。
        let mut h = Harness::new();
        h.click_anims.clear();
        let t0 = Instant::now();
        h.run(Op::Down(PointerButton::Left, (500.0, 350.0)), t0);
        h.run(Op::Up((500.0, 350.0)), t0 + Duration::from_millis(5));
        let events = h.run(Op::Click, t0 + Duration::from_millis(10));
        assert_eq!(events, vec![DragEventOut::ClickNoAnim]);
        assert_eq!(h.calls.borrow().clicks, 1);
        assert!(h.calls.borrow().plays.is_empty());
        assert_eq!(h.calls.borrow().squashes, 0);
        assert_eq!(h.calls.borrow().seqs, 0);
        assert_eq!(h.calls.borrow().once, [true]);

        // pressScoreFired：只停飞行/自主，不播点击。
        let mut h = Harness::new();
        h.grab_velocity.set(Some((500.0, 0.0)));
        let t0 = Instant::now();
        h.run(Op::Down(PointerButton::Left, (500.0, 350.0)), t0);
        let stop_flight_before = h.calls.borrow().stop_flight;
        let stop_autonomy_before = h.calls.borrow().stop_autonomy;
        h.run(Op::Up((500.0, 350.0)), t0 + Duration::from_millis(5));
        h.run(Op::Click, t0 + Duration::from_millis(10));
        assert_eq!(h.calls.borrow().stop_flight, stop_flight_before + 1);
        assert_eq!(h.calls.borrow().stop_autonomy, stop_autonomy_before + 1);
        assert_eq!(h.calls.borrow().clicks, 0);
        assert!(h.calls.borrow().plays.is_empty());
        // 标记消费后下一次点击正常。
        h.run(Op::Click, t0 + Duration::from_millis(20));
        assert_eq!(h.calls.borrow().clicks, 1);
    }

    #[test]
    fn impact_animation_respects_threshold_pool_enabled_and_current() {
        let mut h = Harness::new();
        let t0 = Instant::now();
        assert_eq!(
            h.run(Op::Impact(1700.0), t0),
            vec![DragEventOut::ImpactAnim("impact1".to_owned())]
        );
        assert_eq!(h.calls.borrow().plays, ["impact1"]);
        assert_eq!(h.calls.borrow().squashes, 1);
        assert_eq!(h.calls.borrow().seqs, 1);
        assert_eq!(h.calls.borrow().once, [true]);

        // 当前正在播撞击动画：新撞击不打断。
        let mut h = Harness::new();
        *h.anim.borrow_mut() = "impact1".to_owned();
        assert!(h.run(Op::Impact(1700.0), Instant::now()).is_empty());
        assert!(h.calls.borrow().plays.is_empty());

        // 速度低于门槛 / 开关关 / 空池。
        let mut h = Harness::new();
        assert!(h.run(Op::Impact(1199.0), Instant::now()).is_empty());
        assert!(h.run(Op::Impact(0.0), Instant::now()).is_empty());
        let mut h = Harness::new();
        h.impact_enabled = false;
        assert!(h.run(Op::Impact(1700.0), Instant::now()).is_empty());
        let mut h = Harness::new();
        h.impact_anims.clear();
        assert!(h.run(Op::Impact(1700.0), Instant::now()).is_empty());
        assert!(h.calls.borrow().plays.is_empty());
    }

    #[test]
    fn drag_follow_snaps_to_target_without_spring_lag() {
        let mut h = Harness::new();
        h.box_pos.set((0.0, 0.0));
        let t0 = Instant::now();
        h.run(Op::Down(PointerButton::Left, (100.0, 56.25)), t0);
        h.run(Op::Move((200.0, 56.25)), t0 + Duration::from_millis(10));
        h.run(Op::Follow(0.016), t0 + Duration::from_millis(26));
        assert_eq!(h.box_pos.get(), (100.0, 0.0));
        // stop 后不再推进。
        h.drag.stop_follow();
        let frozen = h.box_pos.get();
        assert!(h
            .run(Op::Follow(0.016), t0 + Duration::from_millis(42))
            .is_empty());
        assert_eq!(h.box_pos.get(), frozen);

        // 即使配置写 dragSpring=true，也直接贴住目标。
        let mut h = Harness::new();
        h.physics.drag_spring = true;
        h.box_pos.set((0.0, 0.0));
        let t0 = Instant::now();
        h.run(Op::Down(PointerButton::Left, (100.0, 56.25)), t0);
        h.run(Op::Move((200.0, 56.25)), t0 + Duration::from_millis(10));
        h.run(Op::Follow(0.016), t0 + Duration::from_millis(26));
        assert_eq!(h.box_pos.get(), (100.0, 0.0));
    }

    #[test]
    fn flight_driver_integrates_lands_once_and_bounces_on_fast_floor_hit() {
        let p = PhysicsParams::default();
        let bounds = super::super::physics::throw_bounds(1000.0, 500.0, 200.0, 62.5);
        let max_y = bounds.max_y;
        // 从空中落下：至少触发一次落地挤压，停飞后归零。
        let mut flight = FlightDriver::new();
        flight.start(400.0, 100.0, 0.0, 0.0, &bounds, &p);
        assert!(flight.is_flying());
        let mut landings = Vec::new();
        let mut rest = false;
        for _ in 0..800 {
            let step = flight.step(0.016);
            if let Some(vy) = step.landing_vy {
                landings.push(vy);
            }
            if step.at_rest {
                rest = true;
                break;
            }
        }
        assert!(rest, "should come to rest on the floor");
        assert!(!landings.is_empty());
        assert!(landings.iter().all(|vy| *vy > 0.0));
        flight.stop();
        assert!(!flight.is_flying());
        assert_eq!(flight.velocity(), (0.0, 0.0));
        assert!(flight.stop().is_none());

        // 高速砸地：首帧末已弹离 maxY-1，首帧同时有 impact 和 landing。
        let mut flight = FlightDriver::new();
        flight.start(400.0, max_y - 2.5, 0.0, 2400.0, &bounds, &p);
        let first = flight.step(0.016);
        assert!(first.box_pos.1 < max_y - 10.0, "应已反弹离开地面");
        assert_eq!(
            first.impact,
            Some(ThrowHit {
                edge: ContactEdge::Floor,
                speed: first.impact.unwrap().speed
            })
        );
        assert!(first.impact.unwrap().speed >= 2400.0);
        assert_eq!(first.landing_vy, Some(2400.0));
        assert!(first.hit_floor);
        // 首帧离地解锁后，下一次落回地面应继续触发 landing。
        let mut landings = 1;
        for _ in 0..200 {
            let step = flight.step(0.016);
            if step.landing_vy.is_some() {
                landings += 1;
            }
            if landings >= 2 || step.at_rest {
                break;
            }
        }
        assert_eq!(landings, 2);
        // 贴地滑行只触发一次 landing。
        let mut flight = FlightDriver::new();
        flight.start(200.0, max_y - 0.8, 500.0, 0.0, &bounds, &p);
        let mut landings = 0;
        for _ in 0..400 {
            let step = flight.step(0.016);
            if step.landing_vy.is_some() {
                landings += 1;
            }
            if step.at_rest {
                break;
            }
        }
        assert_eq!(landings, 1);
    }

    #[test]
    fn flight_set_velocity_is_absolute_and_disturbed_is_false_without_collision() {
        let p = PhysicsParams::default();
        let bounds = super::super::physics::throw_bounds(1000.0, 500.0, 200.0, 62.5);
        let mut flight = FlightDriver::new();
        flight.set_velocity(500.0, 0.0);
        assert_eq!(flight.velocity(), (0.0, 0.0));
        flight.start(400.0, 100.0, 300.0, 0.0, &bounds, &p);
        let step = flight.step(0.016);
        assert!(!step.disturbed);
        assert!(step.velocity.0 > 300.0 - 1.0);
        flight.set_velocity(500.0, 0.0);
        assert_eq!(flight.velocity(), (500.0, 0.0));
    }

    #[test]
    fn squash_and_tilt_states_follow_curves_and_converge() {
        let now = Instant::now();
        let mut squash = SquashState::new();
        assert!(!squash.is_active(now));
        assert_eq!(squash.active_scale_y(now), None);
        squash.start(now, 0.55);
        assert!(squash.is_active(now));
        assert_eq!(squash.scale_y(now), 1.0);
        let mid = squash.scale_y(now + Duration::from_millis(99));
        assert!((0.54..=0.56).contains(&mid), "mid={mid}");
        assert!(squash
            .active_scale_y(now + Duration::from_millis(100))
            .is_some());
        assert!(!squash.is_active(now + Duration::from_millis(220)));
        assert_eq!(squash.scale_y(now + Duration::from_millis(500)), 1.0);
        squash.stop();

        let p = PhysicsParams::default();
        let mut tilt = TiltState::new();
        tilt.follow(1000.0, 0.0, false, &p, now);
        assert_eq!(tilt.deg(), 90.0);
        assert!(!tilt.is_recovering());
        // 静止：朝站直角收，缓动多帧收敛。
        tilt.follow(0.4, 0.2, true, &p, now);
        assert_eq!(tilt.deg(), 90.0, "静止时不按噪声取角");
        assert!(tilt.is_recovering());
        let mut cur = 90.0;
        for _ in 0..120 {
            tilt.ease(1.0 / 60.0);
            cur = tilt.deg();
        }
        assert_eq!(cur, 0.0);
        assert!(!tilt.is_recovering());
        // 开关关闭：直立且不回正。
        let off = PhysicsParams {
            flight_tilt: false,
            ..p
        };
        tilt.follow(1000.0, 0.0, false, &off, now);
        assert_eq!(tilt.deg(), 0.0);
        assert!(!tilt.is_recovering());
        // 回正途中重新起飞：取消回正立即跟速度。
        tilt.follow(1000.0, 0.0, false, &p, now);
        tilt.follow(0.0, 1000.0, true, &p, now);
        assert!(tilt.is_recovering());
        tilt.ease(1.0 / 60.0);
        tilt.follow(0.0, 1000.0, false, &p, now);
        assert_eq!(tilt.deg(), 180.0);
        assert!(!tilt.is_recovering());
    }

    #[test]
    fn collisions_resolve_absolute_velocities_and_separation() {
        let now = Instant::now();
        // 迎面撞上：速度只换一次，对方拿到结算值。
        let mut arena = CollisionArena::new();
        arena.bodies.push(CollisionBody::new(
            "me", 400.0, 100.0, 800.0, 0.0, 200.0, true,
        ));
        arena.bodies.push(CollisionBody::new(
            "other", 410.0, 100.0, -200.0, 0.0, 200.0, true,
        ));
        let events = resolve_collisions(&mut arena, now);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].kind, ImpactKind::Pet);
        assert_eq!(events[0].pet_id, "me");
        assert_eq!(events[0].victim.as_deref(), Some("other"));
        assert!((events[0].victim_velocity.unwrap().0 - 797.5).abs() < 0.01);
        let me = arena.find("me").unwrap();
        assert!((me.vx - -197.5).abs() < 0.01);
        assert!(me.x < 400.0);
        assert!(me.disturbed);
        let other = arena.find("other").unwrap();
        assert!((other.vx - 797.5).abs() < 0.01);

        // 正在分离但仍重叠：只推位置，不写速度不报撞击。
        let mut arena = CollisionArena::new();
        arena.bodies.push(CollisionBody::new(
            "me", 400.0, 100.0, -100.0, 0.0, 200.0, true,
        ));
        arena.bodies.push(CollisionBody::new(
            "other", 410.0, 100.0, 100.0, 0.0, 200.0, true,
        ));
        let events = resolve_collisions(&mut arena, now);
        assert!(events.is_empty());
        let me = arena.find("me").unwrap();
        assert!(me.x < 400.0);
        assert_eq!(me.vx, -100.0);
        assert!(me.disturbed);
        assert_eq!(arena.find("other").unwrap().vx, 100.0);

        // 没重叠与原样返回。
        let mut arena = CollisionArena::new();
        arena.bodies.push(CollisionBody::new(
            "me", 400.0, 100.0, 800.0, 0.0, 200.0, true,
        ));
        arena.bodies.push(CollisionBody::new(
            "other", 1200.0, 100.0, 0.0, 0.0, 200.0, true,
        ));
        let before = arena.clone();
        assert!(resolve_collisions(&mut arena, now).is_empty());
        assert_eq!(arena.bodies, before.bodies);

        // 站场里只有自己。
        let mut arena = CollisionArena::new();
        arena.bodies.push(CollisionBody::new(
            "me", 400.0, 100.0, 800.0, 0.0, 200.0, true,
        ));
        let before = arena.clone();
        assert!(resolve_collisions(&mut arena, now).is_empty());
        assert_eq!(arena.bodies, before.bodies);
    }

    #[test]
    fn position_follow_handles_instant_line_spring_drag_and_stop() {
        let t0 = Instant::now();
        let make_ctx = |box_pos: Rc<Cell<Option<(f64, f64)>>>,
                        commits: Rc<std::cell::RefCell<Vec<(f64, f64)>>>,
                        took_over: Rc<Cell<u32>>,
                        dragging: bool| {
            // 不能返回带借用的 ctx；每个测试分支内联构建。
            let _ = (box_pos, commits, took_over, dragging);
        };
        let _ = make_ctx;

        // instant：一帧到位并提交，先 takeOver。
        {
            let box_pos = Rc::new(Cell::new(None::<(f64, f64)>));
            let commits = Rc::new(std::cell::RefCell::new(Vec::new()));
            let took_over = Rc::new(Cell::new(0u32));
            let mut set_box = {
                let box_pos = Rc::clone(&box_pos);
                move |p: (f64, f64)| box_pos.set(Some(p))
            };
            let mut current_box = {
                let box_pos = Rc::clone(&box_pos);
                move || box_pos.get()
            };
            let mut commit = {
                let commits = Rc::clone(&commits);
                move |center: (f64, f64)| commits.borrow_mut().push(center)
            };
            let mut take_over = {
                let took_over = Rc::clone(&took_over);
                move || took_over.set(took_over.get() + 1)
            };
            let mut ctx = PositionFollowCtx {
                viewport: (1000.0, 500.0),
                half: (100.0, 50.0),
                spring: 1.0,
                is_dragging: false,
                current_box: &mut current_box,
                take_over: &mut take_over,
                set_box: &mut set_box,
                commit: &mut commit,
            };
            let mut follow = PositionFollow::new();
            follow.apply(0.5, 0.5, PositionMode::Instant, 0.0, t0, &mut ctx);
            assert_eq!(*commits.borrow(), [(0.5, 0.5)]);
            assert_eq!(box_pos.get(), Some((400.0, 200.0)));
            assert_eq!(took_over.get(), 1);
            assert!(!follow.is_active());
        }

        // line 时长为 0 视同 instant。
        {
            let box_pos = Rc::new(Cell::new(None::<(f64, f64)>));
            let commits = Rc::new(std::cell::RefCell::new(Vec::new()));
            let took_over = Rc::new(Cell::new(0u32));
            let mut set_box = {
                let box_pos = Rc::clone(&box_pos);
                move |p: (f64, f64)| box_pos.set(Some(p))
            };
            let mut current_box = {
                let box_pos = Rc::clone(&box_pos);
                move || box_pos.get()
            };
            let mut commit = {
                let commits = Rc::clone(&commits);
                move |center: (f64, f64)| commits.borrow_mut().push(center)
            };
            let mut take_over = {
                let took_over = Rc::clone(&took_over);
                move || took_over.set(took_over.get() + 1)
            };
            let mut ctx = PositionFollowCtx {
                viewport: (1000.0, 500.0),
                half: (100.0, 50.0),
                spring: 1.0,
                is_dragging: false,
                current_box: &mut current_box,
                take_over: &mut take_over,
                set_box: &mut set_box,
                commit: &mut commit,
            };
            let mut follow = PositionFollow::new();
            follow.apply(0.2, 0.4, PositionMode::Line, 0.0, t0, &mut ctx);
            assert!(!follow.is_active());
            assert_eq!(commits.borrow().len(), 1);
        }

        // line：像素空间插值，到点精确落位并提交。
        {
            let box_pos = Rc::new(Cell::new(Some((0.0, 0.0))));
            let commits = Rc::new(std::cell::RefCell::new(Vec::new()));
            let took_over = Rc::new(Cell::new(0u32));
            let mut set_box = {
                let box_pos = Rc::clone(&box_pos);
                move |p: (f64, f64)| box_pos.set(Some(p))
            };
            let mut current_box = {
                let box_pos = Rc::clone(&box_pos);
                move || box_pos.get()
            };
            let mut commit = {
                let commits = Rc::clone(&commits);
                move |center: (f64, f64)| commits.borrow_mut().push(center)
            };
            let mut take_over = {
                let took_over = Rc::clone(&took_over);
                move || took_over.set(took_over.get() + 1)
            };
            let mut ctx = PositionFollowCtx {
                viewport: (1000.0, 500.0),
                half: (100.0, 50.0),
                spring: 1.0,
                is_dragging: false,
                current_box: &mut current_box,
                take_over: &mut take_over,
                set_box: &mut set_box,
                commit: &mut commit,
            };
            let mut follow = PositionFollow::new();
            follow.apply(0.5, 0.5, PositionMode::Line, 100.0, t0, &mut ctx);
            follow.step(t0 + Duration::from_millis(50), &mut ctx);
            assert_eq!(box_pos.get(), Some((200.0, 100.0)));
            assert!(commits.borrow().is_empty());
            follow.step(t0 + Duration::from_millis(110), &mut ctx);
            assert_eq!(box_pos.get(), Some((400.0, 200.0)));
            assert_eq!(*commits.borrow(), [(0.5, 0.5)]);
            assert!(!follow.is_active());
        }

        // spring：收敛后精确落位并提交；stop 后迟到帧不写。
        {
            let box_pos = Rc::new(Cell::new(Some((0.0, 0.0))));
            let commits = Rc::new(std::cell::RefCell::new(Vec::new()));
            let took_over = Rc::new(Cell::new(0u32));
            let mut set_box = {
                let box_pos = Rc::clone(&box_pos);
                move |p: (f64, f64)| box_pos.set(Some(p))
            };
            let mut current_box = {
                let box_pos = Rc::clone(&box_pos);
                move || box_pos.get()
            };
            let mut commit = {
                let commits = Rc::clone(&commits);
                move |center: (f64, f64)| commits.borrow_mut().push(center)
            };
            let mut take_over = {
                let took_over = Rc::clone(&took_over);
                move || took_over.set(took_over.get() + 1)
            };
            let mut ctx = PositionFollowCtx {
                viewport: (1000.0, 500.0),
                half: (100.0, 50.0),
                spring: 1.0,
                is_dragging: false,
                current_box: &mut current_box,
                take_over: &mut take_over,
                set_box: &mut set_box,
                commit: &mut commit,
            };
            let mut follow = PositionFollow::new();
            follow.apply(0.5, 0.5, PositionMode::Spring, 0.0, t0, &mut ctx);
            let mut now = t0;
            for _ in 0..200 {
                if !follow.is_active() {
                    break;
                }
                now += Duration::from_millis(16);
                follow.step(now, &mut ctx);
            }
            assert_eq!(*commits.borrow(), [(0.5, 0.5)]);
            assert_eq!(box_pos.get(), Some((400.0, 200.0)));
            assert!(!follow.is_active());

            // stop 之后迟到的帧不再写样式，也不提交。
            let box_pos = Rc::new(Cell::new(Some((0.0, 0.0))));
            let commits = Rc::new(std::cell::RefCell::new(Vec::new()));
            let took_over = Rc::new(Cell::new(0u32));
            let mut set_box = {
                let box_pos = Rc::clone(&box_pos);
                move |p: (f64, f64)| box_pos.set(Some(p))
            };
            let mut current_box = {
                let box_pos = Rc::clone(&box_pos);
                move || box_pos.get()
            };
            let mut commit = {
                let commits = Rc::clone(&commits);
                move |center: (f64, f64)| commits.borrow_mut().push(center)
            };
            let mut take_over = {
                let took_over = Rc::clone(&took_over);
                move || took_over.set(took_over.get() + 1)
            };
            let mut ctx = PositionFollowCtx {
                viewport: (1000.0, 500.0),
                half: (100.0, 50.0),
                spring: 1.0,
                is_dragging: false,
                current_box: &mut current_box,
                take_over: &mut take_over,
                set_box: &mut set_box,
                commit: &mut commit,
            };
            let mut follow = PositionFollow::new();
            follow.apply(0.5, 0.5, PositionMode::Line, 100.0, t0, &mut ctx);
            follow.step(t0 + Duration::from_millis(30), &mut ctx);
            let frozen = box_pos.get();
            follow.stop();
            follow.step(t0 + Duration::from_millis(200), &mut ctx);
            assert_eq!(box_pos.get(), frozen);
            assert!(commits.borrow().is_empty());
        }

        // isDragging：整拍丢弃，不接管也不落位。
        {
            let box_pos = Rc::new(Cell::new(None::<(f64, f64)>));
            let commits = Rc::new(std::cell::RefCell::new(Vec::new()));
            let took_over = Rc::new(Cell::new(0u32));
            let mut set_box = {
                let box_pos = Rc::clone(&box_pos);
                move |p: (f64, f64)| box_pos.set(Some(p))
            };
            let mut current_box = {
                let box_pos = Rc::clone(&box_pos);
                move || box_pos.get()
            };
            let mut commit = {
                let commits = Rc::clone(&commits);
                move |center: (f64, f64)| commits.borrow_mut().push(center)
            };
            let mut take_over = {
                let took_over = Rc::clone(&took_over);
                move || took_over.set(took_over.get() + 1)
            };
            let mut ctx = PositionFollowCtx {
                viewport: (1000.0, 500.0),
                half: (100.0, 50.0),
                spring: 1.0,
                is_dragging: true,
                current_box: &mut current_box,
                take_over: &mut take_over,
                set_box: &mut set_box,
                commit: &mut commit,
            };
            let mut follow = PositionFollow::new();
            follow.apply(0.5, 0.5, PositionMode::Instant, 0.0, t0, &mut ctx);
            assert!(commits.borrow().is_empty());
            assert_eq!(took_over.get(), 0);
            assert_eq!(box_pos.get(), None);
        }

        // 缺少当前盒（等价上游 root()===null）：Line/Spring 也直接 set_box + commit，不启动动画。
        for (mode, duration) in [(PositionMode::Spring, 0.0), (PositionMode::Line, 100.0)] {
            let box_pos = Rc::new(Cell::new(None::<(f64, f64)>));
            let commits = Rc::new(std::cell::RefCell::new(Vec::new()));
            let took_over = Rc::new(Cell::new(0u32));
            let mut set_box = {
                let box_pos = Rc::clone(&box_pos);
                move |p: (f64, f64)| box_pos.set(Some(p))
            };
            let mut current_box = {
                let box_pos = Rc::clone(&box_pos);
                move || box_pos.get()
            };
            let mut commit = {
                let commits = Rc::clone(&commits);
                move |center: (f64, f64)| commits.borrow_mut().push(center)
            };
            let mut take_over = {
                let took_over = Rc::clone(&took_over);
                move || took_over.set(took_over.get() + 1)
            };
            let mut ctx = PositionFollowCtx {
                viewport: (1000.0, 500.0),
                half: (100.0, 50.0),
                spring: 1.0,
                is_dragging: false,
                current_box: &mut current_box,
                take_over: &mut take_over,
                set_box: &mut set_box,
                commit: &mut commit,
            };
            let mut follow = PositionFollow::new();
            follow.apply(0.5, 0.5, mode, duration, t0, &mut ctx);
            assert!(
                !follow.is_active(),
                "mode {mode:?} without a current box should snap immediately"
            );
            assert_eq!(box_pos.get(), Some((400.0, 200.0)));
            assert_eq!(*commits.borrow(), [(0.5, 0.5)]);
            assert_eq!(took_over.get(), 1);
        }
    }

    #[test]
    fn single_monitor_space_flight_matches_legacy_flight_and_cancel_drag_clears_press() {
        let area = crate::pet::geometry::Rect {
            x: 0.0,
            y: 0.0,
            width: 1755.0,
            height: 1097.0,
        };
        let p = PhysicsParams::default();
        let legacy_bounds =
            super::super::physics::throw_bounds(area.width, area.height, 462.0, 20.0);
        let space = super::super::physics::throw_space(&[area], None, 462.0, 20.0);
        assert_eq!(space.bounds[0], legacy_bounds);

        let mut legacy = FlightDriver::new();
        legacy.start(1200.0, 150.0, 1600.0, -700.0, &legacy_bounds, &p);
        let mut multi = FlightDriver::new();
        multi.start_in_space(1200.0, 150.0, 1600.0, -700.0, &space, &p);
        for _ in 0..180 {
            let a = legacy.step(1.0 / 60.0);
            let b = multi.step(1.0 / 60.0);
            assert_eq!(a.box_pos, b.box_pos);
            assert_eq!(a.velocity, b.velocity);
            assert_eq!(a.at_rest, b.at_rest);
        }

        let mut h = Harness::new();
        h.run(
            Op::Down(PointerButton::Left, (480.0, 360.0)),
            Instant::now(),
        );
        assert!(h.drag.is_active());
        assert!(h.drag.cancel_drag());
        assert!(!h.drag.is_active());
        assert!(!h.drag.is_dragging());
        assert!(!h.drag.cancel_drag());
    }

    #[test]
    fn region_flight_crosses_seam_bounces_outer_wall_and_survives_unplug() {
        use crate::pet::geometry::Rect;
        let p = PhysicsParams::default();
        let a = Rect {
            x: 0.0,
            y: 0.0,
            width: 1000.0,
            height: 800.0,
        };
        let b = Rect {
            x: 1000.0,
            y: 0.0,
            width: 1000.0,
            height: 800.0,
        };
        let space = super::super::physics::throw_space(&[a, b], None, 200.0, 0.0);
        let mut flight = FlightDriver::new();
        flight.start_in_space(780.0, 200.0, 1800.0, 0.0, &space, &p);
        let mut crossed = false;
        for _ in 0..90 {
            let step = flight.step(1.0 / 60.0);
            if step.box_pos.0 > 950.0 {
                crossed = true;
            }
            if crossed {
                break;
            }
        }
        assert!(crossed, "throw flies across a seamless monitor boundary");

        // 继续飞行最终落在右侧最外缘内部（B 的 max_x = 2000-200 = 1800 附近）。
        for _ in 0..400 {
            let step = flight.step(1.0 / 60.0);
            assert!(
                step.box_pos.0 <= 1800.5,
                "never tunnels past outer right wall: {}",
                step.box_pos.0
            );
            if step.at_rest {
                break;
            }
        }
        assert!(flight.current_state().unwrap().x <= 1800.5);

        // 热拔插拔掉右屏：更新空间后从当前位置回落并停在剩余 A 屏地板内。
        let only_a = super::super::physics::throw_space(&[a], None, 200.0, 0.0);
        let mut flight2 = FlightDriver::new();
        flight2.start_in_space(1500.0, 100.0, 200.0, 50.0, &space, &p);
        for _ in 0..10 {
            flight2.step(1.0 / 60.0);
        }
        flight2.update_space(&only_a);
        let mut settled_on_a = false;
        for _ in 0..600 {
            let step = flight2.step(1.0 / 60.0);
            if step.at_rest {
                let cy = step.box_pos.1 + 56.0;
                settled_on_a = step.box_pos.0 + 100.0 <= a.width && cy <= a.height + 1.0;
                break;
            }
        }
        assert!(
            settled_on_a,
            "after unplug, pet settles on remaining monitor"
        );
    }
}
