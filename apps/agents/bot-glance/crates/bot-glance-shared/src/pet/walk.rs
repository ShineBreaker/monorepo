//! 自主走位：规划（选动作、算方向距离、判可达性）与按播放时间插值的驱动。
//!
//! 移植自 dsh-pet `client/pet/motion/move-action.ts`、`shared/motion.ts` 与 `motion/walk.ts`。
//! 所有随机数显式注入；帧驱动由原生 `tick` 调用 [`WalkDriver::step`]。

use super::config::{Facing, MovesConfig};
use super::flow::MoveOutcome;
use super::geometry::displays::rect_at_point;
use super::geometry::{PetMetrics, Rect, PET_REF_WIDTH};
use super::pickers::random_between;

/// 元数据未就绪时的兜底时长（秒）。
const FALLBACK_DURATION_SEC: f64 = 10.09;

/// 一次移动的几何参数（比例坐标）。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MovePlan {
    pub start_ratio: f64,
    pub start_y_ratio: f64,
    pub target_ratio: f64,
    pub total_ratio: f64,
}

/// 待执行的走位：几何比例 + 方向与首尾留白（秒）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PendingMove {
    pub plan: MovePlan,
    pub dir: i8,
    pub lead_sec: f64,
    pub tail_sec: f64,
}

/// 规划结果：要播的动作名与待执行走位。
#[derive(Clone, Debug, PartialEq)]
pub struct MoveAction {
    pub anim: String,
    pub pending: PendingMove,
}

/// [`plan_move_action`] 的输入。
#[derive(Clone, Debug, PartialEq)]
pub struct MoveActionInput {
    pub moves: MovesConfig,
    pub preferred_name: Option<String>,
    pub facing: Facing,
    pub size: f64,
    pub center: (f64, f64),
    pub viewport: (f64, f64),
    pub half_w: f64,
    pub side_allow: f64,
    /// 多显示器区域列表（局部于比例坐标原点）；None 时按单一 viewport 边界判断。
    pub areas: Option<Vec<Rect>>,
}

/// [`plan_move`] 的输入。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlanMoveInput {
    pub cx: f64,
    pub cy: f64,
    pub w: f64,
    pub h: f64,
    pub dir: i8,
    pub min_dist: f64,
    pub max_dist: f64,
    pub margin: f64,
    pub half_w: f64,
    pub side_allow: f64,
    pub areas: Option<Vec<Rect>>,
}

/// 走位结束提交的归一化中心。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WalkCommit {
    pub rx: f64,
    pub ry: f64,
}

/// 走位驱动的调用上下文（当帧几何与回调）。
pub struct WalkCtx<'a> {
    pub metrics: PetMetrics,
    pub viewport: (f64, f64),
    pub center: (f64, f64),
    pub facing: Facing,
    pub moves: &'a MovesConfig,
    pub is_flying: bool,
    pub areas: Option<Vec<Rect>>,
    pub on_play: &'a mut dyn FnMut(&str),
    pub on_commit: &'a mut dyn FnMut(WalkCommit),
}

/// 走位动作选择与可达性规划。
pub fn plan_move_action(
    input: MoveActionInput,
    rng: &mut dyn FnMut() -> f64,
) -> Option<MoveAction> {
    let actions = &input.moves.actions;
    if actions.is_empty() {
        return None;
    }
    let chosen = match &input.preferred_name {
        Some(name) => actions
            .iter()
            .find(|action| action.name == *name)
            .cloned()?,
        None => {
            let raw = (rng() * actions.len() as f64).floor();
            let index = if !raw.is_finite() || raw <= 0.0 {
                0
            } else if raw >= actions.len() as f64 {
                actions.len() - 1
            } else {
                raw as usize
            };
            actions[index].clone()
        }
    };
    let param = |key: &str| {
        chosen
            .params
            .get(key)
            .or_else(|| input.moves.default.get(key))
            .copied()
            .unwrap_or(0.0)
    };
    let dir = if input.facing == Facing::Right { 1 } else { -1 };
    let dist_scale = input.size / PET_REF_WIDTH;
    let plan = plan_move(
        PlanMoveInput {
            cx: input.center.0,
            cy: input.center.1,
            w: input.viewport.0,
            h: input.viewport.1,
            dir,
            min_dist: param("minDist") * dist_scale,
            max_dist: param("maxDist") * dist_scale,
            margin: param("margin"),
            half_w: input.half_w,
            side_allow: input.side_allow,
            areas: input.areas,
        },
        rng,
    )?;
    Some(MoveAction {
        anim: chosen.name,
        pending: PendingMove {
            plan,
            dir,
            lead_sec: param("leadSec"),
            tail_sec: param("tailSec"),
        },
    })
}

