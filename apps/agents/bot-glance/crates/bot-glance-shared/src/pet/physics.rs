//! 纯物理：常量、弹簧、接触面、抛掷积分与细分、松手初速估算、弹弓、挤压、倾斜与碰撞。
//!
//! 移植自 dsh-pet `shared/physics/*` 与 `shared/constants.ts`，所有函数不依赖 GTK 与时钟；
//! 时间/随机由调用方注入。`PhysicsParams` 存生效后的配置值，缺键消费语义见 §0.2 第 6 条。

use super::config::{js_number, Facing};
use super::geometry::displays::{index_at_point, nearest_index, rect_bottom, rect_right};
use super::geometry::Rect;
use serde_json::Value;

/// 拖拽弹簧刚度。
pub const SPRING_K: f64 = 200.0;
/// 拖拽弹簧阻尼（ζ≈1.06）。
pub const SPRING_C: f64 = 30.0;
/// 拖拽轨迹保留窗口（ms）。
pub const TRAIL_KEEP_MS: f64 = 200.0;
/// 初速估算窗口（ms）。
pub const RELEASE_WINDOW_MS: f64 = 100.0;
/// 松手前停顿达到它即温柔放下（ms）。
pub const RELEASE_STALE_MS: f64 = 75.0;
/// 窗口内端点净位移下限（px）；低于它视为原地晃动或短距离挪位。
pub const MIN_THROW_DISPLACEMENT_PX: f64 = 56.0;
/// 窗口太短视为不可估算（ms）。
pub const MIN_SPAN_MS: f64 = 20.0;
/// 分段速度的最小 dt（ms）。
pub const SEG_MIN_DT_MS: f64 = 8.0;
/// 低于此速度即不抛（px/s）。
pub const DEAD_ZONE_SPEED: f64 = 1350.0;
/// 甩出速度软上限（px/s）。
pub const MAX_THROW_SPEED: f64 = 3600.0;
/// 端点均值与窗口峰值的权重。
pub const PEAK_WEIGHT: f64 = 0.2;
/// 参考加速度（px/s²）。
pub const ACCEL_REF: f64 = 8000.0;
/// 加速度增益上限。
pub const ACCEL_GAIN_MAX: f64 = 0.25;
/// 抛掷默认重力（px/s²）。
pub const GRAVITY: f64 = 1400.0;
/// 碰边恢复系数。
pub const RESTITUTION: f64 = 0.78;
/// 接触面切向摩擦（/s）。
pub const GROUND_FRICTION: f64 = 2.5;
/// 总力度默认量。
pub const DEFAULT_THROW_POWER: f64 = 1.0;
/// 接触面法向速度低于它即贴住（px/s）。
pub const REST_NORMAL: f64 = 40.0;
/// 接触面切向速度低于它认为已静止（px/s）。
pub const REST_TANGENT: f64 = 15.0;
/// 判静止时法向速度的容差（px/s）。
pub const REST_NORMAL_EPS: f64 = 1.0;
/// 单步最大 dt（s）。
pub const MAX_STEP_DT: f64 = 0.05;
/// 下压幅度：高度压到 55%。
pub const SQ_SQUASH: f64 = 0.55;
/// 挤压时长（ms）。
pub const SQ_DURATION_MS: f64 = 220.0;
/// 落地冲击速度基准。
pub const SQ_SOFT_SPEED: f64 = 300.0;
/// 落地冲击速度上限。
pub const SQ_HARD_SPEED: f64 = 1500.0;
/// 落地最大下压幅度。
pub const SQ_MAX_SQUASH: f64 = 0.55;
/// 身体回正响应（Hz）。
pub const TILT_RECOVER_HZ: f64 = 18.0;
/// 抛掷指令的力度锚点（px/s）。
pub const THROW_SPEED_ANCHOR: f64 = 1200.0;
/// 弹弓参考拉距相对宠物宽的比例。
pub const SLINGSHOT_REF_RATIO: f64 = 0.6;
/// 积分细分：单步允许的最大位移（px）。
pub const SUBSTEP_PX: f64 = 8.0;
/// 单帧最多拆几步。
pub const SUBSTEP_MAX: u32 = 64;
/// 多宠物碰撞恢复系数。
pub const PET_BOUNCE_E: f64 = 0.995;
/// 撞击动画速度下限（px/s）。
pub const IMPACT_ANIM_MIN_SPEED: f64 = 1200.0;

/// 生效后的物理参数（缺失键的消费语义已定型）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PhysicsParams {
    pub gravity: f64,
    pub restitution: f64,
    pub ground_friction: f64,
    pub ceiling_bounce: bool,
    pub throw_power: f64,
    pub pet_collision: bool,
    pub drag_spring: bool,
    pub impact_anim_enabled: bool,
    pub flight_tilt: bool,
    pub tilt_gravity: bool,
    pub shake_throw: bool,
    pub haptic_enabled: bool,
}

impl Default for PhysicsParams {
    /// 对齐内置 `config.jsonc` 的 physics 默认（含 `impact_anim_enabled=true`，
    /// 且 `tilt_gravity`/`shake_throw=true`）。
    fn default() -> Self {
        Self {
            gravity: GRAVITY,
            restitution: RESTITUTION,
            ground_friction: GROUND_FRICTION,
            ceiling_bounce: true,
            throw_power: DEFAULT_THROW_POWER,
            pet_collision: true,
            drag_spring: true,
            impact_anim_enabled: true,
            flight_tilt: true,
            tilt_gravity: true,
            shake_throw: true,
            haptic_enabled: true,
        }
    }
}

impl PhysicsParams {
    /// 从成品 `physics` 对象解析生效值；必填项或类型非法时整段返回 `None`（回退默认）。
    ///
    /// 可选布尔按消费端语义：`dragSpring`/`impactAnimEnabled`/`flightTilt`/`hapticEnabled`
    /// 缺键按开、只有显式 `false` 才关（`!== false`）；`tiltGravity`/`shakeThrow` 严格
    /// `=== true`，缺键或非法按关。
    pub fn from_value(value: &Value) -> Option<Self> {
        let physics = value.as_object()?;
        let gravity = js_number(physics.get("gravity"))?;
        let restitution = js_number(physics.get("restitution"))?;
        let ground_friction = js_number(physics.get("groundFriction"))?;
        let throw_power = js_number(physics.get("throwPower"))?;
        if gravity < 0.0
            || !(0.0..=1.0).contains(&restitution)
            || ground_friction < 0.0
            || throw_power <= 0.0
        {
            return None;
        }
        let ceiling_bounce = physics.get("ceilingBounce")?.as_bool()?;
        let pet_collision = physics.get("petCollision")?.as_bool()?;
        let not_false = |key: &str| !matches!(physics.get(key), Some(Value::Bool(false)));
        Some(Self {
            gravity,
            restitution,
            ground_friction,
            ceiling_bounce,
            throw_power,
            pet_collision,
            drag_spring: not_false("dragSpring"),
            impact_anim_enabled: not_false("impactAnimEnabled"),
            flight_tilt: not_false("flightTilt"),
            haptic_enabled: not_false("hapticEnabled"),
            tilt_gravity: matches!(physics.get("tiltGravity"), Some(Value::Bool(true))),
            shake_throw: matches!(physics.get("shakeThrow"), Some(Value::Bool(true))),
        })
    }
}

/// 过阻尼弹簧单轴速度步进：调用方随后 `x += v * dt`。
pub fn spring_step(v: f64, x: f64, target: f64, dt: f64, power: f64) -> f64 {
    v + ((target - x) * SPRING_K - v * SPRING_C) * power * dt
}

/// 软钳速：`cap * (1 - e^(-s/cap))`，非正数返回 0。
pub fn soft_clamp_speed(speed: f64) -> f64 {
    if speed <= 0.0 {
        return 0.0;
    }
    MAX_THROW_SPEED * (1.0 - (-speed / MAX_THROW_SPEED).exp())
}

/// 轴对齐接触面。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ContactEdge {
    Left,
    Right,
    Ceiling,
    Floor,
}

impl ContactEdge {
    /// 指向可通行一侧的单位法向。
    fn normal(self) -> (f64, f64) {
        match self {
            Self::Left => (1.0, 0.0),
            Self::Right => (-1.0, 0.0),
            Self::Ceiling => (0.0, 1.0),
            Self::Floor => (0.0, -1.0),
        }
    }
}

/// 一次接触求解的结果。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContactResult {
    pub vx: f64,
    pub vy: f64,
    pub normal_speed: f64,
    pub tangent_speed: f64,
}

/// 求一次接触后的速度：法向按恢复系数反弹（低于阈值归零），切向只按摩擦衰减。
pub fn resolve_contact(
    vx: f64,
    vy: f64,
    edge: ContactEdge,
    p: &PhysicsParams,
    dt: f64,
) -> ContactResult {
    let (nx, ny) = edge.normal();
    let (tx, ty) = (-ny, nx);
    let vn = vx * nx + vy * ny;
    let vt = vx * tx + vy * ty;
    let normal_speed = if vn.abs() < REST_NORMAL {
        0.0
    } else {
        vn.abs() * p.restitution
    };
    let tangent_speed = vt * (1.0 - p.ground_friction * dt).max(0.0);
    ContactResult {
        vx: normal_speed * nx + tangent_speed * tx,
        vy: normal_speed * ny + tangent_speed * ty,
        normal_speed,
        tangent_speed,
    }
}

/// 本步接触是否都已静止：每条接触面法向≈0 且切向低于阈值。
pub fn is_resting_on_contacts(edges: &[ContactEdge], vx: f64, vy: f64) -> bool {
    if edges.is_empty() {
        return false;
    }
    edges.iter().all(|edge| {
        let (nx, ny) = edge.normal();
        let normal = (vx * nx + vy * ny).abs();
        let tangent = (vx * -ny + vy * nx).abs();
        normal < REST_NORMAL_EPS && tangent < REST_TANGENT
    })
}

/// 抛掷边界：包围盒左上角的允许范围。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThrowBounds {
    pub min_x: f64,
    pub min_y: f64,
    pub max_x: f64,
    pub max_y: f64,
}

/// 抛体当前状态（包围盒左上角 px + 速度 px/s）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThrowState {
    pub x: f64,
    pub y: f64,
    pub vx: f64,
    pub vy: f64,
}

/// 本步撞到的边与撞击速度。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThrowHit {
    pub edge: ContactEdge,
    pub speed: f64,
}

/// 抛掷单步结果。
#[derive(Clone, Debug, PartialEq)]
pub struct ThrowStepResult {
    pub state: ThrowState,
    pub bounced: bool,
    pub at_rest: bool,
    pub hit: Option<ThrowHit>,
    pub contacts: Vec<ContactEdge>,
}

