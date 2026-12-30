//! 原生 Wayland 紧贴尺寸桌面宠物与按需 Cairo+PangoCairo 气泡层（零 GTK4、零 GStreamer）。

mod work;

use self::work::{watch_snapshot, WorkDisplay, WorkTarget};
use super::monitors::OutputSet;
use super::surface::{LayerSurface, BTN_LEFT, BTN_MIDDLE, BTN_RIGHT};
use super::text;
use crate::driver::host::PetFacts;
use crate::vpx_player::{self, EndMode, PetPlayer};
use bot_glance_backend_api::progress::{ProgressList, ProgressStep, ProgressStepStatus};
use bot_glance_core::backend::{BackendId, BotEvent, BotRunState, PetAction};
use bot_glance_core::i18n;
use bot_glance_core::pet_assets as assets;
use bot_glance_core::status::WorkState;
use bot_glance_dsh_adapter::dsh_client::{BridgeEvent, BridgeStatus, SessionEvent, WorkStreamMsg};
use bot_glance_shared::config::{self, Config, QuotaSettings};
use bot_glance_shared::ipc::{DaemonPush, MenuItemDto, ToastKindDto};
use bot_glance_shared::pet::balance::{self, BalanceReading};
use bot_glance_shared::pet::bubble::{progress, BUBBLE_DURATION_MS};
use bot_glance_shared::pet::config::{Corner, Facing, PetInstanceConfig, PetRoots};

use bot_glance_shared::pet::flow::{
    decide_ended_cue_with_rng, decide_next_animation_with_rng, default_random, EndedCue,
};
use bot_glance_shared::pet::geometry::{
    displays as gd, hit_rect_i32, PetFrameGeometry, PetMetrics, Rect,
};
use bot_glance_shared::pet::lines::{self, WorkLine};
use bot_glance_shared::pet::memes::{self, MemeEntry};
use bot_glance_shared::pet::menu::{
    self, build_native_menu_with_more, has_usable_sleep, is_no_mirror_animation, MenuAction,
    MenuLeaf, MenuMoreItem, MenuNode, NativeMenuFlags,
};
use bot_glance_shared::pet::motion::{
    FlightDriver, SquashState, TiltState, SLINGSHOT_DOUBLE_MS, SLINGSHOT_MIN_DIST,
};
use bot_glance_shared::pet::physics::{
    decide_release, ease_tilt_deg, flight_tilt_deg, landing_squash, pet_transform,
    pet_transform_affine, throw_bounds_in, throw_space_for_frame, trim_trail, DragSample,
    ReleaseDecision, ReleaseInput, SQ_SQUASH,
};
use bot_glance_shared::pet::pickers::{pick, pick_slot, roll_kind, RollKind};
use bot_glance_shared::pet::quota::{self, Reading as QuotaReading};
use bot_glance_shared::pet::sleep::{pick_sleep_names, pick_sleep_text, SleepPhase};
use bot_glance_shared::pet::walk::{WalkCtx, WalkDriver};
use bot_glance_shared::pet::watch::{NoActivityProbe, WatchInput, WatchOutput, WorkStatusMachine};
use bot_glance_shared::work_phrases::{
    bot_event_work_state, compact_bubble_text, next_rotating_work_phrase,
    sanitize_bot_toast_summary, should_ignore_bot_work_update,
};
use std::f64::consts::PI;
use std::path::PathBuf;
use std::sync::mpsc as std_mpsc;
use std::time::{Duration, Instant};
use wayland_client::protocol::{
    wl_buffer, wl_compositor, wl_region, wl_shm, wl_shm_pool, wl_surface,
};
use wayland_client::{Dispatch, QueueHandle};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::ZwlrLayerShellV1;

const PET_NAMESPACE: &str = "bot-glance-pet";
const BUBBLE_NAMESPACE: &str = "bot-glance-bubble";
const BUBBLE_SHADOW_PAD: f64 = 12.0;
const WORK_PHRASE_INTERVAL: Duration = Duration::from_secs(6);
const DRAG_MOVE_THRESHOLD: f64 = 8.0;

/// 对齐上游 `dsh-pet`（`src/shared/whisper.ts` 与 `runtime/electron-helper/index.html`）的气泡尺寸体系：
/// 以宠物宽度派生基准字号 `--f`，纯文字气泡紧凑横向收口，表情包气泡直接按 `7.4725 × --f`
/// （约 `0.34 × 宠物宽`）满幅圆角裁剪展示，不叠多余文案与外留白。
#[derive(Clone, Copy, Debug)]
struct BubbleMetrics {
    font_px: f64,
    pad_x: f64,
    pad_y: f64,
    radius: f64,
    tail_h: f64,
    tail_w: f64,
    min_w: f64,
    max_w: f64,
    meme_w: f64,
    shadow_pad: f64,
}