/// 计算一次移动的起点/终点比例坐标；目标越出边界（含边距）时返回 `None`。
pub fn plan_move(input: PlanMoveInput, rng: &mut dyn FnMut() -> f64) -> Option<MovePlan> {
    let side = input.side_allow;
    let distance = random_between(input.min_dist, input.max_dist, rng) as f64;
    let target = input.cx + f64::from(input.dir) * distance;
    if let Some(areas) = input.areas.as_deref().filter(|areas| !areas.is_empty()) {
        let body_half = input.half_w - side;
        rect_at_point(areas, target - body_half - input.margin, input.cy)?;
        rect_at_point(areas, target + body_half + input.margin, input.cy)?;
    } else {
        let left_bound = input.margin + input.half_w - side;
        let right_bound = input.w - input.margin - input.half_w + side;
        if target < left_bound || target > right_bound {
            return None;
        }
    }
    Some(MovePlan {
        start_ratio: input.cx / input.w,
        start_y_ratio: input.cy / input.h,
        target_ratio: target / input.w,
        total_ratio: (target - input.cx).abs() / input.w,
    })
}

#[derive(Clone, Debug)]
struct WalkRun {
    pending: PendingMove,
    duration: f64,
    travel_window: f64,
}

/// 走位驱动：同一时刻最多一条走位在跑；stop 之后可重新规划。
#[derive(Clone, Debug, Default)]
pub struct WalkDriver {
    pending: Option<PendingMove>,
    active: Option<WalkRun>,
    last_ratio: Option<(f64, f64)>,
}

impl WalkDriver {
    /// 新建空驱动。
    pub fn new() -> Self {
        Self::default()
    }

    /// 是否有排队的动作（等首帧就绪后开跑）。
    pub fn has_pending(&self) -> bool {
        self.pending.is_some()
    }

    /// 是否正在走位。
    pub fn is_active(&self) -> bool {
        self.active.is_some()
    }

    /// 最近一帧的归一化中心 `(rx, ry)`；未走过或 stop 后为 `None`。
    pub fn current_ratio(&self) -> Option<(f64, f64)> {
        self.last_ratio
    }

    /// 尝试发起一次走位：占用返回 Busy，无法移动返回 Unreachable，成功先记 pending 再调 on_play。
    pub fn try_move(
        &mut self,
        preferred: Option<&str>,
        ctx: &mut WalkCtx,
        rng: &mut dyn FnMut() -> f64,
    ) -> MoveOutcome {
        if self.active.is_some() || self.pending.is_some() || ctx.is_flying {
            return MoveOutcome::Busy;
        }
        let action = plan_move_action(
            MoveActionInput {
                moves: ctx.moves.clone(),
                preferred_name: preferred.map(str::to_owned),
                facing: ctx.facing,
                size: ctx.metrics.size,
                center: ctx.center,
                viewport: ctx.viewport,
                half_w: ctx.metrics.half_w,
                side_allow: ctx.metrics.side_allow,
                areas: ctx.areas.clone(),
            },
            rng,
        );
        let Some(action) = action else {
            return MoveOutcome::Unreachable;
        };
        let anim = action.anim.clone();
        self.pending = Some(action.pending);
        (ctx.on_play)(&anim);
        MoveOutcome::Ok(anim)
    }