/// 由 W/H/size 计算抛掷碰撞边界。
pub fn throw_bounds(w: f64, h: f64, size: f64, side_allow: f64) -> ThrowBounds {
    let height = (size * 9.0) / 16.0;
    ThrowBounds {
        min_x: -side_allow,
        min_y: 0.0,
        max_x: w - size + side_allow,
        max_y: h - height,
    }
}

/// 基于任意工作区矩形的抛掷边界（原点不必是 0）。
pub fn throw_bounds_in(area: Rect, size: f64, side_allow: f64) -> ThrowBounds {
    let height = (size * 9.0) / 16.0;
    ThrowBounds {
        min_x: area.x - side_allow,
        min_y: area.y,
        max_x: rect_right(&area) - size + side_allow,
        max_y: rect_bottom(&area) - height,
    }
}

fn clamp_dt(dt: f64) -> f64 {
    dt.clamp(0.0, MAX_STEP_DT)
}

fn gravity_of(p: &PhysicsParams, gravity: Option<(f64, f64)>) -> (f64, f64) {
    gravity.unwrap_or((0.0, p.gravity))
}

fn record_hit(
    contacts: &mut Vec<ContactEdge>,
    hit: &mut Option<ThrowHit>,
    edge: ContactEdge,
    speed: f64,
) {
    contacts.push(edge);
    if hit.is_none_or(|current| speed > current.speed) {
        *hit = Some(ThrowHit { edge, speed });
    }
}

/// 抛体单步积分与边界反弹。
pub fn throw_step(
    s: &ThrowState,
    dt_raw: f64,
    b: &ThrowBounds,
    p: &PhysicsParams,
    gravity: Option<(f64, f64)>,
) -> ThrowStepResult {
    let dt = clamp_dt(dt_raw);
    let (gx, gy) = gravity_of(p, gravity);
    let mut x = s.x;
    let mut y = s.y;
    let mut vx = s.vx + gx * dt;
    let mut vy = s.vy + gy * dt;
    x += vx * dt;
    y += vy * dt;
    let mut bounced = false;
    let mut hit: Option<ThrowHit> = None;
    let mut contacts = Vec::new();
    if x < b.min_x {
        record_hit(&mut contacts, &mut hit, ContactEdge::Left, vx.abs());
        x = b.min_x;
        let out = resolve_contact(vx, vy, ContactEdge::Left, p, dt);
        vx = out.vx;
        vy = out.vy;
        bounced = true;
    } else if x > b.max_x {
        record_hit(&mut contacts, &mut hit, ContactEdge::Right, vx.abs());
        x = b.max_x;
        let out = resolve_contact(vx, vy, ContactEdge::Right, p, dt);
        vx = out.vx;
        vy = out.vy;
        bounced = true;
    }
    if y < b.min_y {
        if p.ceiling_bounce {
            record_hit(&mut contacts, &mut hit, ContactEdge::Ceiling, vy.abs());
            y = b.min_y;
            let out = resolve_contact(vx, vy, ContactEdge::Ceiling, p, dt);
            vx = out.vx;
            vy = out.vy;
            bounced = true;
        }
    } else if y >= b.max_y {
        record_hit(&mut contacts, &mut hit, ContactEdge::Floor, vy.abs());
        y = b.max_y;
        let out = resolve_contact(vx, vy, ContactEdge::Floor, p, dt);
        vx = out.vx;
        vy = out.vy;
        bounced = true;
    }
    let state = ThrowState { x, y, vx, vy };
    ThrowStepResult {
        at_rest: is_resting_on_contacts(&contacts, vx, vy),
        state,
        bounced,
        hit,
        contacts,
    }
}

/// 多屏抛掷空间。
#[derive(Clone, Debug, PartialEq)]
pub struct ThrowSpace {
    pub bounds: Vec<ThrowBounds>,
    pub areas: Vec<Rect>,
    pub panels: Vec<Rect>,
    pub size: f64,
    pub height: f64,
    pub side_allow: f64,
}

/// 由工作区列表构造抛掷空间。
pub fn throw_space(
    areas: &[Rect],
    panels: Option<&[Rect]>,
    size: f64,
    side_allow: f64,
) -> ThrowSpace {
    throw_space_for_frame(areas, panels, size, size * 9. / 16., side_allow)
}
pub fn throw_space_for_frame(
    areas: &[Rect],
    panels: Option<&[Rect]>,
    size: f64,
    height: f64,
    side_allow: f64,
) -> ThrowSpace {
    let bounds = areas
        .iter()
        .map(|area| ThrowBounds {
            max_y: rect_bottom(area) - height,
            ..throw_bounds_in(*area, size, side_allow)
        })
        .collect();
    let panels = match panels {
        Some(panels) if panels.len() == areas.len() => panels.to_vec(),
        _ => areas.to_vec(),
    };
    ThrowSpace {
        bounds,
        areas: areas.to_vec(),
        panels,
        size,
        height,
        side_allow,
    }
}

/// 宠物当前归属哪块屏：身体中心所在屏，落在空洞里取最近（空列表 −1）。
pub fn screen_of_box(space: &ThrowSpace, x: f64, y: f64) -> i32 {
    let cx = x + space.size / 2.0;
    let cy = y + space.height / 2.0;
    let hit = index_at_point(&space.areas, cx, cy);
    if hit >= 0 {
        hit as i32
    } else {
        nearest_index(&space.areas, cx, cy) as i32
    }
}

/// 多屏空间单步积分结果。
#[derive(Clone, Debug, PartialEq)]
pub struct ThrowStepRegionResult {
    pub state: ThrowState,
    pub screen: i32,
    pub bounced: bool,
    pub at_rest: bool,
    pub hit: Option<ThrowHit>,
    pub contacts: Vec<ContactEdge>,
}

/// 多屏抛掷步进：边界取自身体中心所在屏，越界侧有邻屏时放行。
#[allow(
    clippy::too_many_arguments,
    reason = "throw_step_region mirrors the multi-output physics API with six explicit inputs"
)]
pub fn throw_step_region(
    s: &ThrowState,
    dt_raw: f64,
    space: &ThrowSpace,
    p: &PhysicsParams,
    lock_screen: i32,
    gravity: Option<(f64, f64)>,
) -> ThrowStepRegionResult {
    let dt = clamp_dt(dt_raw);
    let (gx, gy) = gravity_of(p, gravity);
    let mut x = s.x;
    let mut y = s.y;
    let mut vx = s.vx + gx * dt;
    let mut vy = s.vy + gy * dt;
    x += vx * dt;
    y += vy * dt;
    if space.areas.is_empty() {
        return ThrowStepRegionResult {
            state: ThrowState { x, y, vx, vy },
            screen: -1,
            bounced: false,
            at_rest: false,
            hit: None,
            contacts: Vec::new(),
        };
    }
    let height = space.height;
    let mut bounced = false;
    let mut hit: Option<ThrowHit> = None;
    let mut contacts = Vec::new();
    let locked = lock_screen >= 0 && (lock_screen as usize) < space.areas.len();
    let pick = |index: i32| -> usize {
        if locked {
            lock_screen as usize
        } else {
            index.clamp(0, space.areas.len() as i32 - 1) as usize
        }
    };
    let mut cur = screen_of_box(space, x, y);
    let mut b = space.bounds[pick(cur)];
    let pa = space.panels[pick(cur)];
    let cy = y + height / 2.0;
    if x < b.min_x {
        if locked || index_at_point(&space.panels, pa.x - 1.0, cy) < 0 {
            record_hit(&mut contacts, &mut hit, ContactEdge::Left, vx.abs());
            x = b.min_x;
            let out = resolve_contact(vx, vy, ContactEdge::Left, p, dt);
            vx = out.vx;
            vy = out.vy;
            bounced = true;
        }
    } else if x > b.max_x && (locked || index_at_point(&space.panels, rect_right(&pa), cy) < 0) {
        record_hit(&mut contacts, &mut hit, ContactEdge::Right, vx.abs());
        x = b.max_x;
        let out = resolve_contact(vx, vy, ContactEdge::Right, p, dt);
        vx = out.vx;
        vy = out.vy;
        bounced = true;
    }
    cur = screen_of_box(space, x, y);
    b = space.bounds[pick(cur)];
    let pa2 = if locked { pa } else { space.panels[pick(cur)] };
    let cx = x + space.size / 2.0;
    if y < b.min_y {
        if p.ceiling_bounce && (locked || index_at_point(&space.panels, cx, pa2.y - 1.0) < 0) {
            record_hit(&mut contacts, &mut hit, ContactEdge::Ceiling, vy.abs());
            y = b.min_y;
            let out = resolve_contact(vx, vy, ContactEdge::Ceiling, p, dt);
            vx = out.vx;
            vy = out.vy;
            bounced = true;
        }
    } else if y >= b.max_y && (locked || index_at_point(&space.panels, cx, rect_bottom(&pa2)) < 0) {
        record_hit(&mut contacts, &mut hit, ContactEdge::Floor, vy.abs());
        y = b.max_y;
        let out = resolve_contact(vx, vy, ContactEdge::Floor, p, dt);
        vx = out.vx;
        vy = out.vy;
        bounced = true;
    }
    let final_screen = pick(screen_of_box(space, x, y)) as i32;
    let state = ThrowState { x, y, vx, vy };
    ThrowStepRegionResult {
        at_rest: is_resting_on_contacts(&contacts, vx, vy),
        state,
        screen: final_screen,
        bounced,
        hit,
        contacts,
    }
}

/// 一帧该积几步（整数 ≥ 1）。
pub fn throw_substeps(vx: f64, vy: f64, dt: f64) -> u32 {
    let travel = vx.hypot(vy) * clamp_dt(dt);
    if travel.is_nan() || travel <= SUBSTEP_PX {
        return 1;
    }
    ((travel / SUBSTEP_PX).ceil() as u32).min(SUBSTEP_MAX)
}

#[derive(Clone, Debug)]
struct SubstepOutcome {
    state: ThrowState,
    bounced: bool,
    at_rest: bool,
    hit: Option<ThrowHit>,
    contacts: Vec<ContactEdge>,
    screen: i32,
}

fn run_substeps(
    s: &ThrowState,
    dt_raw: f64,
    mut step: impl FnMut(&ThrowState, f64) -> SubstepOutcome,
) -> SubstepOutcome {
    let substeps = throw_substeps(s.vx, s.vy, dt_raw);
    if substeps == 1 {
        return step(s, dt_raw);
    }
    let sub_dt = clamp_dt(dt_raw) / f64::from(substeps);
    let mut res = step(s, sub_dt);
    let mut bounced = res.bounced;
    let mut hit = res.hit;
    let mut contacts = res.contacts.clone();
    for _ in 1..substeps {
        if res.at_rest {
            break;
        }
        res = step(&res.state, sub_dt);
        if res.bounced {
            bounced = true;
        }
        if let Some(candidate) = res.hit {
            if hit.is_none_or(|current| candidate.speed > current.speed) {
                hit = Some(candidate);
            }
        }
        for edge in &res.contacts {
            if !contacts.contains(edge) {
                contacts.push(*edge);
            }
        }
    }
    SubstepOutcome {
        bounced,
        hit,
        contacts,
        ..res
    }
}

