//! 原生 Wayland 紧贴尺寸桌面宠物与按需 Cairo+PangoCairo 气泡层（零 GTK4、零 GStreamer）。

use super::monitors::OutputSet;
use super::surface::{LayerSurface, BTN_LEFT, BTN_MIDDLE, BTN_RIGHT};
use super::text;
use crate::driver::host::PetFacts;
use crate::vpx_player::{self, EndMode, PetPlayer};
use bot_glance_backend_api::progress::{ProgressList, ProgressStepStatus};
use bot_glance_core::backend::{BackendId, BotEvent, BotRunState, PetAction};
use bot_glance_core::i18n;
use bot_glance_core::pet_assets as assets;
use bot_glance_core::status::WorkState;
use bot_glance_dsh_adapter::dsh_client::{BridgeEvent, BridgeStatus, SessionEvent, WorkStreamMsg};
use bot_glance_shared::config::{self, Config, QuotaSettings};
use bot_glance_shared::ipc::{DaemonPush, MenuItemDto, ToastKindDto};
use bot_glance_shared::pet::balance::{self, BalanceReading};
use bot_glance_shared::pet::bubble::BUBBLE_DURATION_MS;
use bot_glance_shared::pet::config::{
    flatten_pets, read_all_config, Corner, Facing, PetInstanceConfig, PetRoots,
};
use bot_glance_shared::pet::flow::{
    decide_ended_cue_with_rng, decide_next_animation_with_rng, default_random, EndedCue,
};
use bot_glance_shared::pet::geometry::{
    anchor_pixel, derive_pet_metrics, hit_rect_i32, scaled_hit_rect, PetMetrics, Rect,
};
use bot_glance_shared::pet::lines::{self, WorkLine};
use bot_glance_shared::pet::memes::{self, MemeEntry};
use bot_glance_shared::pet::menu::{
    self, build_native_menu_with_more, has_usable_sleep, is_no_mirror_animation, MenuAction,
    MenuLeaf, MenuMoreItem, MenuNode, NativeMenuFlags,
};
use bot_glance_shared::pet::motion::{FlightDriver, SquashState, TiltState};
use bot_glance_shared::pet::physics::{
    decide_release, ease_tilt_deg, flight_tilt_deg, landing_squash, pet_transform,
    pet_transform_affine, throw_bounds_in, throw_space, trim_trail, DragSample, ReleaseDecision,
    ReleaseInput, SQ_SQUASH,
};
use bot_glance_shared::pet::pickers::{pick, pick_slot, roll_kind, RollKind};
use bot_glance_shared::pet::quota::{self, Reading as QuotaReading};
use bot_glance_shared::pet::sleep::{pick_sleep_names, pick_sleep_text, SleepPhase};
use bot_glance_shared::pet::walk::{WalkCtx, WalkDriver};
use bot_glance_shared::pet::watch::{NoActivityProbe, WatchInput, WatchOutput, WorkStatusMachine};
use bot_glance_shared::work_phrases::{
    bot_event_work_state, compact_bubble_text, next_rotating_work_phrase,
    sanitize_bot_toast_summary, should_ignore_bot_work_update, should_keep_bot_work_phrase,
    should_republish_bot_work_from_stream,
};
use std::f64::consts::PI;
use std::path::PathBuf;
use std::sync::mpsc as std_mpsc;
use std::time::{Duration, Instant};
use wayland_client::protocol::{
    wl_buffer, wl_compositor, wl_region, wl_shm, wl_shm_pool, wl_surface,
};
use wayland_client::{Dispatch, QueueHandle};
use wayland_protocols_wlr::layer_shell::v1::client::{
    zwlr_layer_shell_v1::ZwlrLayerShellV1, zwlr_layer_surface_v1::ZwlrLayerSurfaceV1,
};

const PET_NAMESPACE: &str = "bot-glance-pet";
const BUBBLE_NAMESPACE: &str = "bot-glance-bubble";
const BUBBLE_OVERLAP_RATIO: f64 = 0.050;
const BUBBLE_TAIL_W: f64 = 24.0;
const BUBBLE_TAIL_H: f64 = 8.0;
const BUBBLE_MAX_W: f64 = 276.0;
const BUBBLE_PAD_X: f64 = 12.0;
const BUBBLE_PAD_Y: f64 = 9.0;
const BUBBLE_RADIUS: f64 = 12.0;
const BUBBLE_SHADOW_PAD: f64 = 6.0;
const WORK_PHRASE_INTERVAL: Duration = Duration::from_secs(7);
const DRAG_MOVE_THRESHOLD: f64 = 8.0;

#[derive(Debug)]
pub enum PetWorldAction {
    PushUi(Box<DaemonPush>),
    OpenDshMain,
    OpenBackendWindow {
        backend: BackendId,
        bot_id: Option<String>,
        conversation_id: Option<String>,
    },
    OpenSettings,
    NewChat,
    Reconnect,
    ReloadConfig,
    Quit,
}

impl PetWorldAction {
    pub fn push_ui(push: DaemonPush) -> Self {
        Self::PushUi(Box::new(push))
    }
}

#[derive(Clone, Copy)]
struct MenuContextFlags {
    dsh_main_available: bool,
    ds_bot_bound: bool,
    balance_enabled: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PetAnimOutcome {
    Played,
    UnknownPet,
    UnknownAnimation,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
struct BubbleContent {
    text: String,
    image_path: Option<PathBuf>,
    image_name: Option<String>,
    progress: Option<ProgressList>,
    progress_expanded: bool,
    is_work: bool,
    target_backend: Option<BackendId>,
    target_bot_id: Option<String>,
    target_conversation: Option<String>,
}

impl BubbleContent {
    fn is_visible(&self) -> bool {
        !self.text.trim().is_empty()
            || self.image_path.is_some()
            || self.progress.as_ref().is_some_and(|p| !p.steps.is_empty())
    }
}

pub struct NativePetInstance {
    pub id: String,
    pub name: String,
    pub config: PetInstanceConfig,
    pub body_surface: LayerSurface,
    pub bubble_surface: LayerSurface,
    metrics: PetMetrics,
    body_w: i32,
    body_h: i32,
    box_pos: (f64, f64),
    home_pos: (f64, f64),
    output_origin: (i32, i32),
    output_rect: Rect,
    facing: Facing,
    current_anim: String,
    player: Option<PetPlayer>,
    last_frame_gen: u64,
    cached_frame_w: u32,
    cached_frame_h: u32,
    cached_frame_argb: Vec<u8>,
    body_dirty: bool,

    sleep_phase: Option<SleepPhase>,
    sleep_loop_anim: Option<String>,
    sleep_end_anim: Option<String>,
    walk: WalkDriver,

    press_started: Option<Instant>,
    press_surface_xy: (f64, f64),
    pointer_xy: (f64, f64),
    dragging: bool,
    drag_moved: bool,
    drag_trail: Vec<DragSample>,
    drag_origin: Instant,
    flight: FlightDriver,
    tilt: TiltState,
    squash: SquashState,
    last_tick: Instant,

    bubble: BubbleContent,
    bubble_expires_at: Option<Instant>,
    bubble_dirty: bool,
    bubble_header_height: f64,
    bubble_pointer_xy: (f64, f64),
    cached_meme_path: Option<PathBuf>,
    cached_meme_img: Option<cairo::ImageSurface>,

    work_state: Option<WorkState>,
    work_session: Option<String>,
    work_phrase_cursor: usize,
    last_work_phrase_at: Option<Instant>,
    last_work_phrase: Option<String>,
    work_machine: WorkStatusMachine,
    memes: Vec<MemeEntry>,
}

impl NativePetInstance {
    #[allow(
        clippy::too_many_arguments,
        reason = "Pet instance startup needs compositor globals, roots, output geometry, and app config"
    )]
    fn create<D>(
        compositor: &wl_compositor::WlCompositor,
        layer_shell: &ZwlrLayerShellV1,
        qh: &QueueHandle<D>,
        outputs: &OutputSet,
        roots: &PetRoots,
        app_config: &Config,
        pet_cfg: PetInstanceConfig,
        first_anim: (String, PathBuf),
    ) -> Self
    where
        D: Dispatch<wl_surface::WlSurface, ()>
            + Dispatch<ZwlrLayerSurfaceV1, ()>
            + Dispatch<wl_region::WlRegion, ()>
            + 'static,
    {
        let out = outputs.outputs.first();
        let output_key = out
            .map(|o| o.key(0))
            .unwrap_or_else(|| "default".to_owned());
        let scale = out.map(|o| o.scale.max(1)).unwrap_or(1);
        let output_rect = out.map(super::monitors::OutputInfo::rect).unwrap_or(Rect {
            x: 0.0,
            y: 0.0,
            width: 1920.0,
            height: 1080.0,
        });
        let output_origin = (output_rect.x.round() as i32, output_rect.y.round() as i32);

        let size = pet_cfg.size.clamp(120.0, 960.0);
        let metrics = derive_pet_metrics(size);
        let body_w = size.round().max(64.0) as i32;
        let body_h = (size * 9.0 / 16.0).round().max(36.0) as i32;

        let home_pos = anchor_pixel(
            pet_cfg.position.corner,
            pet_cfg.position.margin_x,
            pet_cfg.position.margin_y,
            size,
            (output_rect.width, output_rect.height),
            Some(output_rect),
        );
        let saved = app_config.pet.positions.get(&pet_cfg.id);
        let box_pos = if let Some(pos) = saved {
            if pos.monitor.as_deref() == Some(output_key.as_str()) {
                (
                    output_rect.x + f64::from(pos.x),
                    output_rect.y + f64::from(pos.y),
                )
            } else {
                (f64::from(pos.x), f64::from(pos.y))
            }
        } else {
            home_pos
        };

        let mut body_surface = LayerSurface::create(
            compositor,
            layer_shell,
            qh,
            out.map(|o| &o.wl_output),
            output_key.clone(),
            &app_config.pet.layer,
            PET_NAMESPACE,
            body_w,
            body_h,
            scale,
            &format!("pet-{}", pet_cfg.id),
        );
        let hit = hit_rect_i32(&scaled_hit_rect(size));
        body_surface.set_input_rect(compositor, qh, Some(hit));
        body_surface.set_position(
            box_pos.0.round() as i32 - output_origin.0,
            box_pos.1.round() as i32 - output_origin.1,
        );

        let bubble_surface = LayerSurface::create_hidden(
            compositor,
            layer_shell,
            qh,
            out.map(|o| &o.wl_output),
            output_key,
            &app_config.pet.layer,
            BUBBLE_NAMESPACE,
            scale,
            &format!("bubble-{}", pet_cfg.id),
        );

        let (anim_name, anim_path) = first_anim;
        let player = PetPlayer::play(&anim_path, EndMode::Once, None).ok();
        let memes = memes::catalog(roots, &pet_cfg.asset_root, &pet_cfg.entry.memes);
        let facing = match pet_cfg.position.corner {
            Corner::TopLeft | Corner::BottomLeft => Facing::Right,
            Corner::TopRight | Corner::BottomRight => Facing::Left,
        };
        let automation_silent = pet_cfg.entry.automation_silent;

        Self {
            id: pet_cfg.id.clone(),
            name: pet_cfg.name.clone(),
            config: pet_cfg,
            body_surface,
            bubble_surface,
            metrics,
            body_w,
            body_h,
            box_pos,
            home_pos,
            output_origin,
            output_rect,
            facing,
            current_anim: anim_name,
            player,
            last_frame_gen: 0,
            cached_frame_w: 0,
            cached_frame_h: 0,
            cached_frame_argb: Vec::new(),
            body_dirty: true,
            sleep_phase: None,
            sleep_loop_anim: None,
            sleep_end_anim: None,
            walk: WalkDriver::default(),
            press_started: None,
            press_surface_xy: (0.0, 0.0),
            pointer_xy: (0.0, 0.0),
            dragging: false,
            drag_moved: false,
            drag_trail: Vec::new(),
            drag_origin: Instant::now(),
            flight: FlightDriver::default(),
            tilt: TiltState::default(),
            squash: SquashState::default(),
            last_tick: Instant::now(),
            bubble: BubbleContent::default(),
            bubble_expires_at: None,
            bubble_dirty: false,
            bubble_header_height: 0.0,
            bubble_pointer_xy: (0.0, 0.0),
            cached_meme_path: None,
            cached_meme_img: None,
            work_state: None,
            work_session: None,
            work_phrase_cursor: 0,
            last_work_phrase_at: None,
            last_work_phrase: None,
            work_machine: WorkStatusMachine::new(automation_silent),
            memes,
        }
    }

