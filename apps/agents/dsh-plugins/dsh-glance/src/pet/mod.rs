//! 原生桌宠：layer-shell 透明窗口、多实例 `PetWorld`/`PetInstance`、配置驱动尺寸与落位、
//! 随机动画链、点击回应与睡觉状态机（M9.2）。
//!
//! 每个实例独立持有 `PetPlayer` 与动画/睡眠/走位状态；所有窗口共享一个 12ms 主循环定时器。
//! 没有任何可用实例时 `PetWorld::try_start` 返回 `None`，由 `main.rs` 回退到 M6 悬浮徽章。

pub mod assets;
pub mod config;
pub mod flow;
pub mod geometry;
pub mod pickers;
pub mod player;
pub mod sleep;
pub mod walk;
#[cfg(feature = "blur-fallback")]
mod wayland_input;

use self::config::{Animations, EntryConfig, Facing, PetInstanceConfig, PetRoots, PositionSpec};
use self::flow::{
    AnimationFlow, ClickDispatch, FlowPort, MoveOutcome, SquashPort, WorkStatusSnapshot,
};
use self::geometry::{HitRect, PetMetrics, Rect};
use self::player::{EndMode, PetPlayer};
use self::sleep::{SleepMachine, SleepPhase, SleepState};
use self::walk::{WalkCommit, WalkCtx, WalkDriver};
use crate::config::Config;
use gtk4::prelude::*;
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

/// 合成器里认出桌宠窗口的名字；niri 的 layer 规则可按它匹配。
const NAMESPACE: &str = "dsh-glance-pet";

/// 主线程取帧的轮询间隔（约 60–83Hz，足够 24fps 动画）。
const FRAME_POLL_INTERVAL: Duration = Duration::from_millis(12);

/// 点击挤压时长（ms）与默认挤压幅度（与 physics 的 SQ_DURATION_MS / SQ_SQUASH 一致）。
const SQUASH_DURATION: Duration = Duration::from_millis(220);
const SQUASH_FACTOR: f64 = 0.55;

/// 窗口层透明；桌宠自己带 alpha 通道。
const PET_STYLE: &str = "window.dsh-pet-window { background-color: transparent; }";

/// dsh-pet 的角色命中框（640×360 画布像素）。
const CANVAS_HIT_BOX: (i32, i32, i32, i32) = (200, 50, 440, 335);
const HIT_BOX_WIDTH: i32 = CANVAS_HIT_BOX.2 - CANVAS_HIT_BOX.0;
const HIT_BOX_HEIGHT: i32 = CANVAS_HIT_BOX.3 - CANVAS_HIT_BOX.1;

/// 一个通过 display 过滤与 idle 素材校验的实例配置。
struct InstanceSpec {
    config: PetInstanceConfig,
    available: Vec<(String, PathBuf)>,
}

/// 过滤可见实例并解析各自条目下可用的 idle 动画；无可用 idle 的实例跳过并记 warn。
fn resolve_instance_specs(
    flattened: Vec<PetInstanceConfig>,
    roots: &PetRoots,
) -> Vec<InstanceSpec> {
    let mut specs = Vec::new();
    for cfg in flattened {
        if !cfg.display.is_desktop_visible() {
            log::info!(
                "pet[{}]: display {:?} is not visible on desktop; skipping",
                cfg.id,
                cfg.display
            );
            continue;
        }
        let available: Vec<(String, PathBuf)> = cfg
            .entry
            .animations
            .idle
            .iter()
            .filter_map(|name| {
                assets::resolve_animation_path(roots, &cfg.asset_root, name)
                    .map(|path| (name.clone(), path))
            })
            .collect();
        if available.is_empty() {
            log::warn!(
                "pet[{}]: no usable idle animation under asset root {:?}; skipping instance",
                cfg.id,
                cfg.asset_root
            );
            continue;
        }
        if let Some(declared_first) = cfg.entry.animations.idle.first() {
            if declared_first != &available[0].0 {
                log::warn!(
                    "pet[{}]: idle animation {declared_first:?} is missing; using {:?}",
                    cfg.id,
                    available[0].0
                );
            }
        }
        specs.push(InstanceSpec {
            config: cfg,
            available,
        });
    }
    specs
}

/// 实例窗口布局（M9.2 无气泡边距；M9.4 引入 `inset` 与 `body_offset`）。
#[derive(Clone, Debug, PartialEq)]
pub struct PetLayout {
    pub size: f64,
    pub body_size: (f64, f64),
    pub window_size: (f64, f64),
    pub inset: (f64, f64),
    pub body_offset: (f64, f64),
    pub window_pos: (i32, i32),
    pub body_box: (f64, f64),
    /// 相对窗口原点的命中区（含 `body_offset`）。
    pub hit_rect: HitRect,
}

#[derive(Clone, Debug)]
struct AnimState {
    current_anim: String,
    once: bool,
    seq: u64,
    facing: Facing,
}

struct PlayerSlot {
    /// 当前已加载（或最近一次尝试加载）的 `(anim, once, seq)`。
    key: Option<(String, bool, u64)>,
    player: Option<PetPlayer>,
    front_ready_notified: bool,
}

/// 每个实例的 [`FlowPort`] 适配器：只借用本实例中与 flow 无关的字段与状态，避免 RefCell 冲突。
struct PetPort<'a> {
    id: &'a str,
    entry: &'a EntryConfig,
    metrics: PetMetrics,
    viewport: (f64, f64),
    fixed_enabled: bool,
    frozen: bool,
    work_status: Option<WorkStatusSnapshot>,
    anim: &'a mut AnimState,
    sleep: &'a RefCell<SleepMachine>,
    walk: &'a mut WalkDriver,
    box_pos: (f64, f64),
    is_flying: bool,
    pending_squash: &'a Cell<bool>,
    rng_state: &'a Cell<u64>,
    last_whisper: &'a RefCell<Option<String>>,
}

impl FlowPort for PetPort<'_> {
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
        &self.entry.animations
    }

    fn weights(&self) -> &config::Weights {
        &self.entry.animation_weights
    }

    fn fixed_enabled(&self) -> bool {
        self.fixed_enabled
    }

    fn work_status(&self) -> Option<&WorkStatusSnapshot> {
        self.work_status.as_ref()
    }

    fn current_anim(&self) -> &str {
        &self.anim.current_anim
    }

    fn facing(&self) -> Facing {
        self.anim.facing
    }

    fn set_facing(&mut self, facing: Facing) {
        self.anim.facing = facing;
    }

    fn set_anim(&mut self, name: &str) {
        self.anim.current_anim = name.to_owned();
    }

    fn set_once(&mut self, once: bool) {
        self.anim.once = once;
    }

    fn bump_seq(&mut self) {
        self.anim.seq = self.anim.seq.wrapping_add(1);
    }

    fn stop_motion(&mut self) {
        self.walk.stop();
    }

    fn try_walk(&mut self) -> MoveOutcome {
        let center = (
            self.box_pos.0 + self.metrics.half_w,
            self.box_pos.1 + self.metrics.half_h,
        );
        let facing = self.anim.facing;
        let mut played: Option<String> = None;
        let mut committed: Option<WalkCommit> = None;
        let outcome = {
            let mut ctx = WalkCtx {
                metrics: self.metrics,
                viewport: self.viewport,
                center,
                facing,
                moves: &self.entry.animations.moves,
                is_flying: self.is_flying,
                on_play: &mut |name: &str| played = Some(name.to_owned()),
                on_commit: &mut |commit: WalkCommit| committed = Some(commit),
            };
            let mut rng = || next_random(self.rng_state);
            self.walk.try_move(None, &mut ctx, &mut rng)
        };
        let _ = committed;
        if let Some(name) = played {
            // walk.try_move 的 deps.play = setOnce(true)+setAnim；不 bumpSeq（由调用方补）。
            self.anim.once = true;
            self.anim.current_anim = name;
        }
        outcome
    }

    fn show_whisper(
        &mut self,
        text: &str,
        image: Option<&str>,
        url: Option<&str>,
        duration_ms: Option<u64>,
    ) {
        *self.last_whisper.borrow_mut() = Some(text.to_owned());
        log::info!(
            "pet[{}]: whisper {:?} (image={:?}, url={:?}, duration={duration_ms:?})",
            self.id,
            truncate_text(text),
            image,
            url
        );
    }

    fn hide_work(&mut self) {
        // M9.2 还没有工作状态气泡；M9.4 接气泡后在这里收起。
    }

    fn log(&self, message: &str) {
        log::info!("pet[{}]: {message}", self.id);
    }

    fn report(&mut self, message: &str) {
        log::debug!("pet[{}]: report {message}", self.id);
    }
}

impl SquashPort for PetPort<'_> {
    fn mark_squash(&mut self) {
        self.pending_squash.set(true);
    }
}

/// 原生桌宠实例。
pub struct PetInstance {
    config: PetInstanceConfig,
    roots: PetRoots,
    screen: (i32, i32),
    layer_name: &'static str,
    window: gtk4::Window,
    fixed: gtk4::Fixed,
    picture: gtk4::Picture,
    available_idles: Vec<String>,
    anim: RefCell<AnimState>,
    sleep: RefCell<SleepMachine>,
    flow: RefCell<AnimationFlow>,
    walk: RefCell<WalkDriver>,
    layout: RefCell<PetLayout>,
    player: RefCell<PlayerSlot>,
    work_status: RefCell<Option<WorkStatusSnapshot>>,
    frozen: Cell<bool>,
    pending_squash: Cell<bool>,
    squash_started: RefCell<Option<Instant>>,
    squash_count: Cell<u64>,
    squash_visual: Cell<bool>,
    last_whisper: RefCell<Option<String>>,
    rng_state: Cell<u64>,
    walk_clock: Cell<Option<Instant>>,
    input_region_applied: Rc<Cell<bool>>,
    applied_region: Cell<Option<(i32, i32, i32, i32)>>,
    crop_mode: Rc<Cell<bool>>,
}

impl PetInstance {
    fn new(
        config: PetInstanceConfig,
        roots: PetRoots,
        screen: (i32, i32),
        layer: Layer,
        layer_name: &'static str,
        initial: InitialInstance,
    ) -> Self {
        let InitialInstance {
            available_idles,
            initial_anim,
            initial_player,
            layout,
            rng_seed,
        } = initial;
        let window = gtk4::Window::new();
        window.set_title(Some("dsh-glance pet"));
        window.set_default_size(
            layout.window_size.0.round() as i32,
            layout.window_size.1.round() as i32,
        );
        window.set_decorated(false);
        window.set_resizable(false);
        window.add_css_class("dsh-pet-window");
        window.init_layer_shell();
        window.set_layer(layer);
        window.set_namespace(Some(NAMESPACE));
        window.set_anchor(Edge::Left, true);
        window.set_anchor(Edge::Top, true);
        window.set_keyboard_mode(KeyboardMode::None);
        window.set_exclusive_zone(0);
        window.set_margin(Edge::Left, layout.window_pos.0);
        window.set_margin(Edge::Top, layout.window_pos.1);

        let fixed = gtk4::Fixed::new();
        fixed.set_hexpand(true);
        fixed.set_vexpand(true);
        let picture = gtk4::Picture::new();
        picture.set_content_fit(gtk4::ContentFit::Contain);
        picture.set_can_shrink(true);
        picture.set_hexpand(true);
        picture.set_vexpand(true);
        picture.set_size_request(
            layout.window_size.0.round() as i32,
            layout.window_size.1.round() as i32,
        );
        fixed.put(&picture, layout.body_offset.0, layout.body_offset.1);
        window.set_child(Some(&fixed));

        let initial_anim_name = initial_anim.clone();
        let input_region_applied = Rc::new(Cell::new(false));
        let crop_mode = Rc::new(Cell::new(false));
        Self {
            config,
            roots,
            screen,
            layer_name,
            window,
            fixed,
            picture,
            available_idles,
            anim: RefCell::new(AnimState {
                current_anim: initial_anim_name,
                once: true,
                seq: 0,
                facing: Facing::Left,
            }),
            sleep: RefCell::new(SleepMachine::new()),
            flow: RefCell::new(AnimationFlow::new()),
            walk: RefCell::new(WalkDriver::new()),
            layout: RefCell::new(layout),
            player: RefCell::new(PlayerSlot {
                key: Some((initial_anim, true, 0)),
                player: Some(initial_player),
                front_ready_notified: false,
            }),
            work_status: RefCell::new(None),
            frozen: Cell::new(false),
            pending_squash: Cell::new(false),
            squash_started: RefCell::new(None),
            squash_count: Cell::new(0),
            squash_visual: Cell::new(false),
            last_whisper: RefCell::new(None),
            rng_state: Cell::new(rng_seed),
            walk_clock: Cell::new(None),
            input_region_applied,
            applied_region: Cell::new(None),
            crop_mode,
        }
    }