/// 单视口一帧细分积分。
pub fn throw_frame(
    s: &ThrowState,
    dt_raw: f64,
    b: &ThrowBounds,
    p: &PhysicsParams,
    gravity: Option<(f64, f64)>,
) -> ThrowStepResult {
    let outcome = run_substeps(s, dt_raw, |cur, sub_dt| {
        let res = throw_step(cur, sub_dt, b, p, gravity);
        SubstepOutcome {
            state: res.state,
            bounced: res.bounced,
            at_rest: res.at_rest,
            hit: res.hit,
            contacts: res.contacts,
            screen: 0,
        }
    });
    ThrowStepResult {
        state: outcome.state,
        bounced: outcome.bounced,
        at_rest: outcome.at_rest,
        hit: outcome.hit,
        contacts: outcome.contacts,
    }
}

/// 多屏空间一帧细分积分。
#[allow(
    clippy::too_many_arguments,
    reason = "throw_frame_region mirrors throw_step_region's multi-output physics inputs"
)]
pub fn throw_frame_region(
    s: &ThrowState,
    dt_raw: f64,
    space: &ThrowSpace,
    p: &PhysicsParams,
    lock_screen: i32,
    gravity: Option<(f64, f64)>,
) -> ThrowStepRegionResult {
    let outcome = run_substeps(s, dt_raw, |cur, sub_dt| {
        let res = throw_step_region(cur, sub_dt, space, p, lock_screen, gravity);
        SubstepOutcome {
            state: res.state,
            bounced: res.bounced,
            at_rest: res.at_rest,
            hit: res.hit,
            contacts: res.contacts,
            screen: res.screen,
        }
    });
    ThrowStepRegionResult {
        state: outcome.state,
        screen: outcome.screen,
        bounced: outcome.bounced,
        at_rest: outcome.at_rest,
        hit: outcome.hit,
        contacts: outcome.contacts,
    }
}

/// 一次轨迹采样（t = 时间戳 ms；x/y = 指针绝对坐标 px）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DragSample {
    pub t: f64,
    pub x: f64,
    pub y: f64,
}

/// 剔除保留窗口外的旧采样（原地裁剪）。
pub fn trim_trail(trail: &mut Vec<DragSample>, now_ms: f64) {
    let cutoff = now_ms - TRAIL_KEEP_MS;
    let keep = trail
        .iter()
        .position(|sample| sample.t.is_nan() || sample.t >= cutoff);
    match keep {
        Some(0) => {}
        Some(index) => {
            trail.drain(..index);
        }
        None => trail.clear(),
    }
}

/// 由拖拽轨迹估算松手初速 `(vx, vy)`；`None` = 原地放下。
pub fn estimate_release_velocity(
    trail: &[DragSample],
    now_ms: f64,
    p: &PhysicsParams,
) -> Option<(f64, f64)> {
    if trail.is_empty() {
        return None;
    }
    let last = trail[trail.len() - 1];
    if now_ms - last.t >= RELEASE_STALE_MS {
        return None;
    }
    let window: Vec<DragSample> = trail
        .iter()
        .copied()
        .filter(|sample| now_ms - sample.t <= RELEASE_WINDOW_MS)
        .collect();
    if window.len() < 2 {
        return None;
    }
    let first = window[0];
    let last = window[window.len() - 1];
    let span_ms = last.t - first.t;
    if span_ms < MIN_SPAN_MS {
        return None;
    }
    let displacement = (last.x - first.x).hypot(last.y - first.y);
    if displacement < MIN_THROW_DISPLACEMENT_PX {
        return None;
    }
    let base_vx = ((last.x - first.x) / span_ms) * 1000.0;
    let base_vy = ((last.y - first.y) / span_ms) * 1000.0;
    let base_speed = base_vx.hypot(base_vy);
    if base_speed < 1e-6 {
        return None;
    }
    let mut segments: Vec<(f64, f64)> = Vec::new();
    let mut px = first.x;
    let mut py = first.y;
    let mut pt = first.t;
    for sample in &window[1..] {
        let dt = sample.t - pt;
        if dt >= SEG_MIN_DT_MS {
            segments.push((
                ((sample.x - px).hypot(sample.y - py) / dt) * 1000.0,
                sample.t,
            ));
            px = sample.x;
            py = sample.y;
            pt = sample.t;
        }
    }
    if let Some(&(tail_speed, tail_t)) = segments.last() {
        // 尾段减速守卫：临近松手时明显刹车停手，一律温柔放下。
        if last.t - tail_t <= 35.0 && (tail_speed < base_speed * 0.45 || tail_speed < 650.0) {
            return None;
        }
    }
    let peak_cap = base_speed * 2.0;
    let peak_speed = segments
        .iter()
        .map(|(speed, _)| (*speed).min(peak_cap))
        .fold(f64::NEG_INFINITY, f64::max);
    let peak_speed = if segments.is_empty() {
        base_speed
    } else {
        peak_speed
    };
    let mut accel = 0.0;
    if segments.len() >= 2 {
        let last_seg = segments[segments.len() - 1];
        let first_seg = segments[0];
        let span_sec = ((last_seg.1 - first_seg.1) / 1000.0).max(MIN_SPAN_MS / 1000.0);
        accel = (last_seg.0 - first_seg.0) / span_sec;
    }
    let speed_before = ((1.0 - PEAK_WEIGHT) * base_speed + PEAK_WEIGHT * peak_speed)
        * (1.0 + (accel.max(0.0) / ACCEL_REF).min(1.0) * ACCEL_GAIN_MAX);
    let speed = soft_clamp_speed(speed_before) * p.throw_power;
    if speed < DEAD_ZONE_SPEED {
        return None;
    }
    Some((
        (base_vx / base_speed) * speed,
        (base_vy / base_speed) * speed,
    ))
}

/// 抛掷指令角度与力度 → 初速度（不乘 `physics.throwPower`）。
pub fn throw_velocity(angle_deg: f64, power: f64) -> (f64, f64) {
    let speed = soft_clamp_speed(power * THROW_SPEED_ANCHOR);
    let rad = angle_deg.to_radians();
    (rad.cos() * speed, -rad.sin() * speed)
}

/// 「一倍力度」的参考拉距（随宠物尺寸缩放）。
pub fn slingshot_ref_dist(size: f64) -> f64 {
    if size > 0.0 {
        size * SLINGSHOT_REF_RATIO
    } else {
        0.0
    }
}

/// 拉距 → 力度倍率（线性、无上限）。
pub fn slingshot_power(dist: f64, size: f64) -> f64 {
    let reference = slingshot_ref_dist(size);
    if !reference.is_finite() || reference <= 0.0 || !dist.is_finite() || dist <= 0.0 {
        return 0.0;
    }
    dist / reference
}

/// 拉向量（起点→松手点，屏幕 y 向下）→ 弹射角度（度）。
pub fn pull_angle(pull_x: f64, pull_y: f64) -> f64 {
    pull_y.atan2(-pull_x).to_degrees()
}

/// 弹弓初速：无软上限。
pub fn slingshot_velocity(angle_deg: f64, power: f64, throw_power: f64) -> (f64, f64) {
    let speed = THROW_SPEED_ANCHOR * power.max(0.0) * throw_power.max(0.0);
    if speed == 0.0 {
        return (0.0, 0.0);
    }
    let rad = angle_deg.to_radians();
    (rad.cos() * speed, -rad.sin() * speed)
}

/// 松手结算输入。
#[derive(Clone, Debug)]
pub struct ReleaseInput {
    pub box_pt: (f64, f64),
    pub anchor: (f64, f64),
    pub half: (f64, f64),
    pub size: f64,
    pub sling: bool,
    pub trail: Vec<DragSample>,
    pub now_ms: f64,
    pub physics: PhysicsParams,
}

/// 松手去向。
#[derive(Clone, Debug, PartialEq)]
pub enum ReleaseDecision {
    Sling {
        dist: f64,
        power: f64,
        velocity: (f64, f64),
    },
    Throw {
        velocity: (f64, f64),
    },
    Place,
}

/// 决定松手之后怎么落：弹弓 > 甩抛 > 原地放下。
pub fn decide_release(input: ReleaseInput) -> ReleaseDecision {
    if input.sling {
        let pull_x = input.box_pt.0 + input.half.0 - input.anchor.0;
        let pull_y = input.box_pt.1 + input.half.1 - input.anchor.1;
        let dist = pull_x.hypot(pull_y);
        let power = slingshot_power(dist, input.size);
        let velocity =
            slingshot_velocity(pull_angle(pull_x, pull_y), power, input.physics.throw_power);
        return ReleaseDecision::Sling {
            dist,
            power,
            velocity,
        };
    }
    match estimate_release_velocity(&input.trail, input.now_ms, &input.physics) {
        Some(velocity) => ReleaseDecision::Throw { velocity },
        None => ReleaseDecision::Place,
    }
}

/// 落地冲击速度 → 下压幅度（含 0.8 平台段）。
pub fn landing_squash(impact_speed: f64) -> f64 {
    let t =
        ((impact_speed.abs() - SQ_SOFT_SPEED) / (SQ_HARD_SPEED - SQ_SOFT_SPEED)).clamp(0.0, 1.0);
    (1.0 - t * (1.0 - SQ_MAX_SQUASH)).min(0.8)
}

/// Q 弹挤压曲线：u∈[0,1] → scaleY。
pub fn squash_scale(u: f64, squash: f64) -> f64 {
    if u < 0.45 {
        let p = u / 0.45;
        1.0 - (1.0 - squash) * p * p
    } else {
        let p = (u - 0.45) / 0.55;
        let c1 = 1.70158;
        let c3 = c1 + 1.0;
        let f = 1.0 + c3 * (p - 1.0).powi(3) + c1 * (p - 1.0).powi(2);
        (squash + (1.0 - squash) * f.max(0.0)).min(1.12)
    }
}

fn heading_to_tilt(vx: f64, vy: f64) -> f64 {
    let mut deg = vy.atan2(vx).to_degrees() + 90.0;
    while deg > 180.0 {
        deg -= 360.0;
    }
    while deg <= -180.0 {
        deg += 360.0;
    }
    deg
}

/// 头朝速度向量的身体角度（°）；零速返回 0。
pub fn flight_tilt_deg(vx: f64, vy: f64) -> f64 {
    if vx == 0.0 && vy == 0.0 {
        return 0.0;
    }
    heading_to_tilt(vx, vy)
}