    pub fn body_anchor_rect(&self) -> (i32, i32, i32, i32) {
        let hit = hit_rect_i32(&scaled_hit_rect(self.metrics.size));
        let bx = self.box_pos.0.round() as i32 + hit.0;
        let by = self.box_pos.1.round() as i32 + hit.1;
        (bx, by, hit.2, hit.3)
    }

    pub fn toast_anchor_rect(&self) -> (i32, i32, i32, i32) {
        let body = self.body_anchor_rect();
        if self.bubble.is_visible() && self.bubble_surface.visible {
            let btop = self.output_origin.1 + self.bubble_surface.margin_top;
            let top = body.1.min(btop);
            let bottom = body.1 + body.3;
            (body.0, top, body.2, (bottom - top).max(1))
        } else {
            body
        }
    }

    fn apply_position(&mut self) {
        let local_x = self.box_pos.0.round() as i32 - self.output_origin.0;
        let local_y = self.box_pos.1.round() as i32 - self.output_origin.1;
        self.body_surface.set_position(local_x, local_y);
        if self.bubble.is_visible() && self.bubble_surface.visible {
            self.reposition_bubble();
        }
    }

    fn compute_bubble_position(&self, bw: i32, bh: i32) -> (i32, i32) {
        let center_x = self.box_pos.0 + f64::from(self.body_w) * 0.5;
        let overlap = f64::from(self.body_w) * BUBBLE_OVERLAP_RATIO;
        let target_bottom = self.box_pos.1 + overlap;
        let raw_x = (center_x - f64::from(bw) * 0.5).round() as i32;
        let raw_y = (target_bottom - f64::from(bh)).round() as i32;

        let min_x = self.output_origin.0 + 8;
        let max_x = (self.output_origin.0 + self.output_rect.width as i32 - bw - 8).max(min_x);
        let min_y = self.output_origin.1 + 8;
        let max_y = (self.output_origin.1 + self.output_rect.height as i32 - bh - 8).max(min_y);

        let clamped_x = raw_x.clamp(min_x, max_x) - self.output_origin.0;
        let clamped_y = raw_y.clamp(min_y, max_y) - self.output_origin.1;
        (clamped_x, clamped_y)
    }

    fn reposition_bubble(&mut self) {
        let (clamped_x, clamped_y) = self
            .compute_bubble_position(self.bubble_surface.logical_w, self.bubble_surface.logical_h);
        self.bubble_surface.set_position(clamped_x, clamped_y);
    }

    pub fn on_body_configure(&mut self, serial: u32, width: u32, height: u32) {
        self.body_surface.on_configure(serial, width, height);
        self.body_dirty = true;
    }

    pub fn on_bubble_configure(&mut self, serial: u32, width: u32, height: u32) {
        self.bubble_surface.on_configure(serial, width, height);
        if self.bubble.is_visible() {
            self.bubble_dirty = true;
        }
    }

    fn play_anim_file(&mut self, roots: &PetRoots, name: &str, once: bool) -> bool {
        let Some(path) = assets::resolve_animation_path(roots, &self.config.asset_root, name)
        else {
            return false;
        };
        if is_no_mirror_animation(&self.config.entry.animations.categories, name) {
            self.facing = Facing::Left;
        }
        let mode = if once { EndMode::Once } else { EndMode::Loop };
        match PetPlayer::play(&path, mode, None) {
            Ok(player) => {
                self.player = Some(player);
                self.current_anim = name.to_owned();
                self.last_frame_gen = 0;
                true
            }
            Err(error) => {
                log::debug!("pet[{}]: cannot play {name:?}: {error}", self.id);
                false
            }
        }
    }

    fn set_bubble(&mut self, content: BubbleContent, duration_ms: Option<u64>) {
        if self.bubble != content {
            self.bubble = content;
            self.bubble_dirty = true;
        }
        self.bubble_expires_at = duration_ms.map(|ms| Instant::now() + Duration::from_millis(ms));
    }

    fn clear_bubble(&mut self) {
        if self.bubble.is_visible() {
            self.bubble = BubbleContent::default();
            self.bubble_dirty = true;
        }
        self.bubble_expires_at = None;
    }

    fn pick_idle_anim(&self) -> Option<String> {
        let mut rng = default_random;
        pick(
            &self.config.entry.animations.idle,
            Some(&self.current_anim),
            &mut rng,
        )
        .or_else(|| {
            self.config
                .entry
                .animations
                .idle
                .first()
                .map(String::as_str)
        })
        .map(str::to_owned)
    }

    fn trigger_sleep(&mut self, roots: &PetRoots) -> bool {
        let mut rng = default_random;
        let Some(picked) = pick_sleep_names(&self.config.entry.animations, &mut rng) else {
            return false;
        };
        self.walk.stop();
        self.flight.stop();
        self.sleep_phase = Some(SleepPhase::Start);
        self.sleep_loop_anim = Some(picked.loop_anim);
        self.sleep_end_anim = Some(picked.end);
        let _ = self.play_anim_file(roots, &picked.start, true);
        if let Some(text) = pick_sleep_text(&self.config.entry.sleep_start_texts, &mut rng) {
            self.set_bubble(
                BubbleContent {
                    text,
                    ..Default::default()
                },
                Some(5000),
            );
        }
        true
    }

    fn trigger_wake(&mut self, roots: &PetRoots) {
        if self.sleep_phase.is_none() {
            return;
        }
        let mut rng = default_random;
        self.sleep_phase = Some(SleepPhase::End);
        if let Some(end_anim) = self.sleep_end_anim.take() {
            if !self.play_anim_file(roots, &end_anim, true) {
                self.sleep_phase = None;
                if let Some(idle) = self.pick_idle_anim() {
                    let _ = self.play_anim_file(roots, &idle, true);
                }
            }
        } else {
            self.sleep_phase = None;
        }
        self.sleep_loop_anim = None;
        if let Some(text) = pick_sleep_text(&self.config.entry.sleep_end_texts, &mut rng) {
            self.set_bubble(
                BubbleContent {
                    text,
                    ..Default::default()
                },
                Some(4500),
            );
        }
    }

    fn is_sleeping(&self) -> bool {
        self.sleep_phase.is_some()
    }