    /// 首帧就绪后开跑；没有 pending 或已在跑直接返回。
    pub fn start(&mut self, duration_secs: Option<f64>, _ctx: &mut WalkCtx) {
        if self.active.is_some() {
            return;
        }
        let Some(pending) = self.pending.take() else {
            return;
        };
        let duration = duration_secs
            .filter(|duration| duration.is_finite() && *duration > 0.0)
            .unwrap_or(FALLBACK_DURATION_SEC);
        let travel_window = (duration - pending.lead_sec - pending.tail_sec).max(0.1);
        self.active = Some(WalkRun {
            pending,
            duration,
            travel_window,
        });
        self.last_ratio = None;
    }

    /// 按播放时间推进一帧；到位时清空活动并返回提交的归一化中心。
    pub fn step(&mut self, position_secs: f64, ctx: &mut WalkCtx) -> Option<WalkCommit> {
        let run = self.active.as_ref()?;
        let t = if position_secs.is_nan() {
            0.0
        } else {
            position_secs
        };
        let pending = run.pending;
        let ratio_x = if t <= pending.lead_sec {
            pending.plan.start_ratio
        } else if t >= run.duration - pending.tail_sec {
            pending.plan.target_ratio
        } else {
            pending.plan.start_ratio
                + (pending.plan.target_ratio - pending.plan.start_ratio)
                    * ((t - pending.lead_sec) / run.travel_window)
        };
        let ratio_y = pending.plan.start_y_ratio;
        self.last_ratio = Some((ratio_x, ratio_y));
        if t < run.duration - pending.tail_sec {
            return None;
        }
        self.active = None;
        self.last_ratio = Some((pending.plan.target_ratio, pending.plan.start_y_ratio));
        let commit = WalkCommit {
            rx: pending.plan.target_ratio,
            ry: pending.plan.start_y_ratio,
        };
        (ctx.on_commit)(commit);
        Some(commit)
    }