/// 站直的角度（°）：头朝重力反方向；无重力取 0。
pub fn upright_tilt_deg(gx: f64, gy: f64) -> f64 {
    if gx.hypot(gy) < 1.0 {
        return 0.0;
    }
    heading_to_tilt(-gx, -gy)
}

/// 回正指数平滑：贴到目标时直接返回目标。
pub fn ease_tilt_deg(current: f64, target: f64, dt: f64) -> f64 {
    let alpha = 1.0 - (-TILT_RECOVER_HZ * dt.max(0.0)).exp();
    let next = current + (target - current) * alpha;
    if (next - target).abs() < 0.05 {
        target
    } else {
        next
    }
}

/// 宠物视频的变换组合：倾斜 → 朝向 → 压扁（与 dsh-pet `petTransform` 顺序一致）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PetTransform {
    pub facing: Facing,
    pub tilt_deg: f64,
    pub scale_y: Option<f64>,
}

/// 由朝向、倾斜角与可选纵向缩放拼出变换描述。
pub fn pet_transform(facing: Facing, tilt_deg: f64, scale_y: Option<f64>) -> PetTransform {
    PetTransform {
        facing,
        tilt_deg,
        scale_y,
    }
}

/// 绕元素中心施加 `rotate(tilt) scaleX(镜像) translateY((1-s)*50%) scaleY(s)` 的仿射矩阵。
///
/// 返回 `[xx, yx, xy, yy, dx, dy]`：`x' = xx*x + xy*y + dx`，`y' = yx*x + yy*y + dy`，
/// 与 Graphene `Matrix::from_2d` 的参数顺序一致。
pub fn pet_transform_affine(transform: &PetTransform, half_w: f64, half_h: f64) -> [f64; 6] {
    let s = transform.scale_y.unwrap_or(1.0);
    let mirror = if transform.facing == Facing::Right {
        -1.0
    } else {
        1.0
    };
    let rad = transform.tilt_deg.to_radians();
    let (sin, cos) = rad.sin_cos();
    // 居中坐标：先 scaleY，再 translateY（平移量按元素半高的两倍百分比折算），再镜像，再旋转。
    let ty = (1.0 - s) * half_h;
    let xx = cos * mirror;
    let yx = sin * mirror;
    let xy = -sin * s;
    let yy = cos * s;
    // p' = L*(p - c) + R*(0, ty) + c
    let dx = half_w - (xx * half_w + xy * half_h) - sin * ty;
    let dy = half_h - (yx * half_w + yy * half_h) + cos * ty;
    [xx, yx, xy, yy, dx, dy]
}

/// 身体命中框在屏幕坐标里的包围盒。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BodyRect {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

/// 命中框比例换算到像素；`bottom_pad` 同上游保留，原生运行时传 0。
pub fn body_pixel_box(x: f64, y: f64, size: f64, bottom_pad: f64) -> BodyRect {
    let height = size * 9.0 / 16.0;
    BodyRect {
        left: x + (200.0 / 640.0) * size,
        top: y + bottom_pad + (50.0 / 360.0) * height,
        right: x + (440.0 / 640.0) * size,
        bottom: y + bottom_pad + (335.0 / 360.0) * height,
    }
}

/// 两矩形是否相交（贴边不算）。
pub fn rects_overlap(a: &BodyRect, b: &BodyRect) -> bool {
    a.left < b.right && a.right > b.left && a.top < b.bottom && a.bottom > b.top
}

/// 两个重叠矩形的最短推出位移（各让一半）；不重叠返回 `None`。
pub fn overlap_push(a: &BodyRect, b: &BodyRect) -> Option<(f64, f64)> {
    let ox = a.right.min(b.right) - a.left.max(b.left);
    let oy = a.bottom.min(b.bottom) - a.top.max(b.top);
    if ox <= 0.0 || oy <= 0.0 {
        return None;
    }
    let along_x = ox <= oy;
    let sign = if along_x {
        if (a.left + a.right) / 2.0 >= (b.left + b.right) / 2.0 {
            1.0
        } else {
            -1.0
        }
    } else if (a.top + a.bottom) / 2.0 >= (b.top + b.bottom) / 2.0 {
        1.0
    } else {
        -1.0
    };
    if along_x {
        Some((sign * ox / 2.0, 0.0))
    } else {
        Some((0.0, sign * oy / 2.0))
    }
}

/// 参与碰撞的宠物：位置（包围盒左上角）+ 速度 + 宽。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PetCollider {
    pub x: f64,
    pub y: f64,
    pub vx: f64,
    pub vy: f64,
    pub size: f64,
}

/// 一次近乎弹性碰撞的结果（绝对速度）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PetBounce {
    pub fvx: f64,
    pub fvy: f64,
    pub hvx: f64,
    pub hvy: f64,
    pub impact_speed: f64,
}

/// 飞行中的宠物撞到另一只：动量守恒 + 恢复系数 0.995，质量 ∝ size²。
pub fn collide_pet(fly: &PetCollider, hit: &PetCollider) -> Option<PetBounce> {
    let hf = fly.size * 9.0 / 16.0 / 2.0;
    let hh = hit.size * 9.0 / 16.0 / 2.0;
    let cx = hit.x + hit.size / 2.0 - (fly.x + fly.size / 2.0);
    let cy = hit.y + hh - (fly.y + hf);
    let dist = cx.hypot(cy);
    if dist < 1e-6 {
        return None;
    }
    let nx = cx / dist;
    let ny = cy / dist;
    let vrel = (fly.vx - hit.vx) * nx + (fly.vy - hit.vy) * ny;
    if vrel <= 0.0 {
        return None;
    }
    let e = PET_BOUNCE_E;
    let m1 = fly.size * fly.size;
    let m2 = hit.size * hit.size;
    let v1n = fly.vx * nx + fly.vy * ny;
    let v2n = hit.vx * nx + hit.vy * ny;
    let v1n2 = ((m1 - e * m2) * v1n + (1.0 + e) * m2 * v2n) / (m1 + m2);
    let v2n2 = ((m2 - e * m1) * v2n + (1.0 + e) * m1 * v1n) / (m1 + m2);
    Some(PetBounce {
        fvx: fly.vx - v1n * nx + v1n2 * nx,
        fvy: fly.vy - v1n * ny + v1n2 * ny,
        hvx: hit.vx - v2n * nx + v2n2 * nx,
        hvy: hit.vy - v2n * ny + v2n2 * ny,
        impact_speed: vrel,
    })
}