    fn on_anim_ended(&mut self, roots: &PetRoots, outputs: &OutputSet) {
        match self.sleep_phase {
            Some(SleepPhase::Start) => {
                self.sleep_phase = Some(SleepPhase::Loop);
                if let Some(loop_anim) = self.sleep_loop_anim.clone() {
                    let _ = self.play_anim_file(roots, &loop_anim, false);
                }
                return;
            }
            Some(SleepPhase::Loop) => return,
            Some(SleepPhase::End) => {
                self.sleep_phase = None;
            }
            None => {}
        }

        let mut rng = default_random;
        let cue = decide_ended_cue_with_rng(
            &self.config.entry.animations,
            &self.current_anim,
            self.work_state,
            &mut rng,
        );
        match cue {
            EndedCue::WorkRotate(next) => {
                let _ = self.play_anim_file(roots, &next, true);
            }
            EndedCue::WorkReplay => {
                let cur = self.current_anim.clone();
                let _ = self.play_anim_file(roots, &cur, true);
            }
            EndedCue::Turn => {
                self.facing = self.facing.flipped();
                self.body_dirty = true;
                if let Some(idle) = self.pick_idle_anim() {
                    let _ = self.play_anim_file(roots, &idle, true);
                }
            }
            EndedCue::EventDone | EndedCue::InteractionDone | EndedCue::Random => {
                let kind = roll_kind(
                    rng(),
                    &self.config.entry.animation_weights,
                    self.config.fixed_enabled,
                );
                let mov = if matches!(kind, RollKind::Move) && !self.config.fixed_enabled {
                    let areas = Some(outputs.rects());
                    let vp = (self.output_rect.width, self.output_rect.height);
                    let center = (
                        self.box_pos.0 + self.metrics.half_w,
                        self.box_pos.1 + self.metrics.half_h,
                    );
                    let mut started_anim: Option<String> = None;
                    let mut ctx = WalkCtx {
                        metrics: self.metrics,
                        viewport: vp,
                        center,
                        facing: self.facing,
                        moves: &self.config.entry.animations.moves,
                        is_flying: self.flight.is_flying(),
                        areas,
                        on_play: &mut |name| {
                            started_anim = Some(name.to_owned());
                        },
                        on_commit: &mut |_| {},
                    };
                    let outcome = self.walk.try_move(None, &mut ctx, &mut rng);
                    if let Some(name) = started_anim {
                        let _ = self.play_anim_file(roots, &name, true);
                    }
                    Some(outcome)
                } else {
                    None
                };

                let next = decide_next_animation_with_rng(
                    kind,
                    &self.config.entry.animations,
                    self.facing,
                    &self.current_anim,
                    mov.as_ref(),
                    &mut rng,
                );
                if next.play {
                    if let Some(name) = next.anim {
                        if !self.play_anim_file(roots, &name, true) {
                            if let Some(idle) = self.pick_idle_anim() {
                                let _ = self.play_anim_file(roots, &idle, true);
                            }
                        }
                    } else if let Some(idle) = self.pick_idle_anim() {
                        let _ = self.play_anim_file(roots, &idle, true);
                    }
                }
            }
        }
    }

    fn tick(&mut self, roots: &PetRoots, outputs: &OutputSet, long_press_ms: u64) {
        let now = Instant::now();
        let dt = now
            .saturating_duration_since(self.last_tick)
            .as_secs_f64()
            .min(0.05);
        self.last_tick = now;

        // 1. 拉取单线程 libvpx 最新解码帧
        if let Some(player) = &self.player {
            if let Some((gen, (w, h))) =
                player.with_latest_frame(self.last_frame_gen, |w, h, src| {
                    self.cached_frame_argb.resize(src.len(), 0);
                    self.cached_frame_argb.copy_from_slice(src);
                    (w, h)
                })
            {
                self.last_frame_gen = gen;
                self.cached_frame_w = w;
                self.cached_frame_h = h;
                self.body_dirty = true;
                if self.walk.has_pending() {
                    let vp = (self.output_rect.width, self.output_rect.height);
                    let center = (
                        self.box_pos.0 + self.metrics.half_w,
                        self.box_pos.1 + self.metrics.half_h,
                    );
                    let mut ctx = WalkCtx {
                        metrics: self.metrics,
                        viewport: vp,
                        center,
                        facing: self.facing,
                        moves: &self.config.entry.animations.moves,
                        is_flying: self.flight.is_flying(),
                        areas: Some(outputs.rects()),
                        on_play: &mut |_| {},
                        on_commit: &mut |_| {},
                    };
                    self.walk.start(player.duration_secs(), &mut ctx);
                }
            }
            if player.take_ended() {
                self.on_anim_ended(roots, outputs);
            }
        }

        // 2. 长按自动进入拖拽状态
        if let Some(started) = self.press_started {
            if !self.dragging
                && !self.config.fixed_enabled
                && started.elapsed() >= Duration::from_millis(long_press_ms)
            {
                self.begin_drag(roots);
            }
        }

        // 3. 自主走位插值
        if self.walk.is_active() && !self.dragging && !self.flight.is_flying() {
            let pos_sec = self
                .player
                .as_ref()
                .and_then(PetPlayer::position_secs)
                .unwrap_or(0.0);
            let vp = (self.output_rect.width, self.output_rect.height);
            let center = (
                self.box_pos.0 + self.metrics.half_w,
                self.box_pos.1 + self.metrics.half_h,
            );
            let mut ctx = WalkCtx {
                metrics: self.metrics,
                viewport: vp,
                center,
                facing: self.facing,
                moves: &self.config.entry.animations.moves,
                is_flying: false,
                areas: Some(outputs.rects()),
                on_play: &mut |_| {},
                on_commit: &mut |_| {},
            };
            let _ = self.walk.step(pos_sec, &mut ctx);
            if let Some((rx, ry)) = self.walk.current_ratio() {
                let cx = rx * vp.0;
                let cy = ry * vp.1;
                self.box_pos = (
                    (cx - self.metrics.half_w).clamp(
                        self.output_rect.x - self.metrics.side_allow,
                        self.output_rect.x + self.output_rect.width - self.metrics.size
                            + self.metrics.side_allow,
                    ),
                    (cy - self.metrics.half_h).clamp(
                        self.output_rect.y,
                        self.output_rect.y + self.output_rect.height - f64::from(self.body_h),
                    ),
                );
                self.apply_position();
            }
        }

        // 4. 物理飞行积分
        if self.flight.is_flying() {
            let step = self.flight.step(dt);
            self.box_pos = step.box_pos;
            self.apply_position();
            if let Some(vy) = step.landing_vy {
                self.squash.start(now, landing_squash(vy.abs()));
            }
            if step.at_rest {
                self.flight.stop();
                self.save_position();
                if let Some(idle) = self.pick_idle_anim() {
                    let _ = self.play_anim_file(roots, &idle, true);
                }
            } else if self.config.entry.physics.flight_tilt {
                let target_deg = flight_tilt_deg(step.velocity.0, step.velocity.1);
                self.tilt.deg = ease_tilt_deg(self.tilt.deg, target_deg, dt);
            }
            self.body_dirty = true;
        } else if self.tilt.deg.abs() > 0.05 {
            self.tilt.deg = ease_tilt_deg(self.tilt.deg, 0.0, dt);
            self.body_dirty = true;
        }

        // 5. 挤压形变动画
        if self.squash.active_scale_y(now).is_some() {
            self.body_dirty = true;
        }

        // 6. 气泡自动到期
        if let Some(deadline) = self.bubble_expires_at {
            if now >= deadline {
                self.clear_bubble();
            }
        }
    }

    fn begin_drag(&mut self, roots: &PetRoots) {
        self.dragging = true;
        self.walk.stop();
        self.flight.stop();
        let _ = crate::driver::revoke_lock_by_user();
        let mut rng = default_random;
        if let Some(anim) = pick(&self.config.entry.animations.drag, None, &mut rng) {
            let anim = anim.to_owned();
            let _ = self.play_anim_file(roots, &anim, false);
        }
    }

    fn save_position(&self) {
        let local_x = self.box_pos.0.round() as i32 - self.output_origin.0;
        let local_y = self.box_pos.1.round() as i32 - self.output_origin.1;
        if let Ok(path) = config::config_path() {
            let _ = config::save_pet_position_on_monitor(
                &path,
                &self.id,
                Some(&self.body_surface.output_key),
                local_x,
                local_y,
            );
        }
    }

    fn start_throw(&mut self, vx: f64, vy: f64, outputs: &OutputSet) {
        let areas = outputs.rects();
        if !areas.is_empty() {
            let space = throw_space(&areas, None, self.metrics.size, self.metrics.side_allow);
            self.flight.start_in_space(
                self.box_pos.0,
                self.box_pos.1,
                vx,
                vy,
                &space,
                &self.config.entry.physics,
            );
        } else {
            let bounds =
                throw_bounds_in(self.output_rect, self.metrics.size, self.metrics.side_allow);
            self.flight.start(
                self.box_pos.0,
                self.box_pos.1,
                vx,
                vy,
                &bounds,
                &self.config.entry.physics,
            );
        }
    }

    fn on_body_motion(&mut self, sx: f64, sy: f64, roots: &PetRoots, long_press_ms: u64) {
        self.pointer_xy = (sx, sy);
        let Some(started) = self.press_started else {
            return;
        };
        let dx = sx - self.press_surface_xy.0;
        let dy = sy - self.press_surface_xy.1;
        let dist = dx.hypot(dy);
        if !self.dragging
            && !self.config.fixed_enabled
            && (started.elapsed() >= Duration::from_millis(long_press_ms)
                || dist >= DRAG_MOVE_THRESHOLD * 2.0)
        {
            self.begin_drag(roots);
        }
        if self.dragging {
            self.box_pos.0 += dx;
            self.box_pos.1 += dy;
            self.drag_moved = true;
            let now_ms = self.drag_origin.elapsed().as_secs_f64() * 1000.0;
            self.drag_trail.push(DragSample {
                x: self.box_pos.0,
                y: self.box_pos.1,
                t: now_ms,
            });
            trim_trail(&mut self.drag_trail, now_ms);
            self.apply_position();
        }
    }