    fn install_input_region(self: &Rc<Self>) {
        let handled = Rc::new(Cell::new(false));
        let weak = Rc::downgrade(self);
        self.window.connect_map(move |_window| {
            if handled.replace(true) {
                return;
            }
            let Some(instance) = weak.upgrade() else {
                return;
            };
            instance.on_window_mapped();
        });
    }

    fn on_window_mapped(&self) {
        let layout = self.layout.borrow().clone();
        let (x, y, width, height) = geometry::hit_rect_i32(&layout.hit_rect);
        if set_input_region(&self.window, x, y, width, height) {
            self.input_region_applied.set(true);
            self.applied_region.set(Some((x, y, width, height)));
            log::info!(
                "pet[{}]: input region limited to the hit box ({x}, {y}, {width}x{height})",
                self.config.id
            );
        } else {
            self.crop_mode.set(true);
            self.window.set_default_size(width, height);
            self.window.set_size_request(width, height);
            let left = layout.window_pos.0 + x;
            let top = layout.window_pos.1 + y;
            self.window.set_margin(Edge::Left, left);
            self.window.set_margin(Edge::Top, top);
            self.picture.set_content_fit(gtk4::ContentFit::Contain);
            self.picture.set_size_request(width, height);
            self.fixed.move_(&self.picture, 0.0, 0.0);
            log::warn!(
                "pet[{}]: Wayland input region unavailable; cropping the window to the hit box {width}x{height}",
                self.config.id
            );
        }
    }

    fn viewport(&self) -> (f64, f64) {
        (f64::from(self.screen.0), f64::from(self.screen.1))
    }

    fn metrics(&self) -> PetMetrics {
        geometry::derive_pet_metrics(self.config.size)
    }