    /// 停走：作废 pending、清空活动与当前位置。
    pub fn stop(&mut self) {
        self.pending = None;
        self.active = None;
        self.last_ratio = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pet::config::MoveSpec;
    use crate::pet::geometry::derive_pet_metrics;
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::rc::Rc;

    fn moves() -> MovesConfig {
        let default = BTreeMap::from([
            ("minDist".to_owned(), 80.0),
            ("maxDist".to_owned(), 120.0),
            ("margin".to_owned(), 16.0),
            ("leadSec".to_owned(), 0.2),
            ("tailSec".to_owned(), 0.3),
        ]);
        let actions = vec![
            MoveSpec {
                name: "walk1".to_owned(),
                params: BTreeMap::new(),
            },
            MoveSpec {
                name: "walk2".to_owned(),
                params: BTreeMap::from([("maxDist".to_owned(), 200.0)]),
            },
            MoveSpec {
                name: "walk3".to_owned(),
                params: BTreeMap::from([
                    ("minDist".to_owned(), 40.0),
                    ("maxDist".to_owned(), 60.0),
                    ("margin".to_owned(), 12.0),
                    ("leadSec".to_owned(), 0.5),
                    ("tailSec".to_owned(), 0.75),
                ]),
            },
        ];
        MovesConfig { default, actions }
    }

    fn action_input() -> MoveActionInput {
        MoveActionInput {
            moves: moves(),
            preferred_name: None,
            facing: Facing::Right,
            size: PET_REF_WIDTH,
            center: (640.0, 400.0),
            viewport: (1280.0, 800.0),
            half_w: 130.0,
            side_allow: 20.0,
            areas: None,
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

    #[test]
    fn plan_move_action_handles_empty_missing_name_params_and_direction() {
        let empty = MoveActionInput {
            moves: MovesConfig {
                default: BTreeMap::new(),
                actions: Vec::new(),
            },
            ..action_input()
        };
        let mut rng = rng_values(&[0.0]);
        assert!(plan_move_action(empty, &mut rng).is_none());

        let input = MoveActionInput {
            preferred_name: Some("nope".to_owned()),
            ..action_input()
        };
        let mut rng = rng_values(&[0.0]);
        assert!(plan_move_action(input, &mut rng).is_none());

        let input = MoveActionInput {
            preferred_name: Some("walk2".to_owned()),
            ..action_input()
        };
        let mut rng = rng_values(&[0.0]);
        let action = plan_move_action(input, &mut rng).unwrap();
        assert_eq!(action.anim, "walk2");
        assert!(action.pending.plan.total_ratio <= 200.0 / 1280.0 + 1e-9);

        // 动作 params 覆盖 min/max/lead/tail/margin（不是只覆盖 maxDist）
        let input = MoveActionInput {
            preferred_name: Some("walk3".to_owned()),
            ..action_input()
        };
        let mut rng = rng_values(&[0.0]);
        let action = plan_move_action(input, &mut rng).unwrap();
        assert_eq!(action.anim, "walk3");
        assert_eq!(action.pending.lead_sec, 0.5);
        assert_eq!(action.pending.tail_sec, 0.75);
        assert!(action.pending.plan.total_ratio >= 40.0 / 1280.0 - 1e-9);
        assert!(action.pending.plan.total_ratio <= 60.0 / 1280.0 + 1e-9);
        // margin=12 覆盖默认 16：x=1097 + 59 = 1156 在 margin=12 内可走（rightBound=1158），
        // 若沿用默认 margin=16（rightBound=1154）则应越界返回 None。
        let near_margin = MoveActionInput {
            preferred_name: Some("walk3".to_owned()),
            center: (1097.0, 400.0),
            ..action_input()
        };
        let mut rng = rng_values(&[0.99]);
        let action = plan_move_action(near_margin, &mut rng).unwrap();
        assert_eq!(action.pending.plan.target_ratio, 1156.0 / 1280.0);

        let mut rng = rng_values(&[0.0, 0.0]);
        let right = plan_move_action(
            MoveActionInput {
                preferred_name: Some("walk1".to_owned()),
                ..action_input()
            },
            &mut rng,
        )
        .unwrap();
        let mut rng = rng_values(&[0.0, 0.0]);
        let left = plan_move_action(
            MoveActionInput {
                preferred_name: Some("walk1".to_owned()),
                facing: Facing::Left,
                ..action_input()
            },
            &mut rng,
        )
        .unwrap();
        assert_eq!(right.pending.dir, 1);
        assert_eq!(left.pending.dir, -1);
        assert!(left.pending.plan.target_ratio < right.pending.plan.target_ratio);
        assert_eq!(right.pending.lead_sec, 0.2);
        assert_eq!(right.pending.tail_sec, 0.3);

        let mut rng = rng_values(&[0.0, 0.0]);
        let normal = plan_move_action(
            MoveActionInput {
                preferred_name: Some("walk1".to_owned()),
                ..action_input()
            },
            &mut rng,
        )
        .unwrap();
        let mut rng = rng_values(&[0.0, 0.0]);
        let big = plan_move_action(
            MoveActionInput {
                preferred_name: Some("walk1".to_owned()),
                size: PET_REF_WIDTH * 2.0,
                ..action_input()
            },
            &mut rng,
        )
        .unwrap();
        assert!(big.pending.plan.total_ratio > normal.pending.plan.total_ratio);

        let near_edge = MoveActionInput {
            preferred_name: Some("walk1".to_owned()),
            center: (1280.0 - 130.0 - 18.0, 400.0),
            ..action_input()
        };
        let mut rng = rng_values(&[0.0, 0.0]);
        assert!(plan_move_action(near_edge, &mut rng).is_none());

        // 未指定 preferred 时随机选动作消耗一次随机数（3 个动作，0.5 → index 1）
        let mut rng = rng_values(&[0.5, 0.0]);
        let picked = plan_move_action(action_input(), &mut rng).unwrap();
        assert_eq!(picked.anim, "walk2");
    }

    #[test]
    fn plan_move_area_checks_both_body_edges_and_supports_riding_a_seam() {
        let input = PlanMoveInput {
            cx: 640.0,
            cy: 400.0,
            w: 1280.0,
            h: 800.0,
            dir: 1,
            min_dist: 100.0,
            max_dist: 100.0,
            margin: 10.0,
            half_w: 150.0,
            side_allow: 50.0,
            areas: Some(vec![Rect {
                x: 0.0,
                y: 0.0,
                width: 1280.0,
                height: 800.0,
            }]),
        };
        let mut rng = rng_values(&[0.0]);
        let plan = plan_move(input.clone(), &mut rng).unwrap();
        assert_eq!(plan.target_ratio, 740.0 / 1280.0);
        assert_eq!(plan.start_ratio, 0.5);
        assert_eq!(plan.start_y_ratio, 0.5);
        assert!((plan.total_ratio - 100.0 / 1280.0).abs() < 1e-9);

        // 两个判定点都用 cy：而 bodyHalf = halfW - sideAllow
        let seam = PlanMoveInput {
            cx: 2550.0,
            cy: 700.0,
            w: 4000.0,
            h: 1400.0,
            dir: 1,
            min_dist: 20.0,
            max_dist: 20.0,
            margin: 0.0,
            half_w: 100.0,
            side_allow: 100.0,
            areas: Some(vec![
                Rect {
                    x: 0.0,
                    y: 0.0,
                    width: 2560.0,
                    height: 1392.0,
                },
                Rect {
                    x: 2560.0,
                    y: -532.0,
                    width: 1235.0,
                    height: 2147.0,
                },
            ]),
        };
        let mut rng = rng_values(&[0.0]);
        assert!(plan_move(seam, &mut rng).is_some());

        // 空洞：点落在屏外
        let hole = PlanMoveInput {
            cx: 200.0,
            cy: 400.0,
            w: 2560.0,
            h: 1392.0,
            dir: 1,
            min_dist: 0.0,
            max_dist: 0.0,
            margin: 0.0,
            half_w: 100.0,
            side_allow: 0.0,
            areas: Some(vec![Rect {
                x: 300.0,
                y: 0.0,
                width: 500.0,
                height: 500.0,
            }]),
        };
        let mut rng = rng_values(&[0.0]);
        assert!(plan_move(hole, &mut rng).is_none());

        // 单矩形边界含端点（rightBound = 1280 - 20 - 130 = 1130）
        let at_bound = PlanMoveInput {
            cx: 640.0,
            cy: 400.0,
            w: 1280.0,
            h: 800.0,
            dir: 1,
            min_dist: 490.0,
            max_dist: 490.0,
            margin: 20.0,
            half_w: 130.0,
            side_allow: 0.0,
            areas: None,
        };
        let mut rng = rng_values(&[0.0]);
        assert!(plan_move(at_bound.clone(), &mut rng).is_some());
        let mut rng = rng_values(&[0.0]);
        assert!(plan_move(
            PlanMoveInput {
                min_dist: 491.0,
                max_dist: 491.0,
                ..at_bound
            },
            &mut rng
        )
        .is_none());
    }

    fn walk_ctx<'a>(
        metrics: PetMetrics,
        moves: &'a MovesConfig,
        on_play: &'a mut dyn FnMut(&str),
        on_commit: &'a mut dyn FnMut(WalkCommit),
    ) -> WalkCtx<'a> {
        WalkCtx {
            metrics,
            viewport: (1000.0, 500.0),
            center: (500.0, 250.0),
            facing: Facing::Right,
            moves,
            is_flying: false,
            areas: None,
            on_play,
            on_commit,
        }
    }

    #[test]
    fn walk_driver_try_move_busy_unreachable_and_success() {
        let metrics = derive_pet_metrics(200.0);
        let moves = moves();
        let played = RefCell::new(Vec::<String>::new());
        let commits = RefCell::new(Vec::<WalkCommit>::new());
        let mut on_play = |anim: &str| played.borrow_mut().push(anim.to_owned());
        let mut on_commit = |commit: WalkCommit| commits.borrow_mut().push(commit);
        let mut rng = rng_values(&[0.0, 0.0]);
        let mut driver = WalkDriver::new();
        {
            let mut ctx = walk_ctx(metrics, &moves, &mut on_play, &mut on_commit);
            assert_eq!(
                driver.try_move(Some("walk1"), &mut ctx, &mut rng),
                MoveOutcome::Ok("walk1".to_owned())
            );
            assert!(driver.has_pending());
            assert_eq!(played.borrow().as_slice(), ["walk1"]);
            assert_eq!(driver.try_move(None, &mut ctx, &mut rng), MoveOutcome::Busy);
        }
        let empty_moves = MovesConfig {
            default: moves.default.clone(),
            actions: Vec::new(),
        };
        let played = RefCell::new(Vec::<String>::new());
        let commits = RefCell::new(Vec::<WalkCommit>::new());
        let mut on_play = |anim: &str| played.borrow_mut().push(anim.to_owned());
        let mut on_commit = |commit: WalkCommit| commits.borrow_mut().push(commit);
        let mut driver = WalkDriver::new();
        {
            let mut ctx = walk_ctx(metrics, &empty_moves, &mut on_play, &mut on_commit);
            let mut rng = rng_values(&[0.0]);
            assert_eq!(
                driver.try_move(None, &mut ctx, &mut rng),
                MoveOutcome::Unreachable
            );
            assert!(!driver.has_pending());
        }
        // 飞行中视为占用
        let mut driver = WalkDriver::new();
        let played = RefCell::new(Vec::<String>::new());
        let commits = RefCell::new(Vec::<WalkCommit>::new());
        let mut on_play = |anim: &str| played.borrow_mut().push(anim.to_owned());
        let mut on_commit = |commit: WalkCommit| commits.borrow_mut().push(commit);
        let mut ctx = WalkCtx {
            metrics,
            viewport: (1000.0, 500.0),
            center: (500.0, 250.0),
            facing: Facing::Right,
            moves: &moves,
            is_flying: true,
            areas: None,
            on_play: &mut on_play,
            on_commit: &mut on_commit,
        };
        let mut rng = rng_values(&[0.0]);
        assert_eq!(driver.try_move(None, &mut ctx, &mut rng), MoveOutcome::Busy);
    }

    #[test]
    fn walk_driver_interpolates_lead_travel_tail_and_commits_target() {
        let metrics = derive_pet_metrics(462.0);
        let moves = moves();
        let played = RefCell::new(Vec::<String>::new());
        let commits = RefCell::new(Vec::<WalkCommit>::new());
        let mut on_play = |anim: &str| played.borrow_mut().push(anim.to_owned());
        let mut on_commit = |commit: WalkCommit| commits.borrow_mut().push(commit);
        let mut rng = rng_values(&[0.0, 0.5]);
        let mut driver = WalkDriver::new();
        {
            let mut ctx = walk_ctx(metrics, &moves, &mut on_play, &mut on_commit);
            let outcome = driver.try_move(Some("walk1"), &mut ctx, &mut rng);
            assert!(matches!(outcome, MoveOutcome::Ok(_)));
            let start_ratio = if let Some(pending) = driver.pending.as_ref() {
                pending.plan.start_ratio
            } else {
                panic!("pending");
            };
            assert_eq!(start_ratio, 0.5);
            // 视频时长 10，lead 0.2 tail 0.3 travelWindow 9.5
            driver.start(Some(10.0), &mut ctx);
            assert!(driver.is_active());
            assert_eq!(driver.step(0.1, &mut ctx), None);
            let ratio = driver.current_ratio().unwrap();
            assert!((ratio.0 - 0.5).abs() < 1e-9);
            assert!((ratio.1 - 0.5).abs() < 1e-9);

            assert_eq!(driver.step(5.0, &mut ctx), None);
            let ratio = driver.current_ratio().unwrap();
            let expected = 0.5 + (0.5 + 80.0 / 1000.0 - 0.5) * ((5.0 - 0.2) / 9.5);
            assert!(
                (ratio.0 - expected).abs() < 1e-9,
                "{} vs {}",
                ratio.0,
                expected
            );
            assert!((ratio.1 - 0.5).abs() < 1e-9);

            let commit = driver.step(9.7, &mut ctx).unwrap();
            assert!((commit.rx - (0.5 + 80.0 / 1000.0)).abs() < 1e-9);
            assert_eq!(commit.ry, 0.5);
            assert!(!driver.is_active());
            assert_eq!(commits.borrow().len(), 1);
        }
        // stop 之后无活动、无 pending、无比例
        driver.stop();
        assert!(!driver.has_pending());
        assert!(!driver.is_active());
        assert_eq!(driver.current_ratio(), None);
    }

    #[test]
    fn walk_driver_negative_distance_fallback_duration_and_short_window() {
        let metrics = derive_pet_metrics(200.0);
        let mut moves = moves();
        moves.default.insert("minDist".to_owned(), -120.0);
        moves.default.insert("maxDist".to_owned(), -80.0);
        let played = RefCell::new(Vec::<String>::new());
        let commits = RefCell::new(Vec::<WalkCommit>::new());
        let mut on_play = |anim: &str| played.borrow_mut().push(anim.to_owned());
        let mut on_commit = |commit: WalkCommit| commits.borrow_mut().push(commit);
        let mut driver = WalkDriver::new();
        let mut rng = rng_values(&[0.5, 0.0]);
        {
            let mut ctx = walk_ctx(metrics, &moves, &mut on_play, &mut on_commit);
            assert!(matches!(
                driver.try_move(Some("walk1"), &mut ctx, &mut rng),
                MoveOutcome::Ok(_)
            ));
            // 时长非法走兜底 10.09：收脚阈值 = 10.09 - 0.3 = 9.79
            driver.start(None, &mut ctx);
            assert_eq!(driver.step(5.0, &mut ctx), None);
            let ratio = driver.current_ratio().unwrap();
            assert!(ratio.0 < 0.5, "负距离应往左走：{}", ratio.0);
            assert_eq!(driver.step(9.7, &mut ctx), None);
            let commit = driver.step(9.8, &mut ctx).unwrap();
            assert!(commit.rx < 0.5);
            assert_eq!(commit.ry, 0.5);
            assert_eq!(commits.borrow().len(), 1);
        }

        // travelWindow 下限 0.1：duration=0.6 / lead=0.2 / tail=0.3 时窗口不压成负数
        let played = RefCell::new(Vec::<String>::new());
        let commits = RefCell::new(Vec::<WalkCommit>::new());
        let mut on_play = |anim: &str| played.borrow_mut().push(anim.to_owned());
        let mut on_commit = |commit: WalkCommit| commits.borrow_mut().push(commit);
        let mut driver = WalkDriver::new();
        let mut rng = rng_values(&[0.5, 0.0]);
        {
            let mut ctx = walk_ctx(metrics, &moves, &mut on_play, &mut on_commit);
            driver.try_move(Some("walk1"), &mut ctx, &mut rng);
            driver.start(Some(0.6), &mut ctx);
            assert_eq!(driver.step(0.1, &mut ctx), None);
            let start = driver.current_ratio().unwrap();
            assert_eq!(driver.step(0.25, &mut ctx), None);
            let mid = driver.current_ratio().unwrap();
            assert!(mid.0.is_finite());
            assert!(
                (mid.0 - start.0).abs() > 1e-9 && mid.0 < start.0,
                "负距离应已向左移动：mid={} start={}",
                mid.0,
                start.0
            );
            let commit = driver.step(0.3, &mut ctx).unwrap();
            assert!(commit.rx.is_finite());
        }

        // 没有 pending：start 不开跑
        let played = RefCell::new(Vec::<String>::new());
        let commits = RefCell::new(Vec::<WalkCommit>::new());
        let mut on_play = |anim: &str| played.borrow_mut().push(anim.to_owned());
        let mut on_commit = |commit: WalkCommit| commits.borrow_mut().push(commit);
        let mut driver = WalkDriver::new();
        let mut ctx = walk_ctx(metrics, &moves, &mut on_play, &mut on_commit);
        driver.start(Some(10.0), &mut ctx);
        assert!(!driver.is_active());
        assert_eq!(driver.step(5.0, &mut ctx), None);
    }

    #[test]
    fn stop_clears_pending_from_try_move_and_allows_a_new_move() {
        let metrics = derive_pet_metrics(200.0);
        let moves = moves();
        let played = RefCell::new(Vec::<String>::new());
        let commits = RefCell::new(Vec::<WalkCommit>::new());
        let mut on_play = |anim: &str| played.borrow_mut().push(anim.to_owned());
        let mut on_commit = |commit: WalkCommit| commits.borrow_mut().push(commit);
        let mut driver = WalkDriver::new();
        let mut rng = rng_values(&[0.0, 0.0, 0.0, 0.0]);
        {
            let mut ctx = walk_ctx(metrics, &moves, &mut on_play, &mut on_commit);
            assert!(matches!(
                driver.try_move(Some("walk1"), &mut ctx, &mut rng),
                MoveOutcome::Ok(_)
            ));
            assert!(driver.has_pending());
            // 回退/失败路径会 stop()：清 pending 后下一次 try_move 不应再拿到 Busy
            driver.stop();
            assert!(!driver.has_pending());
            assert!(!driver.is_active());
            assert_eq!(driver.current_ratio(), None);
            assert!(matches!(
                driver.try_move(Some("walk1"), &mut ctx, &mut rng),
                MoveOutcome::Ok(_)
            ));
            assert!(driver.has_pending());
        }
    }

    #[test]
    fn walk_state_is_send_free_but_callbacks_can_be_shared_in_tests() {
        // 走位提交回调的典型用法：收集最后一次 commit。
        let metrics = derive_pet_metrics(200.0);
        let moves = moves();
        let commits = Rc::new(RefCell::new(Vec::<WalkCommit>::new()));
        let played = Rc::new(RefCell::new(Vec::<String>::new()));
        let mut driver = WalkDriver::new();
        let mut rng = rng_values(&[0.5, 0.0]);
        {
            let commits_handle = Rc::clone(&commits);
            let played_handle = Rc::clone(&played);
            let mut ctx = WalkCtx {
                metrics,
                viewport: (1000.0, 500.0),
                center: (500.0, 250.0),
                facing: Facing::Right,
                moves: &moves,
                is_flying: false,
                areas: None,
                on_play: &mut |anim: &str| played_handle.borrow_mut().push(anim.to_owned()),
                on_commit: &mut |commit: WalkCommit| commits_handle.borrow_mut().push(commit),
            };
            driver.try_move(Some("walk1"), &mut ctx, &mut rng);
            driver.start(Some(10.0), &mut ctx);
            let mut stepped = 0;
            while driver.step(stepped as f64, &mut ctx).is_none() {
                stepped += 1;
                assert!(stepped < 100, "walk should finish");
            }
        }
        assert_eq!(played.borrow().as_slice(), ["walk1"]);
        assert_eq!(commits.borrow().len(), 1);
    }

    #[test]
    fn plan_move_with_monitor_areas_allows_seams_and_rejects_holes() {
        let touching = vec![
            Rect {
                x: 0.0,
                y: 0.0,
                width: 800.0,
                height: 600.0,
            },
            Rect {
                x: 800.0,
                y: 0.0,
                width: 800.0,
                height: 600.0,
            },
        ];
        let cross = plan_move(
            PlanMoveInput {
                cx: 700.0,
                cy: 300.0,
                w: 1600.0,
                h: 600.0,
                dir: 1,
                min_dist: 200.0,
                max_dist: 200.0,
                margin: 10.0,
                half_w: 100.0,
                side_allow: 0.0,
                areas: Some(touching),
            },
            &mut || 0.0,
        )
        .expect("seamless adjacent monitors allow crossing");
        assert!((cross.target_ratio - 900.0 / 1600.0).abs() < 1e-9);

        let holed = vec![
            Rect {
                x: 0.0,
                y: 0.0,
                width: 800.0,
                height: 600.0,
            },
            Rect {
                x: 1400.0,
                y: 0.0,
                width: 800.0,
                height: 600.0,
            },
        ];
        let into_hole = plan_move(
            PlanMoveInput {
                cx: 700.0,
                cy: 300.0,
                w: 2200.0,
                h: 600.0,
                dir: 1,
                min_dist: 500.0,
                max_dist: 500.0,
                margin: 0.0,
                half_w: 100.0,
                side_allow: 0.0,
                areas: Some(holed),
            },
            &mut || 0.0,
        );
        assert!(
            into_hole.is_none(),
            "walk target inside a monitor hole is rejected"
        );
    }
}