    fn on_body_button(
        &mut self,
        button: u32,
        pressed: bool,
        roots: &PetRoots,
        outputs: &OutputSet,
        menu_flags: MenuContextFlags,
    ) -> Option<PetWorldAction> {
        if pressed {
            match button {
                BTN_LEFT => {
                    self.press_started = Some(Instant::now());
                    self.press_surface_xy = self.pointer_xy;
                    self.dragging = false;
                    self.drag_moved = false;
                    self.drag_trail.clear();
                    self.drag_origin = Instant::now();
                }
                BTN_MIDDLE => {
                    return Some(PetWorldAction::push_ui(DaemonPush::OpenBigBang {
                        anchor: self.body_anchor_rect(),
                        text: None,
                    }));
                }
                BTN_RIGHT => {
                    let _ = crate::driver::revoke_lock_by_user();
                    let items = self.build_context_menu_dto(
                        menu_flags.dsh_main_available,
                        menu_flags.ds_bot_bound,
                        menu_flags.balance_enabled,
                    );
                    let anchor = (
                        self.box_pos.0.round() as i32 + self.pointer_xy.0.round() as i32,
                        self.box_pos.1.round() as i32 + self.pointer_xy.1.round() as i32,
                    );
                    return Some(PetWorldAction::push_ui(DaemonPush::ShowContextMenu {
                        anchor,
                        pet_id: self.id.clone(),
                        items,
                    }));
                }
                _ => {}
            }
            return None;
        }

        if button != BTN_LEFT {
            return None;
        }
        let was_dragging = self.dragging;
        let moved = self.drag_moved;
        self.press_started = None;
        self.dragging = false;
        self.drag_moved = false;

        if was_dragging || moved {
            let now_ms = self.drag_origin.elapsed().as_secs_f64() * 1000.0;
            let decision = decide_release(ReleaseInput {
                box_pt: self.box_pos,
                anchor: self.box_pos,
                half: (self.metrics.half_w, self.metrics.half_h),
                size: self.metrics.size,
                sling: false,
                trail: std::mem::take(&mut self.drag_trail),
                now_ms,
                physics: self.config.entry.physics,
            });
            match decision {
                ReleaseDecision::Throw { velocity: (vx, vy) }
                | ReleaseDecision::Sling {
                    velocity: (vx, vy), ..
                } => {
                    self.start_throw(vx, vy, outputs);
                }
                ReleaseDecision::Place => {
                    self.save_position();
                    if let Some(idle) = self.pick_idle_anim() {
                        let _ = self.play_anim_file(roots, &idle, true);
                    }
                }
            }
            return None;
        }

        vpx_player::play_click_sound(self.config.entry.click_sound_enabled, roots);
        self.squash.start(Instant::now(), SQ_SQUASH);
        self.body_dirty = true;
        if self.is_sleeping() {
            self.trigger_wake(roots);
            return None;
        }
        let mut rng = default_random;
        if let Some(click_anim) = pick(&self.config.entry.animations.clicks, None, &mut rng) {
            let click_anim = click_anim.to_owned();
            let _ = self.play_anim_file(roots, &click_anim, true);
        }
        Some(PetWorldAction::push_ui(DaemonPush::TogglePrompt {
            anchor: self.body_anchor_rect(),
            text: None,
            paths: Vec::new(),
            force_open: false,
        }))
    }

    fn on_bubble_button(&mut self, button: u32, pressed: bool) -> Option<PetWorldAction> {
        if !pressed || button != BTN_LEFT || !self.bubble.is_visible() {
            return None;
        }
        if self.bubble.progress.is_some()
            && self.bubble_header_height > 0.0
            && self.bubble_pointer_xy.1
                >= f64::from(self.bubble_surface.logical_h)
                    - self.bubble_header_height
                    - BUBBLE_TAIL_H
                    - BUBBLE_SHADOW_PAD
        {
            self.bubble.progress_expanded = !self.bubble.progress_expanded;
            self.bubble_dirty = true;
            return None;
        }
        if let Some(backend) = self.bubble.target_backend {
            return Some(PetWorldAction::OpenBackendWindow {
                backend,
                bot_id: self.bubble.target_bot_id.clone(),
                conversation_id: self.bubble.target_conversation.clone(),
            });
        }
        None
    }

    fn build_context_menu_dto(
        &self,
        dsh_main_available: bool,
        ds_bot_bound: bool,
        balance_enabled: bool,
    ) -> Vec<MenuItemDto> {
        let flags = NativeMenuFlags {
            sleeping: self.is_sleeping(),
            has_sleep: has_usable_sleep(&self.config.entry.animations),
            ds_bot_bound,
            dsh_main_available,
            balance_enabled,
        };
        let meme_entry = (!self.memes.is_empty()).then(|| {
            MenuNode::Leaf(MenuLeaf::action(
                &i18n::t("wt.pet.meme_title"),
                MenuAction::Meme,
            ))
        });
        let more: Vec<MenuMoreItem> = crate::driver::menu_entries()
            .into_iter()
            .map(|(owner, label)| MenuMoreItem { owner, label })
            .collect();
        let tree = build_native_menu_with_more(
            &self.config.entry.animations,
            self.config.entry.menu.as_deref(),
            flags,
            meme_entry,
            &more,
        );
        menu_nodes_to_dto(&tree)
    }

    fn render_body_if_dirty<D>(&mut self, shm: &wl_shm::WlShm, qh: &QueueHandle<D>)
    where
        D: Dispatch<wl_shm_pool::WlShmPool, ()> + Dispatch<wl_buffer::WlBuffer, ()> + 'static,
    {
        if !self.body_dirty || !self.body_surface.configured || self.cached_frame_w == 0 {
            return;
        }
        let fw = self.cached_frame_w as i32;
        let fh = self.cached_frame_h as i32;
        let stride = fw * 4;
        if self.cached_frame_argb.len() < (stride as usize) * (fh as usize) {
            return;
        }
        let facing = self.facing;
        let tilt = self.tilt.deg;
        let scale_y = self.squash.active_scale_y(Instant::now());
        let half = (self.metrics.half_w, self.metrics.half_h);
        let frame_ptr = self.cached_frame_argb.as_ptr() as *mut u8;

        let res = self.body_surface.present_cairo(shm, qh, |cr, w, h| {
            // SAFETY: `self.cached_frame_argb` 在本闭包执行期间不被修改且长度 >= `stride * fh`，
            // `src_surface` 在返回前销毁，完全不越界。
            let Ok(src_surface) = (unsafe {
                cairo::ImageSurface::create_for_data_unsafe(
                    frame_ptr,
                    cairo::Format::ARgb32,
                    fw,
                    fh,
                    stride,
                )
            }) else {
                return;
            };
            // 无旋转/挤压时目标像素逐点覆写，切到 `Operator::Source` 避免冗余 alpha 混合，
            // 并显式用 `Bilinear` 取代 Cairo 默认的慢速多抽头 `Good` 软件卷积滤波（CPU 降 3–4×）。
            if tilt.abs() < 0.01 && scale_y.is_none() {
                cr.set_operator(cairo::Operator::Source);
            }
            let tr = pet_transform(facing, tilt, scale_y);
            let affine = pet_transform_affine(&tr, half.0, half.1);
            let mat = cairo::Matrix::new(
                affine[0], affine[1], affine[2], affine[3], affine[4], affine[5],
            );
            cr.transform(mat);
            cr.scale(w / f64::from(fw), h / f64::from(fh));
            if cr.set_source_surface(&src_surface, 0.0, 0.0).is_ok() {
                cr.source().set_filter(cairo::Filter::Bilinear);
                let _ = cr.paint();
            }
            drop(src_surface);
        });
        if res.is_ok() {
            self.body_dirty = false;
        }
    }

    fn render_bubble_if_dirty<D>(
        &mut self,
        compositor: &wl_compositor::WlCompositor,
        shm: &wl_shm::WlShm,
        qh: &QueueHandle<D>,
    ) where
        D: Dispatch<wl_shm_pool::WlShmPool, ()>
            + Dispatch<wl_buffer::WlBuffer, ()>
            + Dispatch<wl_region::WlRegion, ()>
            + 'static,
    {
        if !self.bubble_dirty {
            return;
        }
        if !self.bubble.is_visible() {
            self.bubble_surface.hide();
            self.bubble_dirty = false;
            return;
        }
        if self.cached_meme_path != self.bubble.image_path {
            self.cached_meme_path = self.bubble.image_path.clone();
            self.cached_meme_img = self
                .cached_meme_path
                .as_ref()
                .and_then(|p| std::fs::File::open(p).ok())
                .and_then(|mut f| cairo::ImageSurface::create_from_png(&mut f).ok());
        }

        let (card_w, card_h, header_h) =
            measure_bubble(&self.bubble, self.cached_meme_img.is_some());
        self.bubble_header_height = header_h;
        let total_w = (card_w + BUBBLE_SHADOW_PAD * 2.0).ceil() as i32;
        let total_h = (card_h + BUBBLE_TAIL_H + BUBBLE_SHADOW_PAD * 2.0).ceil() as i32;
        let (clamped_x, clamped_y) = self.compute_bubble_position(total_w, total_h);

        self.bubble_surface
            .set_input_rect(compositor, qh, Some((0, 0, total_w, total_h)));
        if !self
            .bubble_surface
            .prepare_present(total_w, total_h, clamped_x, clamped_y)
        {
            return;
        }
        let bubble = self.bubble.clone();
        let meme = self.cached_meme_img.as_ref();
        let res = self.bubble_surface.present_cairo(shm, qh, |cr, w, _h| {
            draw_bubble_card(cr, w, card_w, card_h, &bubble, meme);
        });
        if res.is_ok() {
            self.bubble_dirty = false;
        }
    }

    fn facts(&self) -> PetFacts {
        PetFacts {
            id: self.id.clone(),
            sleeping: self.is_sleeping(),
            position: self.box_pos,
            animation: Some(self.current_anim.clone()),
            bubble_text: (!self.bubble.text.is_empty()).then(|| self.bubble.text.clone()),
            bubble_image: self.bubble.image_name.clone(),
            work_bubble: self.bubble.is_work.then(|| self.bubble.text.clone()),
        }
    }
}

pub struct NativePetWorld {
    pub instances: Vec<NativePetInstance>,
    roots: PetRoots,
    done_toast_secs: u64,
    long_press_ms: u64,
    quota_cfg: QuotaSettings,
    magpie_url: String,
    balance_enabled: bool,
    quota_tracker: quota::Tracker,
    quota_readings: Vec<QuotaReading>,
    last_quota_poll: Option<Instant>,
    quota_rx: Option<std_mpsc::Receiver<Option<Vec<QuotaReading>>>>,
    quota_manual_pending: bool,
}