impl BubbleMetrics {
    fn for_pet(pet_size: f64) -> Self {
        let f = (pet_size * 0.0455).clamp(14.0, 21.0);
        let tail_h = (f * 0.3736).clamp(6.0, 9.0);
        Self {
            font_px: (f * 0.7473).clamp(12.5, 15.5),
            pad_x: (f * 0.6593).clamp(10.0, 15.0),
            pad_y: (f * 0.4835).clamp(8.0, 12.0),
            radius: (f * 0.7692).clamp(12.0, 17.0),
            tail_h,
            tail_w: tail_h * 2.2,
            min_w: (f * 2.1978).clamp(56.0, 84.0),
            max_w: (f * 10.989).clamp(180.0, 240.0).min(pet_size.max(180.0)),
            meme_w: (f * 7.4725)
                .clamp(112.0, 168.0)
                .min((pet_size * 0.42).max(112.0)),
            shadow_pad: BUBBLE_SHADOW_PAD,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct BubbleLayout {
    card_w: f64,
    card_h: f64,
    progress_offset_y: Option<f64>,
    meme_draw_w: f64,
    meme_draw_h: f64,
}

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
    progress_page: Option<usize>,
    work_target: Option<WorkTarget>,
    is_quota: bool,
}

// 每项最多 80 字，长步骤也完整换行，避免面板一次撑出屏幕。
const STEPS_PER_PAGE: usize = 3;
const PROGRESS_BAR_H: f64 = 26.0;
const PAGE_ARROW_W: f64 = 32.0;

impl BubbleContent {
    fn page_count(&self) -> usize {
        self.progress
            .as_ref()
            .map_or(0, |list| list.total().div_ceil(STEPS_PER_PAGE))
    }

    fn page_steps(&self) -> &[ProgressStep] {
        match (&self.progress, self.progress_page) {
            (Some(list), Some(page)) => list.steps.chunks(STEPS_PER_PAGE).nth(page).unwrap_or(&[]),
            _ => &[],
        }
    }

    fn click_progress(&mut self, x: f64, width: f64) {
        let pages = self.page_count();
        self.progress_page = match self.progress_page {
            None => Some(0),
            Some(page) if pages > 1 && x < PAGE_ARROW_W => Some((page + pages - 1) % pages),
            Some(page) if pages > 1 && x >= width - PAGE_ARROW_W => Some((page + 1) % pages),
            Some(_) => None,
        };
    }

    fn is_visible(&self) -> bool {
        !self.text.trim().is_empty()
            || self.image_path.is_some()
            || self.progress.as_ref().is_some_and(|p| !p.steps.is_empty())
    }
}

enum VisualBackend {
    Video,
    Codex {
        sheet: bot_glance_shared::pet::codex::Sheet,
        state: String,
        frame: u32,
        deadline: Instant,
        once: bool,
        physics_throw: bool,
        return_state: String,
        pixel_crisp: bool,
        current: bot_glance_shared::pet::image::DecodedImage,
    },
    Portrait {
        manifest: bot_glance_shared::pet::portrait::Portrait,
        images: std::collections::BTreeMap<String, bot_glance_shared::pet::image::DecodedImage>,
        state: String,
        current: bot_glance_shared::pet::image::DecodedImage,
        prior: Option<bot_glance_shared::pet::image::DecodedImage>,
        changed_at: Instant,
        fade_ms: u64,
        once_until: Option<Instant>,
        return_state: String,
        breath_started: Instant,
    },
}

fn codex_state_name(name: &str) -> &str {
    match name {
        "thinking" | "result" => "review",
        "working" => "running",
        "success" => "jumping",
        "error" => "failed",
        "click" | "drag" | "whisper" => "waving",
        "sleep" => "idle",
        other => other,
    }
}
impl VisualBackend {
    fn is_raster(&self) -> bool {
        !matches!(self, Self::Video)
    }
    /// 立绘包可声明固定位置（Galgame 立绘通常不参与拖拽/抛掷物理）。
    fn fixed(&self) -> bool {
        matches!(self, Self::Portrait { manifest, .. } if manifest.fixed)
    }
    /// 只有显式允许物理抛掷的立绘才进入飞行；视频与 Codex 精灵沿用旧抛掷。
    fn allow_throw(&self) -> bool {
        match self {
            Self::Video { .. } => true,
            Self::Codex { physics_throw, .. } => *physics_throw,
            Self::Portrait { manifest, .. } => manifest.physics_throw,
        }
    }
}

pub struct NativePetInstance {
    pub id: String,
    pub name: String,
    pub config: PetInstanceConfig,
    pub body_surface: LayerSurface,
    pub bubble_surface: LayerSurface,
    metrics: PetMetrics,
    geometry: PetFrameGeometry,
    visual: VisualBackend,
    body_w: i32,
    body_h: i32,
    box_pos: (f64, f64),
    press_box: (f64, f64),
    last_press: Option<Instant>,
    sling: bool,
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
    bubble_progress_top: Option<f64>,
    bubble_tail_on_top: bool,
    bubble_pointer_xy: (f64, f64),
    cached_meme_path: Option<PathBuf>,
    cached_meme_img: Option<cairo::ImageSurface>,
    cached_meme_edges: ((f64, f64, f64), (f64, f64, f64)),

    work: WorkDisplay,
    work_machine: WorkStatusMachine,
    memes: Vec<MemeEntry>,
}

impl NativePetInstance {
    #[allow(
        clippy::too_many_arguments,
        reason = "Pet instance startup needs compositor globals, roots, output geometry, and app config"
    )]
    fn create(
        compositor: &wl_compositor::WlCompositor,
        layer_shell: &ZwlrLayerShellV1,
        qh: &QueueHandle<super::WaylandState>,
        outputs: &OutputSet,
        roots: &PetRoots,
        app_config: &Config,
        pet_cfg: PetInstanceConfig,
        first_anim: Option<(String, PathBuf)>,
        visual: VisualBackend,
        geometry: PetFrameGeometry,
    ) -> Self {
        let areas = outputs.areas();
        let restored = app_config
            .pet
            .positions
            .get(&pet_cfg.id)
            .and_then(|pos| geometry.restore(pos.monitor.as_deref(), (pos.x, pos.y), &areas));
        let invalid_saved = app_config
            .pet
            .positions
            .get(&pet_cfg.id)
            .is_some_and(|pos| {
                restored.is_none_or(|(index, _)| {
                    let Some(area) = areas.get(index).map(|item| item.area) else {
                        return true;
                    };
                    let original = if pos.monitor.is_some() {
                        (area.x + f64::from(pos.x), area.y + f64::from(pos.y))
                    } else {
                        (f64::from(pos.x), f64::from(pos.y))
                    };
                    !geometry.reachable(area, original)
                })
            });
        let saved = (!invalid_saved).then_some(restored).flatten();
        if !outputs.outputs.is_empty() && invalid_saved {
            if let Err(error) =
                config::config_path().and_then(|path| config::clear_pet_position(path, &pet_cfg.id))
            {
                log::warn!(
                    "pet[{}]: invalid startup position not cleared: {error}",
                    pet_cfg.id
                );
            }
        }
        let index = saved.map_or(0, |(index, _)| index);
        let out = outputs.outputs.get(index);
        let output_key = out
            .map(|o| o.key(index))
            .unwrap_or_else(|| "default".to_owned());
        let scale = out.map(|o| o.scale.max(1)).unwrap_or(1);
        let output_rect = out.map(super::monitors::OutputInfo::rect).unwrap_or(Rect {
            x: 0.0,
            y: 0.0,
            width: 1920.0,
            height: 1080.0,
        });
        let output_origin = (output_rect.x.round() as i32, output_rect.y.round() as i32);

        let metrics = geometry.metrics();
        let body_w = geometry.w.round().max(1.0) as i32;
        let body_h = geometry.h.round().max(1.0) as i32;
        let box_pos = saved.map_or_else(
            || Self::home(&pet_cfg, geometry, output_rect),
            |(_, position)| position,
        );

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
        let hit = hit_rect_i32(&geometry.hit);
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

        let player = first_anim
            .as_ref()
            .and_then(|(_, path)| PetPlayer::play(path, EndMode::Once, None).ok());
        let memes = memes::catalog(roots, &pet_cfg.asset_root, &pet_cfg.entry.memes);
        let initial = match &visual {
            VisualBackend::Codex { current, .. } | VisualBackend::Portrait { current, .. } => {
                let crisp = matches!(
                    &visual,
                    VisualBackend::Codex {
                        pixel_crisp: true,
                        ..
                    }
                );
                compose_raster(current.clone(), body_w as u32, body_h as u32, crisp)
            }
            VisualBackend::Video => None,
        };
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
            geometry,
            visual,
            body_w,
            body_h,
            box_pos,
            press_box: box_pos,
            last_press: None,
            sling: false,
            output_origin,
            output_rect,
            facing,
            current_anim: "idle".to_owned(),
            player,
            last_frame_gen: 0,
            cached_frame_w: initial.as_ref().map_or(0, |i| i.width),
            cached_frame_h: initial.as_ref().map_or(0, |i| i.height),
            cached_frame_argb: initial.map_or_else(Vec::new, |i| i.premul_bgra),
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
            bubble_progress_top: None,
            bubble_tail_on_top: false,
            bubble_pointer_xy: (0.0, 0.0),
            cached_meme_path: None,
            cached_meme_img: None,
            cached_meme_edges: ((1.0, 1.0, 1.0), (1.0, 1.0, 1.0)),
            work: WorkDisplay::default(),
            work_machine: WorkStatusMachine::new(automation_silent),
            memes,
        }
    }

    pub fn body_anchor_rect(&self) -> (i32, i32, i32, i32) {
        let hit = hit_rect_i32(&self.geometry.hit);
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

    fn home(config: &PetInstanceConfig, geometry: PetFrameGeometry, area: Rect) -> (f64, f64) {
        let pos = &config.position;
        let x = match pos.corner {
            Corner::TopLeft | Corner::BottomLeft => area.x + pos.margin_x,
            Corner::TopRight | Corner::BottomRight => {
                area.x + area.width - geometry.w - pos.margin_x
            }
        };
        let y = match pos.corner {
            Corner::TopLeft | Corner::TopRight => area.y + pos.margin_y,
            Corner::BottomLeft | Corner::BottomRight => {
                area.y + area.height - geometry.h - pos.margin_y
            }
        };
        let anchor = geometry.clamp(area, (x, y));
        if geometry.reachable(area, anchor) {
            anchor
        } else {
            (
                area.x + (area.width - geometry.w) * 0.5,
                area.y + (area.height - geometry.h) * 0.5,
            )
        }
    }

    fn in_motion(&self) -> bool {
        self.press_started.is_some()
            || self.dragging
            || self.flight.is_flying()
            || self.walk.is_active()
    }

    /// 拖动、走动及飞行中的短暂越界不是异常；只恢复落定后仍不可抓取的实例。
    fn recover_if_lost(&mut self, outputs: &OutputSet) -> bool {
        if outputs.outputs.is_empty()
            || self.in_motion()
            || self.geometry.reachable(self.output_rect, self.box_pos)
        {
            return false;
        }
        self.return_home(outputs);
        true
    }

    pub(super) fn return_home(&mut self, outputs: &OutputSet) {
        let Some(out) = outputs.outputs.first() else {
            return;
        };
        self.stop_motion();
        self.sling = false;
        self.tilt = TiltState::default();
        self.box_pos = Self::home(&self.config, self.geometry, out.rect());
        self.bind_output(outputs, 0);
        self.body_dirty = true;
        self.bubble_dirty = self.bubble.is_visible();
        if let Err(error) =
            config::config_path().and_then(|path| config::clear_pet_position(path, &self.id))
        {
            log::warn!("pet[{}]: position reset not persisted: {error}", self.id);
        }
    }

    fn bind_output(&mut self, outputs: &OutputSet, index: usize) {
        let Some(out) = outputs.outputs.get(index) else {
            return;
        };
        self.output_rect = out.rect();
        self.output_origin = (out.logical_x, out.logical_y);
        let hit = hit_rect_i32(&self.geometry.hit);
        self.body_dirty |= self
            .body_surface
            .retarget(out, index, Some(hit), self.dragging);
        self.bubble_dirty |= self.bubble_surface.retarget(out, index, None, false);
        self.apply_position();
    }

    fn move_body(&mut self, outputs: &OutputSet, position: (f64, f64)) {
        let Some((index, out)) = outputs.nearest_or_first(
            position.0 + self.metrics.half_w,
            position.1 + self.metrics.half_h,
        ) else {
            return;
        };
        self.box_pos = self.geometry.clamp(out.rect(), position);
        self.bind_output(outputs, index);
    }

    fn stop_motion(&mut self) {
        self.walk.stop();
        self.flight.stop();
        self.press_started = None;
        self.last_press = None;
        self.dragging = false;
        self.drag_moved = false;
        self.drag_trail.clear();
        self.body_surface.end_grab();
    }

    pub(super) fn relocate(&mut self, outputs: &OutputSet) {
        self.stop_motion();
        let old_local = gd::pet_local_in_area(self.output_rect, self.box_pos);
        let old_key = self.body_surface.output_key.clone();
        let Some((index, position)) = gd::relocate_body_on_hotplug(
            &outputs.areas(),
            Some(&old_key),
            (self.output_rect.x, self.output_rect.y),
            self.box_pos,
            self.metrics.size,
        ) else {
            return;
        };
        self.box_pos = position;
        self.bind_output(outputs, index);
        if self.body_surface.output_key != old_key
            || gd::pet_local_in_area(self.output_rect, position) != old_local
        {
            self.save_position(outputs);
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

    fn compute_bubble_placement(&self, bw: i32, bh: i32) -> (i32, i32, bool) {
        let center_x = self.box_pos.0 + f64::from(self.body_w) * 0.5;
        let overlap_top = self.geometry.top.max(6.0);
        let overlap_bottom = (f64::from(self.body_h) - self.geometry.feet).max(6.0);
        let raw_x = (center_x - f64::from(bw) * 0.5).round() as i32;
        let raw_y_above = (self.box_pos.1 + overlap_top - f64::from(bh)).round() as i32;
        let body_h = self.geometry.h;
        let raw_y_below = (self.box_pos.1 + body_h - overlap_bottom).round() as i32;

        let min_x = self.output_origin.0 + 8;
        let max_x = (self.output_origin.0 + self.output_rect.width as i32 - bw - 8).max(min_x);
        let min_y = self.output_origin.1 + 8;
        let max_y = (self.output_origin.1 + self.output_rect.height as i32 - bh - 8).max(min_y);

        let (chosen_y, tail_on_top) = if raw_y_above >= min_y {
            (raw_y_above.clamp(min_y, max_y), false)
        } else if raw_y_below <= max_y {
            (raw_y_below.clamp(min_y, max_y), true)
        } else {
            let above_clearance = (self.box_pos.1 + overlap_top) - f64::from(min_y);
            let output_bottom = self.output_origin.1 + self.output_rect.height as i32 - 8;
            let below_clearance =
                f64::from(output_bottom) - (self.box_pos.1 + body_h - overlap_bottom);
            if below_clearance > above_clearance {
                (raw_y_below.clamp(min_y, max_y), true)
            } else {
                (raw_y_above.clamp(min_y, max_y), false)
            }
        };

        let clamped_x = raw_x.clamp(min_x, max_x) - self.output_origin.0;
        let clamped_y = chosen_y - self.output_origin.1;
        (clamped_x, clamped_y, tail_on_top)
    }

    fn reposition_bubble(&mut self) {
        let (clamped_x, clamped_y, tail_on_top) = self
            .compute_bubble_placement(self.bubble_surface.logical_w, self.bubble_surface.logical_h);
        if tail_on_top != self.bubble_tail_on_top {
            self.bubble_tail_on_top = tail_on_top;
            self.bubble_dirty = true;
        }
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

    fn set_visual_state(&mut self, name: &str, once: bool) -> bool {
        let mut raster = None;
        let result = match &mut self.visual {
            VisualBackend::Video => return false,
            VisualBackend::Codex {
                sheet,
                state,
                frame,
                deadline,
                once: active,
                return_state,
                current,
                pixel_crisp,
                ..
            } => {
                let requested = codex_state_name(name);
                let resolved = sheet.atlas.resolve(requested).to_owned();
                if *state != resolved {
                    if once {
                        *return_state = state.clone();
                    }
                    *state = resolved.clone();
                    *frame = 0;
                    *active = once;
                }
                let Some(clip) = sheet.atlas.clips.get(resolved.as_str()) else {
                    return false;
                };
                match sheet.frame(resolved.as_str(), *frame) {
                    Ok(image) => {
                        *deadline = Instant::now()
                            + Duration::from_millis(clip.duration(&resolved, *frame) as u64);
                        *current = image.clone();
                        raster = compose_raster(
                            image,
                            self.body_w as u32,
                            self.body_h as u32,
                            *pixel_crisp,
                        );
                        self.current_anim = resolved;
                        true
                    }
                    Err(e) => {
                        log::warn!("sprite: {e}");
                        false
                    }
                }
            }
            VisualBackend::Portrait {
                manifest,
                images,
                state,
                current,
                prior,
                changed_at,
                fade_ms,
                once_until,
                return_state,
                ..
            } => {
                let Some(resolved) = manifest.resolve(name).map(str::to_owned) else {
                    return true;
                };
                if once {
                    if once_until.is_none() {
                        *return_state = state.clone();
                    }
                    *once_until =
                        Some(Instant::now() + Duration::from_millis(manifest.click_hold_ms));
                } else {
                    *once_until = None;
                }
                if *state == resolved {
                    return true;
                }
                let Some(image) = images.get(&resolved).cloned() else {
                    return false;
                };
                *prior = (*fade_ms > 0).then(|| current.clone());
                *current = image.clone();
                *state = resolved.clone();
                *changed_at = Instant::now();
                self.current_anim = resolved;
                raster = compose_raster(image, self.body_w as u32, self.body_h as u32, false);
                true
            }
        };
        if let Some(image) = raster {
            self.cached_frame_w = image.width;
            self.cached_frame_h = image.height;
            self.cached_frame_argb = image.premul_bgra;
            self.body_dirty = true;
        }
        result
    }

    fn tick_visual(&mut self, now: Instant) {
        let mut raster = None;
        let mut restore = None;
        if let VisualBackend::Codex {
            sheet,
            state,
            frame,
            deadline,
            once,
            return_state,
            current,
            pixel_crisp,
            ..
        } = &mut self.visual
        {
            if now >= *deadline {
                let next = *frame + 1;
                let count = sheet.atlas.clips.get(state.as_str()).map_or(1, |c| c.count);
                if next >= count && *once {
                    *once = false;
                    restore = Some(return_state.clone());
                } else {
                    *frame = next % count;
                    if let Some(clip) = sheet.atlas.clips.get(state.as_str()) {
                        if let Ok(image) = sheet.frame(state.as_str(), *frame) {
                            *deadline =
                                now + Duration::from_millis(clip.duration(state, *frame) as u64);
                            *current = image.clone();
                            raster = compose_raster(
                                image,
                                self.body_w as u32,
                                self.body_h as u32,
                                *pixel_crisp,
                            );
                        }
                    }
                }
            }
        } else if let VisualBackend::Portrait {
            prior,
            changed_at,
            fade_ms,
            once_until,
            return_state,
            manifest,
            state,
            ..
        } = &mut self.visual
        {
            if once_until.is_some_and(|deadline| now >= deadline) {
                *once_until = None;
                restore = Some(return_state.clone());
            }
            if prior.is_some() {
                if now.saturating_duration_since(*changed_at) >= Duration::from_millis(*fade_ms) {
                    *prior = None;
                }
                self.body_dirty = true;
            }
            if manifest.breathing && state == "idle" {
                self.body_dirty = true;
            }
        }
        if let Some(name) = restore {
            let _ = self.set_visual_state(&name, false);
        }
        if let Some(image) = raster {
            self.cached_frame_w = image.width;
            self.cached_frame_h = image.height;
            self.cached_frame_argb = image.premul_bgra;
            self.body_dirty = true;
        }
    }

    fn next_visual_deadline(&self) -> Option<Instant> {
        // 下一帧期限锚定在上次 tick 上：事件循环多次重算也不会把节拍越推越远。
        let next_frame = self.last_tick + Duration::from_millis(16);
        match &self.visual {
            VisualBackend::Video => None,
            VisualBackend::Codex { deadline, .. } => Some(*deadline),
            VisualBackend::Portrait {
                prior,
                changed_at,
                fade_ms,
                once_until,
                manifest,
                state,
                ..
            } => {
                let fade = prior
                    .as_ref()
                    .filter(|_| *fade_ms > 0)
                    .map(|_| (*changed_at + Duration::from_millis(*fade_ms)).min(next_frame));
                let breathing = (manifest.breathing && state == "idle").then_some(next_frame);
                fade.into_iter().chain(*once_until).chain(breathing).min()
            }
        }
    }

    fn next_tick_deadline(
        &self,
        now: Instant,
        long_press_ms: u64,
        frame: Duration,
    ) -> Option<Instant> {
        let mut deadline = self.next_visual_deadline();
        let mut include = |next: Option<Instant>| {
            deadline = match (deadline, next) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
        };
        // 物理/位移动画按显示器刷新节拍推进（不再锁死在 16ms）；视频轮询保持 16ms。
        let smooth = self.walk.is_active()
            || self.flight.is_flying()
            || self.squash.active_scale_y(now).is_some()
            || self.tilt.deg.abs() > 0.05;
        if smooth {
            include(Some(self.last_tick + frame));
        }
        if self.player.is_some() {
            include(Some(self.last_tick + Duration::from_millis(16)));
        }
        if let Some(started) = self.press_started {
            if !self.dragging && !self.config.fixed_enabled && !self.visual.fixed() {
                include(Some(started + Duration::from_millis(long_press_ms)));
            }
        }
        include(self.bubble_expires_at);
        include(self.work.next_deadline());
        include(self.work_machine.next_deadline());
        deadline
    }

    fn play_anim_file(&mut self, roots: &PetRoots, name: &str, once: bool) -> bool {
        if self.visual.is_raster() {
            return self.set_visual_state(name, once);
        }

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

    fn present_work(&mut self, now: Instant) {
        if let Some(content) = self.work.present(
            now,
            &self.bubble,
            &self.config.entry.work_status_texts,
            &self.memes,
        ) {
            if content.is_visible() {
                self.set_bubble(content, None);
            } else if self.bubble.work_target.is_some() {
                self.clear_bubble();
            }
        }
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
        if self.visual.is_raster() {
            self.walk.stop();
            self.flight.stop();
            self.sleep_phase = Some(SleepPhase::Loop);
            let _ = self.set_visual_state("sleep", false);
            return true;
        }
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
        if self.visual.is_raster() {
            self.sleep_phase = None;
            let _ = self.set_visual_state("idle", false);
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
            self.work.state,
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
        if self.visual.is_raster() {
            self.tick_visual(now);
        }

        // 1. 拉取单线程 libvpx 最新解码帧
        if let Some(player) = &self.player {
            if let Some((gen, (w, h))) =
                player.take_latest_frame(self.last_frame_gen, &mut self.cached_frame_argb)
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
                && !self.visual.fixed()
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
                self.move_body(
                    outputs,
                    (cx - self.metrics.half_w, cy - self.metrics.half_h),
                );
            }
        }

        // 4. 物理飞行积分
        if self.flight.is_flying() {
            let step = self.flight.step(dt);
            self.move_body(outputs, step.box_pos);
            if let Some(vy) = step.landing_vy {
                self.squash.start(now, landing_squash(vy.abs()));
            }
            if step.at_rest {
                self.flight.stop();
                self.save_position(outputs);
                if self.visual.is_raster() {
                    let _ = self.set_visual_state("idle", false);
                } else if let Some(idle) = self.pick_idle_anim() {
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
        if self.visual.is_raster() {
            let _ = self.set_visual_state("drag", false);
            return;
        }
        let mut rng = default_random;
        if let Some(anim) = pick(&self.config.entry.animations.drag, None, &mut rng) {
            let anim = anim.to_owned();
            let _ = self.play_anim_file(roots, &anim, false);
        }
    }

    fn save_position(&mut self, outputs: &OutputSet) {
        if outputs.outputs.is_empty() || self.recover_if_lost(outputs) {
            return;
        }
        let (local_x, local_y) = gd::pet_local_in_area(self.output_rect, self.box_pos);
        if let Ok(path) = config::config_path() {
            if let Err(error) = config::save_pet_position_on_monitor(
                &path,
                &self.id,
                Some(&self.body_surface.output_key),
                local_x,
                local_y,
            ) {
                log::warn!("pet[{}]: position save failed: {error}", self.id);
            }
        }
    }

    fn start_throw(&mut self, vx: f64, vy: f64, outputs: &OutputSet) {
        let areas = outputs.rects();
        if areas.is_empty() {
            let mut bounds =
                throw_bounds_in(self.output_rect, self.geometry.w, self.metrics.side_allow);
            bounds.max_y = self.output_rect.y + self.output_rect.height - self.geometry.h;
            self.flight.start(
                self.box_pos.0,
                self.box_pos.1,
                vx,
                vy,
                &bounds,
                &self.config.entry.physics,
            );
        } else {
            let space = throw_space_for_frame(
                &areas,
                None,
                self.geometry.w,
                self.geometry.h,
                self.metrics.side_allow,
            );
            self.flight.start_in_space(
                self.box_pos.0,
                self.box_pos.1,
                vx,
                vy,
                &space,
                &self.config.entry.physics,
            );
        }
    }

    fn on_body_motion(
        &mut self,
        sx: f64,
        sy: f64,
        roots: &PetRoots,
        long_press_ms: u64,
        outputs: &OutputSet,
    ) {
        if self.pointer_xy == (sx, sy) {
            return;
        }
        self.pointer_xy = (sx, sy);
        let Some(started) = self.press_started else {
            return;
        };
        let dx = sx - self.press_surface_xy.0;
        let dy = sy - self.press_surface_xy.1;
        if !self.dragging
            && !self.config.fixed_enabled
            && !self.visual.fixed()
            && (started.elapsed() >= Duration::from_millis(long_press_ms)
                || dx.hypot(dy) >= DRAG_MOVE_THRESHOLD * 2.0)
        {
            self.begin_drag(roots);
        }
        if self.dragging {
            self.move_body(outputs, (self.press_box.0 + dx, self.press_box.1 + dy));
            self.drag_moved = true;
            let now_ms = self.drag_origin.elapsed().as_secs_f64() * 1000.0;
            self.drag_trail.push(DragSample {
                x: self.box_pos.0,
                y: self.box_pos.1,
                t: now_ms,
            });
            trim_trail(&mut self.drag_trail, now_ms);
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
                    let now = Instant::now();
                    self.sling = self.last_press.is_some_and(|last| {
                        now.duration_since(last) < Duration::from_millis(SLINGSHOT_DOUBLE_MS)
                    });
                    self.last_press = (!self.sling).then_some(now);
                    self.press_started = Some(now);
                    self.press_surface_xy = self.pointer_xy;
                    self.press_box = self.box_pos;
                    self.dragging = false;
                    self.drag_moved = false;
                    self.drag_trail.clear();
                    self.drag_origin = now;
                }
                BTN_MIDDLE => {
                    return Some(PetWorldAction::push_ui(DaemonPush::OpenBigBang {
                        pet_id: Some(self.id.clone()),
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

        if button != BTN_LEFT || self.press_started.is_none() {
            return None;
        }
        self.body_surface.end_grab();
        let was_dragging = self.dragging;
        let moved = self.drag_moved;
        self.press_started = None;
        self.dragging = false;
        self.drag_moved = false;

        if was_dragging || moved {
            // raster 后端（Codex/立绘）：无物理配置时稳定归位；显式启用抛掷的立绘
            // 沿用现有 flight 积分器，不影响旧视频后端。
            if self.visual.is_raster() && !self.visual.allow_throw() {
                self.save_position(outputs);
                let _ = self.set_visual_state("idle", false);
                return None;
            }
            let now_ms = self.drag_origin.elapsed().as_secs_f64() * 1000.0;
            let decision = decide_release(ReleaseInput {
                box_pt: self.box_pos,
                anchor: (
                    self.press_box.0 + self.metrics.half_w,
                    self.press_box.1 + self.metrics.half_h,
                ),
                half: (self.metrics.half_w, self.metrics.half_h),
                size: self.metrics.size,
                sling: self.sling,
                trail: std::mem::take(&mut self.drag_trail),
                now_ms,
                physics: self.config.entry.physics,
            });
            match decision {
                ReleaseDecision::Throw { velocity: (vx, vy) } => self.start_throw(vx, vy, outputs),
                ReleaseDecision::Sling {
                    dist,
                    velocity: (vx, vy),
                    ..
                } if dist >= SLINGSHOT_MIN_DIST => {
                    self.start_throw(vx, vy, outputs);
                }
                ReleaseDecision::Place | ReleaseDecision::Sling { .. } => {
                    self.save_position(outputs);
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
        if self.visual.is_raster() {
            let _ = self.set_visual_state("click", true);
        } else {
            let mut rng = default_random;
            if let Some(click_anim) = pick(&self.config.entry.animations.clicks, None, &mut rng) {
                let click_anim = click_anim.to_owned();
                let _ = self.play_anim_file(roots, &click_anim, true);
            }
        }
        Some(PetWorldAction::push_ui(DaemonPush::TogglePrompt {
            pet_id: Some(self.id.clone()),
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
        if let Some(top) = self
            .bubble_progress_top
            .filter(|_| self.bubble.progress.is_some())
        {
            let (x, y) = self.bubble_pointer_xy;
            if y >= top {
                if y < top + PROGRESS_BAR_H {
                    let m = BubbleMetrics::for_pet(self.metrics.size);
                    self.bubble.click_progress(x - m.shadow_pad, m.max_w);
                    self.bubble_dirty = true;
                }
                return None;
            }
        }
        self.bubble
            .work_target
            .as_ref()
            .map(|target| PetWorldAction::OpenBackendWindow {
                backend: target.backend,
                bot_id: target.bot_id.clone(),
                conversation_id: target.conversation.clone(),
            })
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
        let mut tree = build_native_menu_with_more(
            &self.config.entry.animations,
            self.config.entry.menu.as_deref(),
            flags,
            meme_entry,
            &more,
        );
        // 仅迁移全局管理动作；素材显式指定的菜单及无托盘环境保留原入口。
        if crate::tray::is_registered() && self.config.entry.menu.as_ref().is_none_or(Vec::is_empty)
        {
            tree.retain(|node| {
                !matches!(
                    node,
                    MenuNode::Leaf(MenuLeaf {
                        action: Some(MenuAction::Reload | MenuAction::Reconnect | MenuAction::Quit),
                        ..
                    })
                )
            });
        }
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
        let facing = match &self.visual {
            VisualBackend::Portrait { manifest, .. } if !manifest.allow_flip => Facing::Right,
            _ => self.facing,
        };
        let tilt = self.tilt.deg;
        let now = Instant::now();
        let scale_y = self
            .squash
            .active_scale_y(now)
            .or_else(|| match &self.visual {
                VisualBackend::Portrait {
                    manifest,
                    state,
                    breath_started,
                    ..
                } if manifest.breathing && state == "idle" => Some(
                    1.0 + 0.012
                        * (now.saturating_duration_since(*breath_started).as_secs_f64()
                            * std::f64::consts::TAU
                            / 3.2)
                            .sin()
                            .max(0.0),
                ),
                _ => None,
            });
        let fade = match &self.visual {
            VisualBackend::Portrait {
                prior: Some(prior),
                changed_at,
                fade_ms,
                ..
            } if *fade_ms > 0 => {
                let progress = now.saturating_duration_since(*changed_at).as_secs_f64()
                    / (*fade_ms as f64 / 1000.0);
                Some((
                    prior.premul_bgra.as_ptr() as *mut u8,
                    prior.width as i32,
                    prior.height as i32,
                    (1.0 - progress).clamp(0.0, 1.0),
                    progress.clamp(0.0, 1.0),
                ))
            }
            _ => None,
        };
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
            if let Some((prior_ptr, prior_w, prior_h, prior_alpha, current_alpha)) = fade {
                let prior_stride = prior_w * 4;
                // SAFETY: prior image storage remains owned by the backend during this synchronous draw.
                if let Ok(prior_surface) = unsafe {
                    cairo::ImageSurface::create_for_data_unsafe(
                        prior_ptr,
                        cairo::Format::ARgb32,
                        prior_w,
                        prior_h,
                        prior_stride,
                    )
                } {
                    cr.set_operator(cairo::Operator::Over);
                    let tr = pet_transform(facing, tilt, None);
                    let affine = pet_transform_affine(&tr, half.0, half.1);
                    cr.save().ok();
                    cr.transform(cairo::Matrix::new(
                        affine[0], affine[1], affine[2], affine[3], affine[4], affine[5],
                    ));
                    cr.scale(w / f64::from(prior_w), h / f64::from(prior_h));
                    if cr.set_source_surface(&prior_surface, 0.0, 0.0).is_ok() {
                        cr.source().set_filter(cairo::Filter::Bilinear);
                        let _ = cr.paint_with_alpha(prior_alpha);
                    }
                    cr.restore().ok();
                }
                cr.save().ok();
                cr.transform(mat);
                cr.scale(w / f64::from(fw), h / f64::from(fh));
                if cr.set_source_surface(&src_surface, 0.0, 0.0).is_ok() {
                    cr.source().set_filter(cairo::Filter::Bilinear);
                    let _ = cr.paint_with_alpha(current_alpha);
                }
                cr.restore().ok();
            } else {
                cr.transform(mat);
                cr.scale(w / f64::from(fw), h / f64::from(fh));
                if cr.set_source_surface(&src_surface, 0.0, 0.0).is_ok() {
                    cr.source().set_filter(cairo::Filter::Bilinear);
                    let _ = cr.paint();
                }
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
            self.cached_meme_edges = self
                .cached_meme_img
                .as_mut()
                .map(sample_meme_edge_colors)
                .unwrap_or(((1.0, 1.0, 1.0), (1.0, 1.0, 1.0)));
        }

        let metrics = BubbleMetrics::for_pet(self.metrics.size);
        let meme_dims = self
            .cached_meme_img
            .as_ref()
            .map(|img| (img.width(), img.height()));
        let layout = measure_bubble(&self.bubble, meme_dims, metrics);
        let total_w = (layout.card_w + metrics.shadow_pad * 2.0).ceil() as i32;
        let total_h = (layout.card_h + metrics.tail_h + metrics.shadow_pad * 2.0).ceil() as i32;
        let (clamped_x, clamped_y, tail_on_top) = self.compute_bubble_placement(total_w, total_h);
        self.bubble_tail_on_top = tail_on_top;
        let card_top = if tail_on_top {
            metrics.shadow_pad + metrics.tail_h
        } else {
            metrics.shadow_pad
        };
        self.bubble_progress_top = layout.progress_offset_y.map(|dy| card_top + dy);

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
        let meme_edges = self.cached_meme_edges;
        let res = self.bubble_surface.present_cairo(shm, qh, |cr, w, _h| {
            draw_bubble_card(
                cr,
                w,
                layout,
                metrics,
                tail_on_top,
                &bubble,
                meme,
                meme_edges,
            );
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
            work_bubble: self
                .bubble
                .work_target
                .as_ref()
                .map(|_| self.bubble.text.clone()),
        }
    }
}

fn compose_raster(
    raw: bot_glance_shared::pet::image::DecodedImage,
    width: u32,
    height: u32,
    crisp: bool,
) -> Option<bot_glance_shared::pet::image::DecodedImage> {
    let fit = raw.fit(width, height, crisp).ok()?;
    let mut pixels = vec![0u8; width as usize * height as usize * 4];
    let x = (width - fit.width) / 2;
    let y = height - fit.height;
    for row in 0..fit.height {
        let len = fit.width as usize * 4;
        let src = row as usize * len;
        let dst = ((y + row) * width + x) as usize * 4;
        pixels[dst..dst + len].copy_from_slice(&fit.premul_bgra[src..src + len]);
    }
    Some(bot_glance_shared::pet::image::DecodedImage {
        width,
        height,
        premul_bgra: pixels,
    })
}

#[derive(Clone, Copy)]
#[allow(dead_code, reason = "reserved for future pet signals")]
enum PetSignal {
    Thinking,
    Working,
    Result,
    Waiting,
    Success,
    Error,
    Click,
    Whisper,
    Idle,
}
impl PetSignal {
    #[allow(dead_code, reason = "multi-format backend scaffolding")]
    fn name(self) -> &'static str {
        match self {
            Self::Thinking => "thinking",
            Self::Working => "working",
            Self::Result => "result",
            Self::Waiting => "waiting",
            Self::Success => "success",
            Self::Error => "error",
            Self::Click => "click",
            Self::Whisper => "whisper",
            Self::Idle => "idle",
        }
    }
}

#[allow(dead_code, reason = "multi-format backend scaffolding")]
fn bubble_metrics(pet_size: f64) -> BubbleMetrics {
    let f = (pet_size * 0.0455).clamp(14.0, 21.0);
    let tail_h = (f * 0.3736).clamp(6.0, 9.0);
    BubbleMetrics {
        font_px: (f * 0.7473).clamp(12.5, 15.5),
        pad_x: (f * 0.6593).clamp(10.0, 15.0),
        pad_y: (f * 0.4835).clamp(8.0, 12.0),
        radius: (f * 0.7692).clamp(12.0, 17.0),
        tail_h,
        tail_w: tail_h * 2.2,
        min_w: (f * 2.1978).clamp(56.0, 84.0),
        max_w: (f * 10.989).clamp(180.0, 240.0).min(pet_size.max(180.0)),
        meme_w: (f * 7.4725)
            .clamp(112.0, 168.0)
            .min((pet_size * 0.42).max(112.0)),
        shadow_pad: BUBBLE_SHADOW_PAD,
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
    pub fn try_start(
        compositor: &wl_compositor::WlCompositor,
        layer_shell: &ZwlrLayerShellV1,
        qh: &QueueHandle<super::WaylandState>,
        outputs: &OutputSet,
        config: &Config,
    ) -> Option<Self> {
        let entries = bot_glance_shared::pet::catalog::discover(config);
        for entry in
            bot_glance_shared::pet::catalog::candidates(&entries, config.pet.selected.trim())
        {
            let fallback_root = || PetRoots {
                package_root: entry.root().to_path_buf(),
                user_root: entry.root().to_path_buf(),
            };
            let (pet_cfg, first_anim, visual, geometry, roots) = match &entry.source {
                bot_glance_shared::pet::catalog::Source::Video(roots, pet, name, path) => (
                    (**pet).clone(),
                    Some((name.clone(), path.clone())),
                    VisualBackend::Video,
                    PetFrameGeometry::video(pet.size.clamp(120., 960.)),
                    roots.clone(),
                ),
                bot_glance_shared::pet::catalog::Source::Sprite(dir) => {
                    let Ok(sheet) = bot_glance_shared::pet::codex::Sheet::open(dir) else {
                        continue;
                    };
                    let size = config.pet.codex.size as f64;
                    let Ok(raw) = sheet.frame("idle", 0) else {
                        continue;
                    };
                    let Ok(image) = raw.fit(size as u32, size as u32, config.pet.codex.pixel_crisp)
                    else {
                        continue;
                    };
                    let hit = sheet
                        .atlas
                        .hit
                        .map(|h| {
                            let k = size / sheet.atlas.w as f64;
                            bot_glance_shared::pet::geometry::HitRect {
                                x: h.x * k,
                                y: h.y * k,
                                width: h.width * k,
                                height: h.height * k,
                            }
                        })
                        .or_else(|| {
                            image.bounds().map(|b| {
                                let k = size / image.height as f64;
                                bot_glance_shared::pet::geometry::HitRect {
                                    x: b.x as f64 * k,
                                    y: b.y as f64 * k,
                                    width: b.width as f64 * k,
                                    height: b.height as f64 * k,
                                }
                            })
                        })
                        .unwrap_or(bot_glance_shared::pet::geometry::HitRect {
                            x: 0.,
                            y: 0.,
                            width: size,
                            height: size,
                        });
                    let geometry = PetFrameGeometry::image(size, size, hit);
                    let duration = sheet.atlas.clips.get("idle")?.duration("idle", 0) as u64;
                    let visual = VisualBackend::Codex {
                        sheet,
                        state: "idle".to_owned(),
                        frame: 0,
                        deadline: Instant::now() + Duration::from_millis(duration),
                        once: false,
                        physics_throw: config.pet.codex.physics_throw,
                        return_state: "idle".into(),
                        pixel_crisp: config.pet.codex.pixel_crisp,
                        current: image,
                    };
                    (
                        PetInstanceConfig {
                            id: entry.id.clone(),
                            name: entry.name.clone(),
                            size,
                            size_percent: None,
                            balance_enabled: config.pet.balance_enabled,
                            whisper_enabled: true,
                            work_status_enabled: true,
                            fixed_enabled: !config.pet.codex.patrol,
                            display: bot_glance_shared::pet::config::Display::Desktop,
                            position: bot_glance_shared::pet::config::PositionSpec::default(),
                            whisper_prompt: None,
                            asset_root: entry.id.clone(),
                            extra: false,
                            entry: std::sync::Arc::new(Default::default()),
                        },
                        None,
                        visual,
                        geometry,
                        fallback_root(),
                    )
                }
                bot_glance_shared::pet::catalog::Source::Portrait(dir) => {
                    let Ok(manifest) = bot_glance_shared::pet::portrait::Portrait::open(dir) else {
                        continue;
                    };
                    let mut images = std::collections::BTreeMap::new();
                    for key in manifest.states.keys() {
                        let Ok(image) = manifest
                            .image(key)
                            .and_then(|i| i.fit(2048, 2048, false).map_err(std::io::Error::other))
                        else {
                            images.clear();
                            break;
                        };
                        images.insert(key.clone(), image);
                    }
                    let Some(image) = images.get("idle").cloned() else {
                        continue;
                    };
                    let scale = manifest.size as f64 / image.height as f64;
                    let alpha =
                        image
                            .bounds()
                            .unwrap_or(bot_glance_shared::pet::image::PixelRect {
                                x: 0,
                                y: 0,
                                width: image.width,
                                height: image.height,
                            });
                    let geometry = PetFrameGeometry::image(
                        image.width as f64 * scale,
                        image.height as f64 * scale,
                        bot_glance_shared::pet::geometry::HitRect {
                            x: alpha.x as f64 * scale,
                            y: alpha.y as f64 * scale,
                            width: alpha.width as f64 * scale,
                            height: alpha.height as f64 * scale,
                        },
                    );
                    let fade_ms = manifest.fade_ms;
                    let breath_started = Instant::now();
                    let visual = VisualBackend::Portrait {
                        manifest,
                        images,
                        state: "idle".to_owned(),
                        current: image,
                        prior: None,
                        changed_at: Instant::now(),
                        fade_ms,
                        once_until: None,
                        return_state: "idle".to_owned(),
                        breath_started,
                    };
                    (
                        PetInstanceConfig {
                            id: entry.id.clone(),
                            name: entry.name.clone(),
                            size: geometry.w,
                            size_percent: None,
                            balance_enabled: config.pet.balance_enabled,
                            whisper_enabled: true,
                            work_status_enabled: true,
                            fixed_enabled: false,
                            display: bot_glance_shared::pet::config::Display::Desktop,
                            position: bot_glance_shared::pet::config::PositionSpec::default(),
                            whisper_prompt: None,
                            asset_root: entry.id.clone(),
                            extra: false,
                            entry: std::sync::Arc::new(Default::default()),
                        },
                        None,
                        visual,
                        geometry,
                        fallback_root(),
                    )
                }
            };
            let instance = NativePetInstance::create(
                compositor,
                layer_shell,
                qh,
                outputs,
                &roots,
                config,
                pet_cfg,
                first_anim,
                visual,
                geometry,
            );
            return Some(Self {
                instances: vec![instance],
                roots,
                done_toast_secs: config.widget.done_toast_secs,
                long_press_ms: config.widget.long_press_ms,
                quota_cfg: config.pet.quota.clone(),
                magpie_url: config.pet.magpie_url.clone(),
                balance_enabled: config.pet.balance_enabled,
                quota_tracker: quota::Tracker::default(),
                quota_readings: Vec::new(),
                last_quota_poll: None,
                quota_rx: None,
                quota_manual_pending: false,
            });
        }
        None
    }

    pub fn apply_config(&mut self, config: &Config) {
        self.done_toast_secs = config.widget.done_toast_secs;
        self.long_press_ms = config.widget.long_press_ms;
        if self.quota_cfg != config.pet.quota
            || self.magpie_url != config.pet.magpie_url
            || self.balance_enabled != config.pet.balance_enabled
        {
            // 每次请求独占一个通道；丢弃接收端后，旧线程不可能写回新规则的基线。
            self.quota_rx = None;
            self.quota_manual_pending = false;
            self.last_quota_poll = None;
            self.quota_tracker = quota::Tracker::default();
            self.quota_readings.clear();
            self.quota_cfg = config.pet.quota.clone();
            self.magpie_url = config.pet.magpie_url.clone();
            self.balance_enabled = config.pet.balance_enabled;
            for inst in &mut self.instances {
                if inst.bubble.is_quota {
                    inst.clear_bubble();
                }
            }
        }
        if !config.pet.lines_file.trim().is_empty() {
            let _ = lines::load(&config.pet.lines_file);
        } else {
            lines::clear();
        }
        for inst in &mut self.instances {
            inst.body_surface.set_layer(&config.pet.layer);
            inst.bubble_surface.set_layer(&config.pet.layer);
            inst.work.refresh_lines();
        }
    }

    pub(super) fn check_positions(&mut self, config: &Config, old: &Config, outputs: &OutputSet) {
        if outputs.outputs.is_empty() || config.pet.positions == old.pet.positions {
            return;
        }
        let areas = outputs.areas();
        for inst in &mut self.instances {
            // 自己的落点写回同样会触发监听；正常落点不再应用一次，也不打断下一次拖动。
            let saved = config.pet.positions.get(&inst.id);
            if inst.in_motion() || saved == old.pet.positions.get(&inst.id) {
                continue;
            }
            let Some(pos) = saved else {
                continue;
            };
            let size = inst.metrics.size;
            let restored = gd::restore_pet_body(pos.monitor.as_deref(), pos.x, pos.y, &areas, size);
            if restored
                .is_some_and(|(index, point)| !gd::pet_reachable(areas[index].area, point, size))
            {
                inst.return_home(outputs);
            }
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
            .and_then(|i| i.work.state)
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
        if anim && inst.visual.is_raster() {
            let _ = inst.set_visual_state("whisper", true);
        } else if anim {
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

    pub fn place_pet_at(
        &mut self,
        pet_id: &str,
        x: f64,
        y: f64,
        outputs: &OutputSet,
    ) -> Option<(f64, f64)> {
        let inst = self.instances.iter_mut().find(|i| i.id == pet_id)?;
        if !outputs.outputs.is_empty()
            && !outputs
                .areas()
                .iter()
                .any(|area| inst.geometry.reachable(area.area, (x, y)))
        {
            inst.return_home(outputs);
            return Some(inst.box_pos);
        }
        inst.stop_motion();
        inst.move_body(outputs, (x, y));
        inst.save_position(outputs);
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
                if let Some(input) = watch_input {
                    self.handle_watch(input, now);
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
                let target = WorkTarget::bot(*backend, bot_id, conversation_id.clone());
                let current = self.instances.first().and_then(|i| i.work.state);
                self.apply_work_state(
                    target,
                    bot_event_work_state(*state, summary, current),
                    task.as_deref(),
                    progress.clone(),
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
                let session = delta_conv
                    .as_ref()
                    .or(conversation_id.as_ref())
                    .unwrap_or(run_id);
                let inst = self.instances.first()?;
                if !inst
                    .work
                    .target
                    .as_ref()
                    .is_some_and(|t| t.matches_stream(*backend, session))
                {
                    self.apply_work_state(
                        WorkTarget {
                            backend: *backend,
                            bot_id: None,
                            conversation: Some(session.clone()),
                            watch: false,
                        },
                        Some(WorkState::Working),
                        None,
                        None,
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
        if let Some(inst) = self.instances.first_mut() {
            if inst
                .work
                .target
                .as_ref()
                .is_some_and(|t| t.backend == backend)
            {
                inst.work = WorkDisplay::default();
            }
            if inst
                .bubble
                .work_target
                .as_ref()
                .is_some_and(|t| t.backend == backend)
            {
                inst.clear_bubble();
            }
        }
    }

    fn handle_watch(&mut self, input: WatchInput, now: Instant) {
        let Some(inst) = self.instances.first_mut() else {
            return;
        };
        if let Some(snap) = watch_snapshot(&mut inst.work_machine, input, now) {
            self.apply_work_state(
                WorkTarget {
                    backend: BackendId::Dsh,
                    bot_id: None,
                    conversation: snap.session_id,
                    watch: true,
                },
                snap.state,
                snap.task.as_deref(),
                snap.progress,
            );
        }
    }

    fn raster_work_state(state: WorkState) -> (&'static str, bool) {
        match state {
            WorkState::Thinking => ("thinking", false),
            WorkState::Working => ("working", false),
            WorkState::Result => ("result", false),
            WorkState::Waiting => ("waiting", false),
            WorkState::Success => ("success", true),
            WorkState::Error => ("error", true),
        }
    }

    fn apply_work_state(
        &mut self,
        target: WorkTarget,
        next: Option<WorkState>,
        task: Option<&str>,
        progress: Option<ProgressList>,
    ) {
        let Some(inst) = self.instances.first_mut() else {
            return;
        };
        if !inst.config.work_status_enabled || !inst.work.update(target, next, task, progress) {
            return;
        }
        let Some(next_state) = next else {
            if inst.visual.is_raster() {
                let _ = inst.set_visual_state("idle", false);
            }
            if inst.bubble.work_target.is_some() {
                inst.clear_bubble();
            }
            return;
        };
        if inst.is_sleeping() {
            return;
        }
        inst.present_work(Instant::now());
        if inst.visual.is_raster() {
            let (name, once) = Self::raster_work_state(next_state);
            let _ = inst.set_visual_state(name, once);
            return;
        }
        let mut rng = default_random;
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

    pub fn handle_menu_action(
        &mut self,
        pet_id: &str,
        action: &str,
        outputs: &OutputSet,
    ) -> Option<PetWorldAction> {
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
                pet_id: Some(inst.id.clone()),
                anchor: inst.body_anchor_rect(),
                text: None,
                paths: Vec::new(),
                force_open: false,
            })),
            "big_bang" => Some(PetWorldAction::push_ui(DaemonPush::OpenBigBang {
                pet_id: Some(inst.id.clone()),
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
                inst.return_home(outputs);
                None
            }
            "show_balance" if self.balance_enabled => {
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
                    pet_id: Some(inst.id.clone()),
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
                text: String::new(),
                image_path: Some(entry.path),
                image_name: Some(entry.name),
                ..Default::default()
            },
            Some(BUBBLE_DURATION_MS),
        );
    }

    fn spawn_quota_poll(&mut self) {
        if !self.balance_enabled || self.quota_rx.is_some() {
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

    fn quota_reply(&mut self, readings: Vec<QuotaReading>, manual: bool) -> Option<String> {
        if !self.balance_enabled {
            return None;
        }
        self.quota_readings = readings;
        let rules = &self.quota_cfg;
        // 手查也推进告警基线，但只回答选中的目标；静默台词不回退到拼接数字。
        let alert = self.quota_tracker.observe(&self.quota_readings, rules);
        if manual {
            let Some(row) =
                quota::select(&self.quota_readings, &rules.display).filter(|r| !r.stale)
            else {
                return Some(i18n::t("wt.pet.balance_unavailable"));
            };
            return BalanceReading::from(row).line("balance.query", &rules.source, None);
        }
        let alert = alert?;
        BalanceReading::from(&alert.reading).line(alert.scene, &rules.source, alert.threshold)
    }

    fn poll_quota_tick(&mut self) {
        if !self.balance_enabled {
            return;
        }
        if let Some(rx) = &self.quota_rx {
            match rx.try_recv() {
                Ok(result) => {
                    self.quota_rx = None;
                    let manual = std::mem::take(&mut self.quota_manual_pending);
                    if let Some(line) = self.quota_reply(result.unwrap_or_default(), manual) {
                        if let Some(inst) = self
                            .instances
                            .iter_mut()
                            .find(|i| manual || i.config.balance_enabled)
                        {
                            inst.set_bubble(
                                BubbleContent {
                                    text: compact_bubble_text(&line, 72),
                                    is_quota: true,
                                    ..Default::default()
                                },
                                Some(BUBBLE_DURATION_MS),
                            );
                        }
                    }
                }
                Err(std_mpsc::TryRecvError::Disconnected) => {
                    self.quota_rx = None;
                    self.quota_manual_pending = false;
                }
                Err(std_mpsc::TryRecvError::Empty) => {}
            }
        }
        if !self.instances.iter().any(|i| i.config.balance_enabled) {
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

    pub fn next_tick_deadline(&self, now: Instant, frame: Duration) -> Option<Instant> {
        let mut deadline: Option<Instant> = None;
        let mut include = |next: Option<Instant>| {
            deadline = match (deadline, next) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
        };
        for inst in &self.instances {
            include(inst.next_tick_deadline(now, self.long_press_ms, frame));
        }
        if self.balance_enabled
            && self
                .instances
                .iter()
                .any(|inst| inst.config.balance_enabled)
        {
            if self.quota_rx.is_some() {
                include(Some(now + Duration::from_millis(20)));
            } else {
                let interval = self
                    .instances
                    .first()
                    .and_then(|inst| inst.config.entry.events_refresh_sec.get("balance").copied())
                    .unwrap_or(balance::DEFAULT_REFRESH_SECS);
                if interval > 0.0 && interval.is_finite() {
                    let delay = Duration::from_secs_f64(interval);
                    include(Some(self.last_quota_poll.map_or(now, |last| last + delay)));
                }
            }
        }
        deadline
    }
    pub fn tick(&mut self, outputs: &OutputSet) {
        self.poll_quota_tick();
        let now = Instant::now();
        self.handle_watch(WatchInput::Tick(now), now);
        if let Some(inst) = self.instances.first_mut() {
            if !inst.is_sleeping()
                && (!inst.bubble.is_visible() || inst.bubble.work_target.is_some())
            {
                inst.present_work(now);
            }
        }
        for inst in &mut self.instances {
            let was_walking = inst.walk.is_active();
            inst.tick(&self.roots, outputs, self.long_press_ms);
            if was_walking && !inst.walk.is_active() {
                inst.recover_if_lost(outputs);
            }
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

    pub fn on_pointer_motion(
        &mut self,
        surface: &wl_surface::WlSurface,
        sx: f64,
        sy: f64,
        outputs: &OutputSet,
    ) {
        for inst in &mut self.instances {
            if inst.body_surface.matches_surface(surface) {
                inst.on_body_motion(sx, sy, &self.roots, self.long_press_ms, outputs);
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
            pet_id: None,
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

fn measure_bubble(
    bubble: &BubbleContent,
    meme_dims: Option<(i32, i32)>,
    m: BubbleMetrics,
) -> BubbleLayout {
    let fallback = BubbleLayout {
        card_w: 160.0,
        card_h: 44.0,
        progress_offset_y: None,
        meme_draw_w: 0.0,
        meme_draw_h: 0.0,
    };
    let Ok(surf) = cairo::ImageSurface::create(cairo::Format::ARgb32, 1, 1) else {
        return fallback;
    };
    let Ok(cr) = cairo::Context::new(&surf) else {
        return fallback;
    };

    let (meme_draw_w, meme_draw_h) = if let Some((iw, ih)) = meme_dims {
        let iw = f64::from(iw.max(1));
        let ih = f64::from(ih.max(1));
        let w = m.meme_w;
        let h = (w * ih / iw).clamp(72.0, m.meme_w * 1.35);
        (w, h)
    } else {
        (0.0, 0.0)
    };
    let has_meme = meme_draw_w > 0.0;
    let has_progress = bubble
        .progress
        .as_ref()
        .is_some_and(|p| !p.steps.is_empty());

    // 表情包气泡只裁剪显示表情包本身，不叠多余文案与外留白；
    // 若当前工作态还带有可展开进度清单，则仅在图片下方保留紧凑进度栏。
    if has_meme && !has_progress {
        return BubbleLayout {
            card_w: meme_draw_w,
            card_h: meme_draw_h,
            progress_offset_y: None,
            meme_draw_w,
            meme_draw_h,
        };
    }

    let max_text_w = m.max_w - m.pad_x * 2.0;
    let (tw, th) = make_text_layout(&cr, &bubble.text, m.font_px, false, max_text_w).pixel_size();
    let mut content_h = if has_meme {
        meme_draw_h
    } else {
        m.pad_y + f64::from(th)
    };
    let card_w = if has_progress {
        m.max_w
    } else {
        (f64::from(tw) + m.pad_x * 2.0).clamp(m.min_w, m.max_w)
    };
    let progress_offset_y = has_progress.then(|| {
        let top = content_h + 4.0;
        content_h = top + PROGRESS_BAR_H;
        for step in bubble.page_steps() {
            let (_, height) = step_layout(&cr, step, max_text_w).pixel_size();
            content_h += f64::from(height) + 3.0;
        }
        top
    });
    BubbleLayout {
        card_w,
        card_h: (content_h + m.pad_y).max(38.0),
        progress_offset_y,
        meme_draw_w,
        meme_draw_h,
    }
}

fn step_layout(cr: &cairo::Context, step: &ProgressStep, width: f64) -> pango::Layout {
    let glyph = match step.status {
        ProgressStepStatus::Completed => "✓",
        ProgressStepStatus::InProgress => "●",
        ProgressStepStatus::Pending => "○",
    };
    make_text_layout(cr, &format!("{glyph} {}", step.content), 12.0, false, width)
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

/// 采样表情包顶/底边缘背景色（用于气泡尾巴与表情包边缘无缝衔接，支持白底与深色全铺图）。
fn sample_meme_edge_colors(surf: &mut cairo::ImageSurface) -> ((f64, f64, f64), (f64, f64, f64)) {
    let default = ((1.0, 1.0, 1.0), (1.0, 1.0, 1.0));
    let w = surf.width();
    let h = surf.height();
    let stride = surf.stride();
    if w < 4 || h < 4 || stride < w * 4 {
        return default;
    }
    let Ok(data) = surf.data() else {
        return default;
    };
    let read_rgb = |px_x: i32, px_y: i32| -> (u8, u8, u8) {
        let offset = (px_y * stride + px_x * 4) as usize;
        if offset + 4 > data.len() {
            return (255, 255, 255);
        }
        let word = u32::from_ne_bytes([
            data[offset],
            data[offset + 1],
            data[offset + 2],
            data[offset + 3],
        ]);
        (
            ((word >> 16) & 0xff) as u8,
            ((word >> 8) & 0xff) as u8,
            (word & 0xff) as u8,
        )
    };

    let corners = [
        read_rgb(2, 2),
        read_rgb(w - 3, 2),
        read_rgb(2, h - 3),
        read_rgb(w - 3, h - 3),
    ];
    let near_white: Vec<(u8, u8, u8)> = corners
        .iter()
        .copied()
        .filter(|&(r, g, b)| r >= 238 && g >= 238 && b >= 238)
        .collect();
    if near_white.len() >= 2 {
        let n = near_white.len() as f64;
        let r = near_white.iter().map(|c| f64::from(c.0)).sum::<f64>() / (n * 255.0);
        let g = near_white.iter().map(|c| f64::from(c.1)).sum::<f64>() / (n * 255.0);
        let b = near_white.iter().map(|c| f64::from(c.2)).sum::<f64>() / (n * 255.0);
        return ((r, g, b), (r, g, b));
    }

    let avg = |a: (u8, u8, u8), b: (u8, u8, u8)| -> (f64, f64, f64) {
        (
            (f64::from(a.0) + f64::from(b.0)) / 510.0,
            (f64::from(a.1) + f64::from(b.1)) / 510.0,
            (f64::from(a.2) + f64::from(b.2)) / 510.0,
        )
    };
    (avg(corners[0], corners[1]), avg(corners[2], corners[3]))
}

#[allow(
    clippy::too_many_arguments,
    reason = "Cairo bubble renderer takes layout, metrics, orientation, content, optional meme surface, and edge colors"
)]
fn draw_bubble_card(
    cr: &cairo::Context,
    total_w: f64,
    layout: BubbleLayout,
    m: BubbleMetrics,
    tail_on_top: bool,
    bubble: &BubbleContent,
    meme: Option<&cairo::ImageSurface>,
    meme_edges: ((f64, f64, f64), (f64, f64, f64)),
) {
    let x = ((total_w - layout.card_w) * 0.5).max(m.shadow_pad);
    let y = if tail_on_top {
        m.shadow_pad + m.tail_h
    } else {
        m.shadow_pad
    };
    let has_progress = bubble
        .progress
        .as_ref()
        .is_some_and(|p| !p.steps.is_empty());

    // 柔和多层投影（无 1px 线框描边，对齐 dsh-pet 磨砂白圆泡观感）
    for (expand, dy, alpha) in [
        (5.0, 5.0, 0.024),
        (3.0, 3.5, 0.032),
        (1.5, 2.0, 0.042),
        (0.0, 1.0, 0.052),
    ] {
        bubble_outline_path(
            cr,
            x - expand,
            y + dy - expand * 0.35,
            layout.card_w + expand * 2.0,
            layout.card_h + expand * 1.35,
            m.radius + expand * 0.5,
            m.tail_w,
            m.tail_h,
            tail_on_top,
        );
        cr.set_source_rgba(0.04, 0.06, 0.09, alpha);
        let _ = cr.fill();
    }

    // 主体 + 尾巴单路径无缝填充：纯表情包气泡用采样到的边缘底色，文字/进度气泡用磨砂纯白
    bubble_outline_path(
        cr,
        x,
        y,
        layout.card_w,
        layout.card_h,
        m.radius,
        m.tail_w,
        m.tail_h,
        tail_on_top,
    );
    if meme.is_some() && !has_progress {
        let (r, g, b) = if tail_on_top {
            meme_edges.0
        } else {
            meme_edges.1
        };
        cr.set_source_rgba(r, g, b, 1.0);
    } else {
        cr.set_source_rgba(1.0, 1.0, 1.0, 0.95);
    }
    let _ = cr.fill();

    let max_text_w = layout.card_w - m.pad_x * 2.0;

    if let Some(img) = meme {
        // 直接按气泡圆角满幅裁剪绘制表情包，不显示冗余文案
        let iw = f64::from(img.width().max(1));
        let ih = f64::from(img.height().max(1));
        let draw_w = layout.meme_draw_w;
        let draw_h = layout.meme_draw_h;
        let img_x = x + (layout.card_w - draw_w) * 0.5;
        let _ = cr.save();
        rounded_rect_path(cr, x, y, layout.card_w, layout.card_h, m.radius);
        cr.clip();
        cr.translate(img_x, y);
        cr.scale(draw_w / iw, draw_h / ih);
        let _ = cr.set_source_surface(img, 0.0, 0.0);
        cr.source().set_filter(cairo::Filter::Bilinear);
        let _ = cr.paint();
        let _ = cr.restore();
    } else if !bubble.text.trim().is_empty() {
        let text_layout = make_text_layout(cr, &bubble.text, m.font_px, false, max_text_w);
        cr.set_source_rgba(0.17, 0.17, 0.17, 0.96);
        cr.move_to(x + m.pad_x, y + m.pad_y);
        text::show_layout(cr, &text_layout);
    }

    if let Some(top) = layout.progress_offset_y {
        let mut cur_y = y + top;
        let label = |s: &str, center: f64| {
            let line = make_text_layout(cr, s, 12.0, true, max_text_w);
            let (w, h) = line.pixel_size();
            cr.move_to(
                x + center - f64::from(w) * 0.5,
                cur_y + (PROGRESS_BAR_H - f64::from(h)) * 0.5,
            );
            text::show_layout(cr, &line);
        };
        cr.set_source_rgba(0.06, 0.45, 0.41, 0.96);
        if bubble.progress_page.is_some() && bubble.page_count() > 1 {
            label("◀", PAGE_ARROW_W * 0.5);
            label("▶", layout.card_w - PAGE_ARROW_W * 0.5);
        }
        let header = progress::toggle(bubble.progress_page, bubble.page_count());
        label(&header, layout.card_w * 0.5);
        cur_y += PROGRESS_BAR_H;
        for step in bubble.page_steps() {
            let rgba = match step.status {
                ProgressStepStatus::Completed => (0.12, 0.52, 0.36, 0.90),
                ProgressStepStatus::InProgress => (0.06, 0.48, 0.44, 0.98),
                ProgressStepStatus::Pending => (0.38, 0.44, 0.48, 0.88),
            };
            let line = step_layout(cr, step, max_text_w);
            cr.set_source_rgba(rgba.0, rgba.1, rgba.2, rgba.3);
            cr.move_to(x + m.pad_x, cur_y);
            text::show_layout(cr, &line);
            cur_y += f64::from(line.pixel_size().1) + 3.0;
        }
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "Unified bubble+tail Cairo path geometry needs rect, radius, tail size, and orientation"
)]
fn bubble_outline_path(
    cr: &cairo::Context,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    r: f64,
    tail_w: f64,
    tail_h: f64,
    tail_on_top: bool,
) {
    let r = r.min(w * 0.5).min(h * 0.5);
    let cx = x + w * 0.5;
    let half = (tail_w * 0.5).min((w * 0.5 - r).max(4.0));

    cr.new_path();
    cr.move_to(x + r, y);
    if tail_on_top {
        cr.line_to(cx - half, y);
        cr.curve_to(
            cx - half * 0.45,
            y - tail_h * 0.55,
            cx - 2.0,
            y - tail_h,
            cx,
            y - tail_h,
        );
        cr.curve_to(
            cx + 2.0,
            y - tail_h,
            cx + half * 0.45,
            y - tail_h * 0.55,
            cx + half,
            y,
        );
    }
    cr.arc(x + w - r, y + r, r, -PI * 0.5, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, PI * 0.5);
    if !tail_on_top {
        cr.line_to(cx + half, y + h);
        cr.curve_to(
            cx + half * 0.45,
            y + h + tail_h * 0.55,
            cx + 2.0,
            y + h + tail_h,
            cx,
            y + h + tail_h,
        );
        cr.curve_to(
            cx - 2.0,
            y + h + tail_h,
            cx - half * 0.45,
            y + h + tail_h * 0.55,
            cx - half,
            y + h,
        );
    }
    cr.arc(x + r, y + h - r, r, PI * 0.5, PI);
    cr.arc(x + r, y + r, r, PI, PI * 1.5);
    cr.close_path();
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

#[cfg(test)]
mod work_quota_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meme_bubble_crops_to_image_without_caption_text() {
        let m = BubbleMetrics::for_pet(462.0);
        // 与 dsh-pet 462px 默认宠物下的 157px 配图比例对齐（误差 < 2px）
        assert!(
            (m.meme_w - 157.0).abs() < 2.0,
            "expected ~157px meme width at 462px pet, got {}",
            m.meme_w
        );
        let bubble = BubbleContent {
            text: "Ciallo~ 即使带了文案也不应在表情包气泡里撑高卡片".to_owned(),
            image_path: Some(PathBuf::from("Ciallo.png")),
            image_name: Some("Ciallo".to_owned()),
            ..Default::default()
        };
        let layout = measure_bubble(&bubble, Some((384, 384)), m);
        assert!(
            (layout.card_w - m.meme_w).abs() < 0.01 && (layout.card_h - m.meme_w).abs() < 0.01,
            "meme-only bubble should tightly crop to meme size without caption height (w={}, h={}, meme_w={})",
            layout.card_w,
            layout.card_h,
            m.meme_w
        );
        let wide = measure_bubble(&bubble, Some((384, 288)), m);
        assert!(
            (wide.card_h - m.meme_w * 0.75).abs() < 1.0,
            "non-square meme should preserve aspect ratio (h={})",
            wide.card_h
        );
    }

    #[test]
    fn text_only_bubble_remains_compact() {
        let m = BubbleMetrics::for_pet(462.0);
        let bubble = BubbleContent {
            text: "搞定啦！".to_owned(),
            ..Default::default()
        };
        let layout = measure_bubble(&bubble, None, m);
        assert_eq!(layout.meme_draw_w, 0.0);
        assert!(layout.card_h < 80.0);
        assert!(layout.card_w < 160.0);
    }

    #[test]
    fn codex_work_states_map_to_sheet_rows() {
        assert_eq!(codex_state_name("thinking"), "review");
        assert_eq!(codex_state_name("result"), "review");
        assert_eq!(codex_state_name("working"), "running");
        assert_eq!(codex_state_name("waiting"), "waiting");
        assert_eq!(codex_state_name("success"), "jumping");
        assert_eq!(codex_state_name("error"), "failed");
        assert_eq!(codex_state_name("running-left"), "running-left");
    }
    #[test]
    fn raster_work_states_map_to_static_portrait_slots() {
        assert_eq!(
            NativePetWorld::raster_work_state(WorkState::Thinking),
            ("thinking", false)
        );
        assert_eq!(
            NativePetWorld::raster_work_state(WorkState::Working),
            ("working", false)
        );
        assert_eq!(
            NativePetWorld::raster_work_state(WorkState::Result),
            ("result", false)
        );
        assert_eq!(
            NativePetWorld::raster_work_state(WorkState::Waiting),
            ("waiting", false)
        );
        assert_eq!(
            NativePetWorld::raster_work_state(WorkState::Success),
            ("success", true)
        );
        assert_eq!(
            NativePetWorld::raster_work_state(WorkState::Error),
            ("error", true)
        );
    }
}