/// 这一下撞击能否起一段新撞击动画。
pub fn impact_anim_ready(pool: &[String], enabled: bool, current: &str, speed: f64) -> bool {
    if !enabled || pool.is_empty() {
        return false;
    }
    if speed.is_nan() || speed < IMPACT_ANIM_MIN_SPEED {
        return false;
    }
    !pool.iter().any(|name| name == current)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(actual: f64, expected: f64, message: &str) {
        assert!(
            (actual - expected).abs() < 1e-6,
            "{message}（期望 {expected}，实际 {actual}）"
        );
    }

    fn physics() -> PhysicsParams {
        PhysicsParams::default()
    }

    fn bounds() -> ThrowBounds {
        throw_bounds(800.0, 600.0, 100.0, 0.0)
    }

    fn area(x: f64, y: f64, width: f64, height: f64) -> Rect {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn physics_params_from_value_consumes_missing_keys_like_the_source() {
        let complete = serde_json::json!({
            "gravity": 1400, "restitution": 0.78, "groundFriction": 2.5,
            "ceilingBounce": true, "throwPower": 1.0, "petCollision": true,
            "hapticEnabled": true, "impactAnimEnabled": true,
            "tiltGravity": true, "shakeThrow": true,
            "dragSpring": true, "flightTilt": true,
        });
        assert_eq!(
            PhysicsParams::from_value(&complete).unwrap(),
            PhysicsParams::default()
        );

        // 删掉六个可选布尔：dragSpring/impactAnimEnabled/flightTilt/hapticEnabled 按开，
        // tiltGravity/shakeThrow 严格 === true，缺键按关（§0.2 第 6 条）。
        let mut minimal = complete.clone();
        for key in [
            "hapticEnabled",
            "impactAnimEnabled",
            "tiltGravity",
            "shakeThrow",
            "dragSpring",
            "flightTilt",
        ] {
            minimal.as_object_mut().unwrap().remove(key);
        }
        let parsed = PhysicsParams::from_value(&minimal).expect("minimal physics is valid");
        assert!(parsed.drag_spring);
        assert!(parsed.impact_anim_enabled);
        assert!(parsed.flight_tilt);
        assert!(parsed.haptic_enabled);
        assert!(!parsed.tilt_gravity);
        assert!(!parsed.shake_throw);

        // 显式 false 与非法可选值：not_false 只看字面 false；tilt 严格 true。
        let mut mixed = complete.clone();
        mixed["dragSpring"] = serde_json::json!(false);
        mixed["impactAnimEnabled"] = serde_json::json!("yes");
        mixed["flightTilt"] = serde_json::json!(false);
        mixed["hapticEnabled"] = serde_json::json!(0);
        mixed["tiltGravity"] = serde_json::json!("true");
        mixed["shakeThrow"] = serde_json::json!(1);
        let parsed = PhysicsParams::from_value(&mixed).unwrap();
        assert!(!parsed.drag_spring);
        assert!(parsed.impact_anim_enabled);
        assert!(!parsed.flight_tilt);
        assert!(parsed.haptic_enabled);
        assert!(!parsed.tilt_gravity);
        assert!(!parsed.shake_throw);

        // 数字字符串按 Number() 通过。
        let mut stringly = complete.clone();
        stringly["gravity"] = serde_json::json!("700");
        stringly["throwPower"] = serde_json::json!("1.5");
        let parsed = PhysicsParams::from_value(&stringly).unwrap();
        assert_eq!(parsed.gravity, 700.0);
        assert_eq!(parsed.throw_power, 1.5);

        // 必填缺失/越界/类型错 → 整段 None。
        for mutate in [
            |v: &mut Value| {
                v.as_object_mut().unwrap().remove("gravity");
            },
            |v: &mut Value| v["gravity"] = serde_json::json!(-1),
            |v: &mut Value| v["restitution"] = serde_json::json!(1.1),
            |v: &mut Value| v["groundFriction"] = serde_json::json!(-0.1),
            |v: &mut Value| v["throwPower"] = serde_json::json!(0),
            |v: &mut Value| v["ceilingBounce"] = serde_json::json!("yes"),
            |v: &mut Value| v["petCollision"] = serde_json::json!(1),
        ] {
            let mut bad = complete.clone();
            mutate(&mut bad);
            assert!(PhysicsParams::from_value(&bad).is_none());
        }
    }

    #[test]
    fn spring_step_and_soft_clamp_speed_match_the_formulas() {
        near(
            spring_step(0.0, 0.0, 100.0, 1.0 / 60.0, 1.0),
            333.333_333,
            "spring step",
        );
        assert_eq!(soft_clamp_speed(0.0), 0.0);
        assert_eq!(soft_clamp_speed(-100.0), 0.0);
        assert!(
            (soft_clamp_speed(MAX_THROW_SPEED) - 2275.6).abs() < 1.0,
            "soft clamp at cap"
        );
        assert!(soft_clamp_speed(1.0).is_finite());
        assert!(soft_clamp_speed(1e6) <= MAX_THROW_SPEED);
        assert!(soft_clamp_speed(1e6) > MAX_THROW_SPEED * 0.99);
    }

    #[test]
    fn contact_resolution_handles_all_four_edges_and_resting() {
        let half = PhysicsParams {
            restitution: 0.5,
            ground_friction: 1.0,
            ..physics()
        };
        let floor = resolve_contact(60.0, 200.0, ContactEdge::Floor, &half, 0.5);
        assert_eq!(
            (floor.vx, floor.vy, floor.normal_speed, floor.tangent_speed),
            (30.0, -100.0, 100.0, 30.0)
        );
        let left = resolve_contact(-200.0, 60.0, ContactEdge::Left, &half, 0.5);
        assert_eq!((left.vx, left.vy), (100.0, 30.0));
        let right = resolve_contact(200.0, 60.0, ContactEdge::Right, &half, 0.5);
        assert_eq!((right.vx, right.vy), (-100.0, 30.0));
        let ceiling = resolve_contact(60.0, -200.0, ContactEdge::Ceiling, &half, 0.5);
        assert_eq!((ceiling.vx, ceiling.vy), (30.0, 100.0));
        let soft = resolve_contact(0.0, 30.0, ContactEdge::Floor, &half, 0.5);
        assert_eq!((soft.normal_speed, soft.vy), (0.0, 0.0));
        let no_friction = resolve_contact(
            60.0,
            200.0,
            ContactEdge::Floor,
            &PhysicsParams {
                ground_friction: 0.0,
                ..half
            },
            0.5,
        );
        assert_eq!(no_friction.vx, 60.0);

        assert!(!is_resting_on_contacts(&[], 0.0, 0.0));
        assert!(is_resting_on_contacts(&[ContactEdge::Floor], 10.0, 0.0));
        assert!(!is_resting_on_contacts(&[ContactEdge::Floor], 20.0, 0.0));
        assert!(!is_resting_on_contacts(&[ContactEdge::Left], 0.0, 30.0));
        assert!(!is_resting_on_contacts(
            &[ContactEdge::Floor, ContactEdge::Left],
            10.0,
            0.0
        ));
        assert!(is_resting_on_contacts(
            &[ContactEdge::Floor, ContactEdge::Left],
            0.5,
            0.0
        ));
    }

    #[test]
    fn throw_bounds_and_hit_reporting_match_the_source() {
        let b = bounds();
        assert_eq!(
            (b.min_x, b.min_y, b.max_x, b.max_y),
            (0.0, 0.0, 700.0, 543.75)
        );
        let p = physics();
        let idle = throw_step(
            &ThrowState {
                x: 300.0,
                y: 300.0,
                vx: 0.0,
                vy: 0.0,
            },
            1.0 / 60.0,
            &b,
            &p,
            None,
        );
        assert_eq!(idle.hit, None);

        let left = throw_step(
            &ThrowState {
                x: 1.0,
                y: 100.0,
                vx: -500.0,
                vy: 0.0,
            },
            0.01,
            &b,
            &p,
            None,
        );
        assert_eq!(
            left.hit,
            Some(ThrowHit {
                edge: ContactEdge::Left,
                speed: 500.0
            })
        );

        let right = throw_step(
            &ThrowState {
                x: 699.0,
                y: 100.0,
                vx: 500.0,
                vy: 0.0,
            },
            0.01,
            &b,
            &p,
            None,
        );
        assert_eq!(right.hit.unwrap().edge, ContactEdge::Right);

        let floor = throw_step(
            &ThrowState {
                x: 100.0,
                y: 540.0,
                vx: 0.0,
                vy: 600.0,
            },
            0.02,
            &b,
            &p,
            None,
        );
        assert_eq!(floor.hit.unwrap().edge, ContactEdge::Floor);
        assert!(floor.hit.unwrap().speed > 600.0);

        let ceiling = throw_step(
            &ThrowState {
                x: 100.0,
                y: 1.0,
                vx: 0.0,
                vy: -500.0,
            },
            0.01,
            &b,
            &p,
            None,
        );
        assert_eq!(
            ceiling.hit,
            Some(ThrowHit {
                edge: ContactEdge::Ceiling,
                speed: 486.0
            })
        );
        let no_ceiling = throw_step(
            &ThrowState {
                x: 100.0,
                y: 1.0,
                vx: 0.0,
                vy: -500.0,
            },
            0.01,
            &b,
            &PhysicsParams {
                ceiling_bounce: false,
                ..p
            },
            None,
        );
        assert_eq!(no_ceiling.hit, None);

        let corner = throw_step(
            &ThrowState {
                x: 1.0,
                y: 540.0,
                vx: -5000.0,
                vy: 600.0,
            },
            0.01,
            &b,
            &p,
            None,
        );
        assert_eq!(corner.hit.unwrap().edge, ContactEdge::Left);
        assert_eq!(corner.hit.unwrap().speed, 5000.0);
    }

    #[test]
    fn throw_step_friction_contacts_and_resting_cases() {
        let p = physics();
        let b = bounds();
        let no_gravity = Some((0.0, 0.0));
        let wall = throw_step(
            &ThrowState {
                x: 1.0,
                y: 100.0,
                vx: -500.0,
                vy: 300.0,
            },
            0.01,
            &b,
            &p,
            no_gravity,
        );
        near(wall.state.vx, 390.0, "wall restitution");
        near(wall.state.vy, 292.5, "wall friction");
        let ceiling = throw_step(
            &ThrowState {
                x: 100.0,
                y: 1.0,
                vx: 300.0,
                vy: -500.0,
            },
            0.01,
            &b,
            &p,
            no_gravity,
        );
        near(ceiling.state.vx, 292.5, "ceiling friction");
        near(ceiling.state.vy, 390.0, "ceiling restitution");

        let stuck_ceiling = throw_step(
            &ThrowState {
                x: 100.0,
                y: 0.0,
                vx: 0.0,
                vy: 0.0,
            },
            1.0 / 60.0,
            &b,
            &p,
            Some((0.0, -1400.0)),
        );
        assert_eq!(stuck_ceiling.contacts, vec![ContactEdge::Ceiling]);
        assert!(stuck_ceiling.at_rest);

        let moving_along_wall = throw_step(
            &ThrowState {
                x: 0.0,
                y: 100.0,
                vx: -500.0,
                vy: 300.0,
            },
            0.01,
            &b,
            &p,
            no_gravity,
        );
        assert_eq!(moving_along_wall.contacts, vec![ContactEdge::Left]);
        assert!(!moving_along_wall.at_rest);

        let corner = throw_step(
            &ThrowState {
                x: 1.0,
                y: 540.0,
                vx: -5000.0,
                vy: 600.0,
            },
            0.01,
            &b,
            &p,
            no_gravity,
        );
        assert_eq!(corner.contacts, vec![ContactEdge::Left, ContactEdge::Floor]);
        // 左墙接触的切向摩擦先改了 vy，随后 floor 撞击速度是摩擦后的 585 而非 600。
        let corner_friction = throw_step(
            &ThrowState {
                x: 1.0,
                y: 540.0,
                vx: -500.0,
                vy: 600.0,
            },
            0.01,
            &b,
            &p,
            no_gravity,
        );
        assert_eq!(corner_friction.hit.unwrap().edge, ContactEdge::Floor);
        near(corner_friction.hit.unwrap().speed, 585.0, "corner friction");

        let resting_floor = throw_step(
            &ThrowState {
                x: 300.0,
                y: 543.75,
                vx: 10.0,
                vy: 0.0,
            },
            1.0 / 60.0,
            &b,
            &p,
            None,
        );
        assert_eq!(resting_floor.contacts, vec![ContactEdge::Floor]);
        assert!(resting_floor.at_rest);

        let bounds_in = throw_bounds_in(area(100.0, 50.0, 800.0, 600.0), 100.0, 10.0);
        assert_eq!(
            (
                bounds_in.min_x,
                bounds_in.min_y,
                bounds_in.max_x,
                bounds_in.max_y
            ),
            (90.0, 50.0, 810.0, 593.75)
        );
    }

    #[test]
    fn throw_substeps_and_frame_reduction_match_the_source() {
        let p = physics();
        let b = bounds();
        let no_gravity = Some((0.0, 0.0));
        assert_eq!(throw_substeps(300.0, 0.0, 1.0 / 60.0), 1);
        assert_eq!(throw_substeps(0.0, 0.0, 1.0 / 60.0), 1);
        let speed = 8000.0;
        let dt = 1.0 / 60.0;
        // 规格字面值：1 步 / 17 步（ceil(133.33/8)）/ 64 步上限。
        assert_eq!(throw_substeps(speed, 0.0, dt), 17);
        let n = throw_substeps(speed, 0.0, dt);
        assert!((speed * dt) / f64::from(n) <= SUBSTEP_PX);
        assert_eq!(throw_substeps(1e6, 0.0, 1.0 / 60.0), 64);
        assert_eq!(
            throw_substeps(1000.0, 0.0, 10.0),
            throw_substeps(1000.0, 0.0, MAX_STEP_DT)
        );

        let state = ThrowState {
            x: 200.0,
            y: 300.0,
            vx: 300.0,
            vy: -200.0,
        };
        assert_eq!(
            throw_frame(&state, 1.0 / 60.0, &b, &p, None),
            throw_step(&state, 1.0 / 60.0, &b, &p, None)
        );

        let bounced = throw_frame(
            &ThrowState {
                x: 2.0,
                y: 200.0,
                vx: -2400.0,
                vy: 0.0,
            },
            1.0 / 60.0,
            &b,
            &p,
            no_gravity,
        );
        assert!(bounced.state.x > b.min_x + 15.0);
        assert!(bounced.bounced);
        assert_eq!(
            bounced.hit,
            Some(ThrowHit {
                edge: ContactEdge::Left,
                speed: 2400.0
            })
        );
        assert_eq!(bounced.contacts, vec![ContactEdge::Left]);
        assert!(!bounced.at_rest);

        let multi = throw_frame(
            &ThrowState {
                x: 2.0,
                y: b.max_y - 6.0,
                vx: -1800.0,
                vy: 3000.0,
            },
            1.0 / 60.0,
            &b,
            &p,
            no_gravity,
        );
        assert!(multi.state.y < b.max_y - 1.0);
        assert!(multi.bounced);
        assert_eq!(multi.hit.unwrap().edge, ContactEdge::Floor);
        assert!(multi.hit.unwrap().speed > 1800.0);
        assert_eq!(multi.contacts, vec![ContactEdge::Left, ContactEdge::Floor]);

        let slide = throw_frame(
            &ThrowState {
                x: 100.0,
                y: b.max_y,
                vx: 1800.0,
                vy: 0.0,
            },
            1.0 / 60.0,
            &b,
            &p,
            None,
        );
        assert_eq!(slide.contacts, vec![ContactEdge::Floor]);
    }

    #[test]
    fn throw_frame_region_handles_seams_locks_and_empty_areas() {
        let p = physics();
        let b = bounds();
        let screen = area(0.0, 0.0, 800.0, 600.0);
        let space = throw_space(&[screen], None, 100.0, 0.0);
        let state = ThrowState {
            x: 200.0,
            y: 300.0,
            vx: 300.0,
            vy: -200.0,
        };
        assert_eq!(
            throw_frame_region(&state, 1.0 / 60.0, &space, &p, -1, None),
            throw_step_region(&state, 1.0 / 60.0, &space, &p, -1, None)
        );

        let empty = throw_step_region(
            &state,
            1.0 / 60.0,
            &throw_space(&[], None, 100.0, 0.0),
            &p,
            -1,
            None,
        );
        assert_eq!(empty.screen, -1);
        assert!(!empty.bounced);
        assert!(!empty.at_rest);
        assert_eq!(empty.hit, None);
        assert!(empty.contacts.is_empty());

        let hit_floor = throw_frame_region(
            &ThrowState {
                x: 200.0,
                y: b.max_y - 2.0,
                vx: 0.0,
                vy: 2400.0,
            },
            1.0 / 60.0,
            &space,
            &p,
            -1,
            None,
        );
        assert!(hit_floor.state.y < b.max_y - 10.0);
        assert!(hit_floor.bounced);
        assert_eq!(hit_floor.hit.unwrap().edge, ContactEdge::Floor);
        assert!(hit_floor.hit.unwrap().speed >= 2400.0);
        assert_eq!(hit_floor.contacts, vec![ContactEdge::Floor]);

        let stacked = throw_space(&[screen, area(0.0, 600.0, 800.0, 600.0)], None, 100.0, 0.0);
        let cross = throw_frame_region(
            &ThrowState {
                x: 200.0,
                y: b.max_y - 2.0,
                vx: 0.0,
                vy: 2400.0,
            },
            1.0 / 60.0,
            &stacked,
            &p,
            -1,
            None,
        );
        assert!(!cross.bounced);
        assert_eq!(cross.hit, None);
        assert!(cross.contacts.is_empty());

        // 锁定屏：屏缝当墙，跨缝掉落被挡在首屏底边。
        let locked = throw_step_region(
            &ThrowState {
                x: 200.0,
                y: b.max_y - 2.0,
                vx: 0.0,
                vy: 2400.0,
            },
            1.0 / 60.0,
            &stacked,
            &p,
            0,
            None,
        );
        assert_eq!(locked.screen, 0);
        assert!(locked.bounced);
        assert_eq!(locked.hit.unwrap().edge, ContactEdge::Floor);
    }

    #[test]
    fn release_velocity_math_and_trail_handling() {
        let p = physics();
        // throwVelocity 方向与锚点。
        let right = throw_velocity(0.0, 1.0);
        assert!(right.0 > 0.0 && right.1.abs() < 1e-9);
        assert!(
            (right.0.hypot(right.1) - 1020.5).abs() < 1.0,
            "power=1 speed"
        );
        assert!(
            (throw_velocity(0.0, 3.0).0 - 2275.6).abs() < 1.0,
            "power=3 speed"
        );
        assert!(throw_velocity(90.0, 1.0).1 < 0.0);
        assert!(throw_velocity(-90.0, 1.0).1 > 0.0);
        assert!(throw_velocity(180.0, 1.0).0 < 0.0);
        let a = throw_velocity(450.0, 1.0);
        let b = throw_velocity(90.0, 1.0);
        assert!((a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9);
        let mut prev = 0.0;
        for power in [0.001, 0.1, 0.5, 1.0, 2.0, 3.0, 5.0, 10.0, 100.0, 1e6] {
            let v = throw_velocity(45.0, power);
            let speed = v.0.hypot(v.1);
            assert!(speed > prev, "power={power}");
            assert!(speed <= MAX_THROW_SPEED);
            prev = speed;
        }
        assert!(
            throw_velocity(45.0, 1e6)
                .0
                .hypot(throw_velocity(45.0, 1e6).1)
                > MAX_THROW_SPEED * 0.99
        );
        let want = {
            let v = throw_velocity(0.0, 2.0);
            v.0.hypot(v.1)
        };
        for angle in [0.0, 37.0, 90.0, -123.0, 271.0] {
            let v = throw_velocity(angle, 2.0);
            near(v.0.hypot(v.1), want, "angle independent magnitude");
        }

        // pullAngle / 弹弓。
        near(pull_angle(-100.0, 0.0), 0.0, "pull left");
        near(pull_angle(0.0, -100.0), -90.0, "pull up");
        near(pull_angle(0.0, 100.0), 90.0, "pull down");
        near(pull_angle(100.0, 0.0).abs(), 180.0, "pull right");
        let down_right = slingshot_velocity(pull_angle(-100.0, 100.0), 1.0, 1.0);
        assert!(down_right.0 > 0.0 && down_right.1 < 0.0);
        near(slingshot_ref_dist(462.0), 277.2, "ref dist");
        assert_eq!(slingshot_ref_dist(0.0), 0.0);
        near(
            slingshot_power(slingshot_ref_dist(462.0), 462.0),
            1.0,
            "power 1",
        );
        assert_eq!(slingshot_power(100.0, 0.0), 0.0);
        assert_eq!(slingshot_power(0.0, 462.0), 0.0);
        assert_eq!(slingshot_power(f64::NAN, 462.0), 0.0);
        assert_eq!(slingshot_power(f64::INFINITY, 462.0), 0.0);
        assert!(slingshot_power(200.0, 300.0) > slingshot_power(200.0, 600.0));
        assert_eq!(
            slingshot_power(slingshot_ref_dist(462.0) * 100.0, 462.0),
            100.0
        );

        let one = slingshot_velocity(0.0, 1.0, 1.0);
        near(one.0, THROW_SPEED_ANCHOR, "sling power 1");
        let five = slingshot_velocity(0.0, 5.0, 1.0);
        near(
            five.0.hypot(five.1),
            THROW_SPEED_ANCHOR * 5.0,
            "sling no cap",
        );
        assert!(five.0 > MAX_THROW_SPEED);
        assert_eq!(slingshot_velocity(45.0, -3.0, 1.0), (0.0, 0.0));
        assert_eq!(slingshot_velocity(45.0, 1.0, -2.0), (0.0, 0.0));
        let base = slingshot_velocity(30.0, 2.0, 1.0);
        let doubled = slingshot_velocity(30.0, 2.0, 2.0);
        near(
            doubled.0.hypot(doubled.1),
            base.0.hypot(base.1) * 2.0,
            "throwPower doubles sling",
        );
        let clamped = throw_velocity(0.0, 10.0);
        let raw = slingshot_velocity(0.0, 10.0, 1.0);
        assert!(clamped.0 < raw.0);
        near(raw.0, THROW_SPEED_ANCHOR * 10.0, "raw sling speed");

        // trail 裁剪与初速估算。
        let mut trail = vec![
            DragSample {
                t: 100.0,
                x: 0.0,
                y: 0.0,
            },
            DragSample {
                t: 800.0,
                x: 1.0,
                y: 1.0,
            },
            DragSample {
                t: 900.0,
                x: 2.0,
                y: 2.0,
            },
        ];
        trim_trail(&mut trail, 1000.0);
        assert_eq!(trail.len(), 2);
        assert_eq!(trail[0].t, 800.0);
        let mut old_only = vec![DragSample {
            t: 0.0,
            x: 0.0,
            y: 0.0,
        }];
        trim_trail(&mut old_only, 1000.0);
        assert!(old_only.is_empty());

        assert_eq!(estimate_release_velocity(&[], 1000.0, &p), None);
        let stale = [
            DragSample {
                t: 500.0,
                x: 500.0,
                y: 356.0,
            },
            DragSample {
                t: 520.0,
                x: 700.0,
                y: 356.0,
            },
        ];
        assert_eq!(estimate_release_velocity(&stale, 1000.0, &p), None);
        let single = [DragSample {
            t: 990.0,
            x: 500.0,
            y: 356.0,
        }];
        assert_eq!(estimate_release_velocity(&single, 1000.0, &p), None);
        let short_span = [
            DragSample {
                t: 990.0,
                x: 500.0,
                y: 356.0,
            },
            DragSample {
                t: 1000.0,
                x: 900.0,
                y: 356.0,
            },
        ];
        assert_eq!(estimate_release_velocity(&short_span, 1000.0, &p), None);
        let slow = [
            DragSample {
                t: 800.0,
                x: 500.0,
                y: 356.0,
            },
            DragSample {
                t: 900.0,
                x: 502.0,
                y: 356.0,
            },
        ];
        assert_eq!(estimate_release_velocity(&slow, 1000.0, &p), None);
        let fast = [
            DragSample {
                t: 950.0,
                x: 500.0,
                y: 356.0,
            },
            DragSample {
                t: 970.0,
                x: 600.0,
                y: 356.0,
            },
            DragSample {
                t: 990.0,
                x: 700.0,
                y: 356.0,
            },
        ];
        let velocity = estimate_release_velocity(&fast, 1000.0, &p).expect("fast throw");
        assert!(velocity.0 > 0.0);
        near(velocity.1, 0.0, "horizontal throw");
        // 加速甩动比匀速更大（峰值加权 + 加速度增益）。
        let steady = [
            DragSample {
                t: 900.0,
                x: 500.0,
                y: 356.0,
            },
            DragSample {
                t: 950.0,
                x: 600.0,
                y: 356.0,
            },
            DragSample {
                t: 1000.0,
                x: 700.0,
                y: 356.0,
            },
        ];
        let accelerating = [
            DragSample {
                t: 900.0,
                x: 500.0,
                y: 356.0,
            },
            DragSample {
                t: 950.0,
                x: 530.0,
                y: 356.0,
            },
            DragSample {
                t: 1000.0,
                x: 700.0,
                y: 356.0,
            },
        ];
        let steady_v = estimate_release_velocity(&steady, 1000.0, &p).unwrap();
        let accelerating_v = estimate_release_velocity(&accelerating, 1000.0, &p).unwrap();
        assert!(accelerating_v.0 > steady_v.0);

        // PEAK_WEIGHT=0.2：减速样本 accel 增益为 0，初速 = softClamp(0.8*1700 + 0.2*2200) = softClamp(1800)。
        // 尾段 1200 高于 0.45*1700 与 650，不触发尾段减速守卫；若峰值权重缺失，结果会明显偏低。
        let peak_weighted = [
            DragSample {
                t: 900.0,
                x: 0.0,
                y: 0.0,
            },
            DragSample {
                t: 950.0,
                x: 110.0,
                y: 0.0,
            },
            DragSample {
                t: 1000.0,
                x: 170.0,
                y: 0.0,
            },
        ];
        let peak_v = estimate_release_velocity(&peak_weighted, 1000.0, &p).unwrap();
        assert!(
            (peak_v.0 - 1416.4896).abs() < 0.1,
            "peak weight result was {}",
            peak_v.0
        );
        assert!(peak_v.1.abs() < 1e-9);

        // SEG_MIN_DT_MS=8：974/978ms 的密集采样向前合并到 978ms 结算，
        // 分段为 5000 与 3333.33 px/s，端点均值 4000、峰值夹紧后仍取 5000，
        // PEAK_WEIGHT=0.2 → 0.8*4000 + 0.2*5000 = 4200，软钳速约 2478.95；尾段不触发减速守卫。
        // 若不合并，峰值会取 10000（后被夹紧到 8000），初速会更高。
        let dense = [
            DragSample {
                t: 970.0,
                x: 0.0,
                y: 0.0,
            },
            DragSample {
                t: 974.0,
                x: 40.0,
                y: 0.0,
            },
            DragSample {
                t: 978.0,
                x: 40.0,
                y: 0.0,
            },
            DragSample {
                t: 990.0,
                x: 80.0,
                y: 0.0,
            },
        ];
        let dense_v = estimate_release_velocity(&dense, 1000.0, &p).unwrap();
        assert!(
            (dense_v.0 - 2478.9484).abs() < 0.1,
            "seg-min-dt merged result was {}",
            dense_v.0
        );
        assert!(dense_v.1.abs() < 1e-9);

        // decideRelease：弹弓、甩抛、原地放下。
        let base = ReleaseInput {
            box_pt: (400.0, 300.0),
            anchor: (500.0, 356.25),
            half: (100.0, 56.25),
            size: 200.0,
            sling: false,
            trail: vec![],
            now_ms: 1000.0,
            physics: p,
        };
        assert_eq!(decide_release(base.clone()), ReleaseDecision::Place);
        let slow_decision = decide_release(ReleaseInput {
            trail: vec![
                DragSample {
                    t: 800.0,
                    x: 500.0,
                    y: 356.0,
                },
                DragSample {
                    t: 900.0,
                    x: 502.0,
                    y: 356.0,
                },
            ],
            ..base.clone()
        });
        assert_eq!(slow_decision, ReleaseDecision::Place);
        let stale_decision = decide_release(ReleaseInput {
            trail: stale.to_vec(),
            ..base.clone()
        });
        assert_eq!(stale_decision, ReleaseDecision::Place);
        match decide_release(ReleaseInput {
            trail: fast.to_vec(),
            ..base.clone()
        }) {
            ReleaseDecision::Throw { velocity } => {
                assert!(velocity.0 > 0.0);
                near(velocity.1, 0.0, "throw direction");
            }
            other => panic!("expected throw, got {other:?}"),
        }
        let near_sling = decide_release(ReleaseInput {
            sling: true,
            box_pt: (480.0, 340.0),
            ..base.clone()
        });
        let far_sling = decide_release(ReleaseInput {
            sling: true,
            box_pt: (300.0, 250.0),
            ..base.clone()
        });
        match (near_sling, far_sling) {
            (
                ReleaseDecision::Sling {
                    power: near_power, ..
                },
                ReleaseDecision::Sling {
                    power: far_power,
                    velocity,
                    ..
                },
            ) => {
                assert!(far_power > near_power);
                assert!(velocity.0 > 0.0 && velocity.1 > 0.0);
            }
            other => panic!("expected slings, got {other:?}"),
        }
        match decide_release(ReleaseInput {
            sling: true,
            box_pt: (400.0, 300.0),
            ..base.clone()
        }) {
            ReleaseDecision::Sling {
                dist,
                power,
                velocity,
            } => {
                assert_eq!(dist, 0.0);
                assert_eq!(power, 0.0);
                assert_eq!(velocity, (0.0, 0.0));
            }
            other => panic!("expected sling, got {other:?}"),
        }
        let slow_pull = decide_release(ReleaseInput {
            sling: true,
            box_pt: (300.0, 300.0),
            trail: vec![
                DragSample {
                    t: 700.0,
                    x: 300.0,
                    y: 300.0,
                },
                DragSample {
                    t: 990.0,
                    x: 300.0,
                    y: 300.0,
                },
            ],
            ..base
        });
        match slow_pull {
            ReleaseDecision::Sling { velocity, .. } => {
                assert!(velocity.0.hypot(velocity.1) > 0.0)
            }
            other => panic!("expected sling, got {other:?}"),
        }
    }

    #[test]
    fn release_feel_scenarios_place_normal_drags_and_throw_deliberate_flings() {
        let p = physics();
        let sample = |t: f64, x: f64, y: f64| DragSample { t, x, y };

        // 1. 慢速拖动（400 px/s）松手：温柔放下。
        let slow_drag = [
            sample(900.0, 0.0, 100.0),
            sample(950.0, 20.0, 100.0),
            sample(1000.0, 40.0, 100.0),
        ];
        assert_eq!(estimate_release_velocity(&slow_drag, 1000.0, &p), None);

        // 2. 常规快速挪位（950 px/s，持续 120ms）：窗口只取最近 100ms，仍温柔放下。
        let quick_drag: Vec<DragSample> = (0..=6u32)
            .map(|step| {
                let k = f64::from(step);
                sample(880.0 + k * 20.0, k * 19.0, 100.0)
            })
            .collect();
        assert_eq!(estimate_release_velocity(&quick_drag, 1000.0, &p), None);

        // 3. 挪到位后停顿 85ms 再松手：超时直接放下；恰好 75ms 边界也按放下处理。
        let paused_drag = [
            sample(830.0, 0.0, 100.0),
            sample(850.0, 36.0, 100.0),
            sample(870.0, 72.0, 100.0),
            sample(890.0, 108.0, 100.0),
            sample(905.0, 135.0, 100.0),
            sample(915.0, 153.0, 100.0),
        ];
        assert_eq!(estimate_release_velocity(&paused_drag, 1000.0, &p), None);
        let stale_boundary = [sample(900.0, 0.0, 100.0), sample(925.0, 60.0, 100.0)];
        assert_eq!(estimate_release_velocity(&stale_boundary, 1000.0, &p), None);

        // 4. 正常拖动中途单个 8ms 3000 px/s 抖动尖峰：峰值夹紧到 base*2 后仍放下。
        // 端点均值 1050、首段 400、尖峰 3000→夹紧 2100、末段 1112.9（尾段未减速）；
        // 夹紧后加速加权 1575 → 软钳速约 1275.67 < 1350；不夹紧则为 1800 → 1416.49 误甩。
        let jitter = [
            sample(900.0, 0.0, 100.0),
            sample(930.0, 12.0, 100.0),
            sample(938.0, 36.0, 100.0),
            sample(1000.0, 105.0, 100.0),
        ];
        assert_eq!(estimate_release_velocity(&jitter, 1000.0, &p), None);

        // 5. 高速拖动但最后 35ms 减速刹车到 400 px/s：尾段减速守卫温柔放下。
        let braking = [
            sample(900.0, 0.0, 100.0),
            sample(930.0, 72.0, 100.0),
            sample(965.0, 156.0, 100.0),
            sample(1000.0, 170.0, 100.0),
        ];
        assert_eq!(estimate_release_velocity(&braking, 1000.0, &p), None);

        // 6. 短位移抖动（30px / 25ms）：净位移低于 56px 直接放下；55px 快抖也被拦。
        let short_shake = [sample(975.0, 0.0, 100.0), sample(1000.0, 30.0, 100.0)];
        assert_eq!(estimate_release_velocity(&short_shake, 1000.0, &p), None);
        let near_threshold = [sample(975.0, 0.0, 100.0), sample(1000.0, 55.0, 100.0)];
        assert_eq!(estimate_release_velocity(&near_threshold, 1000.0, &p), None);

        // 7. 刻意高速持续甩手（1800 px/s、窗口位移 180px、尾段维持高速）：飞出且方向准确。
        let deliberate = [
            sample(900.0, 0.0, 0.0),
            sample(920.0, 21.6, 28.8),
            sample(940.0, 43.2, 57.6),
            sample(960.0, 64.8, 86.4),
            sample(980.0, 86.4, 115.2),
            sample(1000.0, 108.0, 144.0),
        ];
        let velocity =
            estimate_release_velocity(&deliberate, 1000.0, &p).expect("deliberate fling throws");
        let speed = velocity.0.hypot(velocity.1);
        assert!(speed > DEAD_ZONE_SPEED);
        assert!(
            (velocity.0 / speed - 0.6).abs() < 1e-9,
            "x direction was {}",
            velocity.0 / speed
        );
        assert!(
            (velocity.1 / speed - 0.8).abs() < 1e-9,
            "y direction was {}",
            velocity.1 / speed
        );
    }

    #[test]
    fn landing_squash_and_curve_match_the_source() {
        assert_eq!(landing_squash(0.0), 0.8);
        assert_eq!(landing_squash(SQ_SOFT_SPEED), 0.8);
        assert_eq!(landing_squash(SQ_SOFT_SPEED - 1.0), 0.8);
        // §0.2 第 5 条：|speed| ≤ 833.33 是 0.8 平台段。
        assert_eq!(landing_squash(833.33), 0.8);
        assert!(landing_squash(900.0) < 0.8 && landing_squash(900.0) > 0.55);
        near(landing_squash(SQ_HARD_SPEED), SQ_MAX_SQUASH, "hard speed");
        assert_eq!(landing_squash(SQ_HARD_SPEED * 10.0), SQ_MAX_SQUASH);
        assert_eq!(landing_squash(-900.0), landing_squash(900.0));
        let mut prev = f64::INFINITY;
        for speed in [0.0, 200.0, 300.0, 600.0, 900.0, 1200.0, 1500.0, 2000.0] {
            let value = landing_squash(speed);
            assert!(value <= prev + 1e-12);
            prev = value;
        }
        for speed in [-5000.0, -1.0, 0.0, 1.0, 300.0, 1500.0, 5000.0] {
            let value = landing_squash(speed);
            assert!((SQ_MAX_SQUASH..=0.8).contains(&value), "speed={speed}");
        }

        assert_eq!(squash_scale(0.0, SQ_SQUASH), 1.0);
        near(squash_scale(1.0, SQ_SQUASH), 1.0, "curve end");
        near(squash_scale(0.45, SQ_SQUASH), SQ_SQUASH, "curve mid");
        near(squash_scale(0.45, 0.7), 0.7, "custom squash");
        let mut peak = 0.0f64;
        let mut u = 0.45;
        while u <= 1.0 {
            peak = peak.max(squash_scale(u, SQ_SQUASH));
            u += 0.01;
        }
        assert!(peak > 1.0 && peak <= 1.12);
        assert!(squash_scale(0.2, 0.9) > squash_scale(0.2, 0.55));
    }

    #[test]
    fn tilt_math_and_transform_matrix() {
        assert_eq!(flight_tilt_deg(0.0, 0.0), 0.0);
        assert_eq!(flight_tilt_deg(0.1, 0.0), 90.0);
        assert_eq!(flight_tilt_deg(-0.1, 0.0), -90.0);
        assert_eq!(flight_tilt_deg(1000.0, 0.0), 90.0);
        assert_eq!(flight_tilt_deg(-1000.0, 0.0), -90.0);
        assert_eq!(flight_tilt_deg(1000.0, -1000.0), 45.0);
        assert_eq!(flight_tilt_deg(0.0, 1000.0), 180.0);
        assert_eq!(flight_tilt_deg(0.0, -1000.0), 0.0);
        assert_eq!(
            flight_tilt_deg(200.0, -200.0),
            flight_tilt_deg(4000.0, -4000.0)
        );
        for vx in [-3000.0, -1.0, 0.0, 1.0, 3000.0] {
            for vy in [-3000.0, -1.0, 0.0, 1.0, 3000.0] {
                let deg = flight_tilt_deg(vx, vy);
                assert!(deg > -180.0 && deg <= 180.0, "({vx},{vy}) -> {deg}");
            }
        }
        assert_eq!(upright_tilt_deg(0.0, 1400.0), 0.0);
        assert_eq!(upright_tilt_deg(1400.0, 0.0), -90.0);
        assert_eq!(upright_tilt_deg(-1400.0, 0.0), 90.0);
        assert_eq!(upright_tilt_deg(0.0, -1400.0), 180.0);
        assert_eq!(upright_tilt_deg(0.0, 0.0), 0.0);
        let mid = ease_tilt_deg(90.0, 0.0, 1.0 / 60.0);
        assert!(mid < 90.0 && mid > 0.0);
        let mut cur = 90.0;
        for _ in 0..120 {
            cur = ease_tilt_deg(cur, 0.0, 1.0 / 60.0);
        }
        assert_eq!(cur, 0.0);
        assert_eq!(ease_tilt_deg(0.0, 0.0, 1.0 / 60.0), 0.0);
        assert_eq!(ease_tilt_deg(12.0, 12.0, 1.0 / 60.0), 12.0);
        assert_eq!(ease_tilt_deg(90.0, 0.0, -1.0), 90.0);

        // 矩阵组合顺序：朝右镜像 + 倾斜 + 压扁；绕中心。
        let p = [10.0f64, 20.0];
        let apply = |m: [f64; 6], point: [f64; 2]| {
            [
                m[0] * point[0] + m[2] * point[1] + m[4],
                m[1] * point[0] + m[3] * point[1] + m[5],
            ]
        };
        let identity = pet_transform_affine(&pet_transform(Facing::Left, 0.0, None), 50.0, 25.0);
        for (index, value) in identity.iter().enumerate() {
            let expected = if index == 0 || index == 3 { 1.0 } else { 0.0 };
            near(*value, expected, "identity matrix");
        }
        // 朝右镜像：x -> width - x，y 不变。
        let mirror = pet_transform_affine(&pet_transform(Facing::Right, 0.0, None), 50.0, 25.0);
        let mirrored = apply(mirror, p);
        near(mirrored[0], 100.0 - p[0], "mirror x");
        near(mirrored[1], p[1], "mirror y");

        // 压扁补偿：中心对称，底边中点不动（y' = h - s*h 相对底部固定）。
        let squashed =
            pet_transform_affine(&pet_transform(Facing::Left, 0.0, Some(0.5)), 50.0, 25.0);
        let bottom_mid = apply(squashed, [50.0, 50.0]);
        near(bottom_mid[0], 50.0, "squash x");
        near(bottom_mid[1], 50.0, "bottom stays");
        let top_mid = apply(squashed, [50.0, 0.0]);
        near(top_mid[1], 25.0, "height halves");

        // 顺序：rotate(90) 作用于已镜像/压扁的结果；旋转 90° 顺时针把 (x,y) 相对中心映射为 (-dy, dx)。
        let combined =
            pet_transform_affine(&pet_transform(Facing::Right, 90.0, Some(0.7)), 50.0, 25.0);
        let corner = apply(combined, [p[0], p[1]]);
        // 手算：q=(10-50,20-25)=(-40,-5); scaleY .7 -> (-40,-3.5);
        // translateY (1-.7)*25=7.5 -> (-40,4); mirrorX -> (40,4);
        // rotate90 -> (-4,40); + center -> (46,65).
        near(corner[0], 46.0, "combined x");
        near(corner[1], 65.0, "combined y");
    }

    #[test]
    fn collision_boxes_overlap_and_elastic_bounce() {
        let boxed = body_pixel_box(100.0, 200.0, 640.0, 30.0);
        assert_eq!(
            boxed,
            BodyRect {
                left: 300.0,
                top: 280.0,
                right: 540.0,
                bottom: 565.0
            }
        );
        let a = body_pixel_box(0.0, 0.0, 462.0, 0.0);
        let b = body_pixel_box(0.0, 0.0, 462.0, 40.0);
        assert_eq!(a.left, b.left);
        assert_eq!(a.right, b.right);
        assert_eq!(b.top - a.top, 40.0);
        assert_eq!(b.bottom - a.bottom, 40.0);

        let r = |left: f64, top: f64, right: f64, bottom: f64| BodyRect {
            left,
            top,
            right,
            bottom,
        };
        assert_eq!(
            overlap_push(&r(0.0, 0.0, 10.0, 10.0), &r(20.0, 0.0, 30.0, 10.0)),
            None
        );
        assert_eq!(
            overlap_push(&r(0.0, 0.0, 10.0, 10.0), &r(10.0, 0.0, 20.0, 10.0)),
            None
        );
        assert_eq!(
            overlap_push(&r(0.0, 0.0, 10.0, 10.0), &r(6.0, 2.0, 16.0, 12.0)),
            Some((-2.0, 0.0))
        );
        assert_eq!(
            overlap_push(&r(0.0, 0.0, 10.0, 10.0), &r(2.0, 8.0, 12.0, 18.0)),
            Some((0.0, -1.0))
        );
        assert_eq!(
            overlap_push(&r(0.0, 0.0, 10.0, 10.0), &r(0.0, 0.0, 10.0, 10.0)),
            Some((5.0, 0.0)),
            "ox==oy prefers X and equal centers take +1"
        );
        assert!(rects_overlap(
            &r(0.0, 0.0, 10.0, 10.0),
            &r(5.0, 5.0, 15.0, 15.0)
        ));
        assert!(!rects_overlap(
            &r(0.0, 0.0, 10.0, 10.0),
            &r(10.0, 0.0, 20.0, 10.0)
        ));
        assert!(rects_overlap(
            &r(0.0, 0.0, 100.0, 100.0),
            &r(10.0, 10.0, 20.0, 20.0)
        ));
        assert!(!rects_overlap(
            &r(0.0, 0.0, 10.0, 10.0),
            &r(20.0, 20.0, 30.0, 30.0)
        ));

        let pet = |x: f64, y: f64, vx: f64, vy: f64, size: f64| PetCollider { x, y, vx, vy, size };
        assert_eq!(
            collide_pet(
                &pet(0.0, 0.0, 100.0, 0.0, 462.0),
                &pet(0.0, 0.0, -100.0, 0.0, 462.0)
            ),
            None
        );
        assert_eq!(
            collide_pet(
                &pet(0.0, 0.0, -100.0, 0.0, 462.0),
                &pet(500.0, 0.0, 100.0, 0.0, 462.0)
            ),
            None
        );
        let fly = pet(0.0, 0.0, 200.0, 0.0, 462.0);
        let hit = pet(500.0, 0.0, 0.0, 0.0, 462.0);
        let out = collide_pet(&fly, &hit).unwrap();
        let momentum_before = fly.size * fly.size * fly.vx + hit.size * hit.size * hit.vx;
        let momentum_after = fly.size * fly.size * out.fvx + hit.size * hit.size * out.hvx;
        assert!((momentum_before - momentum_after).abs() < 1e-6);
        let equal = collide_pet(
            &pet(0.0, 0.0, 100.0, 0.0, 462.0),
            &pet(500.0, 0.0, 0.0, 0.0, 462.0),
        )
        .unwrap();
        assert!(equal.fvx >= 0.0 && equal.fvx < 5.0);
        assert!(equal.hvx > 95.0 && equal.hvx <= 100.0);
        let small_hit = collide_pet(
            &pet(0.0, 0.0, 200.0, 0.0, 640.0),
            &pet(500.0, 0.0, 0.0, 0.0, 320.0),
        )
        .unwrap();
        assert!(small_hit.hvx > 200.0);
        let tangential = collide_pet(
            &pet(0.0, 0.0, 200.0, 37.0, 462.0),
            &pet(500.0, 0.0, 0.0, -11.0, 462.0),
        )
        .unwrap();
        assert!((tangential.fvy - 37.0).abs() < 1e-9);
        assert!((tangential.hvy - -11.0).abs() < 1e-9);
        let impact = collide_pet(
            &pet(0.0, 0.0, 120.0, 0.0, 462.0),
            &pet(500.0, 0.0, 20.0, 0.0, 462.0),
        )
        .unwrap();
        assert!((impact.impact_speed - 100.0).abs() < 1e-9);
        let restitution = collide_pet(
            &pet(0.0, 0.0, 100.0, 0.0, 462.0),
            &pet(500.0, 0.0, -100.0, 0.0, 462.0),
        )
        .unwrap();
        let before = (100.0 - -100.0f64).abs();
        let after = (restitution.hvx - restitution.fvx).abs();
        assert!((after - PET_BOUNCE_E * before).abs() < 1e-6);
    }

    #[test]
    fn impact_anim_ready_checks_pool_enabled_current_and_speed() {
        let pool = vec!["impact1".to_owned()];
        assert!(impact_anim_ready(&pool, true, "idle1", 1200.0));
        assert!(impact_anim_ready(&pool, true, "idle1", 1700.0));
        assert!(!impact_anim_ready(&pool, true, "idle1", 1199.0));
        assert!(!impact_anim_ready(&pool, true, "idle1", 0.0));
        assert!(!impact_anim_ready(&pool, true, "impact1", 1500.0));
        assert!(!impact_anim_ready(&[], true, "idle1", 1500.0));
        assert!(!impact_anim_ready(&pool, false, "idle1", 1500.0));
    }
}