impl NativePetWorld {
    pub fn try_start<D>(
        compositor: &wl_compositor::WlCompositor,
        layer_shell: &ZwlrLayerShellV1,
        qh: &QueueHandle<D>,
        outputs: &OutputSet,
        config: &Config,
    ) -> Option<Self>
    where
        D: Dispatch<wl_surface::WlSurface, ()>
            + Dispatch<ZwlrLayerSurfaceV1, ()>
            + Dispatch<wl_region::WlRegion, ()>
            + 'static,
    {
        let roots = bot_glance_shared::pet::asset_roots(config)?;
        let merged = read_all_config(&roots, true).ok()?;
        let mut pets = flatten_pets(&merged);
        let selected = config.pet.selected.trim();
        if !selected.is_empty() && pets.iter().any(|p| p.id == selected) {
            pets.retain(|p| p.id == selected);
        }

        let mut instances = Vec::new();
        for pet_cfg in pets {
            if !pet_cfg.display.is_desktop_visible() {
                continue;
            }
            let first = pet_cfg.entry.animations.idle.iter().find_map(|name| {
                assets::resolve_animation_path(&roots, &pet_cfg.asset_root, name)
                    .map(|path| (name.clone(), path))
            });
            let Some(first_anim) = first else {
                continue;
            };
            instances.push(NativePetInstance::create(
                compositor,
                layer_shell,
                qh,
                outputs,
                &roots,
                config,
                pet_cfg,
                first_anim,
            ));
        }

        if instances.is_empty() {
            return None;
        }
        if !config.pet.lines_file.trim().is_empty() {
            let _ = lines::load(&config.pet.lines_file);
        } else {
            lines::clear();
        }
        let balance_enabled =
            config.pet.balance_enabled || instances.iter().any(|i| i.config.balance_enabled);
        Some(Self {
            instances,
            roots,
            done_toast_secs: config.widget.done_toast_secs,
            long_press_ms: config.widget.long_press_ms,
            quota_cfg: config.pet.quota.clone(),
            magpie_url: config.pet.magpie_url.clone(),
            balance_enabled,
            quota_tracker: quota::Tracker::default(),
            quota_readings: Vec::new(),
            last_quota_poll: None,
            quota_rx: None,
            quota_manual_pending: false,
        })
    }

    pub fn apply_config(&mut self, config: &Config) {
        self.done_toast_secs = config.widget.done_toast_secs;
        self.long_press_ms = config.widget.long_press_ms;
        self.quota_cfg = config.pet.quota.clone();
        self.magpie_url = config.pet.magpie_url.clone();
        self.balance_enabled =
            config.pet.balance_enabled || self.instances.iter().any(|i| i.config.balance_enabled);
        if !config.pet.lines_file.trim().is_empty() {
            let _ = lines::load(&config.pet.lines_file);
        } else {
            lines::clear();
        }
        for inst in &mut self.instances {
            inst.body_surface.set_layer(&config.pet.layer);
            inst.bubble_surface.set_layer(&config.pet.layer);
        }
    }

    pub fn describe(&self) -> String {
        let names: Vec<String> = self
            .instances
            .iter()
            .map(|i| {
                format!(
                    "{}({}x{} @ {},{})",
                    i.id,
                    i.body_w,
                    i.body_h,
                    i.box_pos.0.round() as i32,
                    i.box_pos.1.round() as i32
                )
            })
            .collect();
        format!("pets=[{}]", names.join(", "))
    }

    pub fn primary_anchor_rect(&self) -> (i32, i32, i32, i32) {
        self.instances
            .first()
            .map(NativePetInstance::body_anchor_rect)
            .unwrap_or((100, 100, 180, 200))
    }

    pub fn first_pet_id(&self) -> Option<String> {
        self.instances.first().map(|i| i.id.clone())
    }

    pub fn quota_readings(&self) -> &[QuotaReading] {
        &self.quota_readings
    }

    pub fn driver_facts(&self) -> Vec<PetFacts> {
        self.instances
            .iter()
            .map(NativePetInstance::facts)
            .collect()
    }