    fn with_flow_port<T>(&self, f: impl FnOnce(&mut PetPort<'_>) -> T) -> T {
        let mut anim = self.anim.borrow_mut();
        let mut walk = self.walk.borrow_mut();
        let body_box = self.layout.borrow().body_box;
        let work_status = self.work_status.borrow().clone();
        let mut port = PetPort {
            id: &self.config.id,
            entry: &self.config.entry,
            metrics: self.metrics(),
            viewport: self.viewport(),
            fixed_enabled: self.config.fixed_enabled,
            frozen: self.frozen.get(),
            work_status,
            anim: &mut anim,
            sleep: &self.sleep,
            walk: &mut walk,
            box_pos: body_box,
            is_flying: false,
            pending_squash: &self.pending_squash,
            rng_state: &self.rng_state,
            last_whisper: &self.last_whisper,
        };
        f(&mut port)
    }

    fn apply_layout_to_window(&self, layout: &PetLayout) {
        if self.crop_mode.get() {
            let (x, y, _, _) = geometry::hit_rect_i32(&layout.hit_rect);
            self.window.set_margin(Edge::Left, layout.window_pos.0 + x);
            self.window.set_margin(Edge::Top, layout.window_pos.1 + y);
        } else {
            self.window.set_margin(Edge::Left, layout.window_pos.0);
            self.window.set_margin(Edge::Top, layout.window_pos.1);
            if !self.squash_visual.get() {
                self.fixed
                    .move_(&self.picture, layout.body_offset.0, layout.body_offset.1);
            }
        }
        if self.input_region_applied.get() {
            let region = geometry::hit_rect_i32(&layout.hit_rect);
            if self.applied_region.get() != Some(region)
                && set_input_region(&self.window, region.0, region.1, region.2, region.3)
            {
                self.applied_region.set(Some(region));
            }
        }
    }

    fn set_body_box(&self, body_x: f64, body_y: f64) {
        let new_layout = layout_for(self.config.size, (body_x, body_y), self.screen);
        let old = self.layout.borrow().clone();
        if old == new_layout {
            return;
        }
        *self.layout.borrow_mut() = new_layout.clone();
        self.apply_layout_to_window(&new_layout);
    }

    fn cancel_pending_walk(&self) {
        self.walk.borrow_mut().stop();
        self.walk_clock.set(None);
    }

    fn restore_previous_animation(&self, previous: Option<&(String, bool, u64)>) {
        let mut anim = self.anim.borrow_mut();
        if let Some((name, once, _)) = previous {
            anim.current_anim = name.clone();
            anim.once = *once;
        } else if let Some(fallback) = self.available_idles.first() {
            anim.current_anim = fallback.clone();
        }
        let key = (anim.current_anim.clone(), anim.once, anim.seq);
        drop(anim);
        self.player.borrow_mut().key = Some(key);
    }

    fn sync_player(&self) {
        let (desired_anim, desired_once, desired_seq) = {
            let anim = self.anim.borrow();
            (anim.current_anim.clone(), anim.once, anim.seq)
        };
        let (needs_load, previous_key) = {
            let slot = self.player.borrow();
            (
                slot.key.as_ref() != Some(&(desired_anim.clone(), desired_once, desired_seq)),
                slot.key.clone(),
            )
        };
        if !needs_load {
            return;
        }
        let mut target_anim = desired_anim.clone();
        let mut path =
            assets::resolve_animation_path(&self.roots, &self.config.asset_root, &target_anim);
        let mut used_fallback = false;
        if path.is_none() {
            log::warn!(
                "pet[{}]: animation {target_anim:?} is unavailable under asset root {:?}; falling back to idle",
                self.config.id,
                self.config.asset_root
            );
            if let Some(fallback) = self.available_idles.first().cloned() {
                if let Some(found) =
                    assets::resolve_animation_path(&self.roots, &self.config.asset_root, &fallback)
                {
                    target_anim = fallback;
                    path = Some(found);
                    used_fallback = true;
                    self.anim.borrow_mut().current_anim = target_anim.clone();
                }
            }
        }
        if used_fallback {
            // 缺失动画（尤其走位动作）退回 idle 时，必须清掉 pending：
            // 否则首帧就绪会对 idle 执行 walk.start 横向滑动，或让后续 try_move 一直 Busy。
            self.cancel_pending_walk();
        }
        let Some(path) = path else {
            log::error!(
                "pet[{}]: no playable animation available (wanted {desired_anim:?})",
                self.config.id
            );
            self.cancel_pending_walk();
            self.restore_previous_animation(previous_key.as_ref());
            return;
        };
        let end_mode = if desired_once {
            EndMode::Once
        } else {
            EndMode::Loop
        };
        let player = match PetPlayer::play(&path, end_mode) {
            Ok(player) => player,
            Err(reason) => {
                log::warn!(
                    "pet[{}]: cannot play {}: {reason}",
                    self.config.id,
                    path.display()
                );
                // 播放器创建失败：不保留指向不可播动画的状态；清 pending 并回到旧动画名。
                self.cancel_pending_walk();
                self.restore_previous_animation(previous_key.as_ref());
                return;
            }
        };
        let mut slot = self.player.borrow_mut();
        slot.key = Some((target_anim, desired_once, desired_seq));
        slot.front_ready_notified = false;
        let old = slot.player.replace(player);
        drop(slot);
        // 新播放器创建成功后才丢弃旧播放器，避免换源空窗。
        drop(old);
    }

    fn paint_frame(&self, frame: &mut [u8]) {
        let facing = self.anim.borrow().facing;
        if facing == Facing::Right {
            flip_frame_horizontal(
                frame,
                player::FRAME_WIDTH as usize,
                player::FRAME_HEIGHT as usize,
            );
        }
        let texture = if self.crop_mode.get() {
            let cropped = crop_frame(frame);
            rgba_texture(&cropped, HIT_BOX_WIDTH, HIT_BOX_HEIGHT)
        } else {
            rgba_texture(frame, player::FRAME_WIDTH, player::FRAME_HEIGHT)
        };
        self.picture.set_paintable(Some(&texture));
    }

    fn on_front_ready(&self, duration: Option<f64>, now: Instant) {
        if self.pending_squash.replace(false) {
            self.start_squash(now);
        }
        let has_pending = self.walk.borrow().has_pending();
        if !has_pending {
            return;
        }
        let layout = self.layout.borrow().clone();
        let metrics = self.metrics();
        let center = (
            layout.body_box.0 + metrics.half_w,
            layout.body_box.1 + metrics.half_h,
        );
        let facing = self.anim.borrow().facing;
        let mut played: Option<String> = None;
        let mut committed: Option<WalkCommit> = None;
        {
            let mut walk = self.walk.borrow_mut();
            let mut ctx = WalkCtx {
                metrics,
                viewport: self.viewport(),
                center,
                facing,
                moves: &self.config.entry.animations.moves,
                is_flying: false,
                on_play: &mut |name: &str| played = Some(name.to_owned()),
                on_commit: &mut |commit: WalkCommit| committed = Some(commit),
            };
            walk.start(duration, &mut ctx);
        }
        let _ = played;
        let _ = committed;
        if self.walk.borrow().is_active() {
            self.walk_clock.set(Some(now));
        }
    }

    fn on_animation_ended(&self, now: Instant) {
        let _ = now;
        let current = self.anim.borrow().current_anim.clone();
        let work_state = self
            .work_status
            .borrow()
            .as_ref()
            .and_then(|snapshot| snapshot.state);
        let cue = if self.frozen.get() {
            None
        } else {
            let mut rng = || next_random(&self.rng_state);
            Some(flow::decide_ended_cue_with_rng(
                &self.config.entry.animations,
                &current,
                work_state,
                &mut rng,
            ))
        };
        self.with_flow_port(|port| {
            let mut flow = self.flow.borrow_mut();
            let mut rng = || next_random(&self.rng_state);
            flow.apply_ended_cue(cue, &self.sleep, port, &mut rng);
        });
    }

    fn step_walk(&self, now: Instant) {
        let was_active = self.walk.borrow().is_active();
        if !was_active {
            return;
        }
        let position = {
            let slot = self.player.borrow();
            slot.player.as_ref().and_then(PetPlayer::position_secs)
        }
        .or_else(|| {
            self.walk_clock
                .get()
                .map(|start| now.duration_since(start).as_secs_f64())
        })
        .unwrap_or(0.0);
        let layout = self.layout.borrow().clone();
        let metrics = self.metrics();
        let center = (
            layout.body_box.0 + metrics.half_w,
            layout.body_box.1 + metrics.half_h,
        );
        let facing = self.anim.borrow().facing;
        let mut played: Option<String> = None;
        let mut committed: Option<WalkCommit> = None;
        let (result, ratios) = {
            let mut walk = self.walk.borrow_mut();
            let mut ctx = WalkCtx {
                metrics,
                viewport: self.viewport(),
                center,
                facing,
                moves: &self.config.entry.animations.moves,
                is_flying: false,
                on_play: &mut |name: &str| played = Some(name.to_owned()),
                on_commit: &mut |commit: WalkCommit| committed = Some(commit),
            };
            let result = walk.step(position, &mut ctx);
            let ratios = walk.current_ratio();
            (result, ratios)
        };
        let _ = played;
        if let Some((rx, ry)) = ratios {
            let viewport = self.viewport();
            let body_x = rx * viewport.0 - metrics.half_w;
            let body_y = ry * viewport.1 - metrics.half_h;
            self.set_body_box(body_x, body_y);
        }
        if let Some(commit) = result.or(committed) {
            self.walk_clock.set(None);
            log::info!(
                "pet[{}]: walk committed at ({:.4}, {:.4})",
                self.config.id,
                commit.rx,
                commit.ry
            );
        }
    }

    fn start_squash(&self, now: Instant) {
        *self.squash_started.borrow_mut() = Some(now);
        self.squash_count.set(self.squash_count.get() + 1);
        log::info!("pet[{}]: squash start", self.config.id);
    }

    fn apply_squash_visual(&self, scale: f64) {
        if self.crop_mode.get() {
            return;
        }
        let layout = self.layout.borrow().clone();
        let width = layout.window_size.0.round().max(1.0) as i32;
        let base_height = layout.window_size.1.round().max(1.0);
        let height = (base_height * scale).round().max(1.0) as i32;
        if !self.squash_visual.replace(true) {
            self.picture.set_content_fit(gtk4::ContentFit::Fill);
        }
        self.picture.set_size_request(width, height);
        self.fixed.move_(
            &self.picture,
            layout.body_offset.0,
            layout.body_offset.1 + base_height - f64::from(height),
        );
    }

    fn restore_picture_geometry(&self, layout: &PetLayout) {
        if self.crop_mode.get() {
            return;
        }
        self.picture.set_content_fit(gtk4::ContentFit::Contain);
        self.picture.set_size_request(
            layout.window_size.0.round() as i32,
            layout.window_size.1.round() as i32,
        );
        self.fixed
            .move_(&self.picture, layout.body_offset.0, layout.body_offset.1);
    }

    fn step_squash(&self, now: Instant) {
        let started = *self.squash_started.borrow();
        let mut finished = false;
        let scale = match started {
            Some(started) => {
                let elapsed = now.duration_since(started).as_secs_f64();
                let total = SQUASH_DURATION.as_secs_f64();
                if elapsed >= total {
                    finished = true;
                    None
                } else {
                    Some(squash_scale(elapsed / total, SQUASH_FACTOR))
                }
            }
            None => None,
        };
        if finished {
            self.squash_started.replace(None);
        }
        if let Some(scale) = scale {
            self.apply_squash_visual(scale);
        } else if self.squash_visual.replace(false) {
            let layout = self.layout.borrow().clone();
            self.restore_picture_geometry(&layout);
        }
    }

    fn tick(&self, now: Instant) {
        self.sync_player();
        let (frame, notify_ready, duration, ended) = {
            let mut slot = self.player.borrow_mut();
            let frame = slot.player.as_ref().and_then(PetPlayer::latest_frame);
            let ready = slot.player.as_ref().is_some_and(PetPlayer::frame_ready);
            let notify = ready && !slot.front_ready_notified;
            if notify {
                slot.front_ready_notified = true;
            }
            let duration = if notify {
                slot.player.as_ref().and_then(PetPlayer::duration_secs)
            } else {
                None
            };
            let ended = slot.player.as_ref().is_some_and(PetPlayer::take_ended);
            (frame, notify, duration, ended)
        };
        if let Some(mut frame) = frame {
            self.paint_frame(&mut frame);
        }
        if notify_ready {
            self.on_front_ready(duration, now);
        }
        if ended {
            self.on_animation_ended(now);
        }
        self.step_walk(now);
        self.step_squash(now);
    }

    fn request_sleep(&self) -> bool {
        if self.sleep.borrow().sleeping() {
            return true;
        }
        let names = {
            let mut rng = || next_random(&self.rng_state);
            sleep::pick_sleep_names(&self.config.entry.animations, &mut rng)
        };
        let Some(names) = names else {
            log::warn!(
                "pet[{}]: no usable sleep animations; refusing to sleep",
                self.config.id
            );
            return false;
        };
        let state = SleepState::Asleep(names);
        self.with_flow_port(|port| {
            let mut flow = self.flow.borrow_mut();
            flow.apply_sleep(&state, &self.sleep, port);
        });
        let text = {
            let mut rng = || next_random(&self.rng_state);
            sleep::pick_sleep_text(&self.config.entry.sleep_start_texts, &mut rng)
        };
        if let Some(text) = text {
            self.speak_local(&text, false);
        }
        log::info!(
            "pet[{}]: sleep requested (anim={})",
            self.config.id,
            self.anim.borrow().current_anim
        );
        true
    }

    fn request_wake(&self) {
        let phase = self.sleep.borrow().phase();
        let was_sleeping = self.sleep.borrow().sleeping();
        if phase == Some(SleepPhase::Loop) {
            self.walk.borrow_mut().stop();
            self.walk_clock.set(None);
        }
        self.with_flow_port(|port| {
            let mut flow = self.flow.borrow_mut();
            flow.apply_sleep(&SleepState::Awake, &self.sleep, port);
        });
        if was_sleeping {
            let text = {
                let mut rng = || next_random(&self.rng_state);
                sleep::pick_sleep_text(&self.config.entry.sleep_end_texts, &mut rng)
            };
            if let Some(text) = text {
                self.speak_local(&text, false);
            }
        }
        log::info!(
            "pet[{}]: wake requested (anim={})",
            self.config.id,
            self.anim.borrow().current_anim
        );
    }

    fn speak_local(&self, text: &str, anim: bool) {
        self.with_flow_port(|port| {
            let mut flow = self.flow.borrow_mut();
            let mut rng = || next_random(&self.rng_state);
            flow.speak(text, None, None, None, Some(anim), port, &mut rng);
        });
    }

    fn perform_normal_click(&self) {
        self.with_flow_port(|port| {
            let mut flow = self.flow.borrow_mut();
            let mut rng = || next_random(&self.rng_state);
            let _ = flow.on_click(port, &mut rng);
        });
    }

    fn on_click(&self) {
        let phase = self.sleep.borrow().phase();
        match flow::click_dispatch(phase) {
            ClickDispatch::Normal => self.perform_normal_click(),
            ClickDispatch::CancelSleepThenNormal => {
                // 桌面端顺序：先同步取消本地睡眠态（不播 end、不播收尾），再普通点击。
                self.with_flow_port(|port| {
                    let mut flow = self.flow.borrow_mut();
                    flow.apply_sleep(&SleepState::Awake, &self.sleep, port);
                });
                self.perform_normal_click();
            }
            ClickDispatch::WakeAndSquash => {
                self.start_squash(Instant::now());
                self.request_wake();
            }
        }
    }

    fn describe(&self) -> String {
        let anim = self.anim.borrow();
        let layout = self.layout.borrow();
        let phase = self.sleep.borrow().phase();
        let sleep_label = match phase {
            None => "awake",
            Some(SleepPhase::Start) => "start",
            Some(SleepPhase::Loop) => "loop",
            Some(SleepPhase::End) => "end",
        };
        format!(
            "id={} assetRoot={} extra={} size={} anim={} once={} seq={} facing={} layer={} input={} sleep={} window={}x{}@({},{})",
            self.config.id,
            self.config.asset_root,
            self.config.extra,
            self.config.size,
            anim.current_anim,
            anim.once,
            anim.seq,
            match anim.facing {
                Facing::Left => "left",
                Facing::Right => "right",
            },
            self.layer_name,
            if self.input_region_applied.get() {
                "hit-box"
            } else if self.crop_mode.get() {
                "cropped"
            } else {
                "pending"
            },
            sleep_label,
            layout.window_size.0.round() as i32,
            layout.window_size.1.round() as i32,
            layout.window_pos.0,
            layout.window_pos.1
        )
    }
}

impl Drop for PetInstance {
    fn drop(&mut self) {
        self.picture
            .set_paintable(None::<&gtk4::gdk::MemoryTexture>);
        self.player.borrow_mut().player.take();
        self.window.destroy();
    }
}

struct InitialInstance {
    available_idles: Vec<String>,
    initial_anim: String,
    initial_player: PetPlayer,
    layout: PetLayout,
    rng_seed: u64,
}

/// 多实例桌宠管理器。
pub struct PetWorld {
    instances: RefCell<Vec<Rc<PetInstance>>>,
    screen: Cell<(i32, i32)>,
    layer_name: &'static str,
    roots: PetRoots,
    provider: gtk4::CssProvider,
    timer: RefCell<Option<glib::SourceId>>,
}

impl PetWorld {
    /// 按配置尝试启动桌宠世界；只有至少创建一个实例窗口时才返回 `Some`。
    pub fn try_start(
        application: &gtk4::Application,
        config: &Config,
        screen: (i32, i32),
    ) -> Option<Rc<Self>> {
        if !config.pet.enabled {
            log::debug!("pet: disabled in configuration");
            return None;
        }
        let assets = assets::locate(&config.dsh.home, &config.pet.assets_dir)?;
        let user_root = config::user_root(
            &config.dsh.home,
            std::env::var("DSH_PET_DATA_DIR").ok().as_deref(),
        );
        let roots = PetRoots {
            package_root: assets.root.clone(),
            user_root,
        };
        let merged = match config::read_all_config(&roots, false) {
            Ok(merged) => merged,
            Err(reason) => {
                log::error!("pet: cannot read dsh-pet configuration: {reason}");
                return None;
            }
        };
        Self::start_from_merged(application, config, screen, roots, merged)
    }