    pub fn current_work_state(&self) -> Option<&'static str> {
        self.instances
            .first()
            .and_then(|i| i.work_state)
            .map(WorkState::as_str)
    }

    pub fn announce(&mut self, text: &str) {
        if let Some(inst) = self.instances.first_mut() {
            inst.set_bubble(
                BubbleContent {
                    text: compact_bubble_text(text, 72),
                    ..Default::default()
                },
                Some(BUBBLE_DURATION_MS),
            );
        }
    }

    pub fn say(
        &mut self,
        pet_id: &str,
        text: String,
        image: Option<String>,
        duration_ms: Option<u64>,
        anim: bool,
    ) -> bool {
        let Some(inst) = self.instances.iter_mut().find(|i| i.id == pet_id) else {
            return false;
        };
        let image_path = image
            .as_deref()
            .and_then(|name| memes::meme_path(&self.roots, &inst.config.asset_root, name));
        inst.set_bubble(
            BubbleContent {
                text: compact_bubble_text(&text, 72),
                image_path,
                image_name: image,
                ..Default::default()
            },
            Some(duration_ms.unwrap_or(BUBBLE_DURATION_MS)),
        );
        if anim {
            let mut rng = default_random;
            if let Some(slot) = inst
                .config
                .entry
                .animations
                .events
                .get("whisper")
                .and_then(|v| v.first())
            {
                if let Some(a) = pick_slot(slot, None, &mut rng) {
                    let _ = inst.play_anim_file(&self.roots, &a, true);
                }
            }
        }
        true
    }

    pub fn play_anim(&mut self, pet_id: &str, name: &str, once: bool) -> PetAnimOutcome {
        let Some(inst) = self.instances.iter_mut().find(|i| i.id == pet_id) else {
            return PetAnimOutcome::UnknownPet;
        };
        if inst.play_anim_file(&self.roots, name, once) {
            PetAnimOutcome::Played
        } else {
            PetAnimOutcome::UnknownAnimation
        }
    }

    pub fn reaction_clip(&self, pet_id: &str, reaction: &str) -> Option<String> {
        let inst = self.instances.iter().find(|i| i.id == pet_id)?;
        let mut rng = default_random;
        let pool: &[String] = match reaction {
            "celebrate" | "happy" => &inst.config.entry.animations.clicks,
            "alert" => &inst.config.entry.animations.impacts,
            _ => &inst.config.entry.animations.idle,
        };
        pick(pool, None, &mut rng)
            .or_else(|| {
                inst.config
                    .entry
                    .animations
                    .idle
                    .first()
                    .map(String::as_str)
            })
            .map(str::to_owned)
    }

    pub fn request_sleep(&mut self, pet_id: &str) -> bool {
        let Some(inst) = self.instances.iter_mut().find(|i| i.id == pet_id) else {
            return false;
        };
        inst.trigger_sleep(&self.roots)
    }

    pub fn request_wake(&mut self, pet_id: &str) {
        if let Some(inst) = self.instances.iter_mut().find(|i| i.id == pet_id) {
            inst.trigger_wake(&self.roots);
        }
    }

    pub fn place_pet_at(&mut self, pet_id: &str, x: f64, y: f64) -> Option<(f64, f64)> {
        let inst = self.instances.iter_mut().find(|i| i.id == pet_id)?;
        inst.walk.stop();
        inst.flight.stop();
        inst.box_pos = (x, y);
        inst.apply_position();
        inst.save_position();
        Some(inst.box_pos)
    }

    pub fn throw_pet(&mut self, pet_id: &str, vx: f64, vy: f64, outputs: &OutputSet) -> bool {
        let Some(inst) = self.instances.iter_mut().find(|i| i.id == pet_id) else {
            return false;
        };
        inst.walk.stop();
        inst.start_throw(vx, vy, outputs);
        true
    }

    pub fn on_bridge_event(&mut self, event: &BridgeEvent) -> Option<PetWorldAction> {
        let mut action = None;
        match event {
            BridgeEvent::Work(msg) => {
                let now = Instant::now();
                let watch_input = match msg {
                    WorkStreamMsg::Ready { .. } => None,
                    WorkStreamMsg::Closed { session_id, .. } => Some(WatchInput::SessionClosed {
                        session_id: session_id.clone(),
                        now,
                    }),
                    WorkStreamMsg::Fallback { .. } => Some(WatchInput::EnterFallback),
                    WorkStreamMsg::Event(ev) => Some(WatchInput::Work {
                        meta: ev.meta.clone(),
                        event: ev.clone(),
                        now,
                    }),
                    WorkStreamMsg::FallbackUpdate { meta, update } => Some(WatchInput::Fallback {
                        meta: meta.clone(),
                        update: update.clone(),
                        now,
                    }),
                };
                if let (Some(inst), Some(input)) = (self.instances.first_mut(), watch_input) {
                    let outputs = inst.work_machine.on_input(input);
                    let mut published = None;
                    for out in outputs {
                        if let WatchOutput::Publish(snap) = out {
                            published = Some(snap);
                        }
                    }
                    if let Some(snap) = published {
                        let sid = snap.session_id.unwrap_or_else(|| "dsh".to_owned());
                        self.apply_work_state(
                            BackendId::Dsh,
                            &sid,
                            snap.state,
                            snap.task.as_deref(),
                            snap.progress,
                            None,
                            Some(sid.clone()),
                        );
                    }
                }
            }
            BridgeEvent::Session(session) => match session {
                SessionEvent::NeedsInput {
                    session_id,
                    title,
                    summary,
                } => {
                    action = Some(PetWorldAction::push_ui(DaemonPush::ShowToast {
                        anchor: self.instances[0].toast_anchor_rect(),
                        title: session_display_title(title.as_deref(), session_id),
                        status: non_empty(summary)
                            .unwrap_or_else(|| i18n::t("wt.toast.status_needs_input")),
                        kind: ToastKindDto::NeedsInput,
                        badge: Some("DSH".to_owned()),
                        backend: Some(BackendId::Dsh),
                        bot_id: None,
                        conversation_id: Some(session_id.clone()),
                        session_id: Some(session_id.clone()),
                        duration_secs: 0,
                    }));
                }
                SessionEvent::Error {
                    session_id,
                    title,
                    message,
                } => {
                    action = Some(PetWorldAction::push_ui(DaemonPush::ShowToast {
                        anchor: self.instances[0].toast_anchor_rect(),
                        title: session_display_title(title.as_deref(), session_id),
                        status: non_empty(message)
                            .unwrap_or_else(|| i18n::t("wt.toast.status_error")),
                        kind: ToastKindDto::Error,
                        badge: Some("DSH".to_owned()),
                        backend: Some(BackendId::Dsh),
                        bot_id: None,
                        conversation_id: Some(session_id.clone()),
                        session_id: Some(session_id.clone()),
                        duration_secs: 0,
                    }));
                }
                SessionEvent::Done { session_id, title } if self.done_toast_secs > 0 => {
                    action = Some(PetWorldAction::push_ui(DaemonPush::ShowToast {
                        anchor: self.instances[0].toast_anchor_rect(),
                        title: session_display_title(title.as_deref(), session_id),
                        status: i18n::t("wt.toast.status_done"),
                        kind: ToastKindDto::Done,
                        badge: Some("DSH".to_owned()),
                        backend: Some(BackendId::Dsh),
                        bot_id: None,
                        conversation_id: Some(session_id.clone()),
                        session_id: Some(session_id.clone()),
                        duration_secs: self.done_toast_secs,
                    }));
                }
                _ => {}
            },
            BridgeEvent::PromptSubmitted { .. } => {
                action = Some(PetWorldAction::push_ui(DaemonPush::PromptSubmitted));
            }
            BridgeEvent::PromptFailed { error } => {
                action = Some(PetWorldAction::push_ui(DaemonPush::PromptFailed {
                    reason: error.render(i18n::active()),
                }));
            }
            BridgeEvent::Status(BridgeStatus::Failed(_)) => {}
            BridgeEvent::Status(_) => {}
        }
        action
    }

    pub fn on_bot_event(
        &mut self,
        event: &BotEvent,
        bot_name: &str,
        backend_label: &str,
        conversation_id: Option<String>,
    ) -> Option<PetWorldAction> {
        match event {
            BotEvent::StatusChanged {
                backend,
                bot_id,
                state,
                summary,
                task,
                progress,
                ..
            } => {
                let current = self.instances.first().and_then(|i| i.work_state);
                let next = bot_event_work_state(*state, summary, current);
                self.apply_work_state(
                    *backend,
                    bot_id,
                    next,
                    task.as_deref(),
                    progress.clone(),
                    Some(bot_id.clone()),
                    conversation_id.clone(),
                );
                let detail = sanitize_bot_toast_summary(summary);
                let anchor = self
                    .instances
                    .first()
                    .map(NativePetInstance::toast_anchor_rect)
                    .unwrap_or((100, 100, 180, 200));
                match state {
                    BotRunState::NeedsInput => {
                        Some(PetWorldAction::push_ui(DaemonPush::ShowToast {
                            anchor,
                            title: bot_name.to_owned(),
                            status: detail
                                .unwrap_or_else(|| i18n::t("wt.toast.status_needs_input")),
                            kind: ToastKindDto::NeedsInput,
                            badge: Some(backend_label.to_owned()),
                            backend: Some(*backend),
                            bot_id: Some(bot_id.clone()),
                            conversation_id,
                            session_id: None,
                            duration_secs: 0,
                        }))
                    }
                    BotRunState::Error => Some(PetWorldAction::push_ui(DaemonPush::ShowToast {
                        anchor,
                        title: bot_name.to_owned(),
                        status: detail.unwrap_or_else(|| i18n::t("wt.toast.status_error")),
                        kind: ToastKindDto::Error,
                        badge: Some(backend_label.to_owned()),
                        backend: Some(*backend),
                        bot_id: Some(bot_id.clone()),
                        conversation_id,
                        session_id: None,
                        duration_secs: 0,
                    })),
                    BotRunState::Done if self.done_toast_secs > 0 => {
                        Some(PetWorldAction::push_ui(DaemonPush::ShowToast {
                            anchor,
                            title: bot_name.to_owned(),
                            status: detail.unwrap_or_else(|| i18n::t("wt.toast.status_done")),
                            kind: ToastKindDto::Done,
                            badge: Some(backend_label.to_owned()),
                            backend: Some(*backend),
                            bot_id: Some(bot_id.clone()),
                            conversation_id,
                            session_id: None,
                            duration_secs: self.done_toast_secs,
                        }))
                    }
                    _ => None,
                }
            }
            BotEvent::StreamDelta {
                backend,
                run_id,
                conversation_id: delta_conv,
                ..
            } => {
                let session_key = delta_conv.as_deref().unwrap_or(run_id.as_str());
                let inst = self.instances.first()?;
                if should_republish_bot_work_from_stream(
                    inst.work_state.is_some(),
                    inst.work_session.as_deref(),
                    session_key,
                ) {
                    self.apply_work_state(
                        *backend,
                        session_key,
                        Some(WorkState::Working),
                        None,
                        None,
                        None,
                        conversation_id.or_else(|| delta_conv.clone()),
                    );
                }
                None
            }
            BotEvent::PetDirective(action) => {
                let pet_id = self.first_pet_id()?;
                match action {
                    PetAction::Say { text } => {
                        self.say(&pet_id, text.clone(), None, None, true);
                    }
                    PetAction::Emote { name } => {
                        if name == "sleepy" {
                            self.request_sleep(&pet_id);
                        } else if let Some(clip) = self.reaction_clip(&pet_id, name) {
                            self.play_anim(&pet_id, &clip, true);
                        }
                    }
                    PetAction::Remind { text, .. } => {
                        self.announce(text);
                    }
                }
                None
            }
            BotEvent::ActionRequired(_) => None,
        }
    }

    pub fn on_backend_disabled(&mut self, backend: BackendId) {
        self.clear_work_state(Some(backend));
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "Work state transition bundles backend metadata, state, optional task, and progress"
    )]
    fn apply_work_state(
        &mut self,
        backend: BackendId,
        session_id: &str,
        next: Option<WorkState>,
        task: Option<&str>,
        progress: Option<ProgressList>,
        bot_id: Option<String>,
        conversation_id: Option<String>,
    ) {
        let Some(inst) = self.instances.first_mut() else {
            return;
        };
        if !inst.config.work_status_enabled || inst.is_sleeping() {
            return;
        }
        let Some(next_state) = next else {
            if inst.work_session.as_deref() == Some(session_id) {
                inst.work_state = None;
                inst.work_session = None;
                if inst.bubble.is_work {
                    inst.clear_bubble();
                }
            }
            return;
        };
        let other_session = inst
            .work_session
            .as_deref()
            .is_some_and(|s| s != session_id);
        if should_ignore_bot_work_update(
            inst.work_state.is_some(),
            inst.work_state,
            other_session,
            next_state,
        ) {
            return;
        }
        let now = Instant::now();
        let within = inst
            .last_work_phrase_at
            .is_some_and(|t| now.saturating_duration_since(t) < WORK_PHRASE_INTERVAL);
        let keep_phrase = task.is_none()
            && should_keep_bot_work_phrase(
                inst.work_state.is_some(),
                inst.work_state,
                next_state,
                other_session,
                within,
            );
        let text = if let Some(explicit) = task.filter(|t| !t.trim().is_empty()) {
            compact_bubble_text(explicit, 72)
        } else if keep_phrase {
            inst.last_work_phrase.clone().unwrap_or_default()
        } else {
            match lines::work_line(next_state) {
                WorkLine::Custom(s) => s,
                WorkLine::Silent => String::new(),
                WorkLine::Default => {
                    let phrase = next_rotating_work_phrase(
                        next_state,
                        &inst.config.entry.work_status_texts,
                        inst.last_work_phrase.as_deref(),
                        inst.work_phrase_cursor,
                    );
                    inst.work_phrase_cursor = inst.work_phrase_cursor.wrapping_add(1);
                    phrase
                }
            }
        };
        inst.work_state = Some(next_state);
        inst.work_session = Some(session_id.to_owned());
        if !keep_phrase {
            inst.last_work_phrase_at = Some(now);
            inst.last_work_phrase = Some(text.clone());
        }
        let duration = next_state.is_terminal().then_some(BUBBLE_DURATION_MS);
        let mut rng = default_random;
        let meme_name = memes::random_for_state(&inst.memes, next_state, &mut rng);
        let meme_path = meme_name
            .as_deref()
            .and_then(|n| memes::lookup(&inst.memes, n))
            .map(|m| m.path.clone());
        inst.set_bubble(
            BubbleContent {
                text,
                image_path: meme_path,
                image_name: meme_name,
                progress: progress.or_else(|| {
                    if !other_session {
                        inst.bubble.progress.clone()
                    } else {
                        None
                    }
                }),
                progress_expanded: inst.bubble.progress_expanded,
                is_work: true,
                target_backend: Some(backend),
                target_bot_id: bot_id,
                target_conversation: conversation_id,
            },
            duration,
        );
        if let Some(slot) = inst
            .config
            .entry
            .animations
            .events
            .get("workStatus")
            .and_then(|slots| slots.get(next_state.index()))
        {
            if let Some(clip) = pick_slot(slot, None, &mut rng) {
                let _ = inst.play_anim_file(&self.roots, &clip, true);
            }
        }
    }

    fn clear_work_state(&mut self, backend: Option<BackendId>) {
        if let Some(inst) = self.instances.first_mut() {
            if backend.is_none() || inst.bubble.target_backend == backend {
                inst.work_state = None;
                inst.work_session = None;
                if inst.bubble.is_work {
                    inst.clear_bubble();
                }
            }
        }
    }

    pub fn handle_menu_action(&mut self, pet_id: &str, action: &str) -> Option<PetWorldAction> {
        let inst = self.instances.iter_mut().find(|i| i.id == pet_id)?;
        if let Some(anim) = action.strip_prefix("anim:") {
            let _ = inst.play_anim_file(&self.roots, anim, true);
            return None;
        }
        if let Some(rest) = action.strip_prefix("third_party:") {
            if let Some((owner, label)) = rest.split_once('\t') {
                let _ = crate::driver::click_menu(owner, label);
            }
            return None;
        }
        match action {
            "open_main" => Some(PetWorldAction::OpenDshMain),
            "prompt" => Some(PetWorldAction::push_ui(DaemonPush::TogglePrompt {
                anchor: inst.body_anchor_rect(),
                text: None,
                paths: Vec::new(),
                force_open: false,
            })),
            "big_bang" => Some(PetWorldAction::push_ui(DaemonPush::OpenBigBang {
                anchor: inst.body_anchor_rect(),
                text: None,
            })),
            "settings" => Some(PetWorldAction::OpenSettings),
            "new_chat" => Some(PetWorldAction::NewChat),
            "reconnect" => Some(PetWorldAction::Reconnect),
            "reload" => Some(PetWorldAction::ReloadConfig),
            "quit" => Some(PetWorldAction::Quit),
            "sleep" => {
                inst.trigger_sleep(&self.roots);
                None
            }
            "wake" => {
                inst.trigger_wake(&self.roots);
                None
            }
            "home" => {
                inst.walk.stop();
                inst.flight.stop();
                inst.box_pos = inst.home_pos;
                inst.apply_position();
                if let Ok(path) = config::config_path() {
                    let _ = config::clear_pet_position(&path, &inst.id);
                }
                None
            }
            "show_balance" => {
                self.quota_manual_pending = true;
                self.spawn_quota_poll();
                None
            }
            "meme" => {
                let memes: Vec<(String, String, PathBuf)> = inst
                    .memes
                    .iter()
                    .map(|m| (m.name.clone(), m.desc.clone(), m.path.clone()))
                    .collect();
                let anchor = (
                    inst.box_pos.0.round() as i32 + inst.body_w / 2,
                    inst.box_pos.1.round() as i32 + inst.body_h / 2,
                );
                Some(PetWorldAction::push_ui(DaemonPush::ShowMemePicker {
                    anchor,
                    pet_id: inst.id.clone(),
                    memes,
                }))
            }
            "about" => {
                let anchor = (
                    inst.box_pos.0.round() as i32 + inst.body_w / 2,
                    inst.box_pos.1.round() as i32 + inst.body_h / 2,
                );
                Some(PetWorldAction::push_ui(DaemonPush::ShowAbout {
                    anchor,
                    title: format!("BOT Glance {}", env!("CARGO_PKG_VERSION")),
                    lines: vec![menu::about_text()],
                }))
            }
            _ => None,
        }
    }

    pub fn pick_meme(&mut self, pet_id: &str, name: &str) {
        let Some(inst) = self.instances.iter_mut().find(|i| i.id == pet_id) else {
            return;
        };
        let Some(entry) = memes::lookup(&inst.memes, name).cloned() else {
            return;
        };
        inst.set_bubble(
            BubbleContent {
                text: entry.say_text(),
                image_path: Some(entry.path),
                image_name: Some(entry.name),
                ..Default::default()
            },
            Some(BUBBLE_DURATION_MS),
        );
    }

    fn spawn_quota_poll(&mut self) {
        if self.quota_rx.is_some() {
            return;
        }
        let source = self.quota_cfg.source.clone();
        let url = balance::resolved_magpie_url(&self.magpie_url);
        let (tx, rx) = std_mpsc::sync_channel(1);
        self.quota_rx = Some(rx);
        self.last_quota_poll = Some(Instant::now());
        let _ = std::thread::Builder::new()
            .name("quota-poll".to_owned())
            .stack_size(256 * 1024)
            .spawn(move || {
                let res = quota::fetch(&source, &url);
                let _ = tx.send(res);
            });
    }

    fn poll_quota_tick(&mut self) {
        if let Some(rx) = &self.quota_rx {
            match rx.try_recv() {
                Ok(result) => {
                    self.quota_rx = None;
                    let manual = std::mem::take(&mut self.quota_manual_pending);
                    if let Some(readings) = result {
                        self.quota_readings = readings.clone();
                        if let Some(alert) = self.quota_tracker.observe(&readings, &self.quota_cfg)
                        {
                            let reading = BalanceReading::from(&alert.reading);
                            if let Some(line) =
                                reading.line(alert.scene, &self.quota_cfg.source, alert.threshold)
                            {
                                self.announce(&line);
                            }
                        } else if manual {
                            if let Some(picked) = quota::select(&readings, &self.quota_cfg.display)
                            {
                                let reading = BalanceReading::from(picked);
                                let line = reading
                                    .line("balance.query", &self.quota_cfg.source, None)
                                    .unwrap_or_else(|| {
                                        format!(
                                            "{} {:.0}%",
                                            reading.source_label(),
                                            reading.remaining
                                        )
                                    });
                                self.announce(&line);
                            } else {
                                self.announce(&i18n::t("wt.pet.balance_unavailable"));
                            }
                        }
                    } else if manual {
                        self.announce(&i18n::t("wt.pet.balance_unavailable"));
                    }
                }
                Err(std_mpsc::TryRecvError::Disconnected) => {
                    self.quota_rx = None;
                    self.quota_manual_pending = false;
                }
                Err(std_mpsc::TryRecvError::Empty) => {}
            }
        }
        if !self.balance_enabled {
            return;
        }
        let interval_secs = self
            .instances
            .first()
            .and_then(|i| i.config.entry.events_refresh_sec.get("balance").copied())
            .unwrap_or(balance::DEFAULT_REFRESH_SECS);
        if interval_secs <= 0.0 || !interval_secs.is_finite() {
            return;
        }
        let due = match self.last_quota_poll {
            None => true,
            Some(prev) => prev.elapsed() >= Duration::from_secs_f64(interval_secs),
        };
        if due {
            self.spawn_quota_poll();
        }
    }

    pub fn tick(&mut self, outputs: &OutputSet) {
        self.poll_quota_tick();
        let now = Instant::now();
        let mut published = None;
        if let Some(inst) = self.instances.first_mut() {
            for out in inst.work_machine.poll(now, &NoActivityProbe) {
                if let WatchOutput::Publish(snap) = out {
                    published = Some(snap);
                }
            }
        }
        if let Some(snap) = published {
            let sid = snap.session_id.unwrap_or_else(|| "dsh".to_owned());
            self.apply_work_state(
                BackendId::Dsh,
                &sid,
                snap.state,
                snap.task.as_deref(),
                snap.progress,
                None,
                Some(sid.clone()),
            );
        }
        for inst in &mut self.instances {
            inst.tick(&self.roots, outputs, self.long_press_ms);
        }
    }

    pub fn render_dirty<D>(
        &mut self,
        compositor: &wl_compositor::WlCompositor,
        shm: &wl_shm::WlShm,
        qh: &QueueHandle<D>,
    ) where
        D: Dispatch<wl_shm_pool::WlShmPool, ()>
            + Dispatch<wl_buffer::WlBuffer, ()>
            + Dispatch<wl_region::WlRegion, ()>
            + 'static,
    {
        for inst in &mut self.instances {
            inst.render_body_if_dirty(shm, qh);
            inst.render_bubble_if_dirty(compositor, shm, qh);
        }
    }

    pub fn on_pointer_motion(&mut self, surface: &wl_surface::WlSurface, sx: f64, sy: f64) {
        for inst in &mut self.instances {
            if inst.body_surface.matches_surface(surface) {
                inst.on_body_motion(sx, sy, &self.roots, self.long_press_ms);
                return;
            }
            if inst.bubble_surface.matches_surface(surface) {
                inst.bubble_pointer_xy = (sx, sy);
                return;
            }
        }
    }

    pub fn on_pointer_button(
        &mut self,
        surface: &wl_surface::WlSurface,
        button: u32,
        pressed: bool,
        outputs: &OutputSet,
        dsh_main_available: bool,
        ds_bot_bound: bool,
    ) -> Option<PetWorldAction> {
        let menu_flags = MenuContextFlags {
            dsh_main_available,
            ds_bot_bound,
            balance_enabled: self.balance_enabled,
        };
        for inst in &mut self.instances {
            if inst.body_surface.matches_surface(surface) {
                return inst.on_body_button(button, pressed, &self.roots, outputs, menu_flags);
            }
            if inst.bubble_surface.matches_surface(surface) {
                return inst.on_bubble_button(button, pressed);
            }
        }
        None
    }

    pub fn on_drop(&self, text: Option<String>, paths: Vec<PathBuf>) -> PetWorldAction {
        PetWorldAction::push_ui(DaemonPush::TogglePrompt {
            anchor: self.primary_anchor_rect(),
            text,
            paths,
            force_open: true,
        })
    }
}

fn non_empty(text: &str) -> Option<String> {
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn session_display_title(title: Option<&str>, session_id: &str) -> String {
    title
        .and_then(non_empty)
        .unwrap_or_else(|| session_id.chars().take(8).collect())
}

fn menu_nodes_to_dto(nodes: &[MenuNode]) -> Vec<MenuItemDto> {
    nodes
        .iter()
        .map(|node| match node {
            MenuNode::Branch {
                label, children, ..
            } => MenuItemDto {
                label: label.clone(),
                action: None,
                checked: false,
                separator: false,
                children: menu_nodes_to_dto(children),
            },
            MenuNode::Leaf(leaf) => {
                let action = if let Some(anim) = &leaf.anim {
                    Some(format!("anim:{anim}"))
                } else {
                    match leaf.action {
                        Some(MenuAction::OpenMain) => Some("open_main".to_owned()),
                        Some(MenuAction::Prompt) => Some("prompt".to_owned()),
                        Some(MenuAction::BigBang) => Some("big_bang".to_owned()),
                        Some(MenuAction::Settings) => Some("settings".to_owned()),
                        Some(MenuAction::NewChat) => Some("new_chat".to_owned()),
                        Some(MenuAction::Reconnect) => Some("reconnect".to_owned()),
                        Some(MenuAction::ShowBalance) => Some("show_balance".to_owned()),
                        Some(MenuAction::Meme) => Some("meme".to_owned()),
                        Some(MenuAction::Sleep) => Some("sleep".to_owned()),
                        Some(MenuAction::Wake) => Some("wake".to_owned()),
                        Some(MenuAction::Home) => Some("home".to_owned()),
                        Some(MenuAction::Reload) => Some("reload".to_owned()),
                        Some(MenuAction::About) => Some("about".to_owned()),
                        Some(MenuAction::Quit) => Some("quit".to_owned()),
                        Some(MenuAction::ThirdParty) => leaf
                            .owner
                            .as_ref()
                            .map(|owner| format!("third_party:{owner}\t{}", leaf.label)),
                        _ => None,
                    }
                };
                MenuItemDto {
                    label: leaf.label.clone(),
                    action,
                    checked: false,
                    separator: false,
                    children: Vec::new(),
                }
            }
        })
        .collect()
}

fn measure_bubble(bubble: &BubbleContent, has_meme: bool) -> (f64, f64, f64) {
    let Ok(surf) = cairo::ImageSurface::create(cairo::Format::ARgb32, 1, 1) else {
        return (160.0, 44.0, 0.0);
    };
    let Ok(cr) = cairo::Context::new(&surf) else {
        return (160.0, 44.0, 0.0);
    };
    let max_text_w = BUBBLE_MAX_W - BUBBLE_PAD_X * 2.0;
    let mut content_w: f64 = 0.0;
    let mut content_h: f64 = 0.0;

    if has_meme {
        content_w = content_w.max(72.0);
        content_h += 72.0;
    }
    if !bubble.text.trim().is_empty() {
        let layout = make_text_layout(&cr, &bubble.text, 13.0, false, max_text_w);
        let (tw, th) = layout.pixel_size();
        if content_h > 0.0 {
            content_h += 6.0;
        }
        content_w = content_w.max(f64::from(tw));
        content_h += f64::from(th);
    }
    let mut header_h = 0.0;
    if let Some(progress) = &bubble.progress {
        if !progress.steps.is_empty() {
            let done = progress
                .steps
                .iter()
                .filter(|s| matches!(s.status, ProgressStepStatus::Completed))
                .count();
            let chevron = if bubble.progress_expanded {
                "▾"
            } else {
                "▸"
            };
            let header = format!("{chevron} {done}/{}", progress.steps.len());
            let hl = make_text_layout(&cr, &header, 12.0, true, max_text_w);
            let (hw, hh) = hl.pixel_size();
            if content_h > 0.0 {
                content_h += 8.0;
            }
            content_w = content_w.max(f64::from(hw));
            content_h += f64::from(hh);
            header_h = f64::from(hh) + 8.0;

            if bubble.progress_expanded {
                for step in progress.steps.iter().take(6) {
                    let glyph = match step.status {
                        ProgressStepStatus::Completed => "✓",
                        ProgressStepStatus::InProgress => "●",
                        ProgressStepStatus::Pending => "○",
                    };
                    let line = format!("{glyph} {}", step.content);
                    let sl = make_text_layout(&cr, &line, 12.0, false, max_text_w);
                    let (sw, sh) = sl.pixel_size();
                    content_w = content_w.max(f64::from(sw));
                    content_h += f64::from(sh) + 3.0;
                    header_h += f64::from(sh) + 3.0;
                }
            }
        }
    }
    let card_w = (content_w + BUBBLE_PAD_X * 2.0).clamp(84.0, BUBBLE_MAX_W);
    let card_h = (content_h + BUBBLE_PAD_Y * 2.0).max(36.0);
    (card_w, card_h, header_h)
}

fn make_text_layout(
    cr: &cairo::Context,
    content: &str,
    size_px: f64,
    bold: bool,
    max_width: f64,
) -> pango::Layout {
    let layout = text::create_layout(cr);
    let mut desc = pango::FontDescription::from_string(if bold { "Sans Bold" } else { "Sans" });
    desc.set_absolute_size(size_px * f64::from(pango::SCALE));
    layout.set_font_description(Some(&desc));
    layout.set_width((max_width * f64::from(pango::SCALE)).round() as i32);
    layout.set_wrap(pango::WrapMode::WordChar);
    layout.set_text(content);
    layout
}

fn draw_bubble_card(
    cr: &cairo::Context,
    total_w: f64,
    card_w: f64,
    card_h: f64,
    bubble: &BubbleContent,
    meme: Option<&cairo::ImageSurface>,
) {
    let x = ((total_w - card_w) * 0.5).max(BUBBLE_SHADOW_PAD);
    let y = BUBBLE_SHADOW_PAD;
    let cx = x + card_w * 0.5;

    rounded_rect_path(cr, x, y + 2.0, card_w, card_h, BUBBLE_RADIUS);
    cr.set_source_rgba(0.06, 0.10, 0.12, 0.11);
    let _ = cr.fill();

    rounded_rect_path(cr, x, y, card_w, card_h, BUBBLE_RADIUS);
    cr.set_source_rgba(0.985, 0.99, 0.99, 0.97);
    let _ = cr.fill_preserve();
    cr.set_source_rgba(0.10, 0.16, 0.18, 0.14);
    cr.set_line_width(1.0);
    let _ = cr.stroke();

    let half = BUBBLE_TAIL_W * 0.5;
    let top = y + card_h - 1.0;
    let tip_y = top + BUBBLE_TAIL_H;
    cr.new_path();
    cr.move_to(cx - half, top);
    cr.line_to(cx + half, top);
    cr.curve_to(
        cx + half * 0.45,
        top + BUBBLE_TAIL_H * 0.6,
        cx + 2.0,
        tip_y,
        cx,
        tip_y,
    );
    cr.curve_to(
        cx - 2.0,
        tip_y,
        cx - half * 0.45,
        top + BUBBLE_TAIL_H * 0.6,
        cx - half,
        top,
    );
    cr.close_path();
    cr.set_source_rgba(0.985, 0.99, 0.99, 0.97);
    let _ = cr.fill();

    let mut cur_y = y + BUBBLE_PAD_Y;
    let max_text_w = card_w - BUBBLE_PAD_X * 2.0;

    if let Some(img) = meme {
        let iw = f64::from(img.width().max(1));
        let ih = f64::from(img.height().max(1));
        let scale = (72.0 / iw).min(72.0 / ih);
        let draw_w = iw * scale;
        let draw_h = ih * scale;
        let img_x = x + (card_w - draw_w) * 0.5;
        let _ = cr.save();
        cr.translate(img_x, cur_y);
        cr.scale(scale, scale);
        let _ = cr.set_source_surface(img, 0.0, 0.0);
        let _ = cr.paint();
        let _ = cr.restore();
        cur_y += draw_h + 6.0;
    }

    if !bubble.text.trim().is_empty() {
        let layout = make_text_layout(cr, &bubble.text, 13.0, false, max_text_w);
        let (_, th) = layout.pixel_size();
        cr.set_source_rgba(0.11, 0.14, 0.16, 0.96);
        cr.move_to(x + BUBBLE_PAD_X, cur_y);
        text::show_layout(cr, &layout);
        cur_y += f64::from(th);
    }

    if let Some(progress) = &bubble.progress {
        if !progress.steps.is_empty() {
            if cur_y > y + BUBBLE_PAD_Y {
                cur_y += 8.0;
            }
            let done = progress
                .steps
                .iter()
                .filter(|s| matches!(s.status, ProgressStepStatus::Completed))
                .count();
            let chevron = if bubble.progress_expanded {
                "▾"
            } else {
                "▸"
            };
            let header = format!("{chevron} {done}/{}", progress.steps.len());
            let hl = make_text_layout(cr, &header, 12.0, true, max_text_w);
            let (_, hh) = hl.pixel_size();
            cr.set_source_rgba(0.06, 0.45, 0.41, 0.96);
            cr.move_to(x + BUBBLE_PAD_X, cur_y);
            text::show_layout(cr, &hl);
            cur_y += f64::from(hh) + 3.0;

            if bubble.progress_expanded {
                for step in progress.steps.iter().take(6) {
                    let (glyph, rgba) = match step.status {
                        ProgressStepStatus::Completed => ("✓", (0.12, 0.52, 0.36, 0.90)),
                        ProgressStepStatus::InProgress => ("●", (0.06, 0.48, 0.44, 0.98)),
                        ProgressStepStatus::Pending => ("○", (0.38, 0.44, 0.48, 0.88)),
                    };
                    let line = format!("{glyph} {}", step.content);
                    let sl = make_text_layout(cr, &line, 12.0, false, max_text_w);
                    let (_, sh) = sl.pixel_size();
                    cr.set_source_rgba(rgba.0, rgba.1, rgba.2, rgba.3);
                    cr.move_to(x + BUBBLE_PAD_X, cur_y);
                    text::show_layout(cr, &sl);
                    cur_y += f64::from(sh) + 3.0;
                }
            }
        }
    }
}

fn rounded_rect_path(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    let r = r.min(w * 0.5).min(h * 0.5);
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -PI * 0.5, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, PI * 0.5);
    cr.arc(x + r, y + h - r, r, PI * 0.5, PI);
    cr.arc(x + r, y + r, r, PI, PI * 1.5);
    cr.close_path();
}