    /// 用已读取/合并的配置启动世界（`try_start` 的生产路径；测试也用它注入混合条目验证跳过粒度）。
    fn start_from_merged(
        application: &gtk4::Application,
        config: &Config,
        screen: (i32, i32),
        roots: PetRoots,
        merged: config::MergedConfig,
    ) -> Option<Rc<Self>> {
        let flattened = config::flatten_pets(&merged);
        let layer = layer(&config.pet.layer);
        let layer_name = if layer == Layer::Top {
            "top"
        } else {
            "overlay"
        };

        let specs = resolve_instance_specs(flattened, &roots);
        if specs.is_empty() {
            log::warn!("pet: no usable pet instance; falling back to the floating widget");
            return None;
        }

        let provider = gtk4::CssProvider::new();
        provider.load_from_string(PET_STYLE);
        crate::style::install(&provider, "pet style");

        let mut instances = Vec::new();
        let base_seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(1, |duration| duration.as_nanos() as u64);
        for (index, spec) in specs.into_iter().enumerate() {
            let InstanceSpec {
                config: cfg,
                available,
            } = spec;
            let initial_anim = available[0].0.clone();
            let initial_path = available[0].1.clone();
            let initial_player = match PetPlayer::play(&initial_path, EndMode::Once) {
                Ok(player) => player,
                Err(reason) => {
                    log::info!(
                        "pet[{}]: cannot play initial animation {}: {reason}; skipping instance",
                        cfg.id,
                        initial_path.display()
                    );
                    continue;
                }
            };
            let layout = layout_for(
                cfg.size,
                anchor_body(cfg.size, &cfg.position, screen),
                screen,
            );
            let seed = seed_for(&cfg.id, index, base_seed);
            let initial = InitialInstance {
                available_idles: available.into_iter().map(|(name, _)| name).collect(),
                initial_anim,
                initial_player,
                layout,
                rng_seed: seed,
            };
            let instance = Rc::new(PetInstance::new(
                cfg,
                roots.clone(),
                screen,
                layer,
                layer_name,
                initial,
            ));
            instance.install_input_region();
            application.add_window(&instance.window);
            instance.window.present();
            log::info!("pet: {}", instance.describe());
            instances.push(instance);
        }
        if instances.is_empty() {
            if let Some(display) = gtk4::gdk::Display::default() {
                gtk4::style_context_remove_provider_for_display(&display, &provider);
            }
            log::warn!("pet: no pet instance could start; falling back to the floating widget");
            return None;
        }

        let world = Rc::new(Self {
            instances: RefCell::new(instances),
            screen: Cell::new(screen),
            layer_name,
            roots,
            provider,
            timer: RefCell::new(None),
        });
        let weak: Weak<Self> = Rc::downgrade(&world);
        let timer = glib::timeout_add_local(FRAME_POLL_INTERVAL, move || match weak.upgrade() {
            Some(world) => {
                world.tick(Instant::now());
                glib::ControlFlow::Continue
            }
            None => glib::ControlFlow::Break,
        });
        *world.timer.borrow_mut() = Some(timer);
        let count = world.instances.borrow().len();
        log::info!(
            "pet: active with {count} instance(s), layer={layer_name}, package_assets={}, user_root={}",
            world.roots.package_root.display(),
            world.roots.user_root.display()
        );
        Some(world)
    }

    /// `--status` 的桌宠摘要：实例列表、素材根、层、输入区与睡觉阶段。
    pub fn describe(&self) -> String {
        let instances = self.instances.borrow().clone();
        let screen = self.screen.get();
        let header = format!(
            "pet: instances={} layer={} screen={}x{} package_assets={} user_root={}",
            instances.len(),
            self.layer_name,
            screen.0,
            screen.1,
            self.roots.package_root.display(),
            self.roots.user_root.display()
        );
        let mut lines = vec![header];
        for instance in instances {
            lines.push(format!("pet: {}", instance.describe()));
        }
        lines.join("\n")
    }

    /// 世界统一帧时钟：取帧、首帧就绪、ended、走位插值、挤压收尾。
    pub fn tick(self: &Rc<Self>, now: Instant) {
        let instances = self.instances.borrow().clone();
        for instance in instances {
            instance.tick(now);
        }
    }

    fn find(&self, pet_id: &str) -> Option<Rc<PetInstance>> {
        self.instances
            .borrow()
            .iter()
            .find(|instance| instance.config.id == pet_id)
            .cloned()
    }

    /// 本地入睡触发（等价宿主 `/sleep`）：已在睡幂等；无可用套拒绝并返回 false。
    pub fn request_sleep(&self, pet_id: &str) -> bool {
        let Some(instance) = self.find(pet_id) else {
            log::warn!("pet: request_sleep for unknown pet id {pet_id:?}");
            return false;
        };
        instance.request_sleep()
    }

    /// 本地唤醒触发（等价宿主 `/wake`）：幂等；曾睡着则随机说一句醒来台词。
    pub fn request_wake(&self, pet_id: &str) {
        let Some(instance) = self.find(pet_id) else {
            log::warn!("pet: request_wake for unknown pet id {pet_id:?}");
            return;
        };
        instance.request_wake();
    }

    /// 内部点击入口（M9.2 live 测试与 M9.3 指针事件共用同一路径）。
    pub fn on_click(&self, pet_id: &str) -> bool {
        let Some(instance) = self.find(pet_id) else {
            return false;
        };
        instance.on_click();
        true
    }

    #[cfg(test)]
    fn snapshot(&self, now: Instant, pet_id: &str) -> Option<PetSnapshot> {
        let instance = self.find(pet_id)?;
        Some(instance.snapshot(now))
    }

    #[cfg(test)]
    fn snapshots(&self, now: Instant) -> Vec<PetSnapshot> {
        self.instances
            .borrow()
            .iter()
            .map(|instance| instance.snapshot(now))
            .collect()
    }
}

impl Drop for PetWorld {
    fn drop(&mut self) {
        if let Some(timer) = self.timer.borrow_mut().take() {
            timer.remove();
        }
        self.instances.borrow_mut().clear();
        if let Some(display) = gtk4::gdk::Display::default() {
            gtk4::style_context_remove_provider_for_display(&display, &self.provider);
        }
    }
}

#[cfg(test)]
#[derive(Clone, Debug)]
struct PetSnapshot {
    id: String,
    asset_root: String,
    anim: String,
    once: bool,
    seq: u64,
    facing: Facing,
    sleep_phase: Option<SleepPhase>,
    squash_active: bool,
    squash_count: u64,
    squash_scale: Option<f64>,
    window_pos: (i32, i32),
    window_size: (i32, i32),
    body_box: (f64, f64),
    input_region_applied: bool,
    whisper: Option<String>,
}

#[cfg(test)]
impl PetInstance {
    fn snapshot(&self, now: Instant) -> PetSnapshot {
        let anim = self.anim.borrow();
        let layout = self.layout.borrow();
        let squash_scale = self.squash_started.borrow().and_then(|started| {
            let elapsed = now.duration_since(started).as_secs_f64();
            let total = SQUASH_DURATION.as_secs_f64();
            (elapsed < total).then(|| squash_scale(elapsed / total, SQUASH_FACTOR))
        });
        PetSnapshot {
            id: self.config.id.clone(),
            asset_root: self.config.asset_root.clone(),
            anim: anim.current_anim.clone(),
            once: anim.once,
            seq: anim.seq,
            facing: anim.facing,
            sleep_phase: self.sleep.borrow().phase(),
            squash_active: squash_scale.is_some(),
            squash_count: self.squash_count.get(),
            squash_scale,
            window_pos: layout.window_pos,
            window_size: (
                layout.window_size.0.round() as i32,
                layout.window_size.1.round() as i32,
            ),
            body_box: layout.body_box,
            input_region_applied: self.input_region_applied.get(),
            whisper: self.last_whisper.borrow().clone(),
        }
    }
}

/// 配置驱动的窗口布局（M9.2：窗口 = body，无气泡边距）。
pub fn layout_for(size: f64, body: (f64, f64), screen: (i32, i32)) -> PetLayout {
    let body_h = size * 9.0 / 16.0;
    let window_size = (size.round().max(1.0), body_h.round().max(1.0));
    let hit_body = geometry::scaled_hit_rect(size);
    let reach = geometry::reach_inset(&hit_body, size, window_size.1);
    let area = Rect {
        x: 0.0,
        y: 0.0,
        width: f64::from(screen.0),
        height: f64::from(screen.1),
    };
    let fit = geometry::fit_window_in_area(geometry::FitWindowInput {
        body_x: body.0,
        body_y: body.1,
        width: window_size.0,
        height: window_size.1,
        body_width: size,
        body_height: body_h,
        inset_x: 0.0,
        inset_y: 0.0,
        reach: Some(reach),
        area: Some(area),
        pin: None,
    });
    let fitted_body = (fit.x + fit.offset_x, fit.y + fit.offset_y);
    let window_pos = (fit.x.round() as i32, fit.y.round() as i32);
    let body_offset = (
        fitted_body.0 - f64::from(window_pos.0),
        fitted_body.1 - f64::from(window_pos.1),
    );
    let hit_rect = HitRect {
        x: hit_body.x + body_offset.0,
        y: hit_body.y + body_offset.1,
        width: hit_body.width,
        height: hit_body.height,
    };
    PetLayout {
        size,
        body_size: (size, body_h),
        window_size,
        inset: (0.0, 0.0),
        body_offset,
        window_pos,
        body_box: fitted_body,
        hit_rect,
    }
}

fn anchor_body(size: f64, position: &PositionSpec, screen: (i32, i32)) -> (f64, f64) {
    let area = Rect {
        x: 0.0,
        y: 0.0,
        width: f64::from(screen.0),
        height: f64::from(screen.1),
    };
    geometry::anchor_pixel(
        position.corner,
        position.margin_x,
        position.margin_y,
        size,
        (f64::from(screen.0), f64::from(screen.1)),
        Some(area),
    )
}

/// 点击挤压曲线（u ∈ [0,1]，返回 scaleY）。
fn squash_scale(u: f64, squash: f64) -> f64 {
    let u = u.clamp(0.0, 1.0);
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

fn next_random(state: &Cell<u64>) -> f64 {
    let mut x = state.get();
    if x == 0 {
        x = 0x9E37_79B9_7F4A_7C15;
    }
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    state.set(x);
    ((x >> 11) as f64) / ((1u64 << 53) as f64)
}

fn seed_for(id: &str, index: usize, base: u64) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in id.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    let seed = base ^ hash ^ (index as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    if seed == 0 {
        1
    } else {
        seed
    }
}

fn truncate_text(text: &str) -> String {
    let chars: Vec<char> = text.chars().take(80).collect();
    chars.into_iter().collect()
}

/// 水平翻转 RGBA 帧（朝向 right 的镜像）。
fn flip_frame_horizontal(frame: &mut [u8], width: usize, height: usize) {
    let stride = width * 4;
    if frame.len() < stride * height {
        return;
    }
    for row in frame[..stride * height].chunks_exact_mut(stride) {
        for x in 0..width / 2 {
            let right = width - 1 - x;
            for channel in 0..4 {
                row.swap(x * 4 + channel, right * 4 + channel);
            }
        }
    }
}

/// 配置里的层名转成 layer-shell 层；非法值退回 overlay 并告警。
fn layer(name: &str) -> Layer {
    match name {
        "top" => Layer::Top,
        "overlay" => Layer::Overlay,
        other => {
            log::warn!("pet.layer = {other:?} is not \"overlay\" or \"top\", using \"overlay\"");
            Layer::Overlay
        }
    }
}

/// 把画布上的命中框按窗口宽度（462/640）缩放并四舍五入，返回 `(x, y, width, height)`。
pub fn scaled_hit_box() -> (i32, i32, i32, i32) {
    geometry::hit_rect_i32(&geometry::scaled_hit_rect(geometry::PET_REF_WIDTH))
}

/// 窗口映射后设置输入区；Wayland FFI 不可行时退化为裁剪窗口到角色包围盒。
#[cfg(feature = "blur-fallback")]
fn set_input_region(window: &gtk4::Window, x: i32, y: i32, width: i32, height: i32) -> bool {
    wayland_input::set_input_region(window, x, y, width, height)
}

#[cfg(not(feature = "blur-fallback"))]
fn set_input_region(_window: &gtk4::Window, _x: i32, _y: i32, _width: i32, _height: i32) -> bool {
    false
}

/// 从完整 RGBA 帧里裁出画布命中框对应的像素块（退化裁剪模式使用）。
fn crop_frame(frame: &[u8]) -> Vec<u8> {
    let stride = player::FRAME_WIDTH as usize * 4;
    let mut cropped = Vec::with_capacity(HIT_BOX_WIDTH as usize * HIT_BOX_HEIGHT as usize * 4);
    for row in CANVAS_HIT_BOX.1 as usize..CANVAS_HIT_BOX.3 as usize {
        let start = row * stride + CANVAS_HIT_BOX.0 as usize * 4;
        let end = start + HIT_BOX_WIDTH as usize * 4;
        if let Some(slice) = frame.get(start..end) {
            cropped.extend_from_slice(slice);
        }
    }
    cropped
}

/// RGBA 字节转 GDK 纹理；调用方保证 `bytes` 长度够 `width * height * 4`。
fn rgba_texture(bytes: &[u8], width: i32, height: i32) -> gtk4::gdk::MemoryTexture {
    let data = glib::Bytes::from(bytes);
    gtk4::gdk::MemoryTexture::new(
        width,
        height,
        gtk4::gdk::MemoryFormat::R8g8b8a8,
        &data,
        width as usize * 4,
    )
}

#[cfg(test)]
mod tests {
    use super::{
        anchor_body, crop_frame, flip_frame_horizontal, layer, layout_for, next_random,
        scaled_hit_box, squash_scale, CANVAS_HIT_BOX, HIT_BOX_HEIGHT, HIT_BOX_WIDTH, PET_STYLE,
    };
    use crate::pet::config::{Corner, PositionSpec};
    use gtk4::prelude::*;
    use gtk4_layer_shell::Layer;
    use std::cell::Cell;
    use std::time::Duration;

    #[test]
    fn hit_box_scales_to_the_462_window() {
        assert_eq!(scaled_hit_box(), (144, 36, 174, 206));
    }

    #[test]
    fn only_the_two_documented_layers_are_accepted() {
        assert_eq!(layer("overlay"), Layer::Overlay);
        assert_eq!(layer("top"), Layer::Top);
        assert_eq!(layer("bottom"), Layer::Overlay);
    }

    #[test]
    fn the_window_stylesheet_is_transparent() {
        assert!(PET_STYLE.contains("window.dsh-pet-window"));
        assert!(PET_STYLE.contains("background-color: transparent"));
    }

    #[test]
    fn crop_frame_extracts_exactly_the_canvas_hit_box() {
        let mut frame = vec![0u8; 640 * 360 * 4];
        let set_pixel = |frame: &mut [u8], x: usize, y: usize, value: [u8; 4]| {
            let offset = (y * 640 + x) * 4;
            frame[offset..offset + 4].copy_from_slice(&value);
        };
        set_pixel(&mut frame, 200, 50, [1, 2, 3, 4]);
        set_pixel(&mut frame, 439, 334, [5, 6, 7, 8]);
        set_pixel(&mut frame, 199, 50, [9, 9, 9, 9]);
        let cropped = crop_frame(&frame);
        assert_eq!(
            cropped.len(),
            HIT_BOX_WIDTH as usize * HIT_BOX_HEIGHT as usize * 4
        );
        assert_eq!(&cropped[..4], &[1, 2, 3, 4]);
        let last = cropped.len() - 4;
        assert_eq!(&cropped[last..], &[5, 6, 7, 8]);
        assert!(!cropped.as_chunks::<4>().0.contains(&[9, 9, 9, 9]));
        assert_eq!((CANVAS_HIT_BOX.2 - CANVAS_HIT_BOX.0), HIT_BOX_WIDTH);
    }

    #[test]
    fn layout_uses_corner_anchor_fit_and_reach_clamping() {
        let screen = (1755, 1097);
        let position = PositionSpec {
            corner: Corner::TopRight,
            margin_x: 24.0,
            margin_y: 100.0,
        };
        let body = anchor_body(462.0, &position, screen);
        assert_eq!(body, (1755.0 - 462.0 - 24.0, 100.0));
        let layout = layout_for(462.0, body, screen);
        assert_eq!(layout.window_size, (462.0, 260.0));
        assert_eq!(layout.window_pos, (1269, 100));
        assert_eq!(layout.body_offset, (0.0, 0.0));
        assert_eq!(layout.body_box, body);
        assert_eq!(
            super::geometry::hit_rect_i32(&layout.hit_rect),
            (144, 36, 174, 206)
        );

        let bottom = anchor_body(
            220.0,
            &PositionSpec {
                corner: Corner::BottomRight,
                margin_x: 50.0,
                margin_y: 60.0,
            },
            screen,
        );
        let layout = layout_for(220.0, bottom, screen);
        assert_eq!(layout.window_size, (220.0, 124.0));
        assert_eq!(layout.window_pos, (1485, 913));
        assert!((layout.body_offset.0).abs() < 1e-9);
        assert!((layout.body_offset.1 - 0.25).abs() < 1e-9);

        // 越界摆放：reach 允许命中区挂出屏幕，窗口被钳进工作区，偏移转负/正
        let layout = layout_for(462.0, (-100.0, 100.0), screen);
        assert_eq!(layout.window_pos.0, 0);
        assert!(layout.body_offset.0 < 0.0);
        assert_eq!(
            layout.window_pos.0 as f64 + layout.body_offset.0,
            layout.body_box.0
        );

        // 表达式覆盖负零等边界：窗口比屏幕大时贴起点，不产出 NaN
        let tiny_screen = layout_for(2000.0, (0.0, 0.0), (600, 400));
        assert_eq!(tiny_screen.window_pos.0, 0);
        assert!(tiny_screen.body_box.0.is_finite());
    }

    #[test]
    fn squash_curve_keeps_platform_and_bounds() {
        assert_eq!(squash_scale(0.0, 0.55), 1.0);
        assert!((squash_scale(0.45, 0.55) - 0.55).abs() < 1e-9);
        assert!((squash_scale(1.0, 0.55) - 1.0).abs() < 1e-9);
        assert!((squash_scale(0.45, 0.7) - 0.7).abs() < 1e-9);
        let peak = (0..=100)
            .map(|i| squash_scale(f64::from(i) / 100.0, 0.55))
            .fold(0.0f64, f64::max);
        assert!(peak > 1.0 && peak <= 1.12, "peak={peak}");
    }

    #[test]
    fn horizontal_flip_mirrors_pixels() {
        let mut frame = vec![0u8; 2 * 4];
        frame[..4].copy_from_slice(&[1, 2, 3, 4]);
        frame[4..8].copy_from_slice(&[5, 6, 7, 8]);
        flip_frame_horizontal(&mut frame, 2, 1);
        assert_eq!(&frame[..4], &[5, 6, 7, 8]);
        assert_eq!(&frame[4..8], &[1, 2, 3, 4]);
    }

    #[test]
    fn random_source_stays_in_unit_interval() {
        let state = Cell::new(0);
        for _ in 0..1000 {
            let value = next_random(&state);
            assert!((0.0..1.0).contains(&value), "{value}");
        }
    }

    #[test]
    fn resolve_specs_filters_display_and_skips_only_instances_without_idle_assets() {
        let base = empty_temp_dir("resolve-specs");
        let package = base.join("package");
        std::fs::create_dir_all(package.join("webm")).expect("create package webm");
        std::fs::write(
            package.join("config.jsonc"),
            r#"{
                "animations": {
                    "idle": ["待机呼吸休闲"], "turn": [], "drag": [], "clicks": [],
                    "moves": {"default": {}, "actions": []},
                    "categories": [],
                    "events": {"balance": ["余额"]}
                },
                "pets": [{
                    "id": "main", "name": "默认", "size": 462, "display": "both",
                    "position": {"corner": "top-right", "marginX": 24, "marginY": 100}
                }]
            }"#,
        )
        .expect("write package config");
        std::fs::write(package.join("webm").join("待机呼吸休闲.webm"), b"webm")
            .expect("write idle file");
        let roots = crate::pet::config::PetRoots {
            package_root: package,
            user_root: base.join("user"),
        };
        let default = crate::pet::config::read_default_config(&roots).expect("default config");
        let main = crate::pet::config::flatten_pets(&default).remove(0);

        let mut web_pet = main.clone();
        web_pet.id = "web-only".to_owned();
        web_pet.display = crate::pet::config::Display::Web;

        // 缺失 idle 文件的实例走 main 素材根的真实文件解析（不是靠非 main asset_root 早退）：
        // 待机名单里的文件在 package/webm 与 user main-animation/webm 都不存在。
        let mut ghost_entry = (*main.entry).clone();
        ghost_entry.animations.idle = vec!["不存在的待机".to_owned()];
        let ghost_pet = crate::pet::config::PetInstanceConfig {
            id: "ghost".to_owned(),
            asset_root: "main".to_owned(),
            extra: false,
            entry: std::sync::Arc::new(ghost_entry),
            ..main.clone()
        };
        assert_eq!(ghost_pet.asset_root, "main");

        let specs = super::resolve_instance_specs(vec![main, web_pet, ghost_pet], &roots);
        assert_eq!(specs.len(), 1, "仅 ghost 缺 idle 应被跳过，main 仍保留");
        assert_eq!(specs[0].config.id, "main");
        assert_eq!(specs[0].available[0].0, "待机呼吸休闲");
        let _ = std::fs::remove_dir_all(&base);
    }

    /// 真机验收（手动）：用真实 dsh-pet 素材启动桌宠，验证层、透明、动画帧变化与销毁。
    /// `DSH_GLANCE_TEST_PET_ASSETS=/path/to/dsh-pet/assets cargo test live_pet_playback -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_pet_playback() {
        crate::logging::init();
        let assets_dir = match std::env::var("DSH_GLANCE_TEST_PET_ASSETS") {
            Ok(value) if !value.trim().is_empty() => value,
            _ => {
                eprintln!("skipped: set DSH_GLANCE_TEST_PET_ASSETS");
                return;
            }
        };
        if !niri_available() || !grim_available() {
            eprintln!("skipped: niri or grim is unavailable");
            return;
        }
        let _ = crate::test_ui::on_gtk_thread(move || {
            let Some(app) = crate::test_ui::registered_application("org.dsh.Glance.M9Test.Live")
            else {
                eprintln!("skipped: no D-Bus session bus");
                return;
            };
            let screen = screen();
            if covered_by_full_output_window(screen) {
                eprintln!(
                    "skipped: a window covers the whole output, the pet would be hidden behind it"
                );
                return;
            }
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                live_pet_playback_body(&app, screen, &assets_dir);
            }));
            if let Err(payload) = outcome {
                if covered_by_full_output_window(screen) {
                    eprintln!(
                        "skipped: a window covers the whole output while the check was running"
                    );
                    return;
                }
                std::panic::resume_unwind(payload);
            }
        });
    }

    fn live_pet_playback_body(app: &gtk4::Application, screen: (i32, i32), assets_dir: &str) {
        let _env = EnvGuard::set(
            "DSH_PET_DATA_DIR",
            &empty_temp_dir("live-pet-playback-user"),
        );
        let position_spec = PositionSpec {
            corner: Corner::TopRight,
            margin_x: 24.0,
            margin_y: 100.0,
        };
        let body = anchor_body(462.0, &position_spec, screen);
        let layout = layout_for(462.0, body, screen);
        let position = layout.window_pos;
        let size = (
            layout.window_size.0.round() as i32,
            layout.window_size.1.round() as i32,
        );
        let shots = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/live-shots");
        std::fs::create_dir_all(&shots).expect("create the screenshot directory");

        let bare = shots.join("pet-desktop-bare.png");
        grab(position, size, &bare);

        let mut config = crate::config::Config::default();
        config.pet.enabled = true;
        config.pet.assets_dir = assets_dir.to_owned();
        config.pet.layer = "overlay".to_owned();
        let pet = super::PetWorld::try_start(app, &config, screen)
            .expect("the pet starts with the provided assets");

        // ① 合成器认得它：namespace、Overlay 层、键盘交互关着。
        let mut layer = None;
        wait_until("the compositor maps the pet layer", || {
            layer = niri_json("layers").as_array().and_then(|layers| {
                layers
                    .iter()
                    .find(|layer| layer["namespace"] == super::NAMESPACE)
                    .cloned()
            });
            layer.is_some()
        });
        let layer = layer.unwrap();
        assert_eq!(layer["keyboard_interactivity"], "None");
        assert_eq!(layer["layer"], "Overlay");
        assert_ne!(
            niri_json("focused-window")["app_id"],
            "org.dsh.Glance.M9Test.Live",
            "the pet never takes focus"
        );
        let snapshot = pet.snapshot(std::time::Instant::now(), "main").unwrap();
        assert!(
            snapshot.input_region_applied,
            "the Wayland input region is limited to the hit box"
        );
        assert_eq!(snapshot.window_pos, position);
        assert_eq!(snapshot.window_size, size);

        // ② 等动画跑起来，隔一秒截两张图：帧必须在变。
        pump(Duration::from_secs(1));
        let first = shots.join("pet-playback-1s.png");
        grab(position, size, &first);
        pump(Duration::from_secs(1));
        let second = shots.join("pet-playback-2s.png");
        grab(position, size, &second);

        let (bare_pixels, width, height) = read_pixels(&bare);
        let (first_pixels, first_width, first_height) = read_pixels(&first);
        let (second_pixels, second_width, second_height) = read_pixels(&second);
        assert_eq!((first_width, first_height), (width, height));
        assert_eq!((second_width, second_height), (width, height));

        // 四角与边缘中点（都在角色命中框外）必须和窗口出现前逐像素一致：窗口层透明。
        let scale = width as f64 / f64::from(size.0);
        let sample = |logical_x: f64, logical_y: f64| -> (usize, usize) {
            (
                ((logical_x * scale) as usize).min(width - 1),
                ((logical_y * scale) as usize).min(height - 1),
            )
        };
        for (logical_x, logical_y) in [
            (2.0, 2.0),
            (459.0, 2.0),
            (2.0, 257.0),
            (459.0, 257.0),
            (2.0, 130.0),
            (459.0, 130.0),
            (231.0, 2.0),
            (231.0, 257.0),
        ] {
            let (x, y) = sample(logical_x, logical_y);
            assert_eq!(
                pixel_at(&first_pixels, width, x, y),
                pixel_at(&bare_pixels, width, x, y),
                "background at logical ({logical_x}, {logical_y}) stays transparent"
            );
        }

        // 至少有一块角色像素出现（与背景不同），且两帧之间在动。
        let visible = changed_pixels(&bare_pixels, &first_pixels);
        assert!(
            visible > 500,
            "the character is visible: only {visible} pixels differ from the bare desktop"
        );
        let animated = changed_pixels(&first_pixels, &second_pixels);
        assert!(
            animated > 100,
            "the animation is moving: only {animated} pixels changed between two frames"
        );

        // ③ 销毁后 layer 消失，且没有 WebKit 进程。
        drop(pet);
        wait_until("the pet layer disappears", || {
            !niri_json("layers").as_array().is_some_and(|layers| {
                layers
                    .iter()
                    .any(|layer| layer["namespace"] == super::NAMESPACE)
            })
        });
        pump(Duration::from_millis(300));
        let webkit = crate::test_ui::webkit_processes();
        assert!(
            webkit.is_empty(),
            "the pet never starts WebKit helper processes: {webkit:?}"
        );
    }

    /// 真机验收（手动）：多实例、display 过滤、JSONC 用户覆盖、`include_packs=false`、
    /// 随机链推进、全部不可用回退与资源基线。
    /// `DSH_GLANCE_TEST_PET_ASSETS=/path/to/dsh-pet/assets cargo test live_pet_multi -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_pet_multi() {
        crate::logging::init();
        let assets_dir = match std::env::var("DSH_GLANCE_TEST_PET_ASSETS") {
            Ok(value) if !value.trim().is_empty() => value,
            _ => {
                eprintln!("skipped: set DSH_GLANCE_TEST_PET_ASSETS");
                return;
            }
        };
        if !niri_available() || !grim_available() {
            eprintln!("skipped: niri or grim is unavailable");
            return;
        }
        let _ = crate::test_ui::on_gtk_thread(move || {
            let Some(app) =
                crate::test_ui::registered_application("org.dsh.Glance.M9Test.LiveMulti")
            else {
                eprintln!("skipped: no D-Bus session bus");
                return;
            };
            let screen = screen();
            if covered_by_full_output_window(screen) {
                eprintln!(
                    "skipped: a window covers the whole output, the pet would be hidden behind it"
                );
                return;
            }
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                live_pet_multi_body(&app, screen, &assets_dir);
            }));
            if let Err(payload) = outcome {
                if covered_by_full_output_window(screen) {
                    eprintln!(
                        "skipped: a window covers the whole output while the check was running"
                    );
                    return;
                }
                std::panic::resume_unwind(payload);
            }
        });
    }

    fn live_pet_multi_body(app: &gtk4::Application, screen: (i32, i32), assets_dir: &str) {
        let base = empty_temp_dir("live-pet-multi");
        let user_root = base.join("user");
        std::fs::create_dir_all(&user_root).expect("create user root");
        let env_guard = EnvGuard::set("DSH_PET_DATA_DIR", &user_root);
        std::fs::write(
            user_root.join("main-config.jsonc"),
            r#"{
                // 用户 JSONC：两只桌面可见宠物 + 网页专属 + 非法 id
                "pets": [
                    {
                        "id": "alpha", "name": "甲", "size": 300, "display": "desktop",
                        "position": {"corner": "top-left", "marginX": 30, "marginY": 40},
                    },
                    {
                        "id": "beta", "name": "乙", "size": 220, "display": "both",
                        "position": {"corner": "bottom-right", "marginX": 50, "marginY": 60},
                    },
                    {
                        "id": "web-only", "name": "网页", "size": 300, "display": "web",
                        "position": {"corner": "top-left", "marginX": 0, "marginY": 0},
                    },
                    {"id": "../bad", "name": "坏", "size": 300},
                ],
            }"#,
        )
        .expect("write user main-config.jsonc");
        let pet_dir = user_root.join("pet");
        std::fs::create_dir_all(&pet_dir).expect("create pet dir");
        std::fs::write(
            pet_dir.join("demo-config.jsonc"),
            r#"{
                "pets": [{
                    "id": "packy", "name": "包", "size": 200, "display": "desktop",
                    "position": {"corner": "top-left", "marginX": 10, "marginY": 10}
                }]
            }"#,
        )
        .expect("write pack config");

        let mut config = crate::config::Config::default();
        config.pet.enabled = true;
        config.pet.assets_dir = assets_dir.to_owned();
        config.pet.layer = "overlay".to_owned();
        let alpha_position = PositionSpec {
            corner: Corner::TopLeft,
            margin_x: 30.0,
            margin_y: 40.0,
        };
        let beta_position = PositionSpec {
            corner: Corner::BottomRight,
            margin_x: 50.0,
            margin_y: 60.0,
        };
        let alpha_layout = layout_for(300.0, anchor_body(300.0, &alpha_position, screen), screen);
        let beta_layout = layout_for(220.0, anchor_body(220.0, &beta_position, screen), screen);
        let shots = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/live-shots");
        std::fs::create_dir_all(&shots).expect("create screenshot directory");
        let bare_alpha = shots.join("pet-multi-bare-alpha.png");
        let bare_beta = shots.join("pet-multi-bare-beta.png");
        let alpha_size = (
            alpha_layout.window_size.0.round() as i32,
            alpha_layout.window_size.1.round() as i32,
        );
        let beta_size = (
            beta_layout.window_size.0.round() as i32,
            beta_layout.window_size.1.round() as i32,
        );
        grab(alpha_layout.window_pos, alpha_size, &bare_alpha);
        grab(beta_layout.window_pos, beta_size, &bare_beta);

        let world = super::PetWorld::try_start(app, &config, screen)
            .expect("PetWorld starts with two visible instances");
        wait_until("both pet layers map", || {
            count_layers(super::NAMESPACE) >= 2
        });
        pump(Duration::from_millis(300));
        assert_eq!(
            count_layers(super::NAMESPACE),
            2,
            "only alpha/beta create windows; web-only/invalid/pack are skipped"
        );
        let layers = niri_json("layers");
        for layer in layers.as_array().expect("layers array") {
            if layer["namespace"] == super::NAMESPACE {
                assert_eq!(layer["keyboard_interactivity"], "None");
                assert_eq!(layer["layer"], "Overlay");
            }
        }
        let snapshots = world.snapshots(std::time::Instant::now());
        assert_eq!(snapshots.len(), 2);
        let ids: Vec<&str> = snapshots
            .iter()
            .map(|snapshot| snapshot.id.as_str())
            .collect();
        assert_eq!(ids, ["alpha", "beta"]);
        assert!(snapshots
            .iter()
            .all(|snapshot| snapshot.asset_root == "main"));
        let alpha = snapshots
            .iter()
            .find(|snapshot| snapshot.id == "alpha")
            .unwrap();
        let beta = snapshots
            .iter()
            .find(|snapshot| snapshot.id == "beta")
            .unwrap();
        assert_eq!(alpha.window_size, alpha_size);
        assert_eq!(alpha.window_pos, alpha_layout.window_pos);
        assert!((alpha.body_box.0 - alpha_layout.body_box.0).abs() < 1e-6);
        assert!((alpha.body_box.1 - alpha_layout.body_box.1).abs() < 1e-6);
        assert_eq!(beta.window_size, beta_size);
        assert_eq!(beta.window_pos, beta_layout.window_pos);
        assert!((beta.body_box.0 - beta_layout.body_box.0).abs() < 1e-6);
        assert!((beta.body_box.1 - beta_layout.body_box.1).abs() < 1e-6);
        assert!(alpha.input_region_applied);
        assert!(beta.input_region_applied);
        let description = world.describe();
        for needle in ["id=alpha", "id=beta", "assetRoot=main", assets_dir] {
            assert!(
                description.contains(needle),
                "describe missing {needle:?}: {description}"
            );
        }
        for unwanted in ["packy", "web-only", "../bad"] {
            assert!(
                !description.contains(unwanted),
                "describe leaks {unwanted}: {description}"
            );
        }

        // 截图验证：两个窗口都在各自位置画出角色，且角落透明。
        pump(Duration::from_secs(1));
        let alpha_shot = shots.join("pet-multi-alpha.png");
        let beta_shot = shots.join("pet-multi-beta.png");
        grab(alpha_layout.window_pos, alpha_size, &alpha_shot);
        grab(beta_layout.window_pos, beta_size, &beta_shot);
        for (bare_path, shot_path, logical_size) in [
            (&bare_alpha, &alpha_shot, alpha_size),
            (&bare_beta, &beta_shot, beta_size),
        ] {
            let (bare_pixels, width, height) = read_pixels(bare_path);
            let (pixels, shot_width, shot_height) = read_pixels(shot_path);
            assert_eq!((shot_width, shot_height), (width, height));
            let visible = changed_pixels(&bare_pixels, &pixels);
            assert!(
                visible > 150,
                "{}: only {visible} pixels differ from the bare desktop",
                shot_path.display()
            );
            let scale = width as f64 / f64::from(logical_size.0);
            let x = ((2.0 * scale) as usize).min(width - 1);
            let y = ((2.0 * scale) as usize).min(height - 1);
            assert_eq!(
                pixel_at(&pixels, width, x, y),
                pixel_at(&bare_pixels, width, x, y),
                "{}: corner stays transparent",
                shot_path.display()
            );
        }

        // 2 实例 CPU / RSS 基线（进程 /proc 采样，debug/lavapipe 环境）。
        pump(Duration::from_secs(1));
        let rss_before = proc_rss_kb().expect("read VmRSS");
        let ticks_before = proc_cpu_ticks().expect("read /proc/self/stat");
        let sampled_at = std::time::Instant::now();
        pump(Duration::from_secs(2));
        let elapsed = sampled_at.elapsed().as_secs_f64();
        let rss_after = proc_rss_kb().unwrap_or(rss_before);
        let ticks_after = proc_cpu_ticks().unwrap_or(ticks_before);
        let clk = clock_ticks();
        let cpu_pct = (ticks_after.saturating_sub(ticks_before) as f64 / clk / elapsed) * 100.0;
        eprintln!(
            "live_pet_multi baseline: instances=2 rss_kb={rss_after} rss_mb={:.1} single_core_cpu_pct={cpu_pct:.1}",
            rss_after as f64 / 1024.0
        );

        // 单只 idle 播完转入随机链：seq 会递增。
        let alpha_seq = alpha.seq;
        wait_until_for(
            "alpha idle transitions to the random chain",
            Duration::from_secs(20),
            &mut || {
                world
                    .snapshot(std::time::Instant::now(), "alpha")
                    .is_some_and(|snapshot| snapshot.seq > alpha_seq)
            },
        );

        drop(world);
        wait_until("pet layers disappear", || {
            count_layers(super::NAMESPACE) == 0
        });

        // 混合配置：追加一个 idle 文件缺失的 main 条目实例；只跳过该实例，alpha/beta 仍建窗。
        let roots = crate::pet::config::PetRoots {
            package_root: std::path::PathBuf::from(assets_dir),
            user_root: user_root.clone(),
        };
        let mut mixed_merged =
            crate::pet::config::read_all_config(&roots, false).expect("read user config for mixed");
        let mut ghost_entry = mixed_merged.entries[0].1.clone();
        ghost_entry.animations.idle = vec!["不存在的待机".to_owned()];
        ghost_entry.pets = vec![serde_json::json!({
            "id": "ghost", "name": "缺素材", "size": 300, "display": "desktop",
            "balanceEnabled": true, "whisperEnabled": true, "workStatusEnabled": true,
            "fixedEnabled": false,
            "position": {"corner": "top-right", "marginX": 10, "marginY": 10}
        })];
        mixed_merged.entries.push(("main".to_owned(), ghost_entry));
        let mixed = super::PetWorld::start_from_merged(app, &config, screen, roots, mixed_merged)
            .expect("mixed world starts with the valid alpha/beta instances");
        wait_until("mixed pet layers map", || {
            count_layers(super::NAMESPACE) >= 2
        });
        pump(Duration::from_millis(300));
        assert_eq!(
            count_layers(super::NAMESPACE),
            2,
            "missing idle ghost is skipped while alpha/beta stay visible"
        );
        let mixed_snapshots = mixed.snapshots(std::time::Instant::now());
        assert_eq!(mixed_snapshots.len(), 2);
        assert_eq!(
            mixed_snapshots
                .iter()
                .map(|snapshot| snapshot.id.as_str())
                .collect::<Vec<_>>(),
            ["alpha", "beta"]
        );
        assert!(
            !mixed.describe().contains("ghost"),
            "skipped ghost must not appear in describe: {}",
            mixed.describe()
        );
        drop(mixed);
        wait_until("mixed pet layers disappear", || {
            count_layers(super::NAMESPACE) == 0
        });
        drop(env_guard);

        // 全部实例都没有可用 idle 素材：try_start 返回 None，并回退 M6 徽章。
        let unavailable_root = base.join("unavailable");
        std::fs::create_dir_all(&unavailable_root).expect("create unavailable root");
        std::fs::write(
            unavailable_root.join("main-config.jsonc"),
            r#"{
                "animations": {
                    "idle": ["不存在的待机"], "turn": [], "drag": [], "clicks": [], "impacts": [],
                    "moves": {"default": {}, "actions": []},
                    "categories": [],
                    "events": {"balance": ["余额"]},
                    "sleep": [{"start": ["睡觉-开始"], "loop": ["睡觉-循环"], "end": ["睡觉-起来"]}]
                }
            }"#,
        )
        .expect("write unavailable user config");
        let _env2 = EnvGuard::set("DSH_PET_DATA_DIR", &unavailable_root);
        assert!(
            super::PetWorld::try_start(app, &config, screen).is_none(),
            "all instances skipped -> try_start returns None"
        );
        assert_eq!(count_layers(super::NAMESPACE), 0);
        assert!(config.widget.enabled, "widget fallback stays enabled");
        let actions = crate::widget::Actions {
            open_main: std::rc::Rc::new(|| {}),
            reconnect: std::rc::Rc::new(|| {}),
            submit_prompt: std::rc::Rc::new(|_, _| Ok(())),
            open_session: std::rc::Rc::new(|_| {}),
        };
        let widget = crate::widget::Widget::new(app, &config.widget, screen, actions);
        wait_until("fallback widget maps", || {
            count_layers("dsh-glance-widget") >= 1
        });
        drop(widget);
        wait_until("fallback widget disappears", || {
            count_layers("dsh-glance-widget") == 0
        });
        let _ = std::fs::remove_dir_all(&base);
    }

    /// 真机验收（手动）：点击回应（clicks + 挤压）、睡觉三段与点击唤醒、点击空池。
    /// `DSH_GLANCE_TEST_PET_ASSETS=/path/to/dsh-pet/assets cargo test live_pet_click_sleep -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_pet_click_sleep() {
        crate::logging::init();
        let assets_dir = match std::env::var("DSH_GLANCE_TEST_PET_ASSETS") {
            Ok(value) if !value.trim().is_empty() => value,
            _ => {
                eprintln!("skipped: set DSH_GLANCE_TEST_PET_ASSETS");
                return;
            }
        };
        if !niri_available() || !grim_available() {
            eprintln!("skipped: niri or grim is unavailable");
            return;
        }
        let _ = crate::test_ui::on_gtk_thread(move || {
            let Some(app) =
                crate::test_ui::registered_application("org.dsh.Glance.M9Test.LiveClickSleep")
            else {
                eprintln!("skipped: no D-Bus session bus");
                return;
            };
            let screen = screen();
            if covered_by_full_output_window(screen) {
                eprintln!(
                    "skipped: a window covers the whole output, the pet would be hidden behind it"
                );
                return;
            }
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                live_pet_click_sleep_body(&app, screen, &assets_dir);
            }));
            if let Err(payload) = outcome {
                if covered_by_full_output_window(screen) {
                    eprintln!(
                        "skipped: a window covers the whole output while the check was running"
                    );
                    return;
                }
                std::panic::resume_unwind(payload);
            }
        });
    }

    fn live_pet_click_sleep_body(app: &gtk4::Application, screen: (i32, i32), assets_dir: &str) {
        const CLICK_NAMES: [&str; 5] = [
            "点击回应-开心跃动",
            "点击回应-害羞惊讶",
            "点击回应-傲娇生气",
            "点击回应-挠痒咯咯笑",
            "点击回应-元气挥手",
        ];
        const END_TEXTS: [&str; 2] = ["唔……我醒了。", "睡饱啦，主人！"];

        let base = empty_temp_dir("live-pet-click-sleep");
        let user_root = base.join("user");
        std::fs::create_dir_all(&user_root).expect("create user root");
        let env_guard = EnvGuard::set("DSH_PET_DATA_DIR", &user_root);
        let mut config = crate::config::Config::default();
        config.pet.enabled = true;
        config.pet.assets_dir = assets_dir.to_owned();
        config.pet.layer = "overlay".to_owned();
        let position = PositionSpec {
            corner: Corner::TopRight,
            margin_x: 24.0,
            margin_y: 100.0,
        };
        let layout = layout_for(462.0, anchor_body(462.0, &position, screen), screen);
        let window_pos = layout.window_pos;
        let window_size = (
            layout.window_size.0.round() as i32,
            layout.window_size.1.round() as i32,
        );
        let shots = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/live-shots");
        std::fs::create_dir_all(&shots).expect("create screenshot directory");

        let world = super::PetWorld::try_start(app, &config, screen)
            .expect("PetWorld starts for click/sleep test");
        wait_until("the pet layer maps", || count_layers(super::NAMESPACE) >= 1);
        pump(Duration::from_millis(500));
        let initial = world
            .snapshot(std::time::Instant::now(), "main")
            .expect("main instance snapshot");
        assert_eq!(initial.anim, "待机呼吸休闲");
        assert_eq!(initial.sleep_phase, None);
        assert_eq!(initial.facing, super::Facing::Left);
        assert!(initial.once);

        let before_click = shots.join("pet-click-before.png");
        grab(window_pos, window_size, &before_click);

        // ① 醒着点击：切到 clicks 池动画、once=true、seq 递增、首帧后挤压。
        assert!(world.on_click("main"));
        let clicked = world
            .snapshot(std::time::Instant::now(), "main")
            .expect("main instance snapshot");
        assert!(
            CLICK_NAMES.contains(&clicked.anim.as_str()),
            "click anim was {}",
            clicked.anim
        );
        assert!(clicked.once);
        assert_eq!(clicked.seq, initial.seq + 1);
        wait_until_for(
            "click squash starts on the new front frame",
            Duration::from_secs(5),
            &mut || {
                world
                    .snapshot(std::time::Instant::now(), "main")
                    .is_some_and(|snapshot| snapshot.squash_count > 0 && snapshot.squash_active)
            },
        );
        let squashing = world
            .snapshot(std::time::Instant::now(), "main")
            .expect("main instance snapshot");
        let scale = squashing.squash_scale.expect("squash scale while active");
        assert!(
            (0.54..=1.12).contains(&scale),
            "squash scale out of range: {scale}"
        );
        pump(Duration::from_millis(400));
        let after_click = shots.join("pet-click-after.png");
        grab(window_pos, window_size, &after_click);
        let (before_pixels, before_w, before_h) = read_pixels(&before_click);
        let (after_pixels, after_w, after_h) = read_pixels(&after_click);
        assert_eq!((before_w, before_h), (after_w, after_h));
        let click_moved = changed_pixels(&before_pixels, &after_pixels);
        assert!(
            click_moved > 100,
            "click animation should change frames: {click_moved}"
        );

        // ② 请求入睡：start（once）→ 等待 EOS 进入 loop（无限循环）。
        assert!(world.request_sleep("main"));
        let sleeping = world
            .snapshot(std::time::Instant::now(), "main")
            .expect("main instance snapshot");
        assert_eq!(sleeping.sleep_phase, Some(super::sleep::SleepPhase::Start));
        assert_eq!(sleeping.anim, "睡觉-开始");
        assert!(sleeping.once);
        assert!(
            sleeping.whisper.is_some(),
            "sleep start text should be said"
        );
        wait_until_for(
            "sleep start advances to loop",
            Duration::from_secs(20),
            &mut || {
                world
                    .snapshot(std::time::Instant::now(), "main")
                    .is_some_and(|snapshot| {
                        snapshot.sleep_phase == Some(super::sleep::SleepPhase::Loop)
                    })
            },
        );
        let looped = world
            .snapshot(std::time::Instant::now(), "main")
            .expect("main instance snapshot");
        assert_eq!(looped.anim, "睡觉-循环");
        assert!(!looped.once);

        // ③ 睡着（loop）时点击：挤压 + 叫醒（end），不播点击回应。
        let squash_before_wake = looped.squash_count;
        assert!(world.on_click("main"));
        let waking = world
            .snapshot(std::time::Instant::now(), "main")
            .expect("main instance snapshot");
        assert_eq!(waking.sleep_phase, Some(super::sleep::SleepPhase::End));
        assert_eq!(waking.anim, "睡觉-起来");
        assert!(waking.once);
        assert!(!CLICK_NAMES.contains(&waking.anim.as_str()));
        assert_eq!(waking.squash_count, squash_before_wake + 1);
        assert!(
            waking
                .whisper
                .as_deref()
                .is_some_and(|text| END_TEXTS.contains(&text)),
            "wake text was {:?}",
            waking.whisper
        );
        wait_until_for(
            "sleep end hands back to the random chain",
            Duration::from_secs(20),
            &mut || {
                world
                    .snapshot(std::time::Instant::now(), "main")
                    .is_some_and(|snapshot| snapshot.sleep_phase.is_none())
            },
        );
        let awake = world
            .snapshot(std::time::Instant::now(), "main")
            .expect("main instance snapshot");
        assert_ne!(awake.anim, "睡觉-起来");

        // ④ 入睡过渡（start）里点击：取消本次入睡并走普通点击回应（不播 end）。
        assert!(world.request_sleep("main"));
        let start_again = world
            .snapshot(std::time::Instant::now(), "main")
            .expect("main instance snapshot");
        assert_eq!(
            start_again.sleep_phase,
            Some(super::sleep::SleepPhase::Start)
        );
        assert_eq!(start_again.anim, "睡觉-开始");
        let squash_before_cancel = start_again.squash_count;
        assert!(world.on_click("main"));
        let cancelled = world
            .snapshot(std::time::Instant::now(), "main")
            .expect("main instance snapshot");
        assert_eq!(cancelled.sleep_phase, None);
        assert!(
            CLICK_NAMES.contains(&cancelled.anim.as_str()),
            "start cancel should fall through to a normal click: {}",
            cancelled.anim
        );
        assert!(cancelled.once);
        wait_until_for(
            "cancelled-start click squash starts",
            Duration::from_secs(5),
            &mut || {
                world
                    .snapshot(std::time::Instant::now(), "main")
                    .is_some_and(|snapshot| snapshot.squash_count > squash_before_cancel)
            },
        );
        drop(world);
        wait_until("the pet layer disappears", || {
            count_layers(super::NAMESPACE) == 0
        });
        drop(env_guard);

        // ⑤ 点击空池：仍置 once=true，但不 bumpSeq、不挤压、不换源。
        let empty_clicks_root = base.join("empty-clicks");
        std::fs::create_dir_all(&empty_clicks_root).expect("create empty clicks root");
        std::fs::write(
            empty_clicks_root.join("main-config.jsonc"),
            r#"{
                "animations": {
                    "idle": ["待机呼吸休闲"], "turn": [], "drag": [], "clicks": [], "impacts": [],
                    "moves": {"default": {}, "actions": []},
                    "categories": [],
                    "events": {"balance": ["余额"]},
                    "sleep": [{"start": ["睡觉-开始"], "loop": ["睡觉-循环"], "end": ["睡觉-起来"]}]
                }
            }"#,
        )
        .expect("write empty clicks config");
        let _env2 = EnvGuard::set("DSH_PET_DATA_DIR", &empty_clicks_root);
        let world2 = super::PetWorld::try_start(app, &config, screen)
            .expect("PetWorld starts with empty clicks");
        wait_until("second pet layer maps", || {
            count_layers(super::NAMESPACE) >= 1
        });
        pump(Duration::from_millis(500));
        let before = world2
            .snapshot(std::time::Instant::now(), "main")
            .expect("main instance snapshot");
        assert!(world2.on_click("main"));
        let after = world2
            .snapshot(std::time::Instant::now(), "main")
            .expect("main instance snapshot");
        assert_eq!(after.anim, before.anim);
        assert_eq!(after.seq, before.seq);
        assert_eq!(after.squash_count, before.squash_count);
        assert!(after.once);
        drop(world2);
        wait_until("second pet layer disappears", || {
            count_layers(super::NAMESPACE) == 0
        });
        let _ = std::fs::remove_dir_all(&base);
    }

    fn count_layers(namespace: &str) -> usize {
        niri_json("layers")
            .as_array()
            .map(|layers| {
                layers
                    .iter()
                    .filter(|layer| layer["namespace"] == namespace)
                    .count()
            })
            .unwrap_or(0)
    }

    fn proc_rss_kb() -> Option<u64> {
        let status = std::fs::read_to_string("/proc/self/status").ok()?;
        status.lines().find_map(|line| {
            let rest = line.strip_prefix("VmRSS:")?;
            rest.split_whitespace().next()?.parse().ok()
        })
    }

    fn proc_cpu_ticks() -> Option<u64> {
        let stat = std::fs::read_to_string("/proc/self/stat").ok()?;
        let close = stat.rfind(')')?;
        let rest = stat.get(close + 1..)?.trim_start();
        let fields: Vec<&str> = rest.split_whitespace().collect();
        let utime: u64 = fields.get(11)?.parse().ok()?;
        let stime: u64 = fields.get(12)?.parse().ok()?;
        Some(utime.saturating_add(stime))
    }

    fn clock_ticks() -> f64 {
        // SAFETY: sysconf 只读系统常量，无副作用。
        let ticks = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
        if ticks > 0 {
            ticks as f64
        } else {
            100.0
        }
    }

    struct EnvGuard {
        key: &'static str,
        previous: Option<std::ffi::OsString>,
    }

    impl EnvGuard {
        fn set(key: &'static str, value: &std::path::Path) -> Self {
            let previous = std::env::var_os(key);
            std::env::set_var(key, value);
            Self { key, previous }
        }
    }

    impl Drop for EnvGuard {
        fn drop(&mut self) {
            match self.previous.take() {
                Some(value) => std::env::set_var(self.key, value),
                None => std::env::remove_var(self.key),
            }
        }
    }

    fn empty_temp_dir(name: &str) -> std::path::PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |duration| duration.as_nanos());
        let dir =
            std::env::temp_dir().join(format!("dsh-glance-{name}-{}-{nanos}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temporary directory");
        dir
    }

    fn niri_available() -> bool {
        std::process::Command::new("niri")
            .args(["msg", "--json", "outputs"])
            .output()
            .is_ok_and(|output| output.status.success())
    }

    fn grim_available() -> bool {
        // grim 没有 --version，`-h` 打印用法并以 0 退出。
        std::process::Command::new("grim")
            .arg("-h")
            .output()
            .is_ok_and(|output| output.status.success())
    }

    fn niri_json(query: &str) -> serde_json::Value {
        let output = std::process::Command::new("niri")
            .args(["msg", "--json", query])
            .output()
            .expect("this check needs niri");
        serde_json::from_slice(&output.stdout).expect("niri answers in JSON")
    }

    fn screen() -> (i32, i32) {
        let outputs = niri_json("outputs");
        let (_, first) = outputs
            .as_object()
            .expect("outputs")
            .into_iter()
            .next()
            .expect("an output");
        let logical = &first["logical"];
        (
            logical["width"].as_i64().unwrap() as i32,
            logical["height"].as_i64().unwrap() as i32,
        )
    }

    fn covered_by_full_output_window(screen: (i32, i32)) -> bool {
        let active = niri_json("workspaces").as_array().and_then(|spaces| {
            spaces
                .iter()
                .find(|space| space["is_active"].as_bool() == Some(true))
                .and_then(|space| space["id"].as_i64())
        });
        let whole: Vec<serde_json::Value> = vec![screen.0.into(), screen.1.into()];
        niri_json("windows").as_array().is_some_and(|windows| {
            windows.iter().any(|window| {
                window["workspace_id"].as_i64() == active
                    && window["layout"]["window_size"].as_array() == Some(&whole)
            })
        })
    }

    fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
        wait_until_for(what, Duration::from_secs(10), &mut done);
    }

    fn wait_until_for(what: &str, timeout: Duration, done: &mut impl FnMut() -> bool) {
        let context = glib::MainContext::default();
        let started = std::time::Instant::now();
        while !done() {
            assert!(started.elapsed() < timeout, "timed out waiting for {what}");
            context.iteration(false);
            std::thread::sleep(Duration::from_millis(5));
        }
        eprintln!("ok: {what}");
    }

    fn pump(duration: Duration) {
        let context = glib::MainContext::default();
        let started = std::time::Instant::now();
        while started.elapsed() < duration {
            context.iteration(false);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn grab(at: (i32, i32), size: (i32, i32), path: &std::path::Path) {
        let geometry = format!("{},{} {}x{}", at.0, at.1, size.0, size.1);
        let status = std::process::Command::new("grim")
            .args(["-g", &geometry])
            .arg(path)
            .status();
        eprintln!("screenshot: {} ({geometry})", path.display());
        assert!(
            status.is_ok_and(|status| status.success()),
            "grim failed to capture {geometry}"
        );
    }

    /// 读回截图：每像素 3 字节 RGB。`gdk::Texture::download` 给出的是 BGRA（见
    /// `widget` 模块的 `screenshots_read_back_as_red_green_blue`），这里换回 RGB。
    fn read_pixels(shot: &std::path::Path) -> (Vec<u8>, usize, usize) {
        let texture = gtk4::gdk::Texture::from_filename(shot).expect("read the screenshot back");
        let width = texture.width() as usize;
        let height = texture.height() as usize;
        let mut bgra = vec![0u8; width * 4 * height];
        texture.download(&mut bgra, width * 4);
        let pixels = bgra
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|pixel| [pixel[2], pixel[1], pixel[0]])
            .collect();
        (pixels, width, height)
    }

    fn pixel_at(pixels: &[u8], width: usize, x: usize, y: usize) -> [u8; 3] {
        let offset = (y * width + x) * 3;
        [pixels[offset], pixels[offset + 1], pixels[offset + 2]]
    }

    /// 两张截图里任意通道差超过 8 的像素数（忽略截图压缩/量化噪声）。
    fn changed_pixels(left: &[u8], right: &[u8]) -> usize {
        left.as_chunks::<3>()
            .0
            .iter()
            .zip(right.as_chunks::<3>().0.iter())
            .filter(|(a, b)| (0..3).any(|channel| a[channel].abs_diff(b[channel]) > 8))
            .count()
    }
}
